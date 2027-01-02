//! Die Drohne eines Mandanten.
//!
//! Ein Umlauf (alle `PZ_POLL` Sekunden): Verbindungen vergessen, die getrennt oder entfernt werden;
//! die nächste wartende Anmeldung starten; Ordner suchen und Ablagen schreiben; den
//! Arbeitsprozess pflegen (Rückholen alle 30 Minuten, Leerlauf, gesammeltes Einspielen); stündlich
//! abgleichen. Die Anmeldung selbst läuft in einem eigenen Faden, weil sie auf die Person wartet.
//!
//! Die Sperre des Mandanten ist `work`: Einspielen, Rückholen, Anhalten, Ablage und Abgleich
//! laufen nur, wer sie hält. Geheimnisse (Token, Passwörter) stehen nie in Logs, Meldungen oder
//! Objekten; in ein Skript für den Runner gelangen nur geprüfte `{AES}`-Werte.

use crate::deposit::{self, Kern, Opened, Opener, Refusal};
use crate::fetch;
use crate::gate::{self, Gate};
use crate::imap;
use crate::store::{Entry, Store};
use crate::tool::{self, Tool};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const FETCH_EVERY: Duration = Duration::from_secs(30 * 60);
const INJECT_EVERY: Duration = Duration::from_secs(5 * 60);
const RECONCILE_EVERY: Duration = Duration::from_secs(60 * 60);
const YOUNG: u64 = 60 * 60;
const GONE_AFTER: u64 = 24 * 60 * 60;
const CONFIRMATION_DAYS: u64 = 7;
const RETRIES: u32 = 3;
const RETRY_GAP: Duration = Duration::from_secs(5 * 60);

pub fn now() -> u64 {
    crate::now()
}

/// Zustand des Arbeitsprozesses; wer ihn hält, hält die Sperre des Mandanten.
pub struct Work {
    alive: Arc<AtomicBool>,
    /// eingespielt: Verbindung → generation
    injected: HashMap<String, i64>,
    /// Adressen, die tatsächlich in der Token-Datei des Werkzeugs stehen: das
    /// Rückholen vergleicht damit, nicht mit der inzwischen vielleicht geänderten Ablage
    injected_addr: Vec<String>,
    /// Trennläufe nacheinander, in denen das Rückholen scheiterte
    forget_fetch_fails: u32,
    /// Trennen in der Pause: Verbindung → frühestens wieder
    forget_wait: HashMap<String, Instant>,
    last_use: Instant,
    last_fetch: Instant,
    last_inject: Option<Instant>,
    /// neue oder entfernte Einträge warten auf das nächste Einspielen
    dirty: bool,
    /// andere Fehler beim Erneuern je Verbindung: Anzahl, frühestens wieder
    fails: HashMap<String, (u32, Instant)>,
}

pub struct Tenant {
    pub k: Kern,
    pub signin: Tool,
    pub work: Tool,
    pub store: Mutex<Store>,
    pub w: Mutex<Work>,
    /// Leerlauf, nach dem der Arbeitsprozess endet; `None`: nie
    pub idle: Option<Duration>,
    pub tenant_name: String,
    /// Deposit drafts (`PZ_DEPOSIT`)
    pub deposit: bool,
    signin_busy: AtomicBool,
    fetch: Mutex<FetchCtl>,
}

/// Holen: wann jede Verbindung wieder dran ist, was zuletzt an den Kern gemeldet wurde, wer als
/// Nächstes beginnt.
#[derive(Default)]
pub struct FetchCtl {
    due: HashMap<String, Instant>,
    reported: HashMap<String, String>,
    /// seit wann das Holen einer Verbindung an Netz oder Kern scheitert
    infra_since: HashMap<String, Instant>,
    /// wann das Holen einer Verbindung zuletzt in Ordnung war
    fine: HashMap<String, Instant>,
    /// wann der Kern das zuletzt erfuhr
    told: HashMap<String, Instant>,
    /// letztes Lebenszeichen, das ankam; und frühestens das nächste nach einem Fehlschlag
    contact: Option<Instant>,
    alive_after: Option<Instant>,
    turn: usize,
}

/// Höchstens so lange holt die Drohne je Umlauf, über alle Verbindungen.
const FETCH_SLICE: Duration = Duration::from_secs(30);
/// Abstand der Durchgänge einer Verbindung, wenn nichts mehr offen ist.
const FETCH_IDLE: Duration = Duration::from_secs(5 * 60);
/// So oft sagt die Drohne dem Kern, dass sie da ist und welches Holen in Ordnung ist.
const ALIVE_EVERY: Duration = Duration::from_secs(60 * 60);
/// So viele Verbindungen nennt sie je Aufruf.
const ALIVE_MAX: usize = 50;
/// So viele Objekte nimmt der Kern je Sperre an.
const LOCK_MAX: usize = 100;
/// So oft sieht die Drohne nach, ob jemand das Holen einer Verbindung wieder einschaltet.
const FETCH_PAUSED: Duration = Duration::from_secs(60);
/// So oft fragt sie während einer Scheibe, ob jemand das Holen gerade pausiert.
const PAUSE_ASK: Duration = Duration::from_secs(5);
/// Ist eine Meldung fällig? Nur nach einem Erfolg seit der letzten: Bleibt das Holen an
/// irgendeiner Stelle stecken, hört die Meldung von selbst auf.
fn word_due(fine: Option<Instant>, told: Option<Instant>, now: Instant) -> bool {
    match (fine, told) {
        (None, _) => false,
        (Some(_), None) => true,
        (Some(f), Some(t)) => f > t && now.duration_since(t) >= ALIVE_EVERY,
    }
}

/// Nach einem Fehler, der den Durchgang beendet.
const FETCH_AFTER_ERROR: Duration = Duration::from_secs(60 * 60);

/// Wie eine misslungene Anmeldung am Arbeitsprozess zu lesen ist.
#[derive(Debug, PartialEq)]
pub enum LoginFailure {
    /// `invalid_grant`: das Token gilt nicht mehr → `abgelaufen`
    Expired,
    /// anderer Fehler beim Erneuern → nach drei Versuchen `fehler`
    Other,
    /// der Eintrag fehlt in der Token-Datei → neu einspielen
    Missing,
    /// nichts im Log (Netz, Microsoft nicht erreichbar) → Status bleibt
    Network,
}

/// Liest die Logzeilen, die seit dem Anmeldeversuch dazugekommen sind.
pub fn classify(new_log: &str) -> LoginFailure {
    // Netz- und Dienstfehler beim Erneuern: DavMail loggt sie ebenfalls als
    // „refresh token failed <Meldung>“; sie dürfen nicht zu `fehler` führen.
    const NET: [&str; 12] = [
        "timed out",
        "Connection refused",
        "Connect to",
        "connect timed",
        "No route to host",
        "Network is unreachable",
        "SocketException",
        "SSLException",
        "Connection reset",
        " 502",
        " 503",
        " 504",
    ];
    if new_log.contains("invalid_grant") {
        LoginFailure::Expired
    } else if new_log
        .lines()
        .filter(|l| l.contains("refresh token failed"))
        .any(|l| {
            NET.iter().any(|n| l.contains(n))
                || l.contains("Service Unavailable")
                || l.contains("Gateway")
        })
    {
        LoginFailure::Network
    } else if new_log.contains("refresh token failed") {
        LoginFailure::Other
    } else if new_log.contains("No valid refresh token found") {
        LoginFailure::Missing
    } else {
        LoginFailure::Network
    }
}

fn s(v: &Value, k: &str) -> String {
    deposit::s(v, k)
}

fn part<'a>(view: &'a Value, t: &str) -> Option<&'a Value> {
    view.get("parts")?
        .as_array()?
        .iter()
        .find(|p| p.get("type").and_then(Value::as_str) == Some(t))?
        .get("attributes")
}

/// Status, generation, address, ownerId einer Verbindung aus ihrer Ansicht.
#[derive(Debug, Clone, PartialEq)]
pub struct Conn {
    pub id: String,
    pub status: String,
    pub generation: i64,
    pub address: String,
    pub owner: String,
    /// trägt den Auftrag, das Token zu verwerfen
    pub forgetting: bool,
    /// jemand hat das Holen pausiert; das Token bleibt
    pub fetch_paused: bool,
}

/// Die Wartezeit nach einem Fehlversuch, wie im Kern: 60 s, je Versuch verdoppelt, höchstens 1 h.
fn forget_wait(attempts: u64) -> Duration {
    let doubled = attempts.saturating_sub(1).min(6) as u32;
    Duration::from_secs((60 << doubled).min(3600))
}

pub fn conn_of(view: &Value) -> Option<Conn> {
    let p = part(view, "postzugang:Connection")?;
    Some(Conn {
        id: s(view, "id"),
        status: s(p, "status"),
        generation: p.get("generation").and_then(Value::as_i64).unwrap_or(-1),
        address: s(p, "address"),
        owner: s(p, "ownerId"),
        forgetting: part(view, "postzugang:ForgetToken").is_some(),
        fetch_paused: !s(p, "fetchPausedAt").is_empty(),
    })
}

/// Die Grenze beim APPEND: Ziel, Auftrag, Verbindung und Eintrag passen zusammen.
/// `job` fehlt nur bei der Ordnersuche; dann gilt alles außer `owner = confirmedBy`.
pub fn check_connection(
    target: &Value,
    job: Option<&Value>,
    conn: Option<&Conn>,
    entry: Option<&Entry>,
    now: u64,
) -> Result<(), &'static str> {
    let bad = "pz.connection_invalid";
    let conn = conn.ok_or(bad)?;
    let entry = entry.ok_or(bad)?;
    let account = s(target, "account").to_lowercase();
    let address = s(target, "address");
    let generation = target.get("generation").and_then(Value::as_i64);
    if conn.status != "verbunden"
        || s(target, "connection") != conn.id
        || generation != Some(conn.generation)
        || entry.generation != conn.generation
        || address != conn.address
        || account != conn.address
        || entry.address != conn.address
        || entry.connection != conn.id
    {
        return Err(bad);
    }
    // nur in das Postfach, das mail für diese Verbindung angelegt hat
    let mailbox = job
        .map(|j| s(j, "mailbox"))
        .filter(|m| !m.is_empty())
        .unwrap_or_else(|| s(target, "mailbox"));
    if entry.mailbox.as_deref() != Some(mailbox.as_str()) || mailbox.is_empty() {
        return Err(bad);
    }
    if let Some(job) = job {
        // wer bestätigen darf, entscheidet mail über die Rechte des Raums
        if s(job, "confirmedBy").is_empty() {
            return Err(bad);
        }
        // Bestätigungen gelten höchstens 7 Tage. Fehlt der Zeitpunkt, ist er kein Text oder liegt
        // er mehr als 5 Minuten in der Zukunft, gilt die Bestätigung nicht.
        let t = job
            .get("confirmedAt")
            .and_then(Value::as_str)
            .and_then(parse_rfc3339)
            .ok_or("pz.confirmation_stale")?;
        if now.saturating_sub(t) > CONFIRMATION_DAYS * 86400 || t > now + 300 {
            return Err("pz.confirmation_stale");
        }
    }
    Ok(())
}

/// RFC 3339 in UTC (`…Z` oder mit Versatz) als Unix-Sekunden; nur so viel, wie der Kern schreibt.
pub fn parse_rfc3339(t: &str) -> Option<u64> {
    let (date, rest) = t.split_once('T')?;
    let mut d = date.split('-').map(|x| x.parse::<i64>());
    let (y, m, day) = (d.next()?.ok()?, d.next()?.ok()?, d.next()?.ok()?);
    let (time, off) = match rest.find(['Z', '+', '-']) {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "Z"),
    };
    let mut hms = time.split(':');
    let (h, mi) = (
        hms.next()?.parse::<i64>().ok()?,
        hms.next()?.parse::<i64>().ok()?,
    );
    let sec = hms
        .next()
        .unwrap_or("0")
        .split('.')
        .next()?
        .parse::<i64>()
        .ok()?;
    let offset = if off == "Z" {
        0
    } else {
        let sign = if off.starts_with('-') { -1 } else { 1 };
        let mut o = off[1..].split(':');
        sign * (o.next()?.parse::<i64>().ok()? * 3600
            + o.next().unwrap_or("0").parse::<i64>().ok()? * 60)
    };
    // Tage seit 1970 (Howard Hinnant, days_from_civil)
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + doe - 719468;
    u64::try_from(days * 86400 + h * 3600 + mi * 60 + sec - offset).ok()
}

/// Kleiner Text ohne Steuerzeichen und ohne Adressen (für die Nachricht im Postfach).
pub fn clean_name(t: &str) -> String {
    t.chars()
        .filter(|c| !c.is_control() && !"<>@\"\\".contains(*c))
        .take(64)
        .collect::<String>()
        .trim()
        .to_string()
}

/// Kurztext einer Ablehnung fürs Log.
fn refusal_text(r: &Refusal) -> String {
    match r {
        Refusal::Retry(c, code) | Refusal::Fail(c, code) => format!("{c}/{code}"),
    }
}

/// Ein eingesetzter Wert der Hinweis-Mail: nur Buchstaben, Ziffern, Leerzeichen und `.,-_@()'`,
/// höchstens 80 Zeichen. Bidi-Zeichen, Zeilentrenner, `<>`, `/` und `:` fallen weg.
pub fn notice_value(t: &str) -> String {
    let v: String = t
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| c.is_alphanumeric() || " .,-_@()'".contains(*c))
        .take(80)
        .collect();
    let v = v.split_whitespace().collect::<Vec<_>>().join(" ");
    if v.is_empty() {
        "(unbekannt)".into()
    } else {
        v
    }
}

/// Was die Hinweis-Mail nennt: Mandant, Raum, wer die Anmeldung angefordert hat.
pub struct NoticeFacts<'a> {
    pub tenant: &'a str,
    pub room: &'a str,
    pub name: &'a str,
    pub login: &'a str,
}

/// Die Hinweis-Mail beim Verbinden: fester Warntext vorn, dann die eingesetzten Werte, ohne Links
/// außer dem festen zu Microsoft.
pub fn notice(address: &str, f: &NoticeFacts, when: u64) -> Vec<u8> {
    let t = crate::page_time(when);
    let body = format!(
        "Achtung: Geben Sie bei Microsoft nur Codes ein, die Sie selbst angefordert haben.\r\n\r\n\
         Dieses Postfach wurde am {t} (UTC) mit i3cm verbunden. i3cm holt ab jetzt die Mails dieses\r\n\
         Postfachs und kann Entwürfe darin ablegen.\r\n\r\n\
         Mandant: {}\r\n\
         Raum: {}\r\n\
         Angefordert von: {} (Login {})\r\n\r\n\
         Wenn Sie das nicht veranlasst haben: Entziehen Sie den Zugriff unter\r\n\
         https://myaccount.microsoft.com im Abschnitt Apps. Die App heißt dort \"DavMail\".\r\n",
        notice_value(f.tenant),
        notice_value(f.room),
        notice_value(f.name),
        notice_value(f.login),
    );
    format!(
        "From: i3cm Postzugang <postzugang@invalid>\r\nTo: <{address}>\r\nSubject: =?utf-8?q?Postfach_mit_i3cm_verbunden?=\r\nDate: {}\r\nMessage-ID: <pz-{when}-{}@postzugang.invalid>\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: 8bit\r\n\r\n{body}",
        crate::rfc2822(when),
        crate::random_hex(8),
    )
    .into_bytes()
}

/// What the loop keeps from one cycle to the next.
struct Cycle {
    last_reconcile: Option<Instant>,
    backoff: deposit::Backoff,
    gate: Gate,
    check_at: Instant,
    failed: u32,
}

impl Cycle {
    fn new() -> Cycle {
        Cycle {
            last_reconcile: None,
            backoff: deposit::new_backoff(),
            gate: Gate::Unknown("not checked yet".into()),
            check_at: Instant::now(),
            failed: 0,
        }
    }
}

impl Tenant {
    pub fn new(
        k: Kern,
        signin: Tool,
        work: Tool,
        store: Store,
        idle: Option<Duration>,
        tenant_name: String,
        deposit: bool,
    ) -> Tenant {
        Tenant {
            k,
            signin,
            work,
            store: Mutex::new(store),
            w: Mutex::new(Work {
                alive: Arc::new(AtomicBool::new(false)),
                injected: HashMap::new(),
                injected_addr: Vec::new(),
                forget_fetch_fails: 0,
                forget_wait: HashMap::new(),
                last_use: Instant::now(),
                last_fetch: Instant::now(),
                last_inject: None,
                dirty: false,
                fails: HashMap::new(),
            }),
            idle,
            tenant_name,
            deposit,
            signin_busy: AtomicBool::new(false),
            fetch: Mutex::new(FetchCtl::default()),
        }
    }

    fn op(&self, op: &str, params: Value) -> Result<Value, String> {
        self.k.op_in("postzugang", op, params, None)
    }

    // ------------------------------------------------------------------ Arbeitsprozess

    /// Holt erneuerte Token aus dem laufenden Arbeitsprozess. Übernimmt nur eine
    /// vollständige Datei: jede Zeile im Muster, genau die eingespielten Adressen. Einträge, die
    /// inzwischen aus der Ablage verschwunden sind, werden übergangen, nicht als Fehler gezählt.
    pub(crate) fn fetch_back(&self, w: &mut Work) -> Result<(), String> {
        if !w.alive.load(Ordering::SeqCst) {
            return Ok(());
        }
        let expected = w.injected_addr.clone();
        // Zweimal lesen, eine Sekunde Abstand, nur gleiche Inhalte übernehmen: DavMail schreibt
        // die Datei nicht atomar. Jede Adresse für sich.
        let mut last = String::from("Token-Datei unvollständig");
        for _ in 0..3 {
            let a = self.work.file("oauth.properties");
            std::thread::sleep(Duration::from_secs(1));
            let b = self.work.file("oauth.properties");
            match (a, b) {
                (Ok(Some(x)), Ok(Some(y))) if x == y => {
                    let pairs: Vec<(String, String)> = tool::parse_token_file_lenient(&x)
                        .into_iter()
                        .filter(|(k, _)| expected.contains(k))
                        .collect();
                    let missing = expected
                        .iter()
                        .filter(|a| !pairs.iter().any(|(k, _)| k == *a))
                        .count();
                    let mut st = self.store.lock().unwrap_or_else(|p| p.into_inner());
                    let mut changed = false;
                    for (k, v) in pairs {
                        if let Some(e) = st.entries.iter_mut().find(|e| {
                            e.address == k
                                && w.injected
                                    .get(&e.connection)
                                    .is_none_or(|g| *g == e.generation)
                        }) {
                            if e.aes != v {
                                e.aes = v;
                                changed = true;
                            }
                        }
                    }
                    if changed {
                        st.save()?;
                    }
                    w.last_fetch = Instant::now();
                    if missing > 0 {
                        eprintln!("postzugang: Rückholen: {missing} Adresse(n) ohne gültigen Wert, alter Wert bleibt");
                    }
                    return Ok(());
                }
                (Ok(Some(_)), Ok(Some(_))) => last = "Token-Datei änderte sich beim Lesen".into(),
                (Ok(None), _) | (_, Ok(None)) => last = "Token-Datei fehlt".into(),
                (Err(e), _) | (_, Err(e)) => last = e,
            }
        }
        Err(last)
    }

    /// Rückholen, anhalten. Danach ist kein Token mehr im Werkzeug. Scheitert das Rückholen,
    /// bleibt der Prozess laufen (sonst gingen erneuerte Token verloren), außer mit `force`.
    pub(crate) fn stop_work(&self, w: &mut Work, force: bool) -> Result<(), String> {
        let r = self.fetch_back(w);
        if r.is_err() && !force {
            return r;
        }
        let s = self.work.stop();
        w.alive.store(false, Ordering::SeqCst);
        w.injected.clear();
        w.injected_addr.clear();
        r.and(s)
    }

    /// Startet den Arbeitsprozess mit allen nutzbaren Einträgen.
    pub(crate) fn start_work(&self, w: &mut Work) -> Result<(), String> {
        let (pairs, injected, tid) = {
            let st = self.store.lock().unwrap_or_else(|p| p.into_inner());
            // nur bestätigte oder ganz frische Einträge; der Abgleich räumt den Rest
            let usable: Vec<&Entry> = st
                .entries
                .iter()
                .filter(|e| e.confirmed || now().saturating_sub(e.created) < YOUNG)
                .collect();
            // immer der gemeinsame Endpunkt: Microsoft findet das Verzeichnis jedes Kontos selbst,
            // Konten aus beliebig vielen Verzeichnissen laufen im selben Prozess, und ein neues
            // Verzeichnis stellt die bestehenden Verbindungen nicht um
            let tid = "organizations".to_string();
            (
                usable
                    .iter()
                    .map(|e| (e.address.clone(), e.aes.clone()))
                    .collect::<Vec<_>>(),
                usable
                    .iter()
                    .map(|e| (e.connection.clone(), e.generation))
                    .collect::<HashMap<_, _>>(),
                tid,
            )
        };
        if pairs.is_empty() {
            w.dirty = false;
            return Err("keine Verbindungen".into());
        }
        let tokens = tool::format_token_file(&pairs)?;
        let script = tool::script(&self.work, None, &tid, &tokens, "512m")?;
        if self.work.busy()? {
            // ein Lauf, den dieser Prozess nicht kennt: anhalten (Token-Datei weg), dann neu
            self.work.stop()?;
        }
        self.work.wait_idle(Duration::from_secs(60))?;
        let alive = Arc::new(AtomicBool::new(true));
        {
            let alive = alive.clone();
            let work = Tool {
                name: "work",
                runner: self.work.runner.clone(),
                imap: self.work.imap.clone(),
                workdir: self.work.workdir.clone(),
                davmail: self.work.davmail.clone(),
            };
            std::thread::spawn(move || {
                let r = work.run(script);
                alive.store(false, Ordering::SeqCst);
                if let Err(e) = r {
                    eprintln!("postzugang: Arbeitsprozess beendet: {e}");
                }
            });
        }
        w.alive = alive.clone();
        if !self
            .work
            .wait_imap(Duration::from_secs(120), || alive.load(Ordering::SeqCst))
        {
            let _ = self.work.stop();
            w.alive.store(false, Ordering::SeqCst);
            return Err("Arbeitsprozess antwortet nicht".into());
        }
        w.injected = injected;
        w.injected_addr = pairs.iter().map(|(a, _)| a.clone()).collect();
        w.last_inject = Some(Instant::now());
        w.last_fetch = Instant::now();
        w.last_use = Instant::now();
        w.dirty = false;
        Ok(())
    }

    /// Sorgt dafür, dass der Eintrag der Verbindung eingespielt ist. Neue Einträge kommen
    /// gesammelt, höchstens alle 5 Minuten (`force` für die Nachricht nach einer Anmeldung).
    pub(crate) fn ensure(
        &self,
        w: &mut Work,
        connection: &str,
        generation: i64,
        force: bool,
    ) -> Result<(), Refusal> {
        let running = w.alive.load(Ordering::SeqCst);
        if running && w.injected.get(connection) == Some(&generation) {
            return Ok(());
        }
        if running && !force && w.last_inject.is_some_and(|t| t.elapsed() < INJECT_EVERY) {
            w.dirty = true;
            return Err(Refusal::Retry(
                "pending".into(),
                "pz.not_yet_injected".into(),
            ));
        }
        if running {
            self.stop_work(w, false)
                .map_err(|_| Refusal::Retry("pending".into(), "pz.work_restart".into()))?;
        }
        self.start_work(w)
            .map_err(|_| Refusal::Retry("drone".into(), "pz.work_start".into()))?;
        if w.injected.get(connection) == Some(&generation) {
            Ok(())
        } else {
            Err(Refusal::Fail(
                "target".into(),
                "pz.connection_invalid".into(),
            ))
        }
    }

    /// Meldet sich am Arbeitsprozess als `address` an. Bei Misserfolg liest die Drohne das Log
    /// seit dem Versuch und meldet `abgelaufen` oder (nach drei Versuchen) `fehler`.
    pub(crate) fn login_work(&self, w: &mut Work, e: &Entry) -> Result<imap::Session, Refusal> {
        let before = self.work.log().len();
        let password = self
            .store
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .password(&e.connection, e.generation);
        let r = imap::Session::connect(&self.work.imap, Duration::from_secs(120))
            .and_then(|mut s| s.login(&e.address, &password).map(|_| s));
        w.last_use = Instant::now();
        match r {
            Ok(s) => {
                w.fails.remove(&e.connection);
                Ok(s)
            }
            Err(_) => {
                let log = match self.work.log_checked() {
                    Ok(l) => l,
                    Err(_) => {
                        // Log nicht lesbar (zu groß): nicht raten, Arbeitsprozess neu starten (frisches Log)
                        w.dirty = true;
                        return Err(Refusal::Retry("pending".into(), "pz.work_restart".into()));
                    }
                };
                // nur an einer Zeichengrenze schneiden (sonst Panik)
                let new = if log.len() >= before && log.is_char_boundary(before) {
                    &log[before..]
                } else {
                    &log[..]
                };
                match classify(new) {
                    LoginFailure::Expired => {
                        let _ = self.op("connectionState", json!({"id": e.connection, "status": "abgelaufen", "error": {"class": "auth", "code": "invalid_grant"}}));
                        Err(Refusal::Fail("auth".into(), "pz.expired".into()))
                    }
                    LoginFailure::Other => {
                        let (n, _) = w
                            .fails
                            .get(&e.connection)
                            .copied()
                            .unwrap_or((0, Instant::now()));
                        if n + 1 >= RETRIES {
                            w.fails.remove(&e.connection);
                            let _ = self.op("connectionState", json!({"id": e.connection, "status": "fehler", "error": {"class": "auth", "code": "pz.refresh_failed"}}));
                            Err(Refusal::Fail("auth".into(), "pz.refresh_failed".into()))
                        } else {
                            w.fails
                                .insert(e.connection.clone(), (n + 1, Instant::now() + RETRY_GAP));
                            Err(Refusal::Retry("auth".into(), "pz.refresh_failed".into()))
                        }
                    }
                    LoginFailure::Missing => {
                        w.dirty = true;
                        w.injected.remove(&e.connection);
                        Err(Refusal::Retry(
                            "pending".into(),
                            "pz.not_yet_injected".into(),
                        ))
                    }
                    LoginFailure::Network => {
                        Err(Refusal::Retry("network".into(), "pz.login".into()))
                    }
                }
            }
        }
    }

    /// Pflege: Rückholen alle 30 Minuten, Leerlauf beenden, gesammelt einspielen.
    fn housekeeping(&self, log: &mut Vec<String>) {
        let mut w = self.w.lock().unwrap_or_else(|p| p.into_inner());
        let running = w.alive.load(Ordering::SeqCst);
        if !running && self.work.busy().unwrap_or(false) {
            // Der /run-Aufruf ist zurück, der Lauf im Werkzeug aber nicht beendet:
            // zurückholen und anhalten, damit kein Token ohne Leerlauf-Stopp im Werkzeug bleibt
            w.alive.store(true, Ordering::SeqCst);
            let force = w.forget_fetch_fails >= 3;
            match self.stop_work(&mut w, force) {
                Ok(()) => log.push("verwaister Arbeitsprozess angehalten".into()),
                Err(e) => {
                    w.alive.store(false, Ordering::SeqCst);
                    w.forget_fetch_fails += 1;
                    log.push(format!("verwaister Arbeitsprozess: {e}"));
                }
            }
            return;
        }
        if !running
            && self.signin.busy().unwrap_or(false)
            && !self.signin_busy.load(Ordering::SeqCst)
        {
            // Anmeldewerkzeug läuft ohne Anmeldung: anhalten
            if let Err(e) = self.signin.stop() {
                log.push(format!("Anmeldewerkzeug: {e}"));
            }
        }
        if !running {
            if !w.injected.is_empty() {
                // DavMail ist von selbst geendet: Token-Datei ist weg, erneuerte Token evtl. verloren
                log.push("Arbeitsprozess unerwartet beendet".into());
                w.injected.clear();
                w.injected_addr.clear();
            }
            return;
        }
        if self.idle.is_some_and(|i| w.last_use.elapsed() >= i) {
            match self.stop_work(&mut w, false) {
                Ok(()) => log.push("Arbeitsprozess im Leerlauf beendet".into()),
                Err(e) => log.push(format!("Leerlauf: {e}")),
            }
            return;
        }
        if w.dirty && w.last_inject.is_none_or(|t| t.elapsed() >= INJECT_EVERY) {
            let r = self
                .stop_work(&mut w, false)
                .and_then(|_| self.start_work(&mut w));
            log.push(match r {
                Ok(()) => "Einträge eingespielt".into(),
                Err(e) => format!("Einspielen: {e}"),
            });
            return;
        }
        if w.last_fetch.elapsed() >= FETCH_EVERY {
            if let Err(e) = self.fetch_back(&mut w) {
                log.push(format!("Rückholen: {e}"));
            }
        }
    }

    // ------------------------------------------------------------------ Trennen

    /// Verwirft die Token, deren Verbindung `ForgetToken` trägt. Die Sperre über die Bedingung lässt
    /// Verbindungen aus, deren Arbeit endgültig gescheitert ist oder auf den nächsten Versuch wartet.
    /// Eine pausierte Drohne bekommt vom Kern keine Sperre über eine Bedingung; das Verwerfen geht
    /// auch dann weiter, darum sperrt sie die Verbindungen einzeln und wartet selbst.
    pub(crate) fn forget_pending(&self, paused: bool, log: &mut Vec<String>) {
        const FILTER: &str = "@postzugang:tokensToForget";
        // in der Pause alle: wartende dürfen die übrigen nicht verdecken
        let found = if paused {
            self.k.list_all("postzugang:ForgetToken", FILTER, 50_000)
        } else {
            self.k.list("postzugang:ForgetToken", FILTER)
        };
        let mut ids = match found {
            Ok(x) => x,
            Err(e) => return log.push(format!("Trennen: {e}")),
        };
        if ids.is_empty() {
            return;
        }
        // erst der Arbeitsprozess, dann die Sperre: eine laufende Anmeldung hielte sie sonst auf
        let mut w = self.w.lock().unwrap_or_else(|p| p.into_inner());
        let mut body = json!({"mode": "write", "ttl": 600});
        if paused {
            let now = Instant::now();
            w.forget_wait.retain(|_, t| *t > now);
            ids.retain(|c| !w.forget_wait.contains_key(c));
            if ids.is_empty() {
                return;
            }
            // mehr lehnt der Kern je Sperre ab; der Rest kommt im nächsten Umlauf
            ids.truncate(LOCK_MAX);
            body["objects"] = json!(ids);
        } else {
            w.forget_wait.clear();
            body["filter"] = json!(FILTER);
            body["limit"] = json!(50);
        }
        let lock = match self.k.call(self.k.req("POST", "/v1/locks"), Some(body)) {
            Ok(l) => l,
            Err(e) => return log.push(format!("Trennen: {e}")),
        };
        let Some(lk) = lock.get("lock").and_then(Value::as_str) else {
            return;
        };
        let ids: Vec<String> = lock
            .get("objects")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|x| x.as_str().map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        for (c, step, e) in self.forget(&mut w, &ids, lk, log) {
            log.push(format!("Trennen: Verbindung {c}: {e}"));
            // der Kern zählt; nach dem letzten Versuch steht es in seiner Fehlerliste
            let body = json!({
                "type": "postzugang:ForgetToken",
                "message": format!("the token was not dropped: {step}"),
                "tool": "postzugang",
                "toolVersion": env!("CARGO_PKG_VERSION"),
                "log": e.chars().take(2000).collect::<String>(),
            });
            let r = self.k.call(
                self.k
                    .req("POST", &format!("/v1/objects/{c}/fail"))
                    .set("I3cm-Lock", lk),
                Some(body),
            );
            // die Wartezeit des Kerns gilt nur für Sperren über die Bedingung
            let attempts = match &r {
                Ok(v) if v.get("failed").and_then(Value::as_bool) != Some(true) => {
                    v.get("attempts").and_then(Value::as_u64).unwrap_or(1)
                }
                _ => u64::MAX,
            };
            w.forget_wait
                .insert(c, Instant::now() + forget_wait(attempts));
            if let Err(e) = r {
                log.push(format!("Trennen: Fehlversuch melden: {e}"));
            }
        }
        // immer freigeben: eine ablaufende Sperre zählte als Fehlversuch
        crate::deposit::release(&self.k, lk);
    }

    /// Die Arbeit an den gesperrten Verbindungen. Antwortet mit den gescheiterten: Verbindung,
    /// Schritt (Englisch, für die Fehlerliste), Einzelheiten.
    fn forget(
        &self,
        w: &mut Work,
        ids: &[String],
        lock: &str,
        log: &mut Vec<String>,
    ) -> Vec<(String, &'static str, String)> {
        let all = |step: &'static str, e: String| -> Vec<(String, &'static str, String)> {
            ids.iter().map(|c| (c.clone(), step, e.clone())).collect()
        };
        let had = ids.iter().any(|c| {
            self.store
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .get(c)
                .is_some()
        });
        // 1.–2. zurückholen und anhalten, wenn ein Eintrag dabei ist
        // auch ein Arbeitsprozess, den dieser Prozess nicht kennt (Neustart), zählt: der Runner sagt es
        if had && (w.alive.load(Ordering::SeqCst) || self.work.busy().unwrap_or(true)) {
            // Ohne Rückholen erst nicht weiter, sonst ginge ein erneuertes Token anderer verloren.
            // Nach drei vergeblichen Umläufen wird trotzdem angehalten: der Wunsch der Person, ihr
            // Token aus dem Werkzeug zu haben, geht dann vor.
            let force = w.forget_fetch_fails >= 3;
            match self.stop_work(w, force) {
                Ok(()) => w.forget_fetch_fails = 0,
                Err(e) => {
                    w.forget_fetch_fails += 1;
                    if !force {
                        // noch kein Fehlversuch: der nächste Umlauf versucht es wieder
                        log.push(format!("Trennen: {e}"));
                        return Vec::new();
                    }
                    if self.work.busy().unwrap_or(true) {
                        return all("the work process does not stop", e);
                    }
                    log.push(format!("Trennen: {e}"));
                }
            }
        }
        // Adressen für den Nachweis aus der Ablage, vor dem Entfernen; dazu die des Kerns
        let mut failed = Vec::new();
        let mut addresses: HashMap<String, Vec<String>> = HashMap::new();
        for c in ids {
            let stored = {
                let st = self.store.lock().unwrap_or_else(|p| p.into_inner());
                st.get(c).map(|e| e.address.clone())
            };
            match self.k.view(c) {
                Ok(v) => {
                    let known = v.as_ref().and_then(conn_of).map(|c| c.address);
                    let both = stored.into_iter().chain(known);
                    addresses.insert(c.clone(), both.map(|a| a.to_lowercase()).collect());
                }
                Err(e) => failed.push((c.clone(), "the kernel does not answer", e)),
            }
        }
        // 3. Einträge entfernen
        {
            let mut st = self.store.lock().unwrap_or_else(|p| p.into_inner());
            let mut removed = false;
            for c in addresses.keys() {
                removed |= st.remove(c);
            }
            if removed {
                if let Err(e) = st.save() {
                    return all("the store cannot be written", e.to_string());
                }
            }
        }
        // 5. nachweisen, dass kein Schlüssel mehr im Werkzeug liegt
        let left: Vec<String> = match self.work.file("oauth.properties") {
            Ok(None) => Vec::new(),
            Ok(Some(t)) => match tool::parse_token_file(&t) {
                Ok(p) => p.into_iter().map(|(k, _)| k).collect(),
                Err(e) => return all("the work process cannot be checked", e),
            },
            Err(e) => return all("the work process cannot be checked", e),
        };
        for c in ids {
            let Some(known) = addresses.get(c) else {
                continue;
            };
            if known.iter().any(|a| left.contains(a)) {
                failed.push((
                    c.clone(),
                    "it is still in the work process",
                    "Schlüssel noch im Arbeitsprozess".into(),
                ));
                continue;
            }
            match self
                .k
                .op_in("postzugang", "forgotten", json!({"id": c}), Some(lock))
            {
                Ok(v) if v.get("deleted").and_then(Value::as_bool) == Some(true) => {
                    // entfernt: auch der Stand des Holens geht
                    let p = self
                        .store
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .import_state_path(c);
                    let _ = std::fs::remove_file(p);
                    log.push(format!("Verbindung {c}: vergessen und entfernt"))
                }
                Ok(_) => log.push(format!("Verbindung {c}: vergessen")),
                Err(e) => failed.push((c.clone(), "the kernel refused the report", e)),
            }
        }
        // der Eintrag ist schon fort; ohne ihn hielte der nächste Versuch das Werkzeug nicht an
        if failed.iter().any(|(_, step, _)| step.contains("still in")) {
            let force = w.forget_fetch_fails >= 3;
            match self.stop_work(w, force) {
                Ok(()) => w.forget_fetch_fails = 0,
                Err(e) => {
                    w.forget_fetch_fails += 1;
                    log.push(format!("Trennen: {e}"));
                }
            }
        }
        // 4. angehalten: die übrigen starten beim nächsten Auftrag
        if !w.alive.load(Ordering::SeqCst) {
            w.dirty = false;
        }
        failed
    }

    // ------------------------------------------------------------------ Holen

    /// Bestätigte Einträge ohne Postfach: bei mail anlegen lassen (oder das vorhandene erfahren),
    /// in der Ablage merken und dem Kern melden. Höchstens einmal je Stunde je Verbindung.
    pub(crate) fn ensure_mailboxes(&self, log: &mut Vec<String>) {
        let todo: Vec<String> = self
            .store
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .entries
            .iter()
            .filter(|e| e.confirmed && e.mailbox.is_none())
            .map(|e| e.connection.clone())
            .collect();
        for c in todo {
            let key = format!("mb:{c}");
            if self
                .fetch
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .due
                .get(&key)
                .is_some_and(|t| Instant::now() < *t)
            {
                continue;
            }
            // the module asks mail as its carrier; the drone needs no right to create mailboxes
            let create = || match self.op("makeMailbox", json!({"id": c})) {
                // a module before 0.14.1: there the drone holds the right itself
                Err(e) if e.ends_with(": module.unknown_operation") => self.k.op_in(
                    "mail",
                    "createConnectionMailbox",
                    json!({"connection": c}),
                    None,
                ),
                r => r,
            };
            let mut r = create();
            // someone changed the mailbox at the same moment: the next call finds what they made
            for _ in 0..2 {
                if !r.as_ref().is_err_and(|e| e.ends_with(": version.changed")) {
                    break;
                }
                r = create();
            }
            if r.as_ref().is_ok_and(|v| {
                v.get("result").unwrap_or(v).get("stockPending") == Some(&json!(true))
            }) {
                log.push(format!(
                    "connection {c}: took over an existing mailbox; its earlier mails stay in their room until an administrator runs mail:prepareStock"
                ));
            }
            let id = r.as_ref().ok().and_then(|v| {
                v.get("result")
                    .unwrap_or(v)
                    .get("mailbox")
                    .and_then(Value::as_str)
                    .map(String::from)
            });
            let Some(id) = id.filter(|m| {
                !m.is_empty()
                    && m.len() <= 64
                    && m.chars()
                        .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_')
            }) else {
                log.push(format!(
                    "Postfach für {c}: {}",
                    r.err().unwrap_or_else(|| "Antwort ohne Postfach".into())
                ));
                self.fetch
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .due
                    .insert(key, Instant::now() + FETCH_AFTER_ERROR);
                continue;
            };
            {
                let mut st = self.store.lock().unwrap_or_else(|p| p.into_inner());
                if let Some(e) = st.entries.iter_mut().find(|e| e.connection == c) {
                    e.mailbox = Some(id.clone());
                }
                if let Err(e) = st.save() {
                    log.push(format!("Postfach für {c}: {e}"));
                    continue;
                }
            }
            match self.op("mailboxCreated", json!({"id": c, "mailbox": id})) {
                Ok(_) => log.push(format!("Verbindung {c}: Postfach {id}")),
                Err(e) => log.push(format!("Verbindung {c}: Postfach {id} nicht gemeldet: {e}")),
            }
        }
    }

    /// Ein Umlauf des Holens: reihum über die verbundenen Einträge mit Postfach, höchstens
    /// `FETCH_SLICE` insgesamt, STOP nach jeder Nachricht.
    pub(crate) fn fetch_round(&self, log: &mut Vec<String>) {
        let entries: Vec<Entry> = self
            .store
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .entries
            .iter()
            .filter(|e| e.confirmed && e.mailbox.is_some())
            .cloned()
            .collect();
        if entries.is_empty() {
            return;
        }
        let deadline = Instant::now() + FETCH_SLICE;
        let start = {
            let mut f = self.fetch.lock().unwrap_or_else(|p| p.into_inner());
            f.turn = f.turn.wrapping_add(1);
            f.turn % entries.len()
        };
        for k in 0..entries.len() {
            if Instant::now() >= deadline || crate::STOP.load(Ordering::SeqCst) {
                return;
            }
            let e = &entries[(start + k) % entries.len()];
            if self
                .fetch
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .due
                .get(&e.connection)
                .is_some_and(|t| Instant::now() < *t)
            {
                continue;
            }
            let next = self.fetch_one(e, deadline, log);
            self.fetch
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .due
                .insert(e.connection.clone(), Instant::now() + next);
        }
    }

    /// Eine Scheibe für eine Verbindung; antwortet, wann sie wieder dran ist.
    fn fetch_one(&self, e: &Entry, deadline: Instant, log: &mut Vec<String>) -> Duration {
        let c = &e.connection;
        let Some(mailbox) = e.mailbox.clone() else {
            return FETCH_IDLE;
        };
        let view = match self.k.view(c) {
            Ok(Some(v)) => v,
            Ok(None) => return FETCH_IDLE,
            Err(_) => return FETCH_IDLE,
        };
        let Some(conn) = conn_of(&view) else {
            return FETCH_IDLE;
        };
        if conn.status != "verbunden" || conn.generation != e.generation {
            return FETCH_IDLE;
        }
        if conn.fetch_paused {
            return self.rest_paused(c);
        }
        // eine Pause, die zwischen zwei Blicken lag, hat den Zustand im Kern auf „aus“ gesetzt
        if part(&view, "postzugang:Connection").is_some_and(|p| s(p, "importState") == "aus") {
            self.fetch
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .reported
                .remove(c);
        }
        // ohne gültiges importSince wird nicht geholt (nie „alles“ aus Versehen)
        let Some(since) = part(&view, "postzugang:Connection")
            .map(|p| s(p, "importSince"))
            .filter(|x| fetch::imap_since(x).is_some())
        else {
            self.report_import(c, "fehler", Some("pz.no_import_since"), log);
            return FETCH_AFTER_ERROR;
        };
        let since = Some(since);
        // das Postfach, das der Kern kennt, muss das der Ablage sein; fehlt es dort, nachmelden
        match part(&view, "postzugang:Connection")
            .map(|p| s(p, "mailbox"))
            .filter(|x| !x.is_empty())
        {
            None => {
                if let Err(err) = self.op("mailboxCreated", json!({"id": c, "mailbox": mailbox})) {
                    log.push(format!("Holen {c}: Postfach nicht gemeldet: {err}"));
                }
            }
            Some(m) if m != mailbox => {
                self.report_import(c, "fehler", Some("pz.mailbox_differs"), log);
                return FETCH_AFTER_ERROR;
            }
            Some(_) => {}
        }
        let path = self
            .store
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .import_state_path(c);
        let mut st = match fetch::State::load(&path) {
            Ok(s) => s,
            Err(err) => {
                log.push(format!("Holen {c}: {err}"));
                return FETCH_AFTER_ERROR;
            }
        };
        let mut w = self.w.lock().unwrap_or_else(|p| p.into_inner());
        if let Err(r) = self.ensure(&mut w, c, e.generation, false) {
            log.push(format!("Holen {c}: Arbeitsprozess {}", refusal_text(&r)));
            return FETCH_IDLE;
        }
        let mut sess = match self.login_work(&mut w, e) {
            Ok(s) => s,
            Err(r) => {
                log.push(format!("Holen {c}: Anmeldung {}", refusal_text(&r)));
                return FETCH_IDLE;
            }
        };
        let lim = fetch::Limits {
            messages: 50,
            bytes: 64 << 20,
            deadline,
        };
        // wer pausiert, will vielleicht gleich den Raum abschließen: nicht erst nach der Scheibe ruhen
        let asked = std::cell::Cell::new(Instant::now());
        let paused = std::cell::Cell::new(false);
        let stop = || {
            if !paused.get() && asked.get().elapsed() >= PAUSE_ASK {
                paused.set(self.fetch_is_paused(c) == Some(true));
                asked.set(Instant::now());
            }
            paused.get() || crate::STOP.load(Ordering::SeqCst)
        };
        let mut save = |s: &fetch::State| s.save(&path);
        let mut lines = Vec::new();
        let p = fetch::pass(
            &mut sess,
            &self.k,
            c,
            &mailbox,
            &e.address,
            since.as_deref(),
            &mut st,
            &lim,
            now(),
            &stop,
            &mut save,
            &mut |l| lines.push(l),
        );
        sess.logout();
        w.last_use = Instant::now();
        drop(w);
        for l in lines {
            log.push(format!("Holen {c}: {l}"));
        }
        if p.imported + p.duplicates + p.skipped > 0 {
            log.push(format!(
                "Holen {c}: {} neu, {} schon da, {} übersprungen",
                p.imported, p.duplicates, p.skipped
            ));
        }
        // pausiert und abgeschlossen, während geholt wurde: kein Fehler der Verbindung
        let failed = p.stop.is_some() || p.infra.is_some();
        match if paused.get() {
            Some(true)
        } else if failed {
            self.fetch_is_paused(c)
        } else {
            None
        } {
            Some(true) => return self.rest_paused(c),
            // der Kern sagt es gerade nicht: bald wieder fragen statt lange zu ruhen
            None if p.stop.as_deref() == Some("room.protected") => return FETCH_PAUSED,
            _ => {}
        }
        if p.infra.is_none() {
            self.fetch
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .infra_since
                .remove(c);
        }
        let (state, error, next) = if let Some(why) = &p.stop {
            log.push(format!("Holen {c}: angehalten: {why}"));
            // feste Kennung für den Kern: die Kennung von mail oder des Kerns, sonst eine eigene
            let first = why.split([' ', ':']).next().unwrap_or("");
            let code = if why.contains("gleiche Fehler") {
                "pz.import_same_failure".to_string()
            } else if first.contains('.')
                && first
                    .chars()
                    .all(|ch| ch.is_ascii_alphanumeric() || "._-".contains(ch))
            {
                first.to_string()
            } else {
                "pz.import_stopped".to_string()
            };
            ("fehler", Some(code), FETCH_AFTER_ERROR)
        } else if let Some(why) = &p.infra {
            log.push(format!("Holen {c}: später: {why}"));
            // somebody paused the mailbox: no failure, nothing to report
            if why == fetch::PAUSED {
                self.note_fetch(c, true);
                return FETCH_IDLE;
            }
            // hält es über eine Stunde an, erfährt es der Kern
            let since = *self
                .fetch
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .infra_since
                .entry(c.clone())
                .or_insert_with(Instant::now);
            self.note_fetch(c, false);
            if since.elapsed() >= FETCH_AFTER_ERROR {
                self.report_import(c, "fehler", Some("pz.import_infra"), log);
            }
            return FETCH_IDLE;
        } else if !p.complete {
            ("läuft", None, Duration::ZERO)
        } else if st.open_retries() > 0 {
            ("fehler", Some("pz.import_refused".to_string()), FETCH_IDLE)
        } else if p.folder_errors > 0 {
            ("fehler", Some("pz.import_folder".to_string()), FETCH_IDLE)
        } else {
            ("fertig", None, FETCH_IDLE)
        };
        // eine abgewiesene Mail hält die übrigen nicht auf: das ist kein Stillstand
        let fine = state != "fehler"
            || error.as_deref() == Some("pz.import_refused") && p.folder_errors == 0;
        if !fine || p.moved() {
            self.note_fetch(c, fine);
        }
        self.report_import(c, state, error.as_deref(), log);
        next
    }

    /// Hat jemand das Holen dieser Verbindung pausiert? `None`: der Kern antwortet nicht.
    fn fetch_is_paused(&self, c: &str) -> Option<bool> {
        let view = self.k.view(c).ok()?;
        Some(
            view.and_then(|v| conn_of(&v))
                .is_some_and(|x| x.fetch_paused),
        )
    }

    /// Eine pausierte Verbindung ruht: kein Lebenszeichen für sie, und nach dem Einschalten erfährt
    /// der Kern den Zustand neu, denn das Pausieren hat ihn auf „aus“ gesetzt.
    fn rest_paused(&self, c: &str) -> Duration {
        self.note_fetch(c, false);
        let mut f = self.fetch.lock().unwrap_or_else(|p| p.into_inner());
        f.reported.remove(c);
        f.infra_since.remove(c);
        FETCH_PAUSED
    }

    /// Merkt sich, ob das Holen in Ordnung ist. Nach einem Fehler erfährt der Kern sofort, dass es
    /// wieder geht, nicht erst nach einer Stunde.
    fn note_fetch(&self, c: &str, fine: bool) {
        let mut f = self.fetch.lock().unwrap_or_else(|p| p.into_inner());
        if fine {
            f.fine.insert(c.to_string(), Instant::now());
        } else {
            f.fine.remove(c);
            f.told.remove(c);
        }
    }

    /// Das Lebenszeichen: Der Kern merkt sonst nicht, dass die Drohne steht, denn sie meldet den
    /// Zustand des Holens nur, wenn er sich ändert. In der Pause ist das Ruhen gewollt und gilt als
    /// in Ordnung.
    fn tell_alive(&self, paused: bool, log: &mut Vec<String>) {
        let entries: Vec<String> = self
            .store
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .entries
            .iter()
            .filter(|e| e.confirmed)
            .map(|e| e.connection.clone())
            .collect();
        let now = Instant::now();
        let due: Vec<String> = {
            let mut f = self.fetch.lock().unwrap_or_else(|p| p.into_inner());
            if f.alive_after.is_some_and(|t| now < t) {
                return;
            }
            f.told.retain(|c, _| entries.contains(c));
            f.fine.retain(|c, _| entries.contains(c));
            let due: Vec<String> = entries
                .into_iter()
                .filter(|c| {
                    let fine = if paused {
                        Some(now)
                    } else {
                        f.fine.get(c).copied()
                    };
                    word_due(fine, f.told.get(c).copied(), now)
                })
                .collect();
            if due.is_empty() && !word_due(Some(now), f.contact, now) {
                return;
            }
            due
        };
        // zuerst nur „ich bin da“: das darf an keiner Verbindung scheitern
        let first = self.op("alive", json!({"connections": []}));
        {
            let mut f = self.fetch.lock().unwrap_or_else(|p| p.into_inner());
            match first {
                Ok(_) => f.contact = Some(Instant::now()),
                Err(e) => {
                    f.alive_after = Some(Instant::now() + FETCH_IDLE);
                    log.push(format!("Lebenszeichen: {e}"));
                    return;
                }
            }
        }
        let mut calls: Vec<Vec<String>> = due.chunks(ALIVE_MAX).map(<[String]>::to_vec).collect();
        while let Some(some) = calls.pop() {
            let r = self.op("alive", json!({"connections": some}));
            let mut f = self.fetch.lock().unwrap_or_else(|p| p.into_inner());
            match r {
                Ok(_) => f.told.extend(some.into_iter().map(|c| (c, Instant::now()))),
                Err(e) => {
                    // 4xx: der Kern lehnt eine der Verbindungen ab (gesperrt, eingefroren); sie hält
                    // die anderen nicht auf. Alles andere gilt auch für die übrigen Aufrufe.
                    let refused = e.starts_with("Kern 4") && !e.starts_with("Kern 429");
                    if refused && some.len() > 1 {
                        calls.extend(some.into_iter().map(|c| vec![c]));
                        continue;
                    }
                    f.alive_after = Some(Instant::now() + FETCH_IDLE);
                    log.push(format!("Lebenszeichen {}: {e}", some.join(", ")));
                    if !refused {
                        return;
                    }
                }
            }
        }
    }

    /// Löscht den Stand des Holens von Verbindungen, die es im Kern nicht mehr gibt (entfernt,
    /// auch durch den Admin). `ids` ist die vollständige Liste.
    fn sweep_import_states(&self, ids: &[String], log: &mut Vec<String>) {
        // eine leere Liste ist eher ein Fehler als ein Mandant ohne Verbindungen: nichts löschen
        if ids.is_empty() {
            return;
        }
        let dir = self
            .store
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .import_state_path("x");
        let Some(dir) = dir.parent() else { return };
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        let known: std::collections::HashSet<&str> = ids.iter().map(String::as_str).collect();
        for f in rd.flatten() {
            let name = f.file_name().to_string_lossy().to_string();
            let Some(conn) = name.strip_suffix(".json") else {
                continue;
            };
            if !known.contains(conn) && std::fs::remove_file(f.path()).is_ok() {
                log.push(format!("Abgleich: Stand des Holens von {conn} gelöscht"));
            }
        }
    }

    /// Meldet den Zustand des Holens, nur wenn er sich ändert.
    fn report_import(&self, c: &str, state: &str, error: Option<&str>, log: &mut Vec<String>) {
        let key = format!("{state}/{}", error.unwrap_or(""));
        if self
            .fetch
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .reported
            .get(c)
            == Some(&key)
        {
            return;
        }
        let mut params = json!({"id": c, "state": state});
        if let Some(code) = error {
            let code: String = code
                .chars()
                .filter(|ch| ch.is_ascii_alphanumeric() || "._-".contains(*ch))
                .take(64)
                .collect();
            params["error"] = json!({"class": "import", "code": if code.is_empty() { "pz.import".to_string() } else { code }});
        }
        match self.op("importState", params) {
            Ok(_) => {
                self.fetch
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .reported
                    .insert(c.to_string(), key);
            }
            Err(e) => log.push(format!("Holen {c}: Zustand nicht gemeldet: {e}")),
        }
    }

    // ------------------------------------------------------------------ Abgleich

    pub fn reconcile(&self, log: &mut Vec<String>) -> Result<(), String> {
        let ids = self
            .k
            .list_all("postzugang:Connection", "generation >= 0", 20000)?;
        self.sweep_import_states(&ids, log);
        let mut conns: HashMap<String, Conn> = HashMap::new();
        for id in &ids {
            let v = self
                .k
                .view(id)?
                .ok_or("Verbindung verschwand während des Abgleichs")?;
            let c = conn_of(&v).ok_or("Verbindung unlesbar")?;
            conns.insert(id.clone(), c);
        }
        let now = now();
        // Kern-Abfragen vor dem Sperren: Einträge ohne Verbindung in der Liste
        // einzeln nachsehen
        let unknown: Vec<String> = self
            .store
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .entries
            .iter()
            .filter(|e| !conns.contains_key(&e.connection))
            .map(|e| e.connection.clone())
            .collect();
        let mut exists: HashMap<String, bool> = HashMap::new();
        for c in unknown {
            let found = self.k.view(&c)?.is_some();
            exists.insert(c, found);
        }
        // eine Sperre, einmal genommen (kein zweites lock() auf `w` weiter unten)
        let mut w = self.w.lock().unwrap_or_else(|p| p.into_inner());
        let mut st = self.store.lock().unwrap_or_else(|p| p.into_inner());
        if conns.is_empty() && !st.entries.is_empty() {
            return Err("Kern meldet keine Verbindungen; nichts gelöscht".into());
        }
        let mut keep = Vec::new();
        let mut changed = false;
        for mut e in st.entries.clone() {
            let young = now.saturating_sub(e.created) < YOUNG;
            match conns.get(&e.connection) {
                Some(c) => {
                    if e.missing_since.take().is_some() {
                        changed = true;
                    }
                    if c.generation > e.generation || c.address != e.address {
                        log.push(format!(
                            "Abgleich: Eintrag {} veraltet, entfernt",
                            e.connection
                        ));
                        changed = true;
                        continue;
                    }
                    // getrennt, und kein Auftrag mehr, der den Eintrag noch holte
                    if c.status == "getrennt" && !c.forgetting && !young {
                        log.push(format!(
                            "Abgleich: Verbindung {} ist getrennt, Eintrag entfernt",
                            e.connection
                        ));
                        changed = true;
                        continue;
                    }
                    if !e.confirmed && c.generation == e.generation && c.status == "verbunden" {
                        e.confirmed = true;
                        changed = true;
                    } else if !e.confirmed && !young {
                        log.push(format!(
                            "Abgleich: Anmeldung {} nie bestätigt, entfernt",
                            e.connection
                        ));
                        changed = true;
                        continue;
                    }
                    keep.push(e);
                }
                None if young => keep.push(e),
                None => match exists.get(&e.connection).copied().unwrap_or(true) {
                    true => keep.push(e),
                    false => match e.missing_since {
                        Some(t) if now.saturating_sub(t) >= GONE_AFTER => {
                            log.push(format!(
                                "Abgleich: Verbindung {} fehlt seit 24 h, Eintrag entfernt",
                                e.connection
                            ));
                            changed = true;
                        }
                        Some(_) => keep.push(e),
                        None => {
                            e.missing_since = Some(now);
                            changed = true;
                            keep.push(e);
                        }
                    },
                },
            }
        }
        if changed {
            st.entries = keep;
            st.save()?;
            w.dirty = true;
        }
        let orphans: Vec<&Conn> = conns
            .values()
            .filter(|c| {
                c.status == "verbunden"
                    && !st
                        .entries
                        .iter()
                        .any(|e| e.connection == c.id && e.generation == c.generation)
            })
            .collect();
        drop(st);
        drop(w);
        // verbunden ohne passenden Eintrag → abgelaufen (ohne Sperre)
        for c in orphans {
            {
                match self.op("connectionState", json!({"id": c.id, "status": "abgelaufen", "error": {"class": "drone", "code": "pz.no_entry"}})) {
                    Ok(_) => log.push(format!("Abgleich: Verbindung {} ohne Eintrag → abgelaufen", c.id)),
                    Err(e) => log.push(format!("Abgleich: {e}")),
                }
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------------ Anmeldung

    /// Beim Start: Anmeldungen, die ein früherer Lauf begonnen hat, enden als `abgelaufen`
    /// (nicht neu gestartet).
    fn end_stale_signins(&self, log: &mut Vec<String>) {
        for id in self
            .k
            .list(
                "postzugang:SignIn",
                "status in ('angefordert', 'code') and _frozen = false",
            )
            .unwrap_or_default()
        {
            let r = self.op("signInFailed", json!({"id": id, "status": "abgelaufen", "error": {"class": "drone", "code": "pz.drone_restarted"}}));
            log.push(format!(
                "Anmeldung {id}: nach Neustart beendet{}",
                r.err().map(|e| format!(" ({e})")).unwrap_or_default()
            ));
        }
    }

    fn start_signin(self: &Arc<Self>, log: &mut Vec<String>) {
        if self.signin_busy.load(Ordering::SeqCst) {
            return;
        }
        // eine eingefrorene nimmt der Kern nie mehr an; sie stünde sonst für immer vor allen anderen
        let ids = match self
            .k
            .list("postzugang:SignIn", "status = 'wartet' and _frozen = false")
        {
            Ok(x) => x,
            Err(e) => return log.push(format!("Anmeldungen: {e}")),
        };
        let Some(id) = ids.into_iter().next() else {
            return;
        };
        self.signin_busy.store(true, Ordering::SeqCst);
        let t = self.clone();
        std::thread::spawn(move || {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| t.sign_in(&id)));
            let msg = match r {
                Ok(Ok(())) => "verbunden".to_string(),
                Ok(Err((class, code))) => {
                    let status = if code == "pz.code_expired" {
                        "abgelaufen"
                    } else {
                        "abgelehnt"
                    };
                    let _ = t.op("signInFailed", json!({"id": id, "status": status, "error": {"class": class, "code": code}}));
                    format!("{class}/{code}")
                }
                Err(_) => {
                    let _ = t.op("signInFailed", json!({"id": id, "status": "abgelehnt", "error": {"class": "drone", "code": "pz.panic"}}));
                    "Panic".into()
                }
            };
            let _ = t.signin.stop();
            t.signin_busy.store(false, Ordering::SeqCst);
            eprintln!("postzugang: Anmeldung {id}: {msg}");
        });
    }

    /// Status einer Anmeldung im Kern (`None`, wenn unlesbar).
    fn signin_status(&self, id: &str) -> Option<String> {
        self.k
            .view(id)
            .ok()
            .flatten()
            .and_then(|v| part(&v, "postzugang:SignIn").map(|p| s(p, "status")))
    }

    fn sign_in(&self, id: &str) -> Result<(), (String, String)> {
        let e = |c: &str, code: &str| (c.to_string(), code.to_string());
        let start = self
            .op("signInStart", json!({"id": id}))
            .map_err(|_| e("kernel", "pz.start_refused"))?;
        let connection = s(&start, "connection");
        let address = s(&start, "address");
        let login = s(&start, "login");
        let name = s(&start, "name");
        let room_name = s(&start, "roomName");
        let owner = s(&start, "owner");
        if owner.is_empty() {
            return Err(e("kernel", "pz.no_owner"));
        }
        let generation = start
            .get("generation")
            .and_then(Value::as_i64)
            .ok_or(e("kernel", "pz.no_generation"))?
            + 1;
        if !tool::valid_address(&address) {
            return Err(e("target", "pz.bad_address"));
        }
        // Ein Eintrag einer anderen Verbindung für dieselbe Adresse: vor Microsoft beenden
        if self
            .store
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .address_taken(&address, &connection)
        {
            return Err(e("target", "pz.mailbox_connected"));
        }
        let password = self
            .store
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .password(&connection, generation);
        let script = tool::script(&self.signin, Some(&address), "", "#Oauth tokens\n", "256m")
            .map_err(|_| e("drone", "pz.template"))?;
        self.signin
            .stop()
            .map_err(|_| e("drone", "pz.signin_busy"))?;
        let alive = Arc::new(AtomicBool::new(true));
        {
            let alive = alive.clone();
            let t = Tool {
                name: "signin",
                runner: self.signin.runner.clone(),
                imap: self.signin.imap.clone(),
                workdir: self.signin.workdir.clone(),
                davmail: self.signin.davmail.clone(),
            };
            std::thread::spawn(move || {
                let _ = t.run(script);
                alive.store(false, Ordering::SeqCst);
            });
        }
        // Während DavMail startet, kann die Person schon abbrechen: alle 5 s nachsehen
        let checks = std::cell::Cell::new(0u32);
        let cancelled = std::cell::Cell::new(false);
        let up = self.signin.wait_imap(Duration::from_secs(120), || {
            checks.set(checks.get() + 1);
            if checks.get().is_multiple_of(5) && matches!(self.signin_status(id).as_deref(), Some(s) if s != "angefordert" && s != "code") {
                cancelled.set(true);
            }
            alive.load(Ordering::SeqCst) && !cancelled.get()
        });
        if cancelled.get() {
            return Err(e("user", "pz.cancelled"));
        }
        if !up {
            return Err(e("drone", "pz.signin_start"));
        }
        // Code aus dem Log melden; abbrechen bei zweitem Code oder wenn die Person abbricht
        let done = Arc::new(AtomicBool::new(false));
        let abort = Arc::new(Mutex::new(None::<(String, String)>));
        // Ablauf des Gerätecodes, wie die Drohne ihn gemeldet hat (dann `abgelaufen`)
        let code_until = Mutex::new(None::<Instant>);
        std::thread::scope(|sc| {
            let watcher = sc.spawn(|| {
                let started = Instant::now();
                let mut reported = false;
                let mut unreadable = 0u32;
                let mut code_tries = 0u32;
                while !done.load(Ordering::SeqCst) && started.elapsed() < Duration::from_secs(20 * 60) {
                    std::thread::sleep(Duration::from_secs(2));
                    let log = self.signin.log();
                    let mut codes: Vec<String> = Vec::new();
                    for l in log.lines() {
                        if let Some((_, c, _)) = crate::runner::parse_prompt(l) {
                            if !codes.contains(&c) {
                                codes.push(c);
                            }
                        }
                    }
                    if codes.len() > 1 {
                        *abort.lock().unwrap_or_else(|p| p.into_inner()) = Some(e("drone", "pz.second_code"));
                        break;
                    }
                    if !reported {
                        if let Some((_, code, secs)) = crate::runner::parse_prompt(&log) {
                            let valid = secs.unwrap_or(900).min(900);
                            let expires = crate::rfc3339(now() + valid);
                            *code_until.lock().unwrap_or_else(|p| p.into_inner()) = Some(Instant::now() + Duration::from_secs(valid));
                            match self.op("signInCode", json!({"id": id, "codeKind": "ms-devicelogin", "userCode": code, "expiresAt": expires})) {
                                Ok(_) => reported = true,
                                // ein Fehler beim Melden wird wiederholt, nicht sofort aufgegeben
                                Err(_) if code_tries < 5 => code_tries += 1,
                                Err(_) => {
                                    *abort.lock().unwrap_or_else(|p| p.into_inner()) = Some(e("kernel", "pz.code_refused"));
                                    break;
                                }
                            }
                        }
                    }
                    match self.signin_status(id).as_deref() {
                        Some("angefordert") | Some("code") => unreadable = 0,
                        // Kern kurz nicht lesbar: erst nach 2 Minuten am Stück aufgeben
                        None if unreadable < 60 => unreadable += 1,
                        None => {
                            *abort.lock().unwrap_or_else(|p| p.into_inner()) = Some(e("kernel", "pz.kernel"));
                            break;
                        }
                        Some("abgelaufen") => {
                            *abort.lock().unwrap_or_else(|p| p.into_inner()) = Some(e("time", "pz.code_expired"));
                            break;
                        }
                        _ => {
                            *abort.lock().unwrap_or_else(|p| p.into_inner()) = Some(e("user", "pz.cancelled"));
                            break;
                        }
                    }
                }
                if !done.load(Ordering::SeqCst) {
                    // die blockierende Anmeldung unten löst sich, wenn DavMail endet
                    let _ = self.signin.stop();
                }
            });
            // LOGIN blockiert, bis die Person sich bei Microsoft angemeldet hat
            let r = imap::Session::connect(&self.signin.imap, Duration::from_secs(20 * 60))
                .and_then(|mut sess| sess.login(&address, &password).map(|_| sess.logout()));
            done.store(true, Ordering::SeqCst);
            let _ = watcher.join();
            if let Some(err) = abort.lock().unwrap_or_else(|p| p.into_inner()).take() {
                return Err(err);
            }
            let expired = code_until
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .is_some_and(|t| Instant::now() >= t);
            r.map_err(|_| {
                if expired {
                    e("time", "pz.code_expired")
                } else {
                    e("auth", "pz.signin_failed")
                }
            })
        })?;
        // Prüfen: Claims aus dem Log, Schlüssel der Token-Datei
        let log = self.signin.log();
        let claims = tool::parse_claims(&log).map_err(|c| ("target".to_string(), c))?;
        let tokens = self
            .signin
            .file("oauth.properties")
            .ok()
            .flatten()
            .ok_or(e("drone", "pz.no_token_file"))?;
        let pairs = tool::parse_token_file(&tokens).map_err(|_| e("drone", "pz.token_file"))?;
        let _ = self.signin.stop(); // Token-Datei und Log weg
        if claims.name != address || pairs.len() != 1 || pairs[0].0 != address {
            return Err(e("target", "pz.upn_differs"));
        }
        if !tool::valid_tid(&claims.tid) {
            return Err(e("target", "pz.bad_tid"));
        }
        if !tool::scopes_ok(&claims.scopes, &format!("{} email", tool::SCOPE)) {
            return Err(e("target", "pz.scopes"));
        }
        let entry = Entry {
            connection: connection.clone(),
            generation,
            address: address.clone(),
            oid: claims.oid.clone(),
            tid: claims.tid.clone(),
            aes: pairs[0].1.clone(),
            created: now(),
            confirmed: false,
            owner,
            missing_since: None,
            mailbox: None,
        };
        // Eintrag ablegen (das Postfach einer Erneuerung bleibt), einspielen, Hinweis-Mail schreiben
        let before = {
            let mut w = self.w.lock().unwrap_or_else(|p| p.into_inner());
            let before = {
                let mut st = self.store.lock().unwrap_or_else(|p| p.into_inner());
                let before = st.get(&connection).cloned();
                let mut entry = entry.clone();
                entry.mailbox = before.as_ref().and_then(|b| b.mailbox.clone());
                st.put(entry)
                    .map_err(|_| e("target", "pz.mailbox_connected"))?;
                st.save().map_err(|_| e("drone", "pz.store"))?;
                before
            };
            let facts = NoticeFacts {
                tenant: &self.tenant_name,
                room: &room_name,
                name: &name,
                login: &login,
            };
            let msg = notice(&address, &facts, now());
            let res = self
                .ensure(&mut w, &connection, generation, true)
                .map_err(|_| e("drone", "pz.inject"))
                .and_then(|_| {
                    // die Hinweis-Mail ist Pflicht: bis zu drei Versuche
                    let mut last = e("notice", "pz.notice_failed");
                    for i in 0..3 {
                        if i > 0 {
                            std::thread::sleep(Duration::from_secs(5));
                        }
                        let r = self
                            .login_work(&mut w, &entry)
                            .map_err(|_| e("notice", "pz.notice_login"))
                            .and_then(|mut sess| {
                                let r = sess.append("INBOX", &[], &msg);
                                sess.logout();
                                r.map(|_| ()).map_err(|_| e("notice", "pz.notice_failed"))
                            });
                        match r {
                            Ok(()) => return Ok(()),
                            Err(x) => last = x,
                        }
                    }
                    Err(last)
                });
            if let Err(err) = res {
                self.undo_entry(&mut w, &connection, before);
                return Err(err);
            }
            before
        };
        // Fertig
        let done = json!({"id": id, "msTenant": claims.tid, "oid": claims.oid, "account": address});
        let mut answer = self.op("signInDone", done.clone());
        for _ in 0..3 {
            if answer.is_ok() {
                break;
            }
            // Antwort verloren oder Kern kurz weg: erst nachsehen, ob er angenommen hat
            std::thread::sleep(Duration::from_secs(5));
            answer = match self.k.view(&connection) {
                Ok(Some(v)) => match conn_of(&v) {
                    Some(c) if c.status == "verbunden" && c.generation == generation => {
                        Ok(json!({"generation": generation}))
                    }
                    Some(c) if c.status == "anmeldung" => self.op("signInDone", done.clone()),
                    _ => break,
                },
                _ => answer,
            };
        }
        match answer {
            Ok(v) if v.get("generation").and_then(Value::as_i64) == Some(generation) => {
                let mut st = self.store.lock().unwrap_or_else(|p| p.into_inner());
                if let Some(x) = st.entries.iter_mut().find(|x| x.connection == connection) {
                    x.confirmed = true;
                }
                let _ = st.save();
                Ok(())
            }
            Ok(_) | Err(_) => {
                // Kern lehnt ab (anderes Konto, abgelaufen …): eine Erneuerung lässt die laufende
                // Verbindung stehen, eine erste Anmeldung hinterlässt nichts
                let mut w = self.w.lock().unwrap_or_else(|p| p.into_inner());
                // inzwischen getrennt und schon als verworfen gemeldet: der alte Eintrag kommt nicht
                // zurück. Trägt sie den Auftrag noch, verwirft ihn der nächste Umlauf.
                let ended = match self.k.view(&connection) {
                    Ok(None) => true,
                    Ok(Some(v)) => {
                        conn_of(&v).is_some_and(|c| c.status == "getrennt" && !c.forgetting)
                    }
                    Err(_) => false,
                };
                self.undo_entry(&mut w, &connection, before.filter(|_| !ended));
                Err(e("kernel", "pz.done_refused"))
            }
        }
    }

    /// Nimmt eine gescheiterte Anmeldung zurück: bei einer Erneuerung gilt der vorige Eintrag
    /// weiter, sonst geht der Eintrag.
    fn undo_entry(&self, w: &mut Work, connection: &str, before: Option<Entry>) {
        match before {
            Some(b) => {
                let mut st = self.store.lock().unwrap_or_else(|p| p.into_inner());
                let _ = st.put(b);
                let _ = st.save();
                w.dirty = true;
            }
            None => self.drop_entry(w, connection),
        }
    }

    /// Entfernt einen Eintrag und hält den Arbeitsprozess an, falls er ihn kennt.
    fn drop_entry(&self, w: &mut Work, connection: &str) {
        if w.injected.contains_key(connection) {
            let _ = self.stop_work(w, false);
        }
        let mut st = self.store.lock().unwrap_or_else(|p| p.into_inner());
        if st.remove(connection) {
            let _ = st.save();
        }
        w.dirty = true;
    }

    // ------------------------------------------------------------------ Schleife

    /// Beim Start: Token aus einem noch laufenden Arbeitsprozess zurückholen, beide Werkzeuge
    /// anhalten, liegengebliebene Anmeldungen beenden.
    pub fn startup(&self, log: &mut Vec<String>) {
        let mut w = self.w.lock().unwrap_or_else(|p| p.into_inner());
        if self.work.busy().unwrap_or(true) {
            // Ein Lauf aus einem früheren Prozess: die eingespielten Adressen stehen in der
            // Token-Datei selbst, nicht zwingend die heutige Ablage.
            w.alive.store(true, Ordering::SeqCst);
            w.injected.clear();
            w.injected_addr = match self.work.file("oauth.properties") {
                Ok(Some(t)) => tool::parse_token_file(&t)
                    .map(|p| p.into_iter().map(|(a, _)| a).collect())
                    .unwrap_or_default(),
                _ => Vec::new(),
            };
            if let Err(e) = self.fetch_back(&mut w) {
                log.push(format!("Start: Rückholen: {e}"));
            }
        }
        let _ = self.work.stop();
        w.alive.store(false, Ordering::SeqCst);
        w.injected.clear();
        w.injected_addr.clear();
        drop(w);
        let _ = self.signin.stop();
        self.end_stale_signins(log);
    }

    /// One check of the profiles. False when the kernel did not answer: what held before goes on.
    fn check(&self, gate: &mut Gate, failed: &mut u32, log: &mut Vec<String>) -> bool {
        let answer = fetch::kern_error(self.k.req("GET", "/v1/drones/me").call());
        let seen = gate::decide(answer, self.deposit);
        match &seen {
            Gate::Unknown(e) => {
                log.push(format!("check of the profiles: {e}"));
                return false;
            }
            Gate::Ready => {
                if *gate != Gate::Ready {
                    log.push("all profiles are there, working".into());
                }
                *failed = 0;
            }
            Gate::Paused => {
                if *gate != Gate::Paused {
                    log.push("paused: the configuration of the drone says so; nothing is fetched or deposited".into());
                    // no tokens in a tool that has nothing to do; a later sign-in starts it again
                    let mut w = self.w.lock().unwrap_or_else(|p| p.into_inner());
                    if let Err(e) = self.stop_work(&mut w, false) {
                        log.push(format!("paused: {e}"));
                    }
                }
                *failed = 0;
            }
            Gate::Halted { why, .. } => {
                log.push(format!("halted: {why}"));
                *failed += 1;
                if matches!(*gate, Gate::Ready | Gate::Paused) {
                    let _ = self.signin.stop();
                }
                // also when an earlier attempt did not bring the tokens back
                let mut w = self.w.lock().unwrap_or_else(|p| p.into_inner());
                if let Err(e) = self.stop_work(&mut w, false) {
                    log.push(format!("halted: {e}"));
                }
            }
        }
        *gate = seen;
        true
    }

    /// One cycle: the check of the profiles when it is due, then the work it allows.
    fn cycle(self: &Arc<Self>, c: &mut Cycle, poll: Duration, log: &mut Vec<String>) {
        if Instant::now() >= c.check_at {
            let seen = self.check(&mut c.gate, &mut c.failed, log);
            let next = if seen {
                gate::next_check(c.failed)
            } else {
                poll
            };
            c.check_at = Instant::now() + next;
        }
        match &c.gate {
            Gate::Ready | Gate::Paused => {}
            Gate::Halted {
                forget: true,
                paused,
                ..
            } => return self.forget_pending(*paused, log),
            Gate::Halted { .. } | Gate::Unknown(_) => return,
        }
        let paused = c.gate == Gate::Paused;
        self.forget_pending(paused, log);
        self.start_signin(log);
        if self.deposit && !paused {
            deposit::round(self.as_ref(), &self.k, &mut c.backoff, log);
        }
        self.ensure_mailboxes(log);
        if !paused {
            self.fetch_round(log);
        }
        self.tell_alive(paused, log);
        self.housekeeping(log);
        if c.last_reconcile
            .is_none_or(|t| t.elapsed() >= RECONCILE_EVERY)
        {
            match self.reconcile(log) {
                Ok(()) => c.last_reconcile = Some(Instant::now()),
                Err(e) => log.push(format!("Abgleich abgebrochen, nichts gelöscht: {e}")),
            }
        }
    }

    pub fn run(self: Arc<Self>, poll: Duration) {
        let mut log = Vec::new();
        self.startup(&mut log);
        let mut c = Cycle::new();
        loop {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                self.cycle(&mut c, poll, &mut log)
            }));
            if r.is_err() {
                log.push("Umlauf abgebrochen (Panic)".into());
            }
            for l in log.drain(..) {
                eprintln!("postzugang: {l}");
            }
            let until = Instant::now() + poll;
            while Instant::now() < until && !crate::STOP.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(500));
            }
            if crate::STOP.load(Ordering::SeqCst) {
                self.shutdown();
                return;
            }
        }
    }

    /// Beim Herunterfahren: zurückholen und beide Werkzeuge anhalten, damit kein Token in einem
    /// Werkzeug bleibt, das niemand mehr anhält. Scheitert das Rückholen dreimal, wird trotzdem
    /// angehalten: dann geht höchstens die letzte Erneuerung verloren, die nächste Anmeldung bei
    /// Microsoft gibt ein neues Token, solange das alte gilt.
    pub fn shutdown(&self) {
        let mut w = self.w.lock().unwrap_or_else(|p| p.into_inner());
        if let Err(e) = self.stop_work(&mut w, true) {
            eprintln!("postzugang: Herunterfahren: {e}");
        }
        let _ = self.signin.stop();
        eprintln!("postzugang: angehalten");
    }
}

/// Zugang über die Verbindung (`davmail`) mit allen Prüfungen an der Grenze, oder ein
/// Testpostfach (`imap-password`). Die Sitzung hält die Sperre des Mandanten.
impl Opener for Tenant {
    fn open(&self, target: &Value, job: Option<&Value>) -> Result<Opened<'_>, Refusal> {
        let access = s(target, "access");
        if access != "davmail" {
            return deposit::open_password(target);
        }
        let fail = |code: &str| Refusal::Fail("target".into(), code.into());
        let conn_id = s(target, "connection");
        let conn = self
            .k
            .view(&conn_id)
            .map_err(|_| Refusal::Retry("kernel".into(), "pz.kernel".into()))?
            .and_then(|v| conn_of(&v));
        let entry = self
            .store
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .get(&conn_id)
            .cloned();
        check_connection(target, job, conn.as_ref(), entry.as_ref(), now()).map_err(fail)?;
        let entry = entry.expect("geprüft");
        let mut w = self.w.lock().unwrap_or_else(|p| p.into_inner());
        if let Some((_, at)) = w.fails.get(&entry.connection) {
            if Instant::now() < *at {
                return Err(Refusal::Retry("auth".into(), "pz.refresh_failed".into()));
            }
        }
        self.ensure(&mut w, &entry.connection, entry.generation, false)?;
        let sess = self.login_work(&mut w, &entry)?;
        Ok(Opened {
            sess,
            hold: Some(Box::new(w)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn conn() -> Conn {
        Conn {
            id: "c1".into(),
            status: "verbunden".into(),
            generation: 2,
            address: "anna@firma.de".into(),
            owner: "acc-anna".into(),
            forgetting: false,
            fetch_paused: false,
        }
    }

    fn entry() -> Entry {
        Entry {
            connection: "c1".into(),
            generation: 2,
            address: "anna@firma.de".into(),
            oid: "o".into(),
            tid: "t".into(),
            aes: "{AES}x".into(),
            created: 0,
            confirmed: true,
            owner: "acc-anna".into(),
            missing_since: None,
            mailbox: Some("mb1".into()),
        }
    }

    fn target() -> Value {
        json!({"access": "davmail", "connection": "c1", "generation": 2, "address": "anna@firma.de", "account": "Anna@Firma.de", "owner": "acc-anna"})
    }

    /// The kernel and both runners in one small server; notes every call.
    fn fake_kernel(
        profiles: Arc<Mutex<Vec<&'static str>>>,
        paused: Arc<AtomicBool>,
    ) -> (String, Arc<Mutex<Vec<String>>>) {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.server_addr().to_ip().unwrap());
        let calls: Arc<Mutex<Vec<String>>> = Default::default();
        let seen = calls.clone();
        std::thread::spawn(move || {
            for mut r in server.incoming_requests() {
                let path = r.url().split('?').next().unwrap_or("").to_string();
                let mut body = String::new();
                let _ = r.as_reader().read_to_string(&mut body);
                // one connection the kernel refuses to write
                if path.ends_with("/ops/alive") && body.contains("c-frozen") {
                    seen.lock().unwrap().push(format!("refused {path}"));
                    let no = json!({"error_id": "object.frozen"}).to_string();
                    let _ = r.respond(tiny_http::Response::from_string(no).with_status_code(409));
                    continue;
                }
                let answer = match path.as_str() {
                    "/v1/drones/me" => json!({
                        "profiles": *profiles.lock().unwrap(),
                        "config": {"paused": paused.load(Ordering::SeqCst)},
                    }),
                    "/health" => json!({"ok": true, "busy": false}),
                    "/v1/locks" => json!({"lock": null, "objects": []}),
                    "/v1/types/postzugang:ForgetToken/objects" => json!([]),
                    p if p.starts_with("/v1/types/") => json!([]),
                    _ => json!({}),
                };
                seen.lock().unwrap().push(format!("{} {path}", r.method()));
                let _ = r.respond(tiny_http::Response::from_string(answer.to_string()));
            }
        });
        (base, calls)
    }

    #[derive(Default, Clone, Copy)]
    struct Forget {
        runner_down: bool,
        refuse: bool,
        paused: bool,
        /// the token of c2 is still in the work process
        left: bool,
        cycles: usize,
    }

    /// A kernel with the connections c1 and c2 to forget; notes its calls and the failed attempts.
    fn forget_with(f: Forget) -> (Vec<String>, Vec<String>) {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.server_addr().to_ip().unwrap());
        let calls: Arc<Mutex<(Vec<String>, Vec<String>)>> = Default::default();
        let seen = calls.clone();
        std::thread::spawn(move || {
            for mut r in server.incoming_requests() {
                let path = r.url().split('?').next().unwrap_or("").to_string();
                let mut body = String::new();
                let _ = r.as_reader().read_to_string(&mut body);
                let body: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                let conn = |a: &str| json!({"parts": [{"type": "postzugang:Connection", "attributes": {"address": a}}]});
                let (code, answer) = match path.as_str() {
                    "/v1/types/postzugang:ForgetToken/objects" => {
                        (200, json!([{"id": "c1"}, {"id": "c2"}]))
                    }
                    // the kernel gives a paused drone no lock by filter
                    "/v1/locks" if f.paused && body.get("filter").is_some() => {
                        (200, json!({"lock": null, "objects": []}))
                    }
                    "/v1/locks" => (200, json!({"lock": "lk_1", "objects": ["c1", "c2"]})),
                    "/v1/objects/c1" => (200, conn("a@firma.de")),
                    "/v1/objects/c2" => (200, conn("b@firma.de")),
                    "/health" => (200, json!({"ok": true, "busy": false})),
                    "/file" if !f.left => (404, json!({})),
                    p if p.ends_with("/forgotten") && f.refuse => {
                        (409, json!({"error_id": "version.changed"}))
                    }
                    p if p.ends_with("/fail") => (200, json!({"attempts": 1, "failed": false})),
                    _ => (200, json!({})),
                };
                if path.starts_with("/v1/") {
                    let held = r
                        .headers()
                        .iter()
                        .any(|h| h.field.equiv("I3cm-Lock") && h.value.as_str() == "lk_1");
                    let mut s = seen.lock().unwrap();
                    let mark = if held { " locked" } else { "" };
                    let of = body.get("id").and_then(Value::as_str).unwrap_or("");
                    let gap = if of.is_empty() { "" } else { " " };
                    s.0.push(format!("{} {path}{gap}{of}{mark}", r.method()));
                    if path.ends_with("/fail") {
                        assert_eq!(body["type"], json!("postzugang:ForgetToken"));
                        s.1.push(path.split('/').nth(3).unwrap().to_string());
                    }
                }
                let text = if path == "/file" && f.left {
                    format!("b@firma.de={}\n", token())
                } else {
                    answer.to_string()
                };
                let _ = r.respond(tiny_http::Response::from_string(text).with_status_code(code));
            }
        });
        let tool = |name| Tool {
            name,
            runner: if f.runner_down {
                "http://127.0.0.1:1".into()
            } else {
                base.clone()
            },
            imap: "127.0.0.1:1".into(),
            workdir: "/work/pz".into(),
            davmail: "/davmail/entrypoint.sh".into(),
        };
        let dir = std::env::temp_dir().join(format!("pz-forget-{}", crate::random_hex(8)));
        std::fs::create_dir_all(&dir).unwrap();
        let store =
            Store::open_with(dir.join("store").to_str().unwrap(), &[7u8; 48], None, true).unwrap();
        let t = Tenant::new(
            Kern::new(base.clone(), "account".into()),
            tool("signin"),
            tool("work"),
            store,
            None,
            "demo".into(),
            true,
        );
        for _ in 0..f.cycles.max(1) {
            t.forget_pending(f.paused, &mut Vec::new());
        }
        let _ = std::fs::remove_dir_all(dir);
        let c = calls.lock().unwrap();
        (c.0.clone(), c.1.clone())
    }

    /// A value of the token file as DavMail writes it.
    fn token() -> String {
        format!("{{AES}}{}", "A".repeat(64))
    }

    #[test]
    fn a_dropped_token_is_reported_and_a_failed_attempt_as_well() {
        let forgotten = |c: &str| format!("POST /v1/modules/postzugang/ops/forgotten {c} locked");
        let has = |calls: &[String], c: &str| calls.iter().any(|x| *x == forgotten(c));
        let release = "DELETE /v1/locks/lk_1";
        let (calls, failed) = forget_with(Forget::default());
        assert!(has(&calls, "c1") && has(&calls, "c2"), "{calls:?}");
        assert!(failed.is_empty(), "{failed:?}");
        assert_eq!(calls.last().unwrap(), release);
        // the runner is away: nothing proves that the token is gone
        let (calls, failed) = forget_with(Forget {
            runner_down: true,
            ..Default::default()
        });
        assert!(!has(&calls, "c1") && !has(&calls, "c2"), "{calls:?}");
        assert_eq!(failed, ["c1", "c2"]);
        assert_eq!(calls.last().unwrap(), release);
        // the kernel refuses the report
        let (calls, failed) = forget_with(Forget {
            refuse: true,
            ..Default::default()
        });
        assert!(has(&calls, "c1"), "{calls:?}");
        assert_eq!(failed, ["c1", "c2"]);
        assert_eq!(calls.last().unwrap(), release);
        // one token is left: the other connection does not wait for it
        let (calls, failed) = forget_with(Forget {
            left: true,
            ..Default::default()
        });
        assert!(has(&calls, "c1") && !has(&calls, "c2"), "{calls:?}");
        assert_eq!(failed, ["c2"]);
    }

    #[test]
    fn a_paused_drone_drops_tokens_and_waits_after_a_failed_attempt() {
        let paused = Forget {
            paused: true,
            cycles: 2,
            ..Default::default()
        };
        let (calls, _) = forget_with(paused);
        assert!(
            calls.iter().any(|c| c.contains("/forgotten c1")),
            "{calls:?}"
        );
        let (_, failed) = forget_with(Forget {
            runner_down: true,
            ..paused
        });
        assert_eq!(failed, ["c1", "c2"]);
        let secs: Vec<u64> = [1, 2, 6, 7, 20, u64::MAX]
            .map(|n| forget_wait(n).as_secs())
            .to_vec();
        assert_eq!(secs, [60, 120, 1920, 3600, 3600, 3600]);
    }

    /// The calls of `ensure_mailboxes` for one entry without a mailbox, and the mailbox it has then.
    /// `refusal`: what the module answers to `makeMailbox`, if it does not make one.
    fn mailbox_with(refusal: Option<(u16, &'static str)>) -> (Vec<String>, Option<String>) {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.server_addr().to_ip().unwrap());
        let calls: Arc<Mutex<Vec<String>>> = Default::default();
        let seen = calls.clone();
        std::thread::spawn(move || {
            for r in server.incoming_requests() {
                let op = r.url().trim_start_matches("/v1/modules/").to_string();
                let (code, answer) = match (op.as_str(), refusal) {
                    ("postzugang/ops/makeMailbox", Some((code, id))) => {
                        (code, json!({"error_id": id}))
                    }
                    ("postzugang/ops/makeMailbox", None) => (200, json!({"mailbox": "mb-new"})),
                    ("mail/ops/createConnectionMailbox", _) => (200, json!({"mailbox": "mb-old"})),
                    _ => (200, json!({})),
                };
                seen.lock().unwrap().push(op);
                let _ = r.respond(
                    tiny_http::Response::from_string(answer.to_string()).with_status_code(code),
                );
            }
        });
        let tool = |name| Tool {
            name,
            runner: base.clone(),
            imap: "127.0.0.1:1".into(),
            workdir: "/work/pz".into(),
            davmail: "/davmail/entrypoint.sh".into(),
        };
        let dir = std::env::temp_dir().join(format!("pz-mailbox-{}", crate::random_hex(8)));
        std::fs::create_dir_all(&dir).unwrap();
        let mut store =
            Store::open_with(dir.join("store").to_str().unwrap(), &[7u8; 48], None, true).unwrap();
        store.entries.push(Entry {
            mailbox: None,
            ..entry()
        });
        let t = Tenant::new(
            Kern::new(base.clone(), "account".into()),
            tool("signin"),
            tool("work"),
            store,
            None,
            "demo".into(),
            true,
        );
        t.ensure_mailboxes(&mut Vec::new());
        let mailbox = t.store.lock().unwrap().entries[0].mailbox.clone();
        let _ = std::fs::remove_dir_all(dir);
        let c = calls.lock().unwrap().clone();
        (c, mailbox)
    }

    #[test]
    fn the_module_has_the_mailbox_made_and_an_older_one_leaves_it_to_the_drone() {
        let make = "postzugang/ops/makeMailbox";
        let tell = "postzugang/ops/mailboxCreated";
        let (calls, mailbox) = mailbox_with(None);
        assert_eq!(calls, [make, tell]);
        assert_eq!(mailbox.as_deref(), Some("mb-new"));
        // a module before 0.14.1
        let (calls, mailbox) = mailbox_with(Some((404, "module.unknown_operation")));
        assert_eq!(calls, [make, "mail/ops/createConnectionMailbox", tell]);
        assert_eq!(mailbox.as_deref(), Some("mb-old"));
        // somebody changed the mailbox at the same moment: three calls, then later
        let (calls, mailbox) = mailbox_with(Some((409, "version.changed")));
        assert_eq!(calls, [make, make, make]);
        assert_eq!(mailbox, None);
        // refused: not asked again past the module
        let (calls, mailbox) = mailbox_with(Some((422, "mail.connection_unplaced")));
        assert_eq!(calls, [make]);
        assert_eq!(mailbox, None);
    }

    #[test]
    fn halted_does_no_work_and_goes_on_without_a_restart() {
        let profiles = Arc::new(Mutex::new(vec![gate::SIGNER, gate::DEPOSITOR]));
        let paused = Arc::new(AtomicBool::new(false));
        let (base, calls) = fake_kernel(profiles.clone(), paused.clone());
        let tool = |name| Tool {
            name,
            runner: base.clone(),
            imap: "127.0.0.1:1".into(),
            workdir: "/work/pz".into(),
            davmail: "/davmail/entrypoint.sh".into(),
        };
        let dir = std::env::temp_dir().join(format!("pz-halt-{}", crate::random_hex(8)));
        std::fs::create_dir_all(&dir).unwrap();
        let store =
            Store::open_with(dir.join("store").to_str().unwrap(), &[7u8; 48], None, true).unwrap();
        let t = Arc::new(Tenant::new(
            Kern::new(base.clone(), "account".into()),
            tool("signin"),
            tool("work"),
            store,
            None,
            "demo".into(),
            true,
        ));
        let mut c = Cycle::new();
        let mut log = Vec::new();
        let mut cycle = |c: &mut Cycle| {
            calls.lock().unwrap().clear();
            c.check_at = Instant::now();
            t.cycle(c, Duration::from_secs(1), &mut log);
            let kernel: Vec<String> = calls
                .lock()
                .unwrap()
                .iter()
                .filter(|p| p.contains(" /v1/"))
                .cloned()
                .collect();
            kernel
        };
        let lists = "GET /v1/types/postzugang:ForgetToken/objects";
        // no token to drop, so the only lock is that on the deposits
        let locks = |k: &[String]| k.iter().filter(|p| *p == "POST /v1/locks").count();

        // without the fetcher: the check and the list of the tokens to drop, nothing else
        assert_eq!(cycle(&mut c), ["GET /v1/drones/me", lists]);
        // without the signer not even that
        *profiles.lock().unwrap() = vec![gate::FETCHER, gate::DEPOSITOR];
        assert_eq!(cycle(&mut c), ["GET /v1/drones/me"]);
        assert_eq!(c.failed, 2);
        // complete: it works
        *profiles.lock().unwrap() = vec![gate::SIGNER, gate::FETCHER, gate::DEPOSITOR];
        let k = cycle(&mut c);
        assert_eq!(locks(&k), 1, "{k:?}");
        assert!(
            k.iter()
                .any(|p| p == "GET /v1/types/postzugang:SignIn/objects"),
            "{k:?}"
        );
        assert_eq!((c.failed, &c.gate), (0, &Gate::Ready));
        // paused: no deposit and no fetch, sign-ins and forgetting go on
        let turns = || t.fetch.lock().unwrap().turn;
        let mut mail = entry();
        mail.confirmed = true;
        mail.mailbox = Some("mb1".into());
        let mut frozen = mail.clone();
        frozen.connection = "c-frozen".into();
        t.store.lock().unwrap().entries.extend([mail, frozen]);
        let before = turns();
        let told = || t.fetch.lock().unwrap().told.contains_key("c1");
        assert!(!told());
        paused.store(true, Ordering::SeqCst);
        let k = cycle(&mut c);
        // the kernel learns that this rest is on purpose
        let alive = "POST /v1/modules/postzugang/ops/alive";
        assert!(k.iter().any(|p| p == alive) && told(), "{k:?}");
        // one that is refused holds up neither the others nor the sign of life
        assert!(!t.fetch.lock().unwrap().told.contains_key("c-frozen"));
        assert!(t.fetch.lock().unwrap().contact.is_some());
        // and not in every cycle
        assert!(!cycle(&mut c).iter().any(|p| p == alive));
        assert_eq!((c.failed, &c.gate), (0, &Gate::Paused));
        assert_eq!(locks(&k), 0, "{k:?}");
        assert_eq!(turns(), before);
        for list in [lists, "GET /v1/types/postzugang:SignIn/objects"] {
            assert!(k.iter().any(|p| p == list), "{k:?}");
        }
        // switched back: it works again
        paused.store(false, Ordering::SeqCst);
        let k = cycle(&mut c);
        assert_eq!(locks(&k), 1, "{k:?}");
        assert_eq!(turns(), before + 1);
        // the fetch did not get anywhere: that is no success to tell the kernel
        assert!(t.fetch.lock().unwrap().fine.is_empty());
        // taken away again: halted
        *profiles.lock().unwrap() = vec![gate::SIGNER, gate::FETCHER];
        assert_eq!(cycle(&mut c), ["GET /v1/drones/me", lists]);
        // a success soon after the last word is not told, one after an error at once
        let alive_calls = || {
            calls.lock().unwrap().clear();
            t.tell_alive(false, &mut Vec::new());
            let k = calls.lock().unwrap();
            k.iter().filter(|p| *p == alive).count()
        };
        t.fetch.lock().unwrap().alive_after = None;
        t.note_fetch("c1", true);
        assert_eq!(alive_calls(), 0);
        t.note_fetch("c1", false);
        assert_eq!(alive_calls(), 0);
        t.note_fetch("c1", true);
        assert_eq!(alive_calls(), 2);
        assert!(told());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_paused_connection_rests_without_a_report() {
        let server = tiny_http::Server::http("127.0.0.1:0").unwrap();
        let base = format!("http://{}", server.server_addr().to_ip().unwrap());
        let calls: Arc<Mutex<Vec<String>>> = Default::default();
        let seen = calls.clone();
        std::thread::spawn(move || {
            for r in server.incoming_requests() {
                seen.lock()
                    .unwrap()
                    .push(format!("{} {}", r.method(), r.url()));
                let view = json!({"id": "c1", "parts": [{"type": "postzugang:Connection", "attributes": {
                    "status": "verbunden", "generation": 2, "address": "anna@firma.de",
                    "fetchPausedAt": "2027-01-02T08:00:00Z"}}]});
                let _ = r.respond(tiny_http::Response::from_string(view.to_string()));
            }
        });
        let tool = |name| Tool {
            name,
            runner: "http://127.0.0.1:1".into(),
            imap: "127.0.0.1:1".into(),
            workdir: "/work/pz".into(),
            davmail: "/davmail/entrypoint.sh".into(),
        };
        let dir = std::env::temp_dir().join(format!("pz-rest-{}", crate::random_hex(8)));
        std::fs::create_dir_all(&dir).unwrap();
        let store =
            Store::open_with(dir.join("store").to_str().unwrap(), &[7u8; 48], None, true).unwrap();
        let t = Tenant::new(
            Kern::new(base, "account".into()),
            tool("signin"),
            tool("work"),
            store,
            None,
            "demo".into(),
            true,
        );
        {
            let mut f = t.fetch.lock().unwrap();
            f.reported.insert("c1".into(), "fertig/".into());
            f.fine.insert("c1".into(), Instant::now());
        }
        let mut log = Vec::new();
        let next = t.fetch_one(&entry(), Instant::now() + FETCH_SLICE, &mut log);
        assert_eq!(next, FETCH_PAUSED);
        assert!(log.is_empty(), "{log:?}");
        // one look at the connection, no work process, no report
        assert_eq!(calls.lock().unwrap().len(), 1);
        // afterwards the state is told anew, and no sign of life goes out for it meanwhile
        let f = t.fetch.lock().unwrap();
        assert!(f.reported.is_empty() && f.fine.is_empty());
        drop(f);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn only_a_new_success_is_told() {
        let t0 = Instant::now();
        let at = |minutes: u64| t0 + Duration::from_secs(minutes * 60);
        assert!(!word_due(None, None, at(0)));
        assert!(word_due(Some(at(0)), None, at(0)));
        // about once an hour
        assert!(!word_due(Some(at(55)), Some(at(0)), at(59)));
        assert!(word_due(Some(at(55)), Some(at(0)), at(60)));
        // stuck since the last word, however long: nothing more is said
        assert!(!word_due(Some(at(0)), Some(at(1)), at(600)));
    }

    #[test]
    fn connection_checks() {
        let job = json!({"confirmedBy": "acc-ben", "confirmedAt": "2026-12-04T10:00:00Z", "mailbox": "mb1"});
        let now = parse_rfc3339("2026-12-05T10:00:00Z").unwrap();
        // bestätigen darf auch jemand anderes als der Anleger (Rechte des Raums, geprüft von mail)
        assert_eq!(
            check_connection(&target(), Some(&job), Some(&conn()), Some(&entry()), now),
            Ok(())
        );
        let bad = "pz.connection_invalid";
        let mut c = conn();
        c.status = "abgelaufen".into();
        assert_eq!(
            check_connection(&target(), Some(&job), Some(&c), Some(&entry()), now),
            Err(bad)
        );
        let mut c = conn();
        c.generation = 3;
        assert_eq!(
            check_connection(&target(), Some(&job), Some(&c), Some(&entry()), now),
            Err(bad),
            "Neuanmeldung nach der Bestätigung"
        );
        let nobody = json!({"confirmedAt": "2026-12-04T10:00:00Z", "mailbox": "mb1"});
        assert_eq!(
            check_connection(&target(), Some(&nobody), Some(&conn()), Some(&entry()), now),
            Err(bad),
            "ohne Bestätiger"
        );
        let mut t = target();
        t["account"] = json!("boss@firma.de");
        assert_eq!(
            check_connection(&t, Some(&job), Some(&conn()), Some(&entry()), now),
            Err(bad)
        );
        let mut en = entry();
        en.address = "x@firma.de".into();
        assert_eq!(
            check_connection(&target(), Some(&job), Some(&conn()), Some(&en), now),
            Err(bad)
        );
        // ein anderes Postfach als das der Verbindung, oder noch keins
        let other = json!({"confirmedBy": "acc-ben", "confirmedAt": "2026-12-04T10:00:00Z", "mailbox": "mb-fremd"});
        assert_eq!(
            check_connection(&target(), Some(&other), Some(&conn()), Some(&entry()), now),
            Err(bad),
            "fremdes Postfach"
        );
        let mut en = entry();
        en.mailbox = None;
        assert_eq!(
            check_connection(&target(), Some(&job), Some(&conn()), Some(&en), now),
            Err(bad),
            "Postfach noch nicht angelegt"
        );
        assert_eq!(
            check_connection(&target(), Some(&job), None, Some(&entry()), now),
            Err(bad)
        );
        assert_eq!(
            check_connection(&target(), Some(&job), Some(&conn()), None, now),
            Err(bad)
        );
        let late = parse_rfc3339("2026-12-12T10:00:01Z").unwrap();
        assert_eq!(
            check_connection(&target(), Some(&job), Some(&conn()), Some(&entry()), late),
            Err("pz.confirmation_stale")
        );
        // Ordnersuche ohne Auftrag: das Postfach steht im Ziel
        let mut t = target();
        t["mailbox"] = json!("mb1");
        assert_eq!(
            check_connection(&t, None, Some(&conn()), Some(&entry()), now),
            Ok(())
        );
        assert_eq!(
            check_connection(&target(), None, Some(&conn()), Some(&entry()), now),
            Err(bad)
        );
    }

    #[test]
    fn classify_log() {
        assert_eq!(classify("ERROR davmail.exchange.auth.O365Token - refresh token failed invalid_grant AADSTS70000"), LoginFailure::Expired);
        assert_eq!(
            classify("ERROR x - refresh token failed unexpected"),
            LoginFailure::Other
        );
        assert_eq!(classify("ERROR x - refresh token failed Connect to login.microsoftonline.com:443 failed: connect timed out"), LoginFailure::Network);
        assert_eq!(
            classify("ERROR x - refresh token failed 503 Service Unavailable"),
            LoginFailure::Network
        );
        assert_eq!(
            classify("No valid refresh token found for a@b.de"),
            LoginFailure::Missing
        );
        assert_eq!(classify(""), LoginFailure::Network);
    }

    #[test]
    fn rfc3339() {
        assert_eq!(parse_rfc3339("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_rfc3339("2026-12-04T10:00:00Z"), Some(1796378400));
        assert_eq!(parse_rfc3339("2026-12-04T11:00:00+01:00"), Some(1796378400));
        assert_eq!(
            parse_rfc3339("2026-12-04T10:00:00.123456Z"),
            Some(1796378400)
        );
        assert_eq!(parse_rfc3339("kaputt"), None);
    }

    #[test]
    fn notice_text_is_fixed_and_filtered() {
        let f = NoticeFacts {
            tenant: "Kanzlei <x@evil> \u{7}Müller",
            room: "Buchhaltung\u{202e}gpj.exe https://evil.example/x",
            name: "Anna\r\nBcc: x@y",
            login: "anna",
        };
        let m = String::from_utf8(notice("anna@firma.de", &f, 0)).unwrap();
        assert!(m.contains("From: i3cm Postzugang <postzugang@invalid>"));
        let body = m
            .split("\r\n\r\n")
            .skip(1)
            .collect::<Vec<_>>()
            .join("\r\n\r\n");
        assert!(body.starts_with("Achtung: Geben Sie bei Microsoft nur Codes ein"));
        assert!(body.contains("Mandant: Kanzlei x@evil Müller\r\n"));
        assert!(body.contains("Raum: Buchhaltunggpj.exe httpsevil.examplex\r\n"));
        assert!(body.contains("Angefordert von: Anna Bcc x@y (Login anna)\r\n"));
        assert!(!body.contains('\u{202e}'));
        // der einzige Link ist der feste zu Microsoft
        assert_eq!(body.matches("://").count(), 1);
        assert!(body.contains("https://myaccount.microsoft.com"));
        assert_eq!(notice_value(&"x".repeat(500)).len(), 80);
        assert_eq!(notice_value("\u{0}"), "(unbekannt)");
    }
}
