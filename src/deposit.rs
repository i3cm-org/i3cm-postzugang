//! Ausführer `imap-append` und Ordnersuche, angebunden an das Modul mail
//! (ab 0.22.4: depositJob, beginDeposit, deposited, draftsFolderFound) über die REST-API des Kerns.
//!
//! Regeln:
//! - Abgelegt werden genau die bestätigten Bytes: Die Drohne prüft den Fingerabdruck
//!   (`sha256:` über Länge, `:`, Nachricht, Ziel-JSON) selbst, bevor sie schreibt.
//! - Ordner und UIDVALIDITY müssen dem eingefrorenen Ziel gleichen, sonst `failed`.
//! - Höchstens einmal: Vor dem APPEND sucht die Drohne die `X-I3cm-Deposit-Id` im Zielordner und
//!   meldet dann `beginDeposit`; ohne diese Meldung schreibt sie nicht. Trägt ein Auftrag schon
//!   `begun`, hat ein früherer Versuch vielleicht geschrieben und die Person den Entwurf vielleicht
//!   schon versandt: Dann sucht sie nur noch und meldet `deposited` oder `unclear`.
//! - `failed` und `written: false` meldet sie nur, wenn sicher nichts geschrieben wurde.
//! - Zugangsdaten kommen nie aus dem Kern: `credentialRef` nennt eine Umgebungsvariable
//!   `PZ_CRED_<REF>` der Drohne; bei `davmail` gilt nur die verbundene Mailbox.
//! - Mailbox-Server ohne TLS nur, wenn ihr Host in `PZ_PLAIN_IMAP` steht (Testnetz); TLS ist in
//!   dieser Stufe noch nicht gebaut, andere Server werden abgelehnt.

use crate::{imap, Config, State, Status};
use base64::Engine;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::time::{Duration, Instant};

pub struct Kern {
    base: String,
    token: String,
    agent: ureq::Agent,
    pub(crate) uploads: std::sync::Mutex<crate::fetch::Uploads>,
}

/// Lists of the way module `mail-imap-proposal`.
const READY_TO_DEPOSIT: &str = "@mail-imap-proposal:readyToDeposit";
const WITHOUT_DRAFTS_FOLDER: &str = "@mail-imap-proposal:mailboxesWithoutDraftsFolder";

impl Kern {
    pub fn from_env() -> Option<Kern> {
        let base = std::env::var("PZ_KERN").ok().filter(|s| !s.is_empty())?;
        let file = std::env::var("PZ_KERN_TOKEN_FILE").ok()?;
        let token = std::fs::read_to_string(&file).ok()?.trim().to_string();
        if token.is_empty() {
            return None;
        }
        Some(Kern::new(base, token))
    }

    pub(crate) fn new(base: String, token: String) -> Kern {
        Kern {
            base,
            token,
            agent: ureq::AgentBuilder::new()
                .timeout(Duration::from_secs(60))
                .redirects(0)
                .build(),
            uploads: Default::default(),
        }
    }

    /// A request to the upload address: with its own token, never with the one of the account.
    pub(crate) fn upload_req(&self, method: &str, path: &str, token: &str) -> ureq::Request {
        self.agent
            .request(method, &format!("{}{}", self.base, path))
            .set("Authorization", &format!("Upload {token}"))
    }

    pub fn req(&self, method: &str, path: &str) -> ureq::Request {
        self.agent
            .request(method, &format!("{}{}", self.base, path))
            .set("Authorization", &format!("Bearer {}", self.token))
    }

    pub fn call(&self, r: ureq::Request, body: Option<Value>) -> Result<Value, String> {
        let res = match body {
            Some(b) => r.send_json(b),
            None => r.call(),
        };
        match res {
            Ok(x) => x.into_json().map_err(|e| e.to_string()),
            Err(ureq::Error::Status(code, x)) => {
                let v: Value = x.into_json().unwrap_or(Value::Null);
                let id = s(&v, "error_id");
                let id: String = id
                    .chars()
                    .filter(|c| c.is_ascii_alphanumeric() || "._-".contains(*c))
                    .take(100)
                    .collect();
                Err(format!("Kern {code}: {id}"))
            }
            Err(e) => Err(format!("Kern: {e}")),
        }
    }

    fn op(&self, op: &str, params: Value, lock: Option<&str>) -> Result<Value, String> {
        self.op_in("mail", op, params, lock)
    }

    /// Operation eines Moduls in der Identität der Drohne.
    pub fn op_in(
        &self,
        module: &str,
        op: &str,
        params: Value,
        lock: Option<&str>,
    ) -> Result<Value, String> {
        let mut r = self.req("POST", &format!("/v1/modules/{module}/ops/{op}"));
        if let Some(l) = lock {
            r = r.set("I3cm-Lock", l);
        }
        self.call(r, Some(params))
    }

    /// GET eines Pfads als JSON.
    pub fn get(&self, path: &str) -> Result<Value, String> {
        self.call(self.req("GET", path), None)
    }

    /// Ein Objekt als Ansicht; `Ok(None)` nur bei `404` (fehlt oder nicht lesbar).
    pub fn view(&self, id: &str) -> Result<Option<Value>, String> {
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
            return Ok(None);
        }
        match self.req("GET", &format!("/v1/objects/{id}")).call() {
            Ok(x) => x.into_json().map(Some).map_err(|e| e.to_string()),
            Err(ureq::Error::Status(404, _)) => Ok(None),
            Err(ureq::Error::Status(code, _)) => Err(format!("Kern {code}")),
            Err(e) => Err(format!("Kern: {e}")),
        }
    }

    /// Alle lesbaren Objekte eines Typs (IDs), geblättert; höchstens `max`, sonst Fehler.
    pub fn list_all(&self, ty: &str, where_: &str, max: usize) -> Result<Vec<String>, String> {
        let mut out: Vec<String> = Vec::new();
        loop {
            let mut r = self
                .req("GET", &format!("/v1/types/{ty}/objects"))
                .query("where", where_)
                .query("limit", "500");
            if let Some(last) = out.last() {
                r = r.query("after", last);
            }
            let v = self.call(r, None)?;
            let page: Vec<String> = v
                .as_array()
                .ok_or("Kern: keine Liste")?
                .iter()
                .filter_map(|o| o.get("id").and_then(|i| i.as_str()).map(str::to_string))
                .collect();
            let n = page.len();
            out.extend(page);
            if out.len() > max {
                return Err(format!("mehr als {max} Objekte"));
            }
            if n < 500 {
                return Ok(out);
            }
        }
    }

    pub fn list(&self, ty: &str, filter: &str) -> Result<Vec<String>, String> {
        let v = self.call(
            self.req("GET", &format!("/v1/types/{ty}/objects"))
                .query("where", filter)
                .query("limit", "50"),
            None,
        )?;
        Ok(v.as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|o| o.get("id").and_then(|i| i.as_str()).map(str::to_string))
                    .collect()
            })
            .unwrap_or_default())
    }

    pub fn attributes(&self, id: &str, ty: &str) -> Result<Value, String> {
        let v = self.call(self.req("GET", &format!("/v1/objects/{id}")), None)?;
        v.get("parts")
            .and_then(|p| p.as_array())
            .and_then(|a| {
                a.iter()
                    .find(|p| p.get("type").and_then(|t| t.as_str()) == Some(ty))
            })
            .and_then(|p| p.get("attributes").cloned())
            .ok_or_else(|| format!("{id}: kein {ty}"))
    }
}

/// Warum kein Zugang: `Retry` (später erneut) oder `Fail` (endgültig), je mit Klasse und Code.
pub enum Refusal {
    Retry(String, String),
    Fail(String, String),
}

/// Eine angemeldete IMAP-Sitzung; `hold` hält, was während der Sitzung nicht wechseln darf
/// (bei Verbindungen die Sperre des Arbeitsprozesses).
pub struct Opened<'a> {
    pub sess: imap::Session,
    pub hold: Option<Box<dyn Hold + 'a>>,
}

/// Etwas, das bis zum Ende der Sitzung gehalten wird (z. B. eine Sperre).
pub trait Hold {}
impl<T> Hold for std::sync::MutexGuard<'_, T> {}

/// Öffnet das Postfach eines Ziels. `job` ist der Auftrag (mit `confirmedBy`), bei der
/// Ordnersuche fehlt er.
pub trait Opener {
    fn open(&self, target: &Value, job: Option<&Value>) -> Result<Opened<'_>, Refusal>;
}

/// Betrieb mit Seite: das Postfach der LAN-Seite (`davmail`) oder ein Testpostfach (`imap-password`).
pub struct LanOpener {
    pub cfg: std::sync::Arc<Config>,
    pub state: State,
}

impl Opener for LanOpener {
    fn open(&self, target: &Value, _job: Option<&Value>) -> Result<Opened<'_>, Refusal> {
        let a = access_for(&self.cfg, &self.state, target)
            .map_err(|(c, code)| Refusal::Retry(c, code))?;
        open(&a)
            .map(|sess| Opened { sess, hold: None })
            .map_err(|(c, code)| Refusal::Retry(c, code))
    }
}

/// `imap-password`: Zugang je Verweis aus der Umgebung der Drohne (in beiden Betriebsarten gleich).
pub fn open_password(target: &Value) -> Result<Opened<'static>, Refusal> {
    let a = password_access(target).map_err(|(c, code)| Refusal::Retry(c, code))?;
    open(&a)
        .map(|sess| Opened { sess, hold: None })
        .map_err(|(c, code)| Refusal::Retry(c, code))
}

/// Wie die Drohne ein Postfach erreicht; nie mit Geheimnis im Fehlertext.
struct Access {
    addr: String,
    user: String,
    password: String,
}

pub fn s(v: &Value, k: &str) -> String {
    v.get(k).and_then(|x| x.as_str()).unwrap_or("").to_string()
}

fn access_for(cfg: &Config, state: &State, mb: &Value) -> Result<Access, (String, String)> {
    let access = {
        let a = s(mb, "access");
        if a.is_empty() {
            "imap-password".to_string()
        } else {
            a
        }
    };
    let account = s(mb, "account");
    match access.as_str() {
        "davmail" => {
            if std::env::var("PZ_DEPOSIT_DAVMAIL").as_deref() != Ok("1") {
                return Err(("config".into(), "pz.davmail_deposit_disabled".into()));
            }
            let g = state.lock().unwrap();
            match (&g.status, &g.password) {
                (Status::Verbunden { mailbox, .. }, Some(p))
                    if mailbox.eq_ignore_ascii_case(&account) =>
                {
                    Ok(Access {
                        addr: cfg.imap.clone(),
                        user: mailbox.clone(),
                        password: p.clone(),
                    })
                }
                _ => Err(("auth".into(), "pz.not_connected".into())),
            }
        }
        "imap-password" => password_access(mb),
        _ => Err(("config".into(), "pz.access_not_supported".into())),
    }
}

fn password_access(mb: &Value) -> Result<Access, (String, String)> {
    let account = s(mb, "account");
    {
        {
            let server = s(mb, "server");
            let host = server
                .rsplit_once(':')
                .map(|(h, _)| h)
                .unwrap_or(&server)
                .to_string();
            let plain: Vec<String> = std::env::var("PZ_PLAIN_IMAP")
                .unwrap_or_default()
                .split(',')
                .map(|x| x.trim().to_string())
                .collect();
            if !plain.iter().any(|p| !p.is_empty() && *p == host) {
                return Err(("config".into(), "pz.tls_not_built".into()));
            }
            // Zugang je Verweis: PZ_CRED_<REF> (Passwort), PZ_CRED_<REF>_SERVER und _ACCOUNT. Das
            // Passwort geht nur an den Server und das Konto, die die Drohne selbst dazu kennt.
            let r = s(mb, "credentialRef");
            if r.is_empty() || r.len() > 64 || !r.chars().all(|c| c.is_ascii_alphanumeric()) {
                return Err(("config".into(), "pz.bad_credential_ref".into()));
            }
            let var = format!("PZ_CRED_{}", r.to_uppercase());
            let no = || ("config".to_string(), "pz.no_credentials".to_string());
            let password = std::env::var(&var).map_err(|_| no())?;
            let bound_server = std::env::var(format!("{var}_SERVER")).map_err(|_| no())?;
            let bound_account = std::env::var(format!("{var}_ACCOUNT")).map_err(|_| no())?;
            if bound_server != server || bound_account != account {
                return Err(("config".into(), "pz.credential_mismatch".into()));
            }
            let addr = if server.contains(':') {
                server.clone()
            } else {
                format!("{server}:143")
            };
            Ok(Access {
                addr,
                user: account,
                password,
            })
        }
    }
}

fn open(a: &Access) -> Result<imap::Session, (String, String)> {
    let mut sess = imap::Session::connect(&a.addr, Duration::from_secs(30))
        .map_err(|_| ("network".to_string(), "pz.connect".to_string()))?;
    sess.login(&a.user, &a.password)
        .map_err(|_| ("auth".to_string(), "pz.login".to_string()))?;
    Ok(sess)
}

pub fn drafts_folder(
    sess: &mut imap::Session,
    configured: &str,
) -> Result<String, (String, String)> {
    let folders = sess
        .list()
        .map_err(|_| ("server".to_string(), "pz.list".to_string()))?;
    if !configured.is_empty() {
        return folders
            .iter()
            .find(|f| f.name == configured)
            .map(|f| f.name.clone())
            .ok_or(("target".into(), "pz.drafts_folder_missing".into()));
    }
    let hits: Vec<_> = folders
        .iter()
        .filter(|f| f.attrs.iter().any(|a| a.eq_ignore_ascii_case("\\Drafts")))
        .collect();
    match hits.as_slice() {
        [one] => Ok(one.name.clone()),
        [] => Err(("target".into(), "pz.no_drafts_folder".into())),
        _ => Err(("target".into(), "pz.drafts_ambiguous".into())),
    }
}

/// Abstand nach einem Fehlschlag je Postfach und je Ablage (`paused_key`): 1, 5, 15, dann 60 Minuten.
pub type Backoff = std::collections::HashMap<String, (u32, Instant)>;

fn backoff_due(b: &Backoff, id: &str) -> bool {
    b.get(id)
        .map(|(_, at)| Instant::now() >= *at)
        .unwrap_or(true)
}

fn backoff_fail(b: &mut Backoff, id: &str) {
    let n = b.get(id).map(|(n, _)| n + 1).unwrap_or(1);
    let mins = [1u64, 5, 15, 60][(n as usize - 1).min(3)];
    b.insert(
        id.to_string(),
        (n, Instant::now() + Duration::from_secs(mins * 60)),
    );
}

/// Postfächer ohne bekannten Entwurfsordner: Ordner suchen und melden.
fn resolve_folders(op: &dyn Opener, k: &Kern, b: &mut Backoff, log: &mut Vec<String>) {
    let ids = match k.list("mail:Mailbox", WITHOUT_DRAFTS_FOLDER) {
        Ok(x) => x,
        Err(e) => {
            log.push(format!("Postfächer: {e}"));
            return;
        }
    };
    for id in ids {
        if !backoff_due(b, &id) {
            continue;
        }
        let mb = match k.attributes(&id, "mail:Mailbox") {
            Ok(m) => m,
            Err(e) => {
                log.push(e);
                backoff_fail(b, &id);
                continue;
            }
        };
        let mut mb = mb;
        mb["mailbox"] = json!(id);
        let r = (|| {
            let o = op.open(&mb, None).map_err(|r| match r {
                Refusal::Retry(c, code) | Refusal::Fail(c, code) => (c, code),
            })?;
            let mut sess = o.sess;
            let name = drafts_folder(&mut sess, &s(&mb, "draftsFolder"))?;
            let v = sess
                .examine_uidvalidity(&name)
                .map_err(|_| ("server".to_string(), "pz.examine".to_string()))?;
            sess.logout();
            drop(o.hold);
            Ok::<_, (String, String)>((name, v))
        })();
        match r {
            Ok((name, v)) => match k.op(
                "draftsFolderFound",
                json!({"mailbox": id, "name": name, "uidValidity": v}),
                None,
            ) {
                Ok(_) => {
                    b.remove(&id);
                    log.push(format!("Postfach {id}: Entwurfsordner gemeldet"))
                }
                Err(e) => {
                    backoff_fail(b, &id);
                    log.push(format!("Postfach {id}: {e}"))
                }
            },
            Err((c, code)) => {
                backoff_fail(b, &id);
                log.push(format!("Postfach {id}: {c}/{code}"))
            }
        }
    }
}

fn fingerprint(eml: &[u8], target: &str) -> String {
    let mut h = Sha256::new();
    h.update(eml.len().to_string().as_bytes());
    h.update(b":");
    h.update(eml);
    h.update(target.as_bytes());
    format!(
        "sha256:{}",
        h.finalize()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
    )
}

/// Ziel als kanonischer Text, wie Mail ihn hasht: Schlüssel sortiert, ohne Leerraum
/// (serde_json ohne preserve_order; ein Test sichert die Sortierung).
fn canonical(target: &Value) -> String {
    match target {
        Value::String(t) => t.clone(),
        v => v.to_string(),
    }
}

/// Wert der Kopfzeile `name` im Kopf der Nachricht (ohne Faltung, nur der erste Treffer).
fn header_value(eml: &[u8], name: &str) -> Option<String> {
    let text = String::from_utf8_lossy(eml);
    let head = text.split("\r\n\r\n").next().unwrap_or("");
    head.split("\r\n").find_map(|l| {
        let (k, v) = l.split_once(':')?;
        k.eq_ignore_ascii_case(name).then(|| v.trim().to_string())
    })
}

enum Outcome {
    Deposited {
        folder: String,
        uid: Option<u64>,
        uid_validity: u64,
    },
    Retry {
        folder: String,
        class: String,
        code: String,
        /// Sicher nichts geschrieben, obwohl diese Drohne begonnen hat: der Zeitpunkt ihres eigenen
        /// Beginns. Nur daran erkennt Mail, dass es ihn vergessen darf.
        unwritten: Option<String>,
    },
    /// `uid_validity`: die auf dem Server gesehene UIDVALIDITY, wenn sie vom Ziel abweicht. Mail
    /// erkennt die Abweichung nur an diesen Daten (nicht am Fehlercode) und vergisst dann den Ordner.
    Failed {
        folder: String,
        class: String,
        code: String,
        uid_validity: Option<u64>,
        /// wie `unwritten` bei `Retry`; fehlt vor `beginDeposit`
        begun: Option<String>,
    },
    /// Offen, ob der Entwurf daliegt oder dalag: Eine Person sieht nach, niemand schreibt erneut.
    Unclear {
        folder: String,
        class: String,
        code: String,
        uid_validity: Option<u64>,
    },
    /// nichts melden (Auftrag unlesbar, Sperre zu alt): bleibt eingereiht
    Skip(String),
}

fn run_job(opener: &dyn Opener, k: &Kern, id: &str, lock: &str, deadline: Instant) -> Outcome {
    let job = match k.op("depositJob", json!({ "id": id }), Some(lock)) {
        Ok(j) => j,
        Err(e) => return Outcome::Skip(format!("Auftrag unlesbar: {e}")),
    };
    let begun = has_begun(&job);
    match work(opener, k, id, lock, deadline, &job, begun) {
        // ein früherer Versuch hat vielleicht geschrieben: „gescheitert“ wäre gelogen
        Outcome::Failed {
            folder,
            class,
            code,
            uid_validity,
            ..
        } if begun => Outcome::Unclear {
            folder,
            class,
            code,
            uid_validity,
        },
        o => o,
    }
}

fn has_begun(job: &Value) -> bool {
    !matches!(
        job.get("begun"),
        None | Some(Value::Null) | Some(Value::Bool(false))
    )
}

fn work(
    opener: &dyn Opener,
    k: &Kern,
    id: &str,
    lock: &str,
    deadline: Instant,
    job: &Value,
    begun: bool,
) -> Outcome {
    let Some(target_v) = job.get("target") else {
        return Outcome::Skip("Auftrag ohne Ziel".into());
    };
    let target_str = canonical(target_v);
    let target: Value = match target_v {
        Value::String(t) => serde_json::from_str(t).unwrap_or(Value::Null),
        v => v.clone(),
    };
    let folder = s(&target, "folder");
    let fail = |c: &str, code: &str| Outcome::Failed {
        folder: folder.clone(),
        class: c.into(),
        code: code.into(),
        uid_validity: None,
        begun: None,
    };
    let mismatch = |seen: u64| Outcome::Failed {
        folder: folder.clone(),
        class: "target".into(),
        code: "mail.folder_mismatch".into(),
        uid_validity: Some(seen),
        begun: None,
    };
    let retry = |c: &str, code: &str| Outcome::Retry {
        folder: folder.clone(),
        class: c.into(),
        code: code.into(),
        unwritten: None,
    };
    let eml = match base64::engine::general_purpose::STANDARD.decode(s(job, "eml")) {
        Ok(b) => b,
        Err(_) => return fail("kernel", "pz.bad_eml"),
    };
    // Genau die bestätigten Bytes: Fingerabdruck über Nachricht und Ziel immer prüfen
    if fingerprint(&eml, &target_str) != s(job, "fingerprint") {
        return fail("kernel", "pz.fingerprint_mismatch");
    }
    let deposit_id = s(job, "depositId");
    if !(16..=64).contains(&deposit_id.len())
        || !deposit_id.chars().all(|c| c.is_ascii_alphanumeric())
    {
        return fail("kernel", "pz.bad_deposit_id");
    }
    if header_value(&eml, "X-I3cm-Deposit-Id").as_deref() != Some(deposit_id.as_str()) {
        return fail("kernel", "pz.deposit_id_not_in_message");
    }
    if folder.is_empty() {
        return fail("kernel", "pz.bad_target");
    }
    let Some(want_v) = target.get("uidValidity").and_then(|x| x.as_u64()) else {
        return fail("target", "pz.no_uidvalidity");
    };
    // Flags aus dem Ziel (vom Fingerabdruck gedeckt); \Draft Pflicht, nur \Draft und \Seen erlaubt
    let flags: Vec<String> = target
        .get("flags")
        .and_then(|f| f.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    if !flags.iter().any(|f| f == "\\Draft")
        || flags.iter().any(|f| f != "\\Draft" && f != "\\Seen")
    {
        return fail("kernel", "pz.bad_flags");
    }
    // Zugang aus dem Ziel (server, account, access, credentialRef bzw. connection), nicht aus dem
    // heutigen Postfach; bei Verbindungen prüft der Opener die Verbindung gegen den Auftrag
    let opened = match opener.open(&target, Some(job)) {
        Ok(o) => o,
        Err(Refusal::Retry(c, code)) => return retry(&c, &code),
        Err(Refusal::Fail(c, code)) => return fail(&c, &code),
    };
    let hold = opened.hold;
    let mut sess = opened.sess;
    // Der Zielordner muss bestehen; die feste Bindung ist seine UIDVALIDITY
    match sess.list() {
        Ok(fs) if fs.iter().any(|f| f.name == folder) => {}
        Ok(_) => {
            // Ordner verschwunden: den jetzt per \Drafts gefundenen samt UIDVALIDITY melden, damit
            // Mail die Abweichung an den Daten sieht und den Ordner vergisst (mit Mail abgestimmt)
            let seen = match drafts_folder(&mut sess, "") {
                Ok(name) => sess.examine_uidvalidity(&name).ok().map(|v| (name, v)),
                Err(_) => None,
            };
            sess.logout();
            return match seen {
                Some((name, v)) => Outcome::Failed {
                    folder: name,
                    class: "target".into(),
                    code: "mail.folder_mismatch".into(),
                    uid_validity: Some(v),
                    begun: None,
                },
                None => fail("target", "mail.folder_mismatch"),
            };
        }
        Err(_) => return retry("server", "pz.list"),
    }
    let v = match sess.examine_uidvalidity(&folder) {
        Ok(v) => v,
        Err(_) => return retry("server", "pz.examine"),
    };
    if v != want_v {
        return mismatch(v);
    }
    // schon da? (Wiederholung nach Absturz oder verlorener Meldung)
    match find(&mut sess, &deposit_id) {
        Ok(Some(uid)) => {
            sess.logout();
            return Outcome::Deposited {
                folder,
                uid: Some(uid),
                uid_validity: v,
            };
        }
        Ok(None) => {}
        Err(_) => return retry("server", "pz.search"),
    }
    let unclear = |c: &str, code: &str, seen: Option<u64>| Outcome::Unclear {
        folder: folder.clone(),
        class: c.into(),
        code: code.into(),
        uid_validity: seen,
    };
    if begun {
        // nicht (mehr) da: nie angekommen, oder die Person hat ihn versandt oder verschoben
        sess.logout();
        return unclear("server", "pz.begun_not_found", None);
    }
    // Sperre noch sicher in Kraft? Sonst nicht schreiben (eine andere Drohne könnte übernehmen)
    if Instant::now() >= deadline {
        sess.logout();
        return Outcome::Skip("Sperre zu alt, nicht abgelegt".into());
    }
    // der eigene Beginn, wie Mail ihn vermerkt hat
    let own = match k.op("beginDeposit", json!({ "id": id }), Some(lock)) {
        // ein anderer Versuch hat inzwischen begonnen: nicht schreiben, der nächste Umlauf sucht
        Ok(a) if a.get("repeated").and_then(Value::as_bool) == Some(true) => {
            sess.logout();
            return retry("kernel", "pz.begun_elsewhere");
        }
        // abgelehnt oder unbekannt (Mail vor 0.22.4): es ist kein Beginn vermerkt
        Err(e) if e.starts_with("Kern 4") => {
            sess.logout();
            return retry("kernel", "pz.begin_refused");
        }
        a => match a.ok().map(|a| s(&a["begun"], "at")) {
            Some(at) if !at.is_empty() => at,
            // Antwort verloren oder unlesbar: der Beginn ist vielleicht vermerkt, dann sucht der
            // nächste Umlauf nur noch
            _ => {
                sess.logout();
                return retry("kernel", "pz.begin_lost");
            }
        },
    };
    // ab hier wurde nichts geschrieben, bis der APPEND hinausgeht
    let unwritten = |c: &str, code: &str| Outcome::Retry {
        folder: folder.clone(),
        class: c.into(),
        code: code.into(),
        unwritten: Some(own.clone()),
    };
    let fail = |c: &str, code: &str| Outcome::Failed {
        folder: folder.clone(),
        class: c.into(),
        code: code.into(),
        uid_validity: None,
        begun: Some(own.clone()),
    };
    if Instant::now() >= deadline {
        sess.logout();
        return unwritten("kernel", "pz.lock_too_old");
    }
    let deposited = |uid: u64| Outcome::Deposited {
        folder: folder.clone(),
        uid: Some(uid),
        uid_validity: v,
    };
    // Ablehnung, nach der sicher nichts daliegt; `None`: die Antwort sagt es nicht
    let refused = |why: &str| {
        if why.contains("[TOOBIG]") || why.contains("[LIMIT]") {
            Some(fail("server", "pz.too_big"))
        } else if why.contains("[OVERQUOTA]") {
            Some(unwritten("server", "pz.over_quota"))
        } else {
            None
        }
    };
    // Nachgesehen: da, anderer Ordner oder (noch) nicht da. Der Server kann die Nachricht noch
    // anlegen, deshalb endet „nicht da“ nicht hier: `begun` bleibt stehen, der nächste Versuch sucht.
    let looked = |r: Result<(u64, Option<u64>), String>, c: &str, code: &str| match r {
        Ok((x, _)) if x != v => unclear("target", "mail.folder_mismatch", Some(x)),
        Ok((_, Some(uid))) => deposited(uid),
        _ => retry(c, code),
    };
    sess.set_read_timeout(APPEND_PATIENCE);
    match sess.append(&folder, &flags, &eml) {
        Ok(Some((vv, uid))) if vv == v => {
            sess.logout();
            deposited(uid)
        }
        // angenommen, aber in einen Ordner, der inzwischen ein anderer ist
        Ok(Some((vv, _))) => {
            sess.logout();
            unclear("target", "mail.folder_mismatch", Some(vv))
        }
        Ok(None) => {
            let r = look(&mut sess, &folder, &deposit_id);
            sess.logout();
            looked(r, "server", "pz.unverifiable")
        }
        Err(imap::AppendError::NotSent) => unwritten("network", "pz.append_io"),
        // die Nachricht ging nicht hinaus
        Err(imap::AppendError::Refused(why)) => {
            sess.logout();
            refused(&why).unwrap_or_else(|| {
                if ["[UNAVAILABLE]", "[INUSE]", "[SERVERBUG]"]
                    .iter()
                    .any(|x| why.contains(x))
                {
                    unwritten("server", "pz.unavailable")
                } else {
                    fail("server", "pz.append_refused")
                }
            })
        }
        Err(imap::AppendError::RefusedAfter(why)) => {
            let r = look(&mut sess, &folder, &deposit_id);
            sess.logout();
            match (r, refused(&why)) {
                (Ok((x, None)), Some(o)) if x == v => o,
                (r, _) => looked(r, "server", "pz.append_refused"),
            }
        }
        Err(imap::AppendError::Open) => {
            // Leitung mitten im APPEND verloren: mit neuer Sitzung nachsehen. Die alte und ihre
            // Sperre gehen vorher zu, sonst wartet der Zugang auf sich selbst.
            drop(sess);
            drop(hold);
            let Ok(again) = opener.open(&target, Some(job)) else {
                return retry("network", "pz.append_io");
            };
            let mut sess = again.sess;
            let r = look(&mut sess, &folder, &deposit_id);
            sess.logout();
            looked(r, "network", "pz.append_io")
        }
    }
}

/// So lange wartet die Drohne auf die Antwort zum APPEND. DavMail antwortet erst, wenn Microsoft
/// die Nachricht angelegt hat. Läuft die Sperre darüber doch ab, sucht der nächste Umlauf nur noch.
const APPEND_PATIENCE: Duration = Duration::from_secs(180);

/// Öffnet den Ordner neu und sucht den Entwurf: seine UIDVALIDITY und die UID, falls er daliegt.
fn look(
    sess: &mut imap::Session,
    folder: &str,
    deposit_id: &str,
) -> Result<(u64, Option<u64>), String> {
    sess.set_read_timeout(Duration::from_secs(30));
    Ok((sess.examine_uidvalidity(folder)?, find(sess, deposit_id)?))
}

/// Der Entwurf mit dieser Ablage-Kennung im geöffneten Ordner; bei mehreren der erste.
fn find(sess: &mut imap::Session, deposit_id: &str) -> Result<Option<u64>, String> {
    sess.uid_search_header("X-I3cm-Deposit-Id", deposit_id)
        .map(|hits| hits.into_iter().min())
}

fn report(k: &Kern, id: &str, lock: &str, o: &Outcome) -> Result<Value, String> {
    let p = match o {
        Outcome::Deposited {
            folder,
            uid,
            uid_validity,
        } => {
            let mut p = json!({"id": id, "status": "deposited", "folder": folder, "uidValidity": uid_validity});
            if let Some(u) = uid {
                p["uid"] = json!(u);
            }
            p
        }
        Outcome::Retry {
            folder,
            class,
            code,
            unwritten,
        } => {
            let mut p = json!({"id": id, "status": "retry", "folder": folder, "error": {"class": class, "code": code}});
            if let Some(at) = unwritten {
                p["written"] = json!(false);
                p["begun"] = json!(at);
            }
            // Einspielen läuft gesammelt: Mail soll eine Minute warten statt nach eigenem Rückstau
            if code == "pz.not_yet_injected" || code == "pz.work_restart" {
                p["retryAfter"] = json!(60);
            }
            p
        }
        Outcome::Failed {
            folder,
            class,
            code,
            uid_validity,
            begun,
        } => {
            let mut p = json!({"id": id, "status": "failed", "folder": folder, "error": {"class": class, "code": code}});
            if let Some(v) = uid_validity {
                p["uidValidity"] = json!(v);
            }
            if let Some(at) = begun {
                p["begun"] = json!(at);
            }
            p
        }
        Outcome::Unclear {
            folder,
            class,
            code,
            uid_validity,
        } => {
            let mut p = json!({"id": id, "status": "unclear", "folder": folder, "error": {"class": class, "code": code}});
            if let Some(v) = uid_validity {
                p["uidValidity"] = json!(v);
            }
            p
        }
        Outcome::Skip(_) => return Ok(Value::Null),
    };
    // Kommt keine Antwort, ein Ergebnis gleich noch einmal melden: Danach ist der Auftrag zu Ende,
    // eine zweite Meldung lehnt Mail ab. `retry` nicht: Mail könnte es als weiteren Versuch zählen.
    let again = if matches!(o, Outcome::Retry { .. }) {
        0
    } else {
        2
    };
    let mut r = k.op("deposited", p.clone(), Some(lock));
    for _ in 0..again {
        match &r {
            Err(e) if !e.starts_with("Kern 4") => {
                std::thread::sleep(REPORT_AGAIN);
                r = k.op("deposited", p.clone(), Some(lock));
                // die Meldung davor kam an, nur ihre Antwort nicht: Die Ablage ist nicht mehr
                // eingereiht, oder sie hat den Arbeitsraum verlassen und die Drohne liest sie nicht mehr
                if matches!(&r, Err(e) if e.ends_with("mail.not_deposit_queued") || e.ends_with("mail.not_depositor"))
                {
                    return Ok(Value::Null);
                }
            }
            _ => break,
        }
    }
    r
}

/// Abstand zwischen zwei Meldungen derselben Ablage, wenn keine Antwort kam.
const REPORT_AGAIN: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 5 });

/// Schlüssel einer Ablage im `Backoff`, neben denen der Postfächer.
fn paused_key(id: &str) -> String {
    format!("deposit:{id}")
}

/// Der Kern hat abgelehnt, nicht nur gerade keine Zeit gehabt.
fn refused(e: &str) -> bool {
    e.contains("Kern 4") && !e.contains("Kern 429")
}

/// Abarbeiten der eingereihten Ablagen: je Umlauf eine, per Sperre über den Filter.
///
/// Lehnt der Kern den Auftrag oder seine Meldung ab (etwa `room.protected`: der Raum des Postfachs
/// ist abgeschlossen, der Auftrag liegt im offenen Arbeitsraum), ruht diese Ablage eine Weile. Der
/// Filter nennt sie trotzdem weiter und immer in derselben Reihenfolge; deshalb sperrt die Drohne
/// um so viele mehr, wie gerade ruhen (der Kern erlaubt 100), und nimmt die erste, die nicht ruht.
fn deposits(opener: &dyn Opener, k: &Kern, b: &mut Backoff, log: &mut Vec<String>) {
    const TTL: u64 = 600;
    // Ablagen, die es nicht mehr gibt, kommen nie wieder dran: ihre Einträge nach einem Tag verwerfen
    b.retain(|key, (_, at)| !key.starts_with("deposit:") || at.elapsed().as_secs() < 86_400);
    let resting = b
        .keys()
        .filter(|key| key.starts_with("deposit:") && !backoff_due(b, key))
        .count();
    let taken = Instant::now();
    let lock = match k.call(
        k.req("POST", "/v1/locks"),
        Some(json!({"filter": READY_TO_DEPOSIT, "limit": (resting + 1).min(100), "mode": "write", "ttl": TTL})),
    ) {
        Ok(l) => l,
        Err(e) => {
            log.push(format!("Sperre: {e}"));
            return;
        }
    };
    let Some(lk) = lock
        .get("lock")
        .and_then(|l| l.as_str())
        .map(str::to_string)
    else {
        return;
    };
    let ids: Vec<String> = lock
        .get("objects")
        .and_then(|o| o.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    // vor dem APPEND muss noch die Hälfte der Frist übrig sein
    let deadline = taken + Duration::from_secs(TTL / 2);
    let next = ids.into_iter().find(|id| backoff_due(b, &paused_key(id)));
    if let Some(id) = next {
        let o = run_job(opener, k, &id, &lk, deadline);
        let what = match &o {
            Outcome::Deposited { uid, .. } => format!(
                "abgelegt (UID {})",
                uid.map(|u| u.to_string()).unwrap_or("?".into())
            ),
            Outcome::Retry { class, code, .. } => format!("später erneut ({class}/{code})"),
            Outcome::Failed { class, code, .. } => format!("gescheitert ({class}/{code})"),
            Outcome::Unclear { class, code, .. } => format!("unklar ({class}/{code})"),
            Outcome::Skip(why) => format!("nicht gemeldet ({why})"),
        };
        let told = report(k, &id, &lk, &o);
        let pause = match (&told, &o) {
            (Err(e), _) | (Ok(_), Outcome::Skip(e)) => refused(e),
            _ => false,
        };
        if pause {
            backoff_fail(b, &paused_key(&id));
        } else {
            b.remove(&paused_key(&id));
        }
        match told {
            Ok(_) => log.push(format!("Ablage {id}: {what}")),
            Err(e) => log.push(format!("Ablage {id}: {what}, Meldung: {e}")),
        }
    }
    release(k, &lk);
}

/// Gibt eine Sperre frei, bei einem Netzfehler bis zu dreimal: Eine liegen gebliebene Sperre hielte
/// alle ihre Objekte bis zu ihrem Ablauf auf, und der Ablauf kann als Fehlversuch zählen.
pub(crate) fn release(k: &Kern, lock: &str) {
    for n in 0..3 {
        if n > 0 {
            std::thread::sleep(REPORT_AGAIN / 5);
        }
        match k.call(k.req("DELETE", &format!("/v1/locks/{lock}")), None) {
            Err(e) if !refused(&e) => {}
            _ => return,
        }
    }
}

/// Ein Umlauf: Ordner suchen, dann eine Sperre voll Ablagen. Fehler stehen in `log`.
pub fn round(opener: &dyn Opener, k: &Kern, backoff: &mut Backoff, log: &mut Vec<String>) {
    resolve_folders(opener, k, backoff, log);
    deposits(opener, k, backoff, log);
}

pub fn new_backoff() -> Backoff {
    Backoff::new()
}

/// Schleife des Ausführers im Betrieb mit Seite; läuft nur, wenn PZ_KERN und PZ_KERN_TOKEN_FILE gesetzt sind.
pub fn run(cfg: std::sync::Arc<Config>, state: State) {
    let Some(k) = Kern::from_env() else { return };
    let poll = std::env::var("PZ_POLL")
        .ok()
        .and_then(|x| x.parse().ok())
        .unwrap_or(15u64);
    eprintln!("imap-append: Kern angebunden, alle {poll} s");
    let opener = LanOpener { cfg, state };
    let mut backoff = Backoff::new();
    loop {
        let mut log = Vec::new();
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            round(&opener, &k, &mut backoff, &mut log)
        }));
        if r.is_err() {
            log.push("Umlauf abgebrochen (Panic)".into());
        }
        for l in log {
            eprintln!("imap-append: {l}");
        }
        std::thread::sleep(Duration::from_secs(poll));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn canonical_sorts_keys() {
        let v: Value = serde_json::from_str(r#"{"z":1,"a":{"y":[1,"ä"],"b":null}}"#).unwrap();
        assert_eq!(canonical(&v), r#"{"a":{"b":null,"y":[1,"ä"]},"z":1}"#);
    }

    #[test]
    fn header_lookup() {
        let m = b"From: a\r\nX-I3cm-Deposit-Id: abc123\r\n\r\nX-I3cm-Deposit-Id: nein\r\n";
        assert_eq!(
            header_value(m, "x-i3cm-deposit-id").as_deref(),
            Some("abc123")
        );
        assert_eq!(header_value(m, "Subject"), None);
    }

    #[test]
    fn fingerprint_shape() {
        // sha256("3:abc{}")
        let f = fingerprint(b"abc", "{}");
        assert!(f.starts_with("sha256:"));
        assert_eq!(f.len(), 7 + 64);
        let mut h = Sha256::new();
        h.update(b"3:abc{}");
        assert_eq!(
            f,
            format!(
                "sha256:{}",
                h.finalize()
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>()
            )
        );
    }

    const DID: &str = "abcdefgh12345678";

    /// How the fake mailbox answers an APPEND.
    #[derive(Clone, Copy, PartialEq)]
    enum Append {
        Uid,
        OtherFolder,
        NoUid,
        Refused(&'static str),
        /// refused before the message is taken
        RefusedBefore(&'static str),
        /// refused, and the line is closed at once (DavMail)
        RefusedAndClosed,
        /// accepted without a UID, and the message is not to be found
        Lost,
        /// refused, but the message lies there
        RefusedButThere,
        /// the line breaks before the message is taken
        BreakBefore,
        /// the line breaks after the message; it lies there or not
        BreakAfter(bool),
        /// as before, and the mailbox takes no new session
        BreakAndGone,
    }

    struct Mailbox {
        addr: String,
        there: std::sync::Arc<std::sync::Mutex<usize>>,
        appends: std::sync::Arc<std::sync::Mutex<usize>>,
    }

    fn mailbox(there: usize, how: Append) -> Mailbox {
        use std::io::{BufRead, BufReader, Read, Write};
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let m = Mailbox {
            addr: l.local_addr().unwrap().to_string(),
            there: std::sync::Arc::new(std::sync::Mutex::new(there)),
            appends: Default::default(),
        };
        let (have, appends) = (m.there.clone(), m.appends.clone());
        std::thread::spawn(move || {
            for c in l.incoming() {
                let c = c.unwrap();
                if how == Append::BreakAndGone && *appends.lock().unwrap() > 0 {
                    continue;
                }
                let mut w = c.try_clone().unwrap();
                let mut r = BufReader::new(c);
                let _ = w.write_all(b"* OK ready\r\n");
                loop {
                    let mut line = String::new();
                    if r.read_line(&mut line).unwrap_or(0) == 0 {
                        break;
                    }
                    let (tag, cmd) = line.trim_end().split_once(' ').unwrap();
                    let mut out = String::new();
                    if cmd.starts_with("LIST") {
                        out += "* LIST (\\Drafts) \"/\" \"Drafts\"\r\n";
                    } else if cmd.starts_with("EXAMINE") {
                        out += "* OK [UIDVALIDITY 7] ok\r\n";
                    } else if cmd.starts_with("UID SEARCH") {
                        out += if *have.lock().unwrap() > 0 {
                            "* SEARCH 5\r\n"
                        } else {
                            "* SEARCH\r\n"
                        };
                    } else if cmd.starts_with("APPEND") {
                        *appends.lock().unwrap() += 1;
                        if how == Append::BreakBefore {
                            break;
                        }
                        if let Append::RefusedBefore(a) = how {
                            w.write_all(format!("{tag} {a}\r\n").as_bytes()).unwrap();
                            continue;
                        }
                        let n: usize = cmd
                            .rsplit_once('{')
                            .unwrap()
                            .1
                            .trim_end_matches('}')
                            .parse()
                            .unwrap();
                        w.write_all(b"+ go\r\n").unwrap();
                        let mut msg = vec![0; n + 2];
                        r.read_exact(&mut msg).unwrap();
                        if !matches!(
                            how,
                            Append::Refused(_) | Append::Lost | Append::BreakAfter(false)
                        ) {
                            *have.lock().unwrap() += 1;
                        }
                        let answer = match how {
                            Append::Uid => "OK [APPENDUID 7 5] done",
                            Append::OtherFolder => "OK [APPENDUID 8 1] done",
                            Append::NoUid | Append::Lost => "OK done",
                            Append::Refused(a) => a,
                            Append::RefusedButThere => "NO timeout",
                            Append::RefusedAndClosed => {
                                let _ = w.write_all(format!("{tag} BAD broken\r\n").as_bytes());
                                break;
                            }
                            _ => break,
                        };
                        w.write_all(format!("{tag} {answer}\r\n").as_bytes())
                            .unwrap();
                        continue;
                    }
                    out += &format!("{tag} OK done\r\n");
                    if w.write_all(out.as_bytes()).is_err() || cmd.starts_with("LOGOUT") {
                        break;
                    }
                }
            }
        });
        m
    }

    /// Opens the fake mailbox and holds a lock meanwhile, as the drone does with its work process.
    struct FakeOpener(String, std::sync::Mutex<()>);

    impl Opener for FakeOpener {
        fn open(&self, _: &Value, _: Option<&Value>) -> Result<Opened<'_>, Refusal> {
            let hold = self.1.try_lock().expect("the first session is still held");
            let a = Access {
                addr: self.0.clone(),
                user: "u".into(),
                password: "p".into(),
            };
            open(&a)
                .map(|sess| Opened {
                    sess,
                    hold: Some(Box::new(hold)),
                })
                .map_err(|(c, code)| Refusal::Retry(c, code))
        }
    }

    /// A kernel with one order. `begin`: status and answer of `beginDeposit`; `lost`: how many
    /// reports get no proper answer. Returns the operations called and the reports.
    #[allow(clippy::type_complexity)]
    fn kernel(
        begun: bool,
        begin: (u16, Value),
        lost: usize,
    ) -> (Kern, std::sync::Arc<std::sync::Mutex<Vec<(String, Value)>>>) {
        kernel_answering(begun, begin, lost, (502, json!({})))
    }

    /// `kernel` with the answer the first `lost` reports get.
    #[allow(clippy::type_complexity)]
    fn kernel_answering(
        begun: bool,
        begin: (u16, Value),
        lost: usize,
        refusal: (u16, Value),
    ) -> (Kern, std::sync::Arc<std::sync::Mutex<Vec<(String, Value)>>>) {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.server_addr().to_ip().unwrap());
        let calls: std::sync::Arc<std::sync::Mutex<Vec<(String, Value)>>> = Default::default();
        let seen = calls.clone();
        std::thread::spawn(move || {
            let (mut lost, mut begun) = (lost, begun);
            for mut r in server.incoming_requests() {
                let path = r.url().to_string();
                let mut body = String::new();
                let _ = r.as_reader().read_to_string(&mut body);
                let body: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                let held = r
                    .headers()
                    .iter()
                    .any(|h| h.field.equiv("I3cm-Lock") && h.value.as_str() == "lk_1");
                let name = path.rsplit('/').next().unwrap().to_string();
                let (code, answer) = match name.as_str() {
                    "locks" => {
                        let n = body["limit"].as_u64().unwrap() as usize;
                        let queue = ["d1", "d2"];
                        let taken = &queue[..n.min(queue.len())];
                        (200, json!({"lock": "lk_1", "objects": taken}))
                    }
                    "depositJob" => {
                        let eml = format!("Subject: x\r\nX-I3cm-Deposit-Id: {DID}\r\n\r\nhi\r\n");
                        let target =
                            json!({"folder": "Drafts", "uidValidity": 7, "flags": ["\\Draft"]});
                        let fp = fingerprint(eml.as_bytes(), &canonical(&target));
                        let eml = base64::engine::general_purpose::STANDARD.encode(eml);
                        let mut j = json!({"eml": eml, "target": target, "fingerprint": fp, "depositId": DID});
                        if begun {
                            j["begun"] = json!({"at": "2026-12-30T14:00:00Z"});
                        }
                        (200, j)
                    }
                    "beginDeposit" => {
                        begun = begun || begin.0 == 200;
                        begin.clone()
                    }
                    "deposited" if lost > 0 => {
                        lost -= 1;
                        refusal.clone()
                    }
                    _ => (200, json!({})),
                };
                if path.contains("/ops/") {
                    assert!(held, "{name} without the lock");
                    seen.lock().unwrap().push((name, body));
                }
                let _ = r.respond(
                    tiny_http::Response::from_string(answer.to_string()).with_status_code(code),
                );
            }
        });
        (Kern::new(base, "t".into()), calls)
    }

    /// One order against one mailbox: (operations in order, last report, APPENDs, drafts there).
    fn order(
        begun: bool,
        begin: (u16, Value),
        there: usize,
        how: Append,
    ) -> (Vec<String>, Value, usize, usize) {
        let m = mailbox(there, how);
        let (k, calls) = kernel(begun, begin, 0);
        let o = FakeOpener(m.addr.clone(), Default::default());
        deposits(&o, &k, &mut Backoff::new(), &mut Vec::new());
        let calls = calls.lock().unwrap();
        let last = calls.last().unwrap();
        assert_eq!(last.0, "deposited");
        let r = (
            calls.iter().map(|c| c.0.clone()).collect(),
            last.1.clone(),
            *m.appends.lock().unwrap(),
            *m.there.lock().unwrap(),
        );
        r
    }

    const AT: &str = "2026-12-30T14:00:00Z";

    fn ok() -> (u16, Value) {
        (200, json!({"deposit": "d1", "begun": {"at": AT}}))
    }

    #[test]
    fn begins_before_it_writes() {
        let (ops, r, appends, there) = order(false, ok(), 0, Append::Uid);
        assert_eq!(ops, ["depositJob", "beginDeposit", "deposited"]);
        assert_eq!((appends, there), (1, 1));
        assert_eq!(
            r,
            json!({"id": "d1", "status": "deposited", "folder": "Drafts", "uidValidity": 7, "uid": 5})
        );
    }

    #[test]
    fn a_begun_order_is_never_written_again() {
        // still there: found; sent or moved by the person meanwhile: a person decides
        for (there, status) in [(1, "deposited"), (0, "unclear")] {
            let (ops, r, appends, _) = order(true, ok(), there, Append::Uid);
            assert_eq!(ops, ["depositJob", "deposited"]);
            assert_eq!((r["status"].as_str(), appends), (Some(status), 0));
        }
    }

    #[test]
    fn without_a_recorded_begin_nothing_is_written() {
        for (begin, written) in [
            ((404, json!({"error_id": "op.unknown"})), Value::Null),
            ((502, json!({})), Value::Null),
            ((200, json!({})), Value::Null),
            (
                (200, json!({"repeated": true, "begun": {"at": AT}})),
                Value::Null,
            ),
        ] {
            let (_, r, appends, _) = order(false, begin, 0, Append::Uid);
            assert_eq!((r["status"].as_str(), appends), (Some("retry"), 0));
            assert_eq!(r["written"], written);
        }
    }

    #[test]
    fn says_what_became_of_the_append() {
        let no = json!(false);
        for (how, status, code, written) in [
            (Append::NoUid, "deposited", None, Value::Null),
            (
                Append::OtherFolder,
                "unclear",
                Some("mail.folder_mismatch"),
                Value::Null,
            ),
            (
                Append::Refused("NO [OVERQUOTA] full"),
                "retry",
                Some("pz.over_quota"),
                no.clone(),
            ),
            (
                Append::Refused("NO [TOOBIG] no"),
                "failed",
                Some("pz.too_big"),
                Value::Null,
            ),
            (
                Append::Refused("NO no"),
                "retry",
                Some("pz.append_refused"),
                Value::Null,
            ),
            (
                Append::Refused("NO [UNAVAILABLE] x"),
                "retry",
                Some("pz.append_refused"),
                Value::Null,
            ),
            (
                Append::RefusedBefore("NO no"),
                "failed",
                Some("pz.append_refused"),
                Value::Null,
            ),
            (
                Append::RefusedBefore("NO [UNAVAILABLE] x"),
                "retry",
                Some("pz.unavailable"),
                no.clone(),
            ),
            (
                Append::RefusedAndClosed,
                "retry",
                Some("pz.append_refused"),
                Value::Null,
            ),
            (Append::RefusedButThere, "deposited", None, Value::Null),
            (Append::Lost, "retry", Some("pz.unverifiable"), Value::Null),
            (Append::BreakBefore, "retry", Some("pz.append_io"), no),
            (Append::BreakAfter(true), "deposited", None, Value::Null),
            (
                Append::BreakAfter(false),
                "retry",
                Some("pz.append_io"),
                Value::Null,
            ),
            (
                Append::BreakAndGone,
                "retry",
                Some("pz.append_io"),
                Value::Null,
            ),
        ] {
            let (_, r, appends, _) = order(false, ok(), 0, how);
            assert_eq!(r["status"], json!(status), "{r}");
            assert_eq!(r["error"]["code"].as_str(), code, "{r}");
            assert_eq!(r["written"], written, "{r}");
            // the own beginning goes along when nothing was written, and only then
            let echo = (status == "failed" || written == json!(false)).then_some(AT);
            assert_eq!(r["begun"].as_str(), echo, "{r}");
            assert_eq!(appends, 1);
        }
    }

    #[test]
    fn a_lost_report_is_repeated_at_once() {
        let m = mailbox(0, Append::Uid);
        let (k, calls) = kernel(false, ok(), 2);
        let o = FakeOpener(m.addr.clone(), Default::default());
        deposits(&o, &k, &mut Backoff::new(), &mut Vec::new());
        let n = |x: &str| calls.lock().unwrap().iter().filter(|c| c.0 == x).count();
        assert_eq!((n("deposited"), n("beginDeposit")), (3, 1));
        assert_eq!(*m.appends.lock().unwrap(), 1);
    }

    #[test]
    fn a_failure_of_a_begun_order_is_unclear_and_a_retry_keeps_the_beginning() {
        let dead = |begun: bool, refusal: fn() -> Refusal| {
            struct No(fn() -> Refusal);
            impl Opener for No {
                fn open(&self, _: &Value, _: Option<&Value>) -> Result<Opened<'_>, Refusal> {
                    Err(self.0())
                }
            }
            let (k, calls) = kernel(begun, ok(), 0);
            deposits(&No(refusal), &k, &mut Backoff::new(), &mut Vec::new());
            let c = calls.lock().unwrap().last().unwrap().1.clone();
            c
        };
        let fail = || Refusal::Fail("target".into(), "pz.x".into());
        let later = || Refusal::Retry("network".into(), "pz.x".into());
        assert_eq!(dead(false, fail)["status"], json!("failed"));
        assert_eq!(dead(true, fail)["status"], json!("unclear"));
        let r = dead(true, later);
        assert_eq!(
            (&r["status"], &r["written"]),
            (&json!("retry"), &Value::Null)
        );
    }

    #[test]
    fn an_old_lock_writes_nothing() {
        let m = mailbox(0, Append::Uid);
        let (k, calls) = kernel(false, ok(), 0);
        let o = FakeOpener(m.addr.clone(), Default::default());
        assert!(matches!(
            run_job(&o, &k, "d1", "lk_1", Instant::now()),
            Outcome::Skip(_)
        ));
        assert!(calls.lock().unwrap().iter().all(|c| c.0 != "beginDeposit"));
        assert_eq!(*m.appends.lock().unwrap(), 0);
    }

    /// The room was closed between the append and the report: the draft lies in the mailbox, the
    /// next lock finds it and tells it; it is written once.
    #[test]
    fn a_report_refused_by_a_closed_room_is_told_after_it_opens() {
        let m = mailbox(0, Append::Uid);
        let refusal = (400, json!({"error_id": "room.protected"}));
        let (k, calls) = kernel_answering(false, ok(), 1, refusal);
        let o = FakeOpener(m.addr.clone(), Default::default());
        let mut b = Backoff::new();
        deposits(&o, &k, &mut b, &mut Vec::new());
        assert_eq!(calls.lock().unwrap().len(), 3, "one report");
        // meanwhile it rests, and the next one in the queue has its turn
        deposits(&o, &k, &mut b, &mut Vec::new());
        // its time has come
        b.get_mut("deposit:d1").unwrap().1 = Instant::now();
        deposits(&o, &k, &mut b, &mut Vec::new());
        assert!(b.is_empty());
        let calls = calls.lock().unwrap();
        let ops: Vec<(&str, &str)> = calls
            .iter()
            .map(|c| (c.0.as_str(), c.1["id"].as_str().unwrap()))
            .collect();
        assert_eq!(
            ops,
            [
                ("depositJob", "d1"),
                ("beginDeposit", "d1"),
                ("deposited", "d1"),
                ("depositJob", "d2"),
                ("deposited", "d2"),
                ("depositJob", "d1"),
                ("deposited", "d1"),
            ]
        );
        assert_eq!(calls[6].1["status"], json!("deposited"));
        assert_eq!(*m.appends.lock().unwrap(), 1);
    }

    #[test]
    fn only_a_refusal_lets_a_deposit_rest() {
        for (status, rests) in [(400, true), (403, true), (429, false), (502, false)] {
            let m = mailbox(0, Append::Uid);
            let (k, _) = kernel_answering(false, ok(), 3, (status, json!({})));
            let o = FakeOpener(m.addr.clone(), Default::default());
            let mut b = Backoff::new();
            deposits(&o, &k, &mut b, &mut Vec::new());
            assert_eq!(b.contains_key("deposit:d1"), rests, "{status}");
        }
    }

    #[test]
    fn a_lost_retry_is_not_told_twice() {
        let m = mailbox(0, Append::BreakAndGone);
        let (k, calls) = kernel(false, ok(), 1);
        let o = FakeOpener(m.addr.clone(), Default::default());
        deposits(&o, &k, &mut Backoff::new(), &mut Vec::new());
        let calls = calls.lock().unwrap();
        assert_eq!(calls.iter().filter(|c| c.0 == "deposited").count(), 1);
    }

    #[test]
    fn marks_of_a_beginning() {
        for (job, begun) in [
            (json!({}), false),
            (json!({"begun": null}), false),
            (json!({"begun": false}), false),
            (json!({"begun": true}), true),
            (json!({"begun": {"at": "2026-12-30T14:00:00Z"}}), true),
        ] {
            assert_eq!(has_begun(&job), begun, "{job}");
        }
    }

    /// The case this is made for: the report gets lost, the person sends the draft, and the drone
    /// takes the order again. This kernel keeps the beginning itself.
    #[test]
    fn a_draft_sent_meanwhile_is_not_written_again() {
        let m = mailbox(0, Append::Uid);
        // all three reports of the first round get lost
        let (k, calls) = kernel(false, ok(), 3);
        let o = FakeOpener(m.addr.clone(), Default::default());
        deposits(&o, &k, &mut Backoff::new(), &mut Vec::new());
        assert_eq!(*m.there.lock().unwrap(), 1);
        *m.there.lock().unwrap() = 0;
        deposits(&o, &k, &mut Backoff::new(), &mut Vec::new());
        assert_eq!(*m.appends.lock().unwrap(), 1);
        let last = calls.lock().unwrap().last().unwrap().1.clone();
        assert_eq!(last["status"], json!("unclear"));
        assert_eq!(last["error"]["code"], json!("pz.begun_not_found"));
    }
}
