//! Mails holen: liest die Ordner eines Postfachs nur lesend (EXAMINE, UID SEARCH, UID FETCH mit
//! BODY.PEEK) und übergibt jede Nachricht an `mail:import`, wie der IMAP-Importeur. Gesetzt,
//! verschoben oder gelöscht wird nichts.
//!
//! Der Stand je Verbindung hält je Ordner UIDVALIDITY, die nächste UID und die UIDs, die noch einmal
//! versucht werden. Ein Durchgang endet an seiner Grenze (Zahl, Bytes) und setzt beim nächsten fort.

use std::collections::BTreeMap;
use std::path::Path;

use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::imap::{Fetched, Folder, Session};

/// The drone up to 0.3.0 left out messages over 16 MiB. They are looked up once more by the size the
/// server names; DavMail is set to name the size in Exchange (`imapAlwaysApproxMsgSize`), below the one
/// of the message itself. Asked for the exact size it would load every message as a whole.
const ONCE_LEFT_OUT: u64 = 10 << 20;
/// A read waits this long for a large message, else as long as the session was opened with.
const PATIENCE: std::time::Duration = std::time::Duration::from_secs(300);
const PATIENCE_ELSE: std::time::Duration = std::time::Duration::from_secs(120);
/// So viele gleiche Fehler bei neuen Nachrichten hintereinander beenden den Durchgang: die Ursache
/// ist nicht die Nachricht.
pub const SAME_FAILURE_STOP: u32 = 5;
/// Abstand der Wiederholungen einer abgewiesenen Nachricht: 1 h, 4 h, dann täglich.
pub fn retry_gap(tries: u32) -> u64 {
    match tries {
        0 | 1 => 3600,
        2 => 4 * 3600,
        _ => 24 * 3600,
    }
}

/// Eine abgewiesene Nachricht: Versuche, frühestens wieder (Unix-Sekunden), letzter Fehler.
#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct Retry {
    pub tries: u32,
    pub next_at: u64,
    #[serde(default)]
    pub error: String,
}

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct FolderState {
    pub uidvalidity: u64,
    /// Nächste UID, die noch nicht angesehen wurde.
    pub next: u64,
    /// Abgewiesene UIDs.
    #[serde(default)]
    pub retry: BTreeMap<u64, Retry>,
    /// Leitungsfehler (Abbruch, Zeitüberschreitung) beim Holen je UID: ab `LINE_TRIES` gilt die
    /// Nachricht als abgewiesen, damit sie den Ordner nicht für immer aufhält.
    #[serde(default)]
    pub line_fails: BTreeMap<u64, u32>,
    /// Answers 500 to the import of a message, per UID. From `SERVER_TRIES` on the drone goes on to
    /// the next message: if the kernel takes a decision there, this one counts as refused and does
    /// not hold up the mailbox; if it fails there as well, the kernel is down and nothing is booked.
    #[serde(default)]
    pub server_fails: BTreeMap<u64, u32>,
    /// Large messages an earlier version left out are noted in `retry`.
    #[serde(default)]
    pub large_seen: bool,
    /// How far the looking for them has come: the UIDs below are done.
    #[serde(default)]
    pub large_next: u64,
}

/// So oft darf das Holen einer Nachricht die Leitung abbrechen, bevor sie als abgewiesen gilt.
pub const LINE_TRIES: u32 = 3;
pub const SERVER_TRIES: u32 = 3;

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
pub struct State {
    pub version: u32,
    pub folders: BTreeMap<String, FolderState>,
    #[serde(default)]
    pub imported: u64,
    #[serde(default)]
    pub skipped: u64,
    /// Ordner, bei dem die letzte Scheibe stand: die nächste fährt dort fort.
    #[serde(default)]
    pub cursor: Option<String>,
}

impl State {
    /// Offene Wiederholungen über alle Ordner.
    pub fn open_retries(&self) -> usize {
        self.folders.values().map(|f| f.retry.len()).sum()
    }
}

impl State {
    pub fn load(path: &Path) -> Result<State, String> {
        match std::fs::read(path) {
            Ok(b) => {
                let s: State = serde_json::from_slice(&b)
                    .map_err(|e| format!("Stand {}: {e}", path.display()))?;
                if s.version != 1 {
                    return Err(format!("Stand {}: Fassung {}", path.display(), s.version));
                }
                Ok(s)
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(State {
                version: 1,
                ..Default::default()
            }),
            Err(e) => Err(format!("Stand {}: {e}", path.display())),
        }
    }

    /// Schreibt atomar (temporäre Datei, Umbenennen, Verzeichnis sichern), Rechte 600.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        use std::io::Write;
        use std::os::unix::fs::OpenOptionsExt;
        let dir = path.parent().ok_or("Stand ohne Verzeichnis")?;
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let tmp = path.with_extension("tmp");
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&tmp)
            .map_err(|e| format!("Stand {}: {e}", tmp.display()))?;
        f.write_all(&serde_json::to_vec(self).map_err(|e| e.to_string())?)
            .map_err(|e| e.to_string())?;
        f.sync_all().map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, path).map_err(|e| e.to_string())?;
        if let Ok(d) = std::fs::File::open(dir) {
            let _ = d.sync_all();
        }
        Ok(())
    }
}

/// Fehler des Kerns, wie das Holen sie unterscheidet.
#[derive(Debug)]
pub enum KernError {
    /// Netz, Zeitüberschreitung, 5xx: Durchgang beenden, nichts buchen.
    Infra(String),
    /// 401/403: gilt für jede Nachricht, Import anhalten.
    Auth(String),
    /// Abweisung mit Kennung und Parametern.
    Refused(String, Value),
}

/// Was das Holen vom Kern braucht (im Test ersetzt).
pub trait Importer {
    /// Uploads bytes and answers the ticket to hand on. The same `key` again answers the same
    /// ticket while the last one is not released: a repeated import then has the same body.
    fn upload(&self, bytes: &[u8], key: &str) -> Result<String, KernError>;
    /// Opens an upload in parts and answers its address.
    fn open(&self) -> Result<String, KernError>;
    /// Sends one part, numbered from 1.
    fn part(&self, session: &str, n: u32, bytes: &[u8]) -> Result<(), KernError>;
    /// Puts the parts together and answers the ticket.
    fn complete(&self, session: &str, parts: u32, sha256: &str) -> Result<String, KernError>;
    /// Gives up an upload in parts; a failure does no harm.
    fn abandon(&self, session: &str);
    fn import(&self, body: &Value, key: &str) -> Result<Value, KernError>;
    /// Notes at a mail stored before where it was found as well.
    fn add_source(&self, mail: &str, account: &str, folder: &str) -> Result<(), String>;
    /// Gives up a ticket nobody took; a failure does no harm, the ticket ends by itself.
    fn release(&self, ticket: &str);
}

/// The upload token of the drone and the last ticket.
#[derive(Default)]
pub struct Uploads {
    /// token, path of the upload address, time to ask for a new one
    token: Option<(String, String, std::time::Instant)>,
    /// key of the message, its ticket
    last: Option<(String, String)>,
}

/// An upload token is used this long; the kernel takes it for an hour unless set otherwise.
const UPLOAD_TOKEN_USE: std::time::Duration = std::time::Duration::from_secs(1800);

/// Somebody paused the channel of the mailbox: wait, without an error.
pub const PAUSED: &str = "dms.channel_paused";

/// Refusals that pass by themselves: end the pass, book nothing.
const LATER: [&str; 5] = [
    "upload.too_many",
    "upload.staging_full",
    "upload.completing",
    "ticket.too_many",
    "idempotency.in_progress",
];

pub(crate) fn kern_error(r: Result<ureq::Response, ureq::Error>) -> Result<Value, KernError> {
    match r {
        Ok(x) => x
            .into_json()
            .map_err(|e| KernError::Infra(format!("Antwort: {e}"))),
        Err(ureq::Error::Status(code, x)) => {
            let v: Value = x.into_json().unwrap_or(Value::Null);
            let id: String = v
                .get("error_id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || "._-".contains(*c))
                .take(100)
                .collect();
            match code {
                401 | 403 if id.is_empty() || id.starts_with("auth.") => {
                    Err(KernError::Auth(format!("Kern {code}")))
                }
                _ if LATER.contains(&id.as_str()) => {
                    Err(KernError::Infra(format!("Kern {code}: {id}")))
                }
                429 | 500..=599 => Err(KernError::Infra(format!("Kern {code}: {id}"))),
                _ => Err(KernError::Refused(
                    if id.is_empty() {
                        format!("http.{code}")
                    } else {
                        id
                    },
                    v.get("params").cloned().unwrap_or(Value::Null),
                )),
            }
        }
        Err(e) => Err(KernError::Infra(format!("Kern: {e}"))),
    }
}

/// The path of the upload address. Its host is left out: the kernel builds it from the request, and
/// the drone sends to the kernel it is set up for, nowhere else.
fn upload_path(url: &str) -> Option<String> {
    let at = url.find("/upload/")?;
    let tenant = &url[at + "/upload/".len()..];
    (!tenant.is_empty() && tenant.chars().all(|c| c.is_ascii_hexdigit() || c == '-'))
        .then(|| url[at..].to_string())
}

impl crate::deposit::Kern {
    /// The current upload token with the path to send to, a new one if `fresh` or too old.
    fn upload_token(&self, up: &mut Uploads, fresh: bool) -> Result<(String, String), KernError> {
        if let Some((token, path, until)) = &up.token {
            if !fresh && std::time::Instant::now() < *until {
                return Ok((token.clone(), path.clone()));
            }
        }
        up.token = None;
        let v = kern_error(self.req("POST", "/v1/upload-tokens").call())?;
        let text = |k: &str| v.get(k).and_then(Value::as_str).unwrap_or_default();
        let (token, path) = (text("token").to_string(), upload_path(text("url")));
        let Some(path) = path.filter(|_| !token.is_empty()) else {
            return Err(KernError::Infra("answer without an upload address".into()));
        };
        up.token = Some((
            token.clone(),
            path.clone(),
            std::time::Instant::now() + UPLOAD_TOKEN_USE,
        ));
        Ok((token, path))
    }
}

impl Importer for crate::deposit::Kern {
    fn upload(&self, bytes: &[u8], key: &str) -> Result<String, KernError> {
        let mut up = self.uploads.lock().unwrap_or_else(|p| p.into_inner());
        if let Some((_, ticket)) = up.last.as_ref().filter(|(k, _)| k == key) {
            return Ok(ticket.clone());
        }
        let sum: String = Sha256::digest(bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let mut fresh = false;
        let v = loop {
            let (token, path) = self.upload_token(&mut up, fresh)?;
            let sent = kern_error(
                self.upload_req(
                    "POST",
                    &format!("{path}?single=1&mediaType=message/rfc822&sha256={sum}"),
                    &token,
                )
                .send_bytes(bytes),
            );
            match sent {
                // the token ended early: once more with a new one
                Err(KernError::Refused(id, _))
                    if !fresh
                        && matches!(id.as_str(), "upload.token_expired" | "upload.bad_token") =>
                {
                    fresh = true;
                }
                other => break other?,
            }
        };
        let ticket = v
            .get("ticket")
            .and_then(Value::as_str)
            .map(String::from)
            .ok_or_else(|| KernError::Infra("answer without a ticket".into()))?;
        up.last = Some((key.to_string(), ticket.clone()));
        Ok(ticket)
    }
    fn open(&self) -> Result<String, KernError> {
        let mut up = self.uploads.lock().unwrap_or_else(|p| p.into_inner());
        // a new token: it has to last for all the parts
        let (token, path) = self.upload_token(&mut up, true)?;
        let v = kern_error(
            self.upload_req("POST", &format!("{path}/sessions"), &token)
                .call(),
        )?;
        let id = v.get("id").and_then(Value::as_str).unwrap_or_default();
        // base64url: letters, digits, `-` and `_`
        if id.is_empty()
            || !id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err(KernError::Infra("answer without an upload session".into()));
        }
        Ok(format!("{path}/sessions/{id}"))
    }
    fn part(&self, session: &str, n: u32, bytes: &[u8]) -> Result<(), KernError> {
        let mut up = self.uploads.lock().unwrap_or_else(|p| p.into_inner());
        let (token, _) = self.upload_token(&mut up, false)?;
        kern_error(
            self.upload_req("PUT", &format!("{session}/parts/{n}"), &token)
                .send_bytes(bytes),
        )
        .map(|_| ())
    }
    fn complete(&self, session: &str, parts: u32, sha256: &str) -> Result<String, KernError> {
        let mut up = self.uploads.lock().unwrap_or_else(|p| p.into_inner());
        let (token, _) = self.upload_token(&mut up, false)?;
        let v = kern_error(
            self.upload_req("POST", &format!("{session}/complete"), &token)
                .send_json(
                    json!({"parts": parts, "sha256": sha256, "mediaType": "message/rfc822"}),
                ),
        )?;
        v.get("ticket")
            .and_then(Value::as_str)
            .map(String::from)
            .ok_or_else(|| KernError::Infra("answer without a ticket".into()))
    }
    fn abandon(&self, session: &str) {
        let mut up = self.uploads.lock().unwrap_or_else(|p| p.into_inner());
        if let Ok((token, _)) = self.upload_token(&mut up, false) {
            let _ = self.upload_req("DELETE", session, &token).call();
        }
    }
    fn release(&self, ticket: &str) {
        let mut up = self.uploads.lock().unwrap_or_else(|p| p.into_inner());
        up.last.take_if(|(_, t)| t == ticket);
        drop(up);
        let _ = self
            .req("POST", "/v1/tickets/release")
            .send_json(json!({ "ticket": ticket }));
    }
    fn import(&self, body: &Value, key: &str) -> Result<Value, KernError> {
        kern_error(
            self.req("POST", "/v1/modules/mail/ops/import")
                .set("Idempotency-Key", key)
                .send_json(body.clone()),
        )
    }
    fn add_source(&self, mail: &str, account: &str, folder: &str) -> Result<(), String> {
        let p = json!({"mail": mail, "origin": ORIGIN, "account": account, "path": folder});
        self.op_in("mail", "addSource", p, None).map(|_| ())
    }
}

/// How the mails came, as `mail` records it.
const ORIGIN: &str = "imap";

/// Ergebnis eines Durchgangs.
#[derive(Default, Debug)]
pub struct Pass {
    pub imported: u64,
    pub duplicates: u64,
    /// Of these, the ones whose folder could not be noted.
    pub not_noted: u64,
    pub skipped: u64,
    pub retried: u64,
    pub bytes: u64,
    /// Alle Ordner bis zum Ende angesehen.
    pub complete: bool,
    /// Import anhalten (Rechte, gleiche Fehler in Folge); Text ohne Inhalte.
    pub stop: Option<String>,
    /// Netz oder Kern kurz weg: im nächsten Takt weiter.
    pub infra: Option<String>,
    /// Ordner, die bis zum Ende angesehen wurden.
    pub folders: u32,
    /// Ordner, die nicht geöffnet oder durchsucht werden konnten.
    pub folder_errors: u32,
}

pub struct Limits {
    pub messages: u64,
    pub bytes: u64,
    pub deadline: std::time::Instant,
}

/// IMAP modified UTF-7 (RFC 3501 §5.1.3) nach UTF-8; Trennzeichen wird `/`.
pub fn folder_name(raw: &str, delimiter: Option<&str>) -> String {
    let mut out = String::new();
    let mut rest = raw;
    while let Some(p) = rest.find('&') {
        out.push_str(&rest[..p]);
        rest = &rest[p + 1..];
        let end = rest.find('-').unwrap_or(rest.len());
        let chunk = &rest[..end];
        if chunk.is_empty() {
            out.push('&');
        } else {
            let b64 = chunk.replace(',', "/");
            let bytes = base64::engine::general_purpose::STANDARD_NO_PAD
                .decode(b64.trim_end_matches('='))
                .unwrap_or_default();
            let units: Vec<u16> = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_be_bytes(*c))
                .collect();
            out.push_str(&String::from_utf16_lossy(&units));
        }
        rest = rest.get(end + 1..).unwrap_or("");
    }
    out.push_str(rest);
    match delimiter {
        Some(d) if d != "/" && !d.is_empty() => out.replace(d, "/"),
        _ => out,
    }
}

/// Ordner, die nicht geholt werden: nicht wählbar, Papierkorb, Junk, Entwürfe, Postausgang, und
/// alles darunter.
pub fn skip_folder(f: &Folder, name: &str, special: &[String]) -> bool {
    let has = |a: &str| f.attrs.iter().any(|x| x.eq_ignore_ascii_case(a));
    if has("\\Noselect")
        || has("\\NonExistent")
        || has("\\Trash")
        || has("\\Junk")
        || has("\\Drafts")
    {
        return true;
    }
    if special.iter().any(|p| name.starts_with(&format!("{p}/"))) {
        return true;
    }
    name.split('/').any(|seg| {
        matches!(
            seg.to_lowercase().as_str(),
            "trash"
                | "papierkorb"
                | "spam"
                | "junk"
                | "junk-e-mail"
                | "junk e-mail"
                | "deleted items"
                | "gelöschte elemente"
                | "drafts"
                | "entwürfe"
                | "outbox"
                | "postausgang"
        )
    })
}

/// Namen (dekodiert) der Ordner, unter denen nichts geholt wird.
pub fn special_parents(folders: &[Folder]) -> Vec<String> {
    folders
        .iter()
        .filter(|f| {
            f.attrs.iter().any(|a| {
                ["\\Trash", "\\Junk", "\\Drafts"]
                    .iter()
                    .any(|x| a.eq_ignore_ascii_case(x))
            })
        })
        .map(|f| folder_name(&f.name, Some("/")))
        .collect()
}

/// Schlüssel für Upload und Import: gleich bei Wiederholung, also kein zweites Objekt.
pub fn message_key(
    connection: &str,
    mailbox: &str,
    folder: &str,
    uidvalidity: u64,
    uid: u64,
) -> String {
    let h = Sha256::digest(
        [
            "pz-import",
            "v1",
            connection,
            mailbox,
            folder,
            &uidvalidity.to_string(),
            &uid.to_string(),
        ]
        .join("\0"),
    );
    h.iter().take(16).map(|b| format!("{b:02x}")).collect()
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// INTERNALDATE (`04-Dec-2026 10:22:05 +0100`) nach RFC 3339.
pub fn internaldate_rfc3339(d: &str) -> Option<String> {
    let mut it = d.split_whitespace();
    let (date, time, zone) = (it.next()?, it.next()?, it.next()?);
    let mut dp = date.split('-');
    let day: u32 = dp.next()?.trim().parse().ok()?;
    let mname = dp.next()?;
    let mon = MONTHS.iter().position(|m| m.eq_ignore_ascii_case(mname))? + 1;
    let year: u32 = dp.next()?.parse().ok()?;
    let tp: Vec<u32> = time
        .split(':')
        .map(|x| x.parse().ok())
        .collect::<Option<Vec<_>>>()?;
    if tp.len() != 3
        || zone.len() != 5
        || !(zone.starts_with('+') || zone.starts_with('-'))
        || !zone[1..].chars().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    if !(1..=31).contains(&day) || tp[0] > 23 || tp[1] > 59 || tp[2] > 60 {
        return None;
    }
    Some(format!(
        "{year:04}-{mon:02}-{day:02}T{:02}:{:02}:{:02}{}:{}",
        tp[0],
        tp[1],
        tp[2],
        &zone[..3],
        &zone[3..]
    ))
}

/// RFC 3339 (nur das Datum zählt) nach IMAP-Datum für SEARCH SINCE (`4-Dec-2026`).
pub fn imap_since(rfc3339: &str) -> Option<String> {
    let date = rfc3339.get(..10)?;
    let mut p = date.split('-');
    let y: u32 = p.next()?.parse().ok()?;
    let m: usize = p.next()?.parse().ok()?;
    let d: u32 = p.next()?.parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    Some(format!("{d}-{}-{y}", MONTHS[m - 1]))
}

/// Flags, die mail übernimmt: nur Systemflags und einfache Schlüsselwörter.
fn clean_flags(flags: &[String]) -> Vec<String> {
    flags
        .iter()
        .filter(|f| {
            f.len() <= 64
                && f.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "\\$_-.".contains(c))
        })
        .filter(|f| !f.eq_ignore_ascii_case("\\Recent"))
        .cloned()
        .collect()
}

enum Outcome {
    Imported,
    /// There already; with the reason when the folder could not be noted at it.
    Duplicate(Option<String>),
    /// No longer there.
    Gone,
    Failed(String),
    Infra(String),
    /// The kernel failed on this import (500).
    Server(String),
    Stop(String),
}

/// What a refused upload means.
fn upload_outcome(e: KernError) -> Outcome {
    match e {
        KernError::Infra(e) => Outcome::Infra(e),
        KernError::Auth(e) => Outcome::Stop(e),
        KernError::Refused(id, _) => Outcome::Failed(id),
    }
}

/// A large message on its way: every chunk the server sends goes on to the kernel as one part.
struct Parts<'a> {
    imp: &'a dyn Importer,
    stop: &'a dyn Fn() -> bool,
    session: Option<String>,
    sent: u32,
    bytes: u64,
    sum: Sha256,
    error: Option<KernError>,
}

impl<'a> Parts<'a> {
    fn new(imp: &'a dyn Importer, stop: &'a dyn Fn() -> bool) -> Parts<'a> {
        Parts {
            imp,
            stop,
            session: None,
            sent: 0,
            bytes: 0,
            sum: Sha256::new(),
            error: None,
        }
    }
    fn try_take(&mut self, chunk: &[u8]) -> Result<(), KernError> {
        if (self.stop)() {
            return Err(KernError::Infra("die Drohne hält an".into()));
        }
        if self.session.is_none() {
            self.session = Some(self.imp.open()?);
        }
        let session = self.session.as_deref().unwrap_or_default();
        // the same part again changes nothing at the kernel
        match self.imp.part(session, self.sent + 1, chunk) {
            Err(KernError::Infra(_)) => self.imp.part(session, self.sent + 1, chunk)?,
            other => other?,
        }
        self.sent += 1;
        self.bytes += chunk.len() as u64;
        self.sum.update(chunk);
        Ok(())
    }
    /// One chunk; false ends the reading, `error` says why.
    fn take(&mut self, chunk: &[u8]) -> bool {
        match self.try_take(chunk) {
            Ok(()) => true,
            Err(e) => {
                self.error = Some(e);
                false
            }
        }
    }
    fn finish(&mut self) -> Result<String, KernError> {
        let session = self
            .session
            .as_deref()
            .ok_or_else(|| KernError::Infra("nothing was uploaded".into()))?;
        let sum: String = self
            .sum
            .clone()
            .finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let ticket = self.imp.complete(session, self.sent, &sum)?;
        self.session = None;
        Ok(ticket)
    }
}

impl Drop for Parts<'_> {
    /// What did not become a ticket is given up.
    fn drop(&mut self) {
        if let Some(s) = self.session.take() {
            self.imp.abandon(&s);
        }
    }
}

/// Where a message goes: the mailbox in `mail`, its account and the folder.
#[derive(Clone, Copy)]
struct Place<'a> {
    mailbox: &'a str,
    account: &'a str,
    folder: &'a str,
}

fn import_one(imp: &dyn Importer, key: &str, to: Place, m: &Fetched) -> Outcome {
    match imp.upload(&m.raw, key) {
        Ok(ticket) => import_ticket(imp, key, to, m, ticket),
        Err(e) => upload_outcome(e),
    }
}

fn import_ticket(imp: &dyn Importer, key: &str, to: Place, m: &Fetched, ticket: String) -> Outcome {
    let mut body = json!({"mailbox": to.mailbox, "ticket": ticket, "folder": to.folder, "flags": clean_flags(&m.flags), "origin": ORIGIN});
    if let Some(r) = m.internal_date.as_deref().and_then(internaldate_rfc3339) {
        body["receivedAt"] = json!(r);
    }
    let answer = match imp.import(&body, key) {
        // The key was used before with another ticket: progress or ticket got lost. That does not say
        // the import succeeded; a key also stays behind when the kernel broke off. The ticket is
        // still good: ask once more under a key of its own and let mail decide. The key comes from
        // the ticket, so a repetition with the same ticket is the same call.
        Err(KernError::Refused(id, _)) if id == "idempotency.conflict" => {
            let sum = Sha256::digest(ticket.as_bytes());
            let own: String = sum[..8].iter().map(|b| format!("{b:02x}")).collect();
            imp.import(&body, &format!("{key}-t{own}"))
        }
        other => other,
    };
    match answer {
        Ok(v) => {
            let v = v.get("result").unwrap_or(&v);
            if v.get("duplicateOf").is_some_and(|d| !d.is_null())
                || v.get("duplicate").and_then(Value::as_bool) == Some(true)
            {
                Outcome::Duplicate(None)
            } else {
                Outcome::Imported
            }
        }
        Err(KernError::Infra(e)) if e.starts_with("Kern 500") => Outcome::Server(e),
        Err(KernError::Infra(e)) => Outcome::Infra(e),
        Err(KernError::Auth(e)) => Outcome::Stop(e),
        Err(KernError::Refused(id, params)) => {
            imp.release(&ticket);
            if id == "mail.duplicate"
                || (id == "integrity.not_unique"
                    && params.get("attribute").and_then(Value::as_str) == Some("contentHash"))
            {
                // the mail may have come from another folder; the same place again changes nothing.
                // It is there in any case, so a failure here does not hold up the fetching
                let noted = match params.get("existing").and_then(Value::as_str) {
                    Some(there) => imp.add_source(there, to.account, to.folder),
                    None => Ok(()),
                };
                Outcome::Duplicate(noted.err())
            } else if id == PAUSED {
                Outcome::Infra(id)
            } else if matches!(
                id.as_str(),
                "rights.denied"
                    | "object.not_found"
                    | "mail.not_importer"
                    | "mail.not_a_mailbox"
                    | "mail.cannot_freeze"
                    | "dms.channel_retired"
            ) {
                // about the mailbox, not the message: it holds for every one
                Outcome::Stop(id)
            } else {
                Outcome::Failed(id)
            }
        }
    }
}

/// Ein Durchgang über die Ordner, ab dem Ordner der letzten Scheibe, bis zur Grenze (Zahl, Bytes,
/// Frist) oder bis `stop()`. Je Ordner zuerst neue UIDs, dann fällige Wiederholungen. `save` wird
/// nach jeder gebuchten Nachricht gerufen; schlägt es fehl, endet der Durchgang (Infra).
#[allow(clippy::too_many_arguments)]
pub fn pass(
    sess: &mut Session,
    imp: &dyn Importer,
    connection: &str,
    mailbox: &str,
    account: &str,
    since: Option<&str>,
    st: &mut State,
    lim: &Limits,
    now: u64,
    stop: &dyn Fn() -> bool,
    save: &mut dyn FnMut(&State) -> Result<(), String>,
    log: &mut dyn FnMut(String),
) -> Pass {
    let mut p = Pass::default();
    let folders = match sess.list() {
        Ok(f) => f,
        Err(e) => {
            p.infra = Some(format!("LIST: {e}"));
            return p;
        }
    };
    let special = special_parents(&folders);
    let since_imap = since.and_then(imap_since);
    let mut names: Vec<(String, &Folder)> = folders
        .iter()
        .map(|f| (folder_name(&f.name, Some("/")), f))
        .filter(|(n, f)| !skip_folder(f, n, &special))
        .collect();
    // reihum: ab dem Ordner der letzten Scheibe
    if let Some(c) = &st.cursor {
        if let Some(k) = names.iter().position(|(n, _)| n == c) {
            names.rotate_left(k);
        }
    }
    let mut streak: (String, u32) = (String::new(), 0);
    // the message the kernel failed on too often: folder, UID, answer
    let mut suspect: Option<(String, u64, String)> = None;
    let full = |p: &Pass| {
        p.imported + p.duplicates + p.skipped + p.retried >= lim.messages
            || p.bytes >= lim.bytes
            || std::time::Instant::now() >= lim.deadline
            || stop()
    };
    for (name, f) in names {
        if full(&p) {
            st.cursor = Some(name);
            return p;
        }
        let v = match sess.examine_uidvalidity(&f.name) {
            Ok(v) => v,
            Err(e) => {
                log(format!("Ordner ausgelassen: {e}"));
                p.folder_errors += 1;
                continue;
            }
        };
        let fs = st.folders.entry(name.clone()).or_default();
        if fs.uidvalidity != v {
            *fs = FolderState {
                uidvalidity: v,
                next: 1,
                large_seen: true,
                ..Default::default()
            };
        }
        let mut new = match sess.uid_search_from(fs.next.max(1), since_imap.as_deref()) {
            Ok(u) => u,
            Err(e) => {
                log(format!("Suche im Ordner: {e}"));
                p.folder_errors += 1;
                continue;
            }
        };
        if !fs.large_seen {
            // the ones left out get a place among the retries, due at once
            let mut old = Vec::new();
            if fs.next > 1 {
                match sess.uid_search_from(fs.large_next.max(1), since_imap.as_deref()) {
                    Ok(u) => old = u,
                    Err(e) => {
                        log(format!("Suche im Ordner: {e}"));
                        p.folder_errors += 1;
                        continue;
                    }
                }
            }
            old.retain(|u| *u < fs.next && *u >= fs.large_next);
            old.sort_unstable();
            for chunk in old.chunks(50) {
                if full(&p) {
                    st.cursor = Some(name);
                    return p;
                }
                let fs = st.folders.get_mut(&name).expect("Ordner im Stand");
                match sess.uid_sizes(chunk) {
                    Ok(z) => {
                        let mut n = 0;
                        for (u, _) in z.iter().filter(|(_, z)| *z > ONCE_LEFT_OUT) {
                            fs.retry.entry(*u).or_insert_with(|| {
                                n += 1;
                                Retry::default()
                            });
                        }
                        if n > 0 {
                            log(format!(
                                "Ordner {name}: {n} große Nachrichten werden nachgeholt"
                            ));
                        }
                    }
                    // no sizes from this server: nothing to go by
                    Err(crate::imap::FetchError::Msg(e)) => {
                        log(format!(
                            "Ordner {name}: große Nachrichten nicht gesucht, Größen abgelehnt: {e}"
                        ));
                        break;
                    }
                    Err(e) => {
                        // the same messages must not hold up the folder for ever; no UID is 0
                        let n = fs.line_fails.entry(0).or_default();
                        *n += 1;
                        if *n >= LINE_TRIES {
                            fs.line_fails.remove(&0);
                            fs.large_next = chunk.last().map_or(0, |u| u + 1);
                            log(format!(
                                "Ordner {name}: UID {} bis {} nicht nach großen Nachrichten durchsucht",
                                chunk[0],
                                fs.large_next - 1
                            ));
                        }
                        p.infra = Some(match save(st) {
                            Ok(()) => format!("Größen: {e}"),
                            Err(e) => e,
                        });
                        st.cursor = Some(name);
                        return p;
                    }
                }
                fs.line_fails.remove(&0);
                fs.large_next = chunk.last().map_or(0, |u| u + 1);
                if let Err(e) = save(st) {
                    p.infra = Some(e);
                    return p;
                }
            }
            let fs = st.folders.get_mut(&name).expect("Ordner im Stand");
            fs.large_seen = true;
            if let Err(e) = save(st) {
                p.infra = Some(e);
                return p;
            }
        }
        let fs = st.folders.get_mut(&name).expect("Ordner im Stand");
        new.retain(|u| !fs.retry.contains_key(u));
        let due: Vec<u64> = fs
            .retry
            .iter()
            .filter(|(_, r)| r.next_at <= now)
            .map(|(u, _)| *u)
            .collect();
        // neue zuerst: eine dauerhaft abgewiesene Mail hält neue nicht auf
        let order: Vec<(u64, bool)> = new
            .iter()
            .map(|u| (*u, true))
            .chain(due.iter().map(|u| (*u, false)))
            .collect();
        for chunk in order.chunks(50) {
            let uids: Vec<u64> = chunk.iter().map(|(u, _)| *u).collect();
            let sizes: Option<BTreeMap<u64, u64>> = match sess.uid_sizes(&uids) {
                Ok(s) => Some(s.into_iter().collect()),
                // der Server lehnt die Größen ab: einzeln holen
                Err(crate::imap::FetchError::Msg(e)) => {
                    log(format!("Größen abgelehnt, hole einzeln: {e}"));
                    None
                }
                Err(e) => {
                    p.infra = Some(format!("Größen: {e}"));
                    st.cursor = Some(name);
                    return p;
                }
            };
            for &(uid, is_new) in chunk {
                if full(&p) {
                    st.cursor = Some(name);
                    return p;
                }
                let tries = st
                    .folders
                    .get(&name)
                    .and_then(|f| f.retry.get(&uid))
                    .map_or(0, |r| r.tries);
                // die Leitung brach beim dritten Mal ab: gebucht, aber die Sitzung ist hin
                let mut line_broke: Option<String> = None;
                // eine Wiederholung bekommt frische Schlüssel: der vorige Upload kann verfallen sein,
                // und angelegt wurde beim gescheiterten Versuch nichts
                let key = message_key(connection, mailbox, &name, v, uid)
                    + &if tries > 0 {
                        format!("-r{tries}")
                    } else {
                        String::new()
                    };
                // fehlt die Größe, wird trotzdem geholt: der Server sagt dann, ob es sie noch gibt
                let size = sizes.as_ref().and_then(|z| z.get(&uid).copied());
                let large = size.is_some_and(|z| z > ONCE_LEFT_OUT);
                if large {
                    sess.set_read_timeout(PATIENCE);
                }
                let to = Place {
                    mailbox,
                    account,
                    folder: &name,
                };
                let mut parts = Parts::new(imp, stop);
                let got = sess.uid_fetch_peek(uid, &mut |chunk| parts.take(chunk));
                if large {
                    sess.set_read_timeout(PATIENCE_ELSE);
                }
                p.bytes += parts.bytes;
                let outcome = if let Some(e) = parts.error.take() {
                    // the kernel did not take a part; the rest of the message was not read
                    let o = upload_outcome(e);
                    if matches!(o, Outcome::Failed(_)) {
                        line_broke = Some("Hochladen abgewiesen".into());
                    }
                    o
                } else {
                    match got {
                        Ok(Some(m)) if m.streamed => match parts.finish() {
                            Ok(ticket) => {
                                let o = import_ticket(imp, &key, to, &m, ticket.clone());
                                // nobody uses it again: the next try reads and sends the message
                                // anew. An import that still runs takes it first or fails.
                                if matches!(
                                    o,
                                    Outcome::Infra(_) | Outcome::Server(_) | Outcome::Stop(_)
                                ) {
                                    imp.release(&ticket);
                                }
                                o
                            }
                            Err(e) => upload_outcome(e),
                        },
                        Ok(Some(m)) => {
                            p.bytes += m.raw.len() as u64;
                            import_one(imp, &key, to, &m)
                        }
                        Ok(None) => Outcome::Gone,
                        Err(crate::imap::FetchError::Msg(e)) => Outcome::Failed(format!(
                            "imap.fetch: {}",
                            e.chars().take(120).collect::<String>()
                        )),
                        Err(crate::imap::FetchError::Line(e)) => {
                            let fs = st.folders.get_mut(&name).expect("Ordner im Stand");
                            let n = fs.line_fails.entry(uid).or_default();
                            *n += 1;
                            if *n >= LINE_TRIES {
                                fs.line_fails.remove(&uid);
                                line_broke = Some(e);
                                Outcome::Failed("imap.line".into())
                            } else {
                                let _ = save(st);
                                Outcome::Infra(format!("FETCH: {e}"))
                            }
                        }
                    }
                };
                drop(parts);
                let fs = st.folders.get_mut(&name).expect("Ordner im Stand");
                let outcome = match outcome {
                    Outcome::Server(e) => {
                        let n = fs.server_fails.entry(uid).or_default();
                        *n += 1;
                        let often = *n >= SERVER_TRIES;
                        // an error of saving shows again with the next message booked
                        let _ = save(st);
                        if often && suspect.is_none() {
                            suspect = Some((name.clone(), uid, e));
                            continue;
                        }
                        Outcome::Infra(e)
                    }
                    o => o,
                };
                if !matches!(outcome, Outcome::Infra(_) | Outcome::Stop(_)) {
                    // before this message is booked and the folder goes on past the suspect
                    if let Some((folder, u, _)) = suspect.take() {
                        let fs = st.folders.get_mut(&folder).expect("Ordner im Stand");
                        fs.server_fails.remove(&u);
                        let r = fs.retry.entry(u).or_default();
                        r.tries += 1;
                        r.next_at = now + retry_gap(r.tries);
                        r.error = "kernel.failed".into();
                        fs.next = fs.next.max(u + 1);
                        p.retried += 1;
                        log(format!(
                            "abgewiesen, später erneut: Ordner {folder}, UID {u}: kernel.failed"
                        ));
                    }
                }
                let fs = st.folders.get_mut(&name).expect("Ordner im Stand");
                if !matches!(outcome, Outcome::Infra(_)) {
                    fs.line_fails.remove(&uid);
                    fs.server_fails.remove(&uid);
                }
                match outcome {
                    Outcome::Infra(e) | Outcome::Server(e) => {
                        p.infra = Some(e);
                        st.cursor = Some(suspect.map_or(name, |s| s.0));
                        return p;
                    }
                    Outcome::Stop(e) => {
                        p.stop = Some(e);
                        st.cursor = Some(suspect.map_or(name, |s| s.0));
                        return p;
                    }
                    Outcome::Imported | Outcome::Duplicate(_) | Outcome::Gone => {
                        fs.retry.remove(&uid);
                        match &outcome {
                            Outcome::Imported => {
                                p.imported += 1;
                                st.imported += 1;
                            }
                            Outcome::Duplicate(not_noted) => {
                                p.duplicates += 1;
                                if let Some(e) = not_noted {
                                    p.not_noted += 1;
                                    if p.not_noted == 1 {
                                        log(format!("Fundort nicht vermerkt: {e}"));
                                    }
                                }
                            }
                            Outcome::Gone => {
                                p.skipped += 1;
                                st.skipped += 1;
                                log(format!(
                                    "übersprungen: Ordner {name}, UID {uid}: nicht mehr da"
                                ));
                            }
                            _ => {}
                        }
                        if is_new {
                            streak = (String::new(), 0);
                        }
                    }
                    Outcome::Failed(id) => {
                        let r = fs.retry.entry(uid).or_default();
                        r.tries += 1;
                        r.next_at = now + retry_gap(r.tries);
                        r.error = id.clone();
                        p.retried += 1;
                        if r.tries == 1 {
                            log(format!(
                                "abgewiesen, später erneut: Ordner {name}, UID {uid}: {id}"
                            ));
                        }
                        if is_new {
                            if streak.0 == id {
                                streak.1 += 1;
                            } else {
                                streak = (id.clone(), 1);
                            }
                        }
                    }
                }
                let fs = st.folders.get_mut(&name).expect("Ordner im Stand");
                if is_new {
                    fs.next = fs.next.max(uid + 1);
                }
                if let Err(e) = save(st) {
                    p.infra = Some(e);
                    return p;
                }
                if let Some(e) = line_broke {
                    p.infra = Some(format!("FETCH: {e}"));
                    st.cursor = Some(name);
                    return p;
                }
                if streak.1 >= SAME_FAILURE_STOP {
                    p.stop = Some(format!(
                        "{SAME_FAILURE_STOP} gleiche Fehler in Folge: {}",
                        streak.0
                    ));
                    st.cursor = Some(name);
                    return p;
                }
            }
        }
        p.folders += 1;
    }
    if let Some((folder, _, e)) = suspect {
        // no other message to tell the message from the kernel: try again, book nothing
        p.infra = Some(e);
        st.cursor = Some(folder);
        return p;
    }
    st.cursor = None;
    p.complete = true;
    p
}

impl Pass {
    /// Kam der Durchgang voran? Eine Scheibe, die vorher endet, sagt nichts über das Holen.
    pub fn moved(&self) -> bool {
        self.complete
            || self.folders > 0
            || self.imported + self.duplicates + self.skipped + self.retried > 0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn f(name: &str, attrs: &[&str]) -> Folder {
        Folder {
            name: name.into(),
            attrs: attrs.iter().map(|s| s.to_string()).collect(),
        }
    }

    #[test]
    fn folders_left_out() {
        let all = vec![
            f("INBOX", &[]),
            f("Gel&APY-schte Elemente", &["\\Trash"]),
            f("Gel&APY-schte Elemente/alt", &[]),
            f("Entw&APw-rfe", &[]),
            f("Archiv", &["\\Noselect"]),
            f("Gesendete Elemente", &["\\Sent"]),
        ];
        let sp = special_parents(&all);
        let kept: Vec<String> = all
            .iter()
            .map(|x| (x, folder_name(&x.name, Some("/"))))
            .filter(|(x, n)| !skip_folder(x, n, &sp))
            .map(|(_, n)| n)
            .collect();
        assert_eq!(kept, vec!["INBOX", "Gesendete Elemente"]);
    }

    #[test]
    fn dates() {
        assert_eq!(
            internaldate_rfc3339("04-Dec-2026 10:22:05 +0100").as_deref(),
            Some("2026-12-04T10:22:05+01:00")
        );
        assert_eq!(
            internaldate_rfc3339(" 4-Dec-2026 01:02:03 -0500").as_deref(),
            Some("2026-12-04T01:02:03-05:00")
        );
        assert_eq!(internaldate_rfc3339("4-Foo-2026 01:02:03 +0000"), None);
        assert_eq!(internaldate_rfc3339("4-Dec-2026 01:02:03 +01"), None);
        assert_eq!(
            imap_since("2026-12-04T00:00:00Z").as_deref(),
            Some("4-Dec-2026")
        );
        assert_eq!(imap_since("2026-13-04"), None);
    }

    #[test]
    fn retry_gaps_grow() {
        assert_eq!(retry_gap(1), 3600);
        assert_eq!(retry_gap(2), 4 * 3600);
        assert_eq!(retry_gap(9), 24 * 3600);
    }

    #[test]
    fn keys_stable_and_distinct() {
        let a = message_key("c", "m", "INBOX", 1, 2);
        assert_eq!(a, message_key("c", "m", "INBOX", 1, 2));
        assert_ne!(a, message_key("c", "m", "INBOX", 2, 2));
        assert_ne!(a, message_key("c", "m", "Sent", 1, 2));
        assert_eq!(a.len(), 32);
    }

    #[test]
    fn flags_cleaned() {
        let f = clean_flags(&[
            "\\Seen".into(),
            "\\Recent".into(),
            "$Label1".into(),
            "bad\"x".into(),
        ]);
        assert_eq!(f, vec!["\\Seen", "$Label1"]);
    }

    #[test]
    fn state_roundtrip() {
        let dir = std::env::temp_dir().join(format!("pz-fetch-{}", std::process::id()));
        let p = dir.join("c.json");
        let mut s = State::load(&p).unwrap();
        assert_eq!(s.version, 1);
        s.folders.insert(
            "INBOX".into(),
            FolderState {
                uidvalidity: 7,
                next: 12,
                retry: [(
                    5,
                    Retry {
                        tries: 1,
                        next_at: 9,
                        error: "x".into(),
                    },
                )]
                .into(),
                ..Default::default()
            },
        );
        s.save(&p).unwrap();
        assert_eq!(State::load(&p).unwrap(), s);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Ein kleiner IMAP-Server: INBOX mit UIDs 1–3 (UID 2 nimmt mail nicht an), Papierkorb mit 9.
    /// Er schreibt jeden Befehl mit.
    /// With this `bad`, UID 1 is a message of 17 MiB that the server calls 12 MiB large.
    const LARGE: u64 = 500;

    fn large_body() -> Vec<u8> {
        let mut b = b"Subject: m1\r\n\r\n".to_vec();
        b.extend((0..(17usize << 20)).map(|i| (i % 251) as u8));
        b
    }

    fn fake_imap() -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        fake_imap_with(0)
    }

    /// Wie `fake_imap`; die UID `bad` lehnt der Server beim Holen mit `NO` ab.
    fn fake_imap_with(bad: u64) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
        use std::io::{BufRead, BufReader, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap().to_string();
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen2 = seen.clone();
        std::thread::spawn(move || {
            for conn in l.incoming().take(3) {
                let mut w = conn.unwrap();
                let mut r = BufReader::new(w.try_clone().unwrap());
                w.write_all(b"* OK fake\r\n").unwrap();
                let mut folder = String::new();
                loop {
                    let mut line = String::new();
                    if r.read_line(&mut line).unwrap_or(0) == 0 {
                        break;
                    }
                    let line = line.trim_end().to_string();
                    seen2.lock().unwrap().push(line.clone());
                    let (tag, cmd) = line.split_once(' ').unwrap();
                    let mut out = String::new();
                    if cmd.starts_with("LIST") {
                        out += "* LIST () \"/\" \"INBOX\"\r\n* LIST (\\Trash) \"/\" \"Papierkorb\"\r\n";
                    } else if let Some(f) = cmd.strip_prefix("EXAMINE ") {
                        folder = f.trim_matches('"').to_string();
                        out += "* 3 EXISTS\r\n* OK [UIDVALIDITY 1] x\r\n";
                    } else if cmd.starts_with("UID SEARCH") {
                        let from: u64 = cmd
                            .rsplit("UID ")
                            .next()
                            .unwrap()
                            .split(':')
                            .next()
                            .unwrap()
                            .parse()
                            .unwrap();
                        let all: Vec<u64> = if folder == "INBOX" {
                            vec![1, 2, 3]
                        } else {
                            vec![9]
                        };
                        let hit: Vec<String> = all
                            .iter()
                            .filter(|u| **u >= from)
                            .map(u64::to_string)
                            .collect();
                        out += &format!(
                            "* SEARCH {}\r\n",
                            if hit.is_empty() {
                                "3".to_string()
                            } else {
                                hit.join(" ")
                            }
                        );
                    } else if cmd.contains("RFC822.SIZE") {
                        let set = cmd.split_whitespace().nth(2).unwrap();
                        for (n, u) in set.split(',').enumerate() {
                            let z = if bad == LARGE && u == "1" {
                                12 << 20
                            } else {
                                20
                            };
                            out += &format!("* {} FETCH (UID {u} RFC822.SIZE {z})\r\n", n + 1);
                        }
                    } else if bad > 1000
                        && cmd.contains("BODY.PEEK[]")
                        && cmd.split_whitespace().nth(2) == Some(&(bad - 1000).to_string())
                    {
                        // Leitung bricht ab
                        break;
                    } else if cmd.contains("BODY.PEEK[]")
                        && cmd.split_whitespace().nth(2) == Some(&bad.to_string())
                    {
                        w.write_all(format!("{tag} NO kaputt\r\n").as_bytes())
                            .unwrap();
                        continue;
                    } else if cmd.contains("BODY.PEEK[]") {
                        let u: u64 = cmd.split_whitespace().nth(2).unwrap().parse().unwrap();
                        let body = if bad == LARGE && u == 1 {
                            large_body()
                        } else {
                            format!("Subject: m{u}\r\n\r\nhi{u}\r\n").into_bytes()
                        };
                        w.write_all(format!("* 1 FETCH (UID {u} INTERNALDATE \"04-Dec-2026 10:00:00 +0000\" FLAGS (\\Seen) BODY[] {{{}}}\r\n", body.len()).as_bytes()).unwrap();
                        // the drone may leave in the middle
                        if w.write_all(&body).is_err() || w.write_all(b")\r\n").is_err() {
                            break;
                        }
                    }
                    out += &format!("{tag} OK done\r\n");
                    w.write_all(out.as_bytes()).unwrap();
                    if cmd.starts_with("LOGOUT") {
                        break;
                    }
                }
            }
        });
        (addr, seen)
    }

    #[derive(Default)]
    struct FakeKern {
        bodies: std::cell::RefCell<Vec<Value>>,
        released: std::cell::RefCell<Vec<String>>,
        sources: std::cell::RefCell<Vec<String>>,
        /// `import` answers 500 to the messages named, `addSource` to every one
        broken: &'static [&'static str],
    }

    const MB: Place = Place {
        mailbox: "mb",
        account: "anna@firma.de",
        folder: "INBOX",
    };

    /// No parts: these kernels are asked with small messages only.
    macro_rules! no_parts {
        () => {
            fn open(&self) -> Result<String, KernError> {
                panic!("open")
            }
            fn part(&self, _: &str, _: u32, _: &[u8]) -> Result<(), KernError> {
                panic!("part")
            }
            fn complete(&self, _: &str, _: u32, _: &str) -> Result<String, KernError> {
                panic!("complete")
            }
            fn abandon(&self, _: &str) {
                panic!("abandon")
            }
        };
    }

    impl Importer for FakeKern {
        no_parts!();
        fn upload(&self, bytes: &[u8], _key: &str) -> Result<String, KernError> {
            Ok(String::from_utf8_lossy(bytes)
                .lines()
                .next()
                .unwrap_or("")
                .replace("Subject: ", "up-"))
        }
        fn import(&self, body: &Value, _key: &str) -> Result<Value, KernError> {
            self.bodies.borrow_mut().push(body.clone());
            match body["ticket"].as_str() {
                Some(m) if self.broken.contains(&m) => {
                    Err(KernError::Infra("Kern 500: internal".into()))
                }
                Some("up-m2") => Err(KernError::Refused("mail.bad_mime".into(), Value::Null)),
                Some("up-m3") => Err(KernError::Refused(
                    "mail.duplicate".into(),
                    json!({"existing": "m-old"}),
                )),
                _ => Ok(json!({"mail": "x"})),
            }
        }
        fn add_source(&self, mail: &str, account: &str, folder: &str) -> Result<(), String> {
            let line = format!("{mail} {account} {folder}");
            self.sources.borrow_mut().push(line);
            if !self.broken.is_empty() {
                return Err("Kern 500: internal".into());
            }
            Ok(())
        }
        fn release(&self, ticket: &str) {
            self.released.borrow_mut().push(ticket.into());
        }
    }

    #[test]
    fn pass_reads_only_and_books_everything() {
        let (addr, seen) = fake_imap();
        let k = FakeKern::default();
        let mut st = State {
            version: 1,
            ..Default::default()
        };
        let lim = Limits {
            messages: 50,
            bytes: 1 << 20,
            deadline: std::time::Instant::now() + std::time::Duration::from_secs(20),
        };
        let mut lines = Vec::new();
        let mut sess = Session::connect(&addr, std::time::Duration::from_secs(5)).unwrap();
        let p = pass(
            &mut sess,
            &k,
            "c1",
            "mb1",
            "anna@firma.de",
            Some("2026-11-01T00:00:00Z"),
            &mut st,
            &lim,
            1000,
            &|| false,
            &mut |_| Ok(()),
            &mut |l| lines.push(l),
        );
        sess.logout();
        assert!(p.complete && p.stop.is_none() && p.infra.is_none(), "{p:?}");
        assert_eq!((p.imported, p.duplicates, p.retried), (1, 1, 1));
        let inbox = &st.folders["INBOX"];
        assert_eq!(inbox.next, 4);
        assert_eq!(inbox.retry[&2].tries, 1);
        assert_eq!(inbox.retry[&2].next_at, 1000 + 3600);
        assert!(
            !st.folders.contains_key("Papierkorb"),
            "Papierkorb wird nicht geholt"
        );
        // tickets nobody took are given back
        assert_eq!(*k.released.borrow(), ["up-m2", "up-m3"]);
        let b = k.bodies.borrow()[0].clone();
        assert_eq!(b["mailbox"], json!("mb1"));
        assert_eq!(b["folder"], json!("INBOX"));
        assert_eq!(b["origin"], json!("imap"));
        // the one there already gets the folder it was found in
        assert_eq!(*k.sources.borrow(), ["m-old anna@firma.de INBOX"]);
        assert_eq!(b["receivedAt"], json!("2026-12-04T10:00:00+00:00"));
        assert_eq!(b["flags"], json!(["\\Seen"]));
        // nur lesende Befehle; Inhalte nur mit PEEK
        for c in seen.lock().unwrap().iter() {
            let up = c.to_uppercase();
            for bad in [
                "STORE", "EXPUNGE", "MOVE", "COPY", "APPEND", "DELETE", "SELECT ",
            ] {
                assert!(!up.contains(bad), "{c}");
            }
            if up.contains("BODY[") {
                assert!(up.contains("BODY.PEEK["), "{c}");
            }
        }
        assert!(seen
            .lock()
            .unwrap()
            .iter()
            .any(|c| c.contains("SINCE 1-Nov-2026")));

        // zweiter Durchgang vor der Wiederholung: nichts Neues, UID 2 noch nicht fällig
        let mut sess = Session::connect(&addr, std::time::Duration::from_secs(5)).unwrap();
        let p = pass(
            &mut sess,
            &k,
            "c1",
            "mb1",
            "anna@firma.de",
            None,
            &mut st,
            &lim,
            2000,
            &|| false,
            &mut |_| Ok(()),
            &mut |_| {},
        );
        sess.logout();
        assert_eq!(
            (p.imported, p.duplicates, p.retried, p.skipped),
            (0, 0, 0, 0)
        );
        // nach einer Stunde: UID 2 noch einmal, dann 4 h Abstand
        let mut sess = Session::connect(&addr, std::time::Duration::from_secs(5)).unwrap();
        let p = pass(
            &mut sess,
            &k,
            "c1",
            "mb1",
            "anna@firma.de",
            None,
            &mut st,
            &lim,
            1000 + 3600,
            &|| false,
            &mut |_| Ok(()),
            &mut |_| {},
        );
        sess.logout();
        assert_eq!(p.retried, 1);
        assert_eq!(st.folders["INBOX"].retry[&2].tries, 2);
        assert_eq!(
            st.folders["INBOX"].retry[&2].next_at,
            1000 + 3600 + 4 * 3600
        );
    }

    #[test]
    fn a_message_the_kernel_fails_on_does_not_block_the_mailbox() {
        let (addr, _) = fake_imap();
        let k = FakeKern {
            broken: &["up-m1"],
            ..Default::default()
        };
        let mut st = State {
            version: 1,
            ..Default::default()
        };
        let lim = Limits {
            messages: 50,
            bytes: 1 << 20,
            deadline: std::time::Instant::now() + std::time::Duration::from_secs(20),
        };
        for i in 1..=SERVER_TRIES {
            let mut lines = Vec::new();
            let mut saved = 0;
            let mut sess = Session::connect(&addr, std::time::Duration::from_secs(5)).unwrap();
            let p = pass(
                &mut sess,
                &k,
                "c1",
                "mb1",
                "anna@firma.de",
                None,
                &mut st,
                &lim,
                1000,
                &|| false,
                &mut |s| {
                    saved = s.folders["INBOX"]
                        .server_fails
                        .get(&1)
                        .copied()
                        .unwrap_or(0);
                    Ok(())
                },
                &mut |l| lines.push(l),
            );
            sess.logout();
            let inbox = &st.folders["INBOX"];
            if i < SERVER_TRIES {
                assert_eq!(p.infra.as_deref(), Some("Kern 500: internal"));
                // the count outlives a restart
                assert_eq!((inbox.server_fails[&1], saved), (i, i));
                assert!(inbox.retry.is_empty());
            } else {
                assert!(p.complete && p.infra.is_none(), "{p:?}");
                assert_eq!(inbox.retry[&1].error, "kernel.failed");
                assert!(inbox.server_fails.is_empty());
                // the others went on; a folder that could not be noted is said once and holds nothing up
                assert_eq!((p.duplicates, p.not_noted, inbox.next), (1, 1, 4));
                assert!(lines.iter().any(|l| l.contains("Fundort nicht vermerkt")));
            }
        }
    }

    /// One pass of `k` over a mailbox with the messages m1 to m3.
    fn server_pass(k: &FakeKern, st: &mut State, now: u64) -> Pass {
        let (addr, _) = fake_imap();
        let lim = Limits {
            messages: 50,
            bytes: 1 << 20,
            deadline: std::time::Instant::now() + std::time::Duration::from_secs(20),
        };
        let mut sess = Session::connect(&addr, std::time::Duration::from_secs(5)).unwrap();
        let p = pass(
            &mut sess,
            k,
            "c1",
            "mb1",
            "anna@firma.de",
            None,
            st,
            &lim,
            now,
            &|| false,
            &mut |_| Ok(()),
            &mut |_| {},
        );
        sess.logout();
        p
    }

    #[test]
    fn a_kernel_that_is_down_books_no_message() {
        let down = FakeKern {
            broken: &["up-m1", "up-m2", "up-m3"],
            ..Default::default()
        };
        let mut st = State {
            version: 1,
            ..Default::default()
        };
        for _ in 0..20 {
            let p = server_pass(&down, &mut st, 1000);
            assert!(p.infra.is_some() && !p.complete && p.retried == 0, "{p:?}");
            let inbox = &st.folders["INBOX"];
            assert!(inbox.retry.is_empty() && inbox.next <= 1, "{inbox:?}");
            assert_eq!(st.cursor.as_deref(), Some("INBOX"));
        }
        // back again: everything is fetched, nothing is left of the counting
        let p = server_pass(&FakeKern::default(), &mut st, 1000);
        assert!(p.complete && p.imported == 1, "{p:?}");
        assert!(st.folders["INBOX"].server_fails.is_empty());
    }

    #[test]
    fn a_due_retry_the_kernel_fails_on_waits_until_another_message_tells() {
        let k = FakeKern {
            broken: &["up-m2"],
            ..Default::default()
        };
        let mut st = State {
            version: 1,
            ..Default::default()
        };
        // m2 is refused at first, then due while there is nothing else to fetch
        server_pass(&FakeKern::default(), &mut st, 1000);
        for _ in 0..5 {
            let p = server_pass(&k, &mut st, 5000);
            assert!(p.infra.is_some() && !p.complete, "{p:?}");
            assert_eq!(st.folders["INBOX"].retry[&2].tries, 1);
        }
        // another message comes through: m2 is put back further
        let inbox = st.folders.get_mut("INBOX").unwrap();
        inbox.retry.insert(3, Retry::default());
        let p = server_pass(&k, &mut st, 5000);
        assert!(p.complete && p.duplicates == 1, "{p:?}");
        let inbox = &st.folders["INBOX"];
        assert_eq!(inbox.retry[&2].error, "kernel.failed");
        assert_eq!((inbox.retry[&2].tries, inbox.retry.len()), (2, 1));
    }

    #[test]
    fn a_refused_message_does_not_block_the_folder() {
        let (addr, _) = fake_imap_with(1);
        let k = FakeKern::default();
        let mut st = State {
            version: 1,
            ..Default::default()
        };
        let lim = Limits {
            messages: 50,
            bytes: 1 << 20,
            deadline: std::time::Instant::now() + std::time::Duration::from_secs(20),
        };
        let mut sess = Session::connect(&addr, std::time::Duration::from_secs(5)).unwrap();
        let p = pass(
            &mut sess,
            &k,
            "c1",
            "mb1",
            "anna@firma.de",
            None,
            &mut st,
            &lim,
            1000,
            &|| false,
            &mut |_| Ok(()),
            &mut |_| {},
        );
        sess.logout();
        // UID 1 vom Server abgelehnt, UID 2 von mail abgewiesen, UID 3 Dublette: weiter bis zum Ende
        assert!(p.complete && p.infra.is_none(), "{p:?}");
        assert_eq!(p.retried, 2);
        assert!(st.folders["INBOX"].retry[&1]
            .error
            .starts_with("imap.fetch"));
        assert_eq!(st.folders["INBOX"].next, 4);
    }

    /// A kernel that takes parts; from part `refuse` on it answers `code`.
    #[derive(Default)]
    struct PartKern {
        small: FakeKern,
        got: std::cell::RefCell<Vec<u8>>,
        log: std::cell::RefCell<Vec<String>>,
        refuse: Option<(u32, &'static str)>,
        /// Answer of the import.
        away: bool,
    }

    impl Importer for PartKern {
        fn upload(&self, bytes: &[u8], key: &str) -> Result<String, KernError> {
            self.small.upload(bytes, key)
        }
        fn open(&self) -> Result<String, KernError> {
            self.log.borrow_mut().push("open".into());
            Ok("s1".into())
        }
        fn part(&self, session: &str, n: u32, bytes: &[u8]) -> Result<(), KernError> {
            assert!(bytes.len() <= crate::imap::CHUNK);
            self.log.borrow_mut().push(format!("{session} {n}"));
            match self.refuse {
                Some((from, "")) if n >= from => Err(KernError::Infra("away".into())),
                Some((from, id)) if n >= from => Err(KernError::Refused(id.into(), Value::Null)),
                _ => {
                    self.got.borrow_mut().extend_from_slice(bytes);
                    Ok(())
                }
            }
        }
        fn complete(&self, session: &str, parts: u32, sha256: &str) -> Result<String, KernError> {
            let sum: String = Sha256::digest(&*self.got.borrow())
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            assert_eq!(sum, sha256);
            self.log
                .borrow_mut()
                .push(format!("{session} complete {parts}"));
            Ok("up-large".into())
        }
        fn abandon(&self, session: &str) {
            self.log.borrow_mut().push(format!("{session} abandon"));
        }
        fn import(&self, body: &Value, key: &str) -> Result<Value, KernError> {
            if self.away {
                return Err(KernError::Infra("import away".into()));
            }
            self.small.import(body, key)
        }
        fn add_source(&self, mail: &str, account: &str, folder: &str) -> Result<(), String> {
            self.small.add_source(mail, account, folder)
        }
        fn release(&self, ticket: &str) {
            self.small.release(ticket)
        }
    }

    fn large_pass(k: &PartKern, st: &mut State) -> Pass {
        large_pass_until(k, st, &|| false)
    }

    fn large_pass_until(k: &PartKern, st: &mut State, stop: &dyn Fn() -> bool) -> Pass {
        let (addr, _) = fake_imap_with(LARGE);
        let lim = Limits {
            messages: 50,
            bytes: 64 << 20,
            deadline: std::time::Instant::now() + std::time::Duration::from_secs(20),
        };
        let mut sess = Session::connect(&addr, std::time::Duration::from_secs(5)).unwrap();
        let p = pass(
            &mut sess,
            k,
            "c1",
            "mb1",
            "anna@firma.de",
            None,
            st,
            &lim,
            1000,
            stop,
            &mut |_| Ok(()),
            &mut |_| {},
        );
        // ends at once, also in the middle of an answer
        sess.logout();
        p
    }

    /// The state of a drone that left UID 1 out: everything was looked at.
    fn state_of_0_3_0() -> State {
        serde_json::from_value(json!({
            "version": 1,
            "folders": {"INBOX": {"uidvalidity": 1, "next": 4}},
            "skipped": 1,
        }))
        .unwrap()
    }

    #[test]
    fn a_large_message_left_out_before_is_fetched_once_in_parts() {
        let k = PartKern::default();
        let mut st = state_of_0_3_0();
        let p = large_pass(&k, &mut st);
        assert!(p.complete && p.infra.is_none(), "{p:?}");
        // the small ones are not fetched again
        assert_eq!((p.imported, p.duplicates, p.retried), (1, 0, 0));
        assert_eq!(p.bytes, large_body().len() as u64);
        assert!(*k.got.borrow() == large_body());
        assert_eq!(
            *k.log.borrow(),
            ["open", "s1 1", "s1 2", "s1 3", "s1 complete 3"]
        );
        let b = k.small.bodies.borrow()[0].clone();
        assert_eq!(
            (&b["ticket"], &b["flags"]),
            (&json!("up-large"), &json!(["\\Seen"]))
        );
        let inbox = &st.folders["INBOX"];
        assert!(inbox.large_seen && inbox.retry.is_empty());
        // and not a second time
        let p = large_pass(&k, &mut st);
        assert_eq!((p.imported, k.log.borrow().len()), (0, 5));
    }

    #[test]
    fn a_large_message_the_kernel_does_not_take() {
        // refused: booked for another try, the upload is given up
        let k = PartKern {
            refuse: Some((2, "upload.too_large")),
            ..Default::default()
        };
        let mut st = state_of_0_3_0();
        let p = large_pass(&k, &mut st);
        assert!(p.infra.is_some(), "{p:?}");
        assert_eq!(*k.log.borrow(), ["open", "s1 1", "s1 2", "s1 abandon"]);
        let r = &st.folders["INBOX"].retry[&1];
        assert_eq!((r.tries, r.error.as_str()), (1, "upload.too_large"));
        // away: the part once more, then later, nothing is booked
        let k = PartKern {
            refuse: Some((1, "")),
            ..Default::default()
        };
        let mut st = state_of_0_3_0();
        let p = large_pass(&k, &mut st);
        assert_eq!(p.infra.as_deref(), Some("away"));
        assert_eq!(*k.log.borrow(), ["open", "s1 1", "s1 1", "s1 abandon"]);
        assert_eq!(st.folders["INBOX"].retry[&1].tries, 0);
        assert!(st.folders["INBOX"].line_fails.is_empty());
        // uploaded, but no answer to the import: the ticket is given back, nothing is booked
        let k = PartKern {
            away: true,
            ..Default::default()
        };
        let mut st = state_of_0_3_0();
        let p = large_pass(&k, &mut st);
        assert_eq!(p.infra.as_deref(), Some("import away"));
        assert_eq!(*k.small.released.borrow(), ["up-large"]);
        assert_eq!(st.folders["INBOX"].retry[&1].tries, 0);
    }

    #[test]
    fn a_stop_in_the_middle_of_a_large_message() {
        let k = PartKern::default();
        let mut st = state_of_0_3_0();
        // as soon as the first part is there
        let p = large_pass_until(&k, &mut st, &|| k.log.borrow().len() >= 2);
        assert!(p.infra.is_some(), "{p:?}");
        assert_eq!(*k.log.borrow(), ["open", "s1 1", "s1 abandon"]);
        assert_eq!(st.folders["INBOX"].retry[&1].tries, 0);
        // the next pass goes on with it
        k.log.borrow_mut().clear();
        k.got.borrow_mut().clear();
        assert_eq!(large_pass(&k, &mut st).imported, 1);
    }

    #[test]
    fn looking_for_large_messages_stops_and_goes_on() {
        let k = PartKern::default();
        let mut st = state_of_0_3_0();
        // stopped once the folder is open: nothing is taken for done
        let calls = std::cell::Cell::new(0);
        let p = large_pass_until(&k, &mut st, &|| {
            calls.set(calls.get() + 1);
            calls.get() > 1
        });
        assert!(!p.complete && p.infra.is_none(), "{p:?}");
        assert!(!st.folders["INBOX"].large_seen);
        // an earlier slice came past UID 1: it is not looked at again
        st.folders.get_mut("INBOX").unwrap().large_next = 2;
        let p = large_pass(&k, &mut st);
        assert!(p.complete && st.folders["INBOX"].large_seen);
        assert_eq!(p.imported, 0);
    }

    #[test]
    fn stop_ends_the_pass_and_keeps_the_cursor() {
        let (addr, _) = fake_imap();
        let k = FakeKern::default();
        let mut st = State {
            version: 1,
            ..Default::default()
        };
        let lim = Limits {
            messages: 50,
            bytes: 1 << 20,
            deadline: std::time::Instant::now() + std::time::Duration::from_secs(20),
        };
        let mut sess = Session::connect(&addr, std::time::Duration::from_secs(5)).unwrap();
        let p = pass(
            &mut sess,
            &k,
            "c1",
            "mb1",
            "anna@firma.de",
            None,
            &mut st,
            &lim,
            1000,
            &|| true,
            &mut |_| Ok(()),
            &mut |_| {},
        );
        sess.logout();
        assert!(!p.complete && !p.moved());
        assert_eq!(p.imported + p.retried, 0);
        assert_eq!(st.cursor.as_deref(), Some("INBOX"));
    }

    #[test]
    fn a_message_that_breaks_the_line_is_booked_after_three_tries() {
        let (addr, _) = fake_imap_with(1001);
        let k = FakeKern::default();
        let mut st = State {
            version: 1,
            ..Default::default()
        };
        let lim = Limits {
            messages: 50,
            bytes: 1 << 20,
            deadline: std::time::Instant::now() + std::time::Duration::from_secs(20),
        };
        for i in 1..=3 {
            let mut sess = Session::connect(&addr, std::time::Duration::from_secs(5)).unwrap();
            let p = pass(
                &mut sess,
                &k,
                "c1",
                "mb1",
                "anna@firma.de",
                None,
                &mut st,
                &lim,
                1000,
                &|| false,
                &mut |_| Ok(()),
                &mut |_| {},
            );
            if i < 3 {
                assert!(p.infra.is_some(), "{p:?}");
                assert_eq!(st.folders["INBOX"].line_fails[&1], i);
            } else {
                // dritter Abbruch: als abgewiesen gebucht, der Ordner geht weiter
                assert_eq!(st.folders["INBOX"].retry[&1].error, "imap.line");
                assert!(st.folders["INBOX"].line_fails.is_empty());
                assert_eq!(st.cursor.as_deref(), Some("INBOX"));
            }
        }
    }

    /// A kernel that refuses or takes an import with one answer.
    struct Answer(&'static str);
    impl Importer for Answer {
        no_parts!();
        fn upload(&self, _: &[u8], _: &str) -> Result<String, KernError> {
            Ok("tk_1".into())
        }
        fn import(&self, _: &Value, _: &str) -> Result<Value, KernError> {
            match self.0 {
                "" => Ok(json!({"mail": "x", "cut": "pending", "waiting": "cut"})),
                id => Err(KernError::Refused(id.into(), Value::Null)),
            }
        }
        fn add_source(&self, _: &str, _: &str, _: &str) -> Result<(), String> {
            panic!("nothing to note")
        }
        fn release(&self, _: &str) {}
    }

    #[test]
    fn answers_of_import() {
        let m = Fetched {
            raw: b"Subject: x".to_vec(),
            streamed: false,
            internal_date: None,
            flags: vec![],
        };
        let kind = |id| match import_one(&Answer(id), "k", MB, &m) {
            Outcome::Imported => "imported",
            Outcome::Duplicate(_) => "duplicate",
            Outcome::Gone => "gone",
            Outcome::Failed(_) => "failed",
            Outcome::Infra(_) => "infra",
            Outcome::Server(_) => "server",
            Outcome::Stop(_) => "stop",
        };
        assert_eq!(kind(PAUSED), "infra");
        // an uncut mail is stored; the cutting drone goes on with it
        assert_eq!(kind(""), "imported");
        assert_eq!(kind("mail.duplicate"), "duplicate");
        for id in [
            "rights.denied",
            "object.not_found",
            "mail.not_importer",
            "mail.not_a_mailbox",
            "mail.cannot_freeze",
            "dms.channel_retired",
        ] {
            assert_eq!(kind(id), "stop", "{id}");
        }
        // reported and tried again, not passed over in silence
        for id in [
            "ticket.invalid",
            "module.timeout",
            "mail.bad_params",
            "mail.too_large",
            "x.y",
        ] {
            assert_eq!(kind(id), "failed", "{id}");
        }
    }

    /// The first key was used before; what the import under another key answers is up to mail.
    struct UsedKey(std::cell::RefCell<Vec<String>>, Option<&'static str>);
    impl Importer for UsedKey {
        no_parts!();
        fn upload(&self, _: &[u8], _: &str) -> Result<String, KernError> {
            Ok("tk_9".into())
        }
        fn import(&self, _: &Value, key: &str) -> Result<Value, KernError> {
            self.0.borrow_mut().push(key.into());
            match (key, self.1) {
                ("k", _) => Err(KernError::Refused(
                    "idempotency.conflict".into(),
                    Value::Null,
                )),
                (_, Some(id)) => Err(KernError::Refused(id.into(), Value::Null)),
                _ => Ok(json!({"mail": "x"})),
            }
        }
        fn add_source(&self, _: &str, _: &str, _: &str) -> Result<(), String> {
            panic!("nothing to note")
        }
        fn release(&self, _: &str) {}
    }

    #[test]
    fn a_used_key_is_no_proof_that_the_mail_is_there() {
        let m = Fetched {
            raw: b"Subject: x".to_vec(),
            streamed: false,
            internal_date: None,
            flags: vec![],
        };
        // not there: it is stored now
        let k = UsedKey(Default::default(), None);
        assert!(matches!(import_one(&k, "k", MB, &m), Outcome::Imported));
        let _ = import_one(&k, "k", MB, &m);
        let keys = k.0.borrow();
        assert_eq!(keys.len(), 4);
        // the same ticket gives the same key, and the key does not show the ticket
        assert!(keys[1].starts_with("k-t") && keys[1] == keys[3] && !keys[1].contains("tk_9"));
        // there already: mail says so
        let k = UsedKey(Default::default(), Some("mail.duplicate"));
        assert!(matches!(
            import_one(&k, "k", MB, &m),
            Outcome::Duplicate(None)
        ));
    }

    #[test]
    fn upload_address_only_by_its_path() {
        assert_eq!(
            upload_path("https://elsewhere.example/upload/0a-1b").as_deref(),
            Some("/upload/0a-1b")
        );
        for bad in [
            "",
            "https://x/other/1",
            "https://x/upload/",
            "https://x/upload/a/../v1",
            "https://x/upload/1?x",
        ] {
            assert_eq!(upload_path(bad), None, "{bad}");
        }
    }

    /// One recorded request: method and path, the Authorization header, the body.
    type Seen = std::sync::Arc<std::sync::Mutex<Vec<(String, String, String)>>>;

    /// A small kernel over HTTP: tokens T1, T2, …; T1 has already ended when it is used.
    fn upload_server() -> (String, Seen) {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.server_addr().to_ip().unwrap());
        let seen: Seen = Default::default();
        let log = seen.clone();
        std::thread::spawn(move || {
            let (mut tokens, mut tickets) = (0, 0);
            for mut r in server.incoming_requests() {
                let auth = r
                    .headers()
                    .iter()
                    .find(|h| h.field.equiv("Authorization"))
                    .map(|h| h.value.to_string())
                    .unwrap_or_default();
                let mut body = Vec::new();
                r.as_reader().read_to_end(&mut body).unwrap();
                let url = r.url().to_string();
                let (code, answer) = if url == "/v1/upload-tokens" {
                    tokens += 1;
                    (
                        200,
                        json!({"token": format!("T{tokens}"), "url": "http://elsewhere.invalid/upload/0a-1b"}),
                    )
                } else if url == "/v1/tickets/release" {
                    (200, json!({"released": true}))
                } else if auth == "Upload T1" {
                    (401, json!({"error_id": "upload.token_expired"}))
                } else if url.ends_with("/sessions") {
                    (200, json!({"id": "5e-5_5"}))
                } else if r.method() == &tiny_http::Method::Put {
                    (200, json!({"part": 1}))
                } else if body == b"full" {
                    (409, json!({"error_id": "upload.staging_full"}))
                } else {
                    tickets += 1;
                    (200, json!({"ticket": format!("tk_{tickets}")}))
                };
                log.lock().unwrap().push((
                    format!("{} {url}", r.method()),
                    auth,
                    String::from_utf8_lossy(&body).into_owned(),
                ));
                let _ = r.respond(
                    tiny_http::Response::from_string(answer.to_string()).with_status_code(code),
                );
            }
        });
        (base, seen)
    }

    #[test]
    fn upload_with_a_token_of_its_own_and_one_ticket_per_message() {
        let (base, seen) = upload_server();
        let k = crate::deposit::Kern::new(base, "account".into());
        // T1 has ended: a new token, the same message once more
        assert_eq!(k.upload(b"abc", "k1").unwrap(), "tk_1");
        {
            let s = seen.lock().unwrap();
            assert_eq!(s.len(), 4);
            assert_eq!(
                (s[0].0.as_str(), s[0].1.as_str()),
                ("POST /v1/upload-tokens", "Bearer account")
            );
            assert_eq!(s[3].1, "Upload T2");
            assert_eq!(s[3].2, "abc");
            assert_eq!(
                s[3].0,
                "POST /upload/0a-1b?single=1&mediaType=message/rfc822&sha256=ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
            );
        }
        // the same message again, after a lost answer: same ticket, nothing sent
        assert_eq!(k.upload(b"abc", "k1").unwrap(), "tk_1");
        assert_eq!(seen.lock().unwrap().len(), 4);
        // the next message: same token, another ticket
        assert_eq!(k.upload(b"def", "k2").unwrap(), "tk_2");
        assert_eq!(seen.lock().unwrap().len(), 5);
        // released: the same message gets a new one
        k.release("tk_2");
        assert_eq!(seen.lock().unwrap()[5].2, r#"{"ticket":"tk_2"}"#);
        assert_eq!(k.upload(b"def", "k2").unwrap(), "tk_3");
        // no room at the kernel: later, not refused
        let Err(KernError::Infra(e)) = k.upload(b"full", "k3") else {
            panic!("full")
        };
        // errors go to the log: no token in them
        assert!(!e.contains("T2") && !e.contains("account"), "{e}");
        // in parts: a new token for all of them
        let from = seen.lock().unwrap().len();
        let up = k.open().unwrap();
        k.part(&up, 1, b"ab").unwrap();
        assert_eq!(k.complete(&up, 1, "00").unwrap(), "tk_4");
        k.abandon(&up);
        let s: Vec<String> = seen.lock().unwrap()[from..]
            .iter()
            .map(|(u, a, b)| format!("{u} {a} {b}"))
            .collect();
        assert_eq!(
            s,
            [
                "POST /v1/upload-tokens Bearer account ",
                "POST /upload/0a-1b/sessions Upload T3 ",
                "PUT /upload/0a-1b/sessions/5e-5_5/parts/1 Upload T3 ab",
                r#"POST /upload/0a-1b/sessions/5e-5_5/complete Upload T3 {"mediaType":"message/rfc822","parts":1,"sha256":"00"}"#,
                "DELETE /upload/0a-1b/sessions/5e-5_5 Upload T3 ",
            ]
        );
    }
}
