//! Die beiden DavMail-Container eines Mandanten: `signin` für den kurzen
//! Anmeldeprozess, `work` für die Arbeit mit gespeicherten Token. Beide sprechen den unveränderten
//! i3cm-runner (`/run`, `/health`, `/remove`, `/file`). DavMail läuft unter einer Hülle, die es am
//! Leben hält, solange die Datei `run` besteht; die Drohne beendet es über `/remove`, die Hülle
//! löscht danach die Token-Datei. Alles liegt auf dem tmpfs des Containers.
//!
//! In ein Skript gelangen nur Werte, die ein festes Zeichenmuster bestehen (Adresse, Mandant,
//! `{AES}`-Wert); alles andere ist feste Vorlage.

use serde_json::{json, Value};
use std::time::{Duration, Instant};

pub struct Tool {
    pub name: &'static str,
    pub runner: String,
    pub imap: String,
    pub workdir: String,
    /// Startbefehl von DavMail im Image (Vorgabe `/davmail/entrypoint.sh`)
    pub davmail: String,
}

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(5))
        .redirects(0)
        .build()
}

/// Adresse (Kleinbuchstaben), wie sie in Skript, Einstellungen und Token-Datei darf.
pub fn valid_address(s: &str) -> bool {
    let Some((local, domain)) = s.split_once('@') else {
        return false;
    };
    (3..=254).contains(&s.len())
        && !local.is_empty()
        && domain.contains('.')
        && !domain.starts_with(['.', '-'])
        && !domain.contains("..")
        && local
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "._+-".contains(c))
        && domain
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || ".-".contains(c))
}

/// Verzeichnis-ID von Microsoft (GUID in Kleinbuchstaben).
pub fn valid_tid(s: &str) -> bool {
    s.len() == 36
        && s.chars().enumerate().all(|(i, c)| {
            if [8, 13, 18, 23].contains(&i) {
                c == '-'
            } else {
                c.is_ascii_digit() || ('a'..='f').contains(&c)
            }
        })
}

/// DavMails Wert in der Token-Datei, wie `Properties.store` ihn schreibt: `{AES}` und Base64, `=` als `\=`.
pub fn valid_aes(s: &str) -> bool {
    let Some(rest) = s.strip_prefix("{AES}") else {
        return false;
    };
    // Base64, `=` nur als Füllung am Ende und dort als `\=` maskiert (Java Properties); kein
    // anderer Rückstrich, vor allem keiner am Zeilenende
    let body = rest.trim_end_matches("\\=");
    let pad = (rest.len() - body.len()) / 2;
    (16..=16384).contains(&rest.len())
        && pad <= 2
        && body
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+/".contains(c))
}

/// Die Token-Datei als Paare (Schlüssel in Kleinbuchstaben, Wert). Fehler, wenn eine Zeile nicht
/// dem Muster folgt: dann liest die Drohne erneut, statt halbe Dateien zu übernehmen.
pub fn parse_token_file(s: &str) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    for line in s.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        let (k, v) = l.split_once('=').ok_or("Token-Datei: Zeile ohne =")?;
        let k = k.trim().to_lowercase();
        let v = v.trim();
        if !valid_address(&k) || !valid_aes(v) {
            return Err("Token-Datei: Zeile folgt nicht dem Muster".into());
        }
        out.push((k, v.to_string()));
    }
    Ok(out)
}

/// Nachsichtig lesen, für das Rückholen: jede Zeile für sich. Zeilen, die nicht dem
/// Muster folgen (etwa `adresse=` leer, wie DavMail es nach einem gescheiterten Erneuern schreiben
/// kann), zählen als fehlend; die Ablage behält dann den alten Wert.
pub fn parse_token_file_lenient(s: &str) -> Vec<(String, String)> {
    s.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim().to_lowercase(), v.trim().to_string()))
        .filter(|(k, v)| valid_address(k) && valid_aes(v))
        .collect()
}

/// Die Token-Datei aus Einträgen (nur geprüfte Werte).
pub fn format_token_file(entries: &[(String, String)]) -> Result<String, String> {
    let mut s = String::from("#Oauth tokens\n");
    for (k, v) in entries {
        if !valid_address(k) || !valid_aes(v) {
            return Err("Eintrag folgt nicht dem Muster; nicht eingesetzt".into());
        }
        s.push_str(&format!("{k}={v}\n"));
    }
    Ok(s)
}

/// Claims der Anmeldung aus dem Log von `O365Token` auf DEBUG.
#[derive(Debug, PartialEq)]
pub struct Claims {
    pub tid: String,
    pub oid: String,
    pub name: String,
    pub scopes: Vec<String>,
}

/// Genau eine `Token:`-Zeile, Kontoname nach DavMails Regel (`unique_name`, sonst
/// `preferred_username`, `O365Token.java:175-178`), Scopes aus „Obtained token for scopes“.
pub fn parse_claims(log: &str) -> Result<Claims, String> {
    // An der Stelle des Loggers verankert: `<Zeit> <Stufe> [<Faden>] <Logger> - <Text>`;
    // eine Meldung eines anderen Loggers, die den Namen nur im Text trägt, zählt nicht
    let tokens: Vec<&str> = log
        .lines()
        .filter_map(|l| l.split_once("] ").map(|(_, r)| r))
        .filter_map(|r| r.strip_prefix("davmail.exchange.auth.O365Token"))
        .filter_map(|r| r.trim_start().strip_prefix("- Token: "))
        .collect();
    if tokens.len() != 1 {
        return Err(format!("pz.claims_count_{}", tokens.len().min(9)));
    }
    let v: Value = serde_json::from_str(tokens[0].trim()).map_err(|_| "pz.claims_unreadable")?;
    let get = |k: &str| {
        v.get(k)
            .and_then(Value::as_str)
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    };
    let name = get("unique_name")
        .or_else(|| get("preferred_username"))
        .ok_or("pz.claims_no_name")?
        .to_lowercase();
    let tid = get("tid").ok_or("pz.claims_no_tid")?.to_lowercase();
    let oid = get("oid").ok_or("pz.claims_no_oid")?;
    // privates Microsoft-Konto: Aussteller live.com oder das Verzeichnis der Privatkonten
    if get("iss").is_some_and(|i| i.contains("login.live.com"))
        || tid == "9188040d-6c67-4c5b-b112-36a304b66dad"
    {
        return Err("pz.personal_account".into());
    }
    let scopes = log
        .lines()
        .filter(|l| l.contains("davmail.exchange.auth.O365Token"))
        .filter_map(|l| {
            l.split_once("Obtained token for scopes: ")
                .map(|(_, s)| s.trim().to_string())
        })
        .next_back()
        .map(|s| s.split_whitespace().map(String::from).collect())
        .unwrap_or_default();
    Ok(Claims {
        tid,
        oid,
        name,
        scopes,
    })
}

/// Scopes über die angefragten hinaus (z. B. `.Shared`) sind ein Grund zum Verwerfen.
pub fn scopes_ok(granted: &[String], requested: &str) -> bool {
    let req: Vec<String> = requested
        .split_whitespace()
        .map(|s| s.to_lowercase())
        .collect();
    let short = |s: &str| s.rsplit('/').next().unwrap_or(s).to_lowercase();
    !granted.is_empty()
        && granted
            .iter()
            .all(|g| req.iter().any(|r| short(r) == short(g)))
        && !granted.iter().any(|g| g.to_lowercase().contains(".shared"))
}

pub const SCOPE: &str = "openid profile offline_access Mail.ReadWrite";

/// Einstellungen für DavMail. `signin`: Gerätecode für genau `address` über `organizations`
/// (das Verzeichnis ergibt sich aus der Anmeldung). `work`: gespeicherte Token, Mandant `tid`,
/// keine Positivliste, kein DEBUG.
fn props(t: &Tool, signin: Option<&str>, tid: &str) -> Result<String, String> {
    let w = &t.workdir;
    let (auth, white, tenant) = match signin {
        Some(address) => {
            if !valid_address(address) {
                return Err("Adresse folgt nicht dem Muster".into());
            }
            (
                "davmail.authentication=O365DeviceCode\n".to_string(),
                address.to_string(),
                "organizations".to_string(),
            )
        }
        None => {
            if !valid_tid(tid) && tid != "organizations" {
                return Err("Verzeichnis-ID folgt nicht dem Muster".into());
            }
            (
                "davmail.authenticator=davmail.exchange.auth.O365StoredTokenAuthenticator\n"
                    .to_string(),
                String::new(),
                tid.to_string(),
            )
        }
    };
    Ok(format!(
        "davmail.server=true\n\
         davmail.mode=O365Graph\n\
         {auth}\
         davmail.enableOidc=true\n\
         davmail.imapPort=1143\n\
         davmail.popPort=\n\
         davmail.smtpPort=\n\
         davmail.caldavPort=\n\
         davmail.ldapPort=\n\
         davmail.allowRemote=true\n\
         davmail.bindAddress=\n\
         davmail.enableKeepAlive=false\n\
         davmail.disableUpdateCheck=true\n\
         davmail.imapAlwaysApproxMsgSize=true\n\
         davmail.oauth.persistToken=true\n\
         davmail.oauth.tokenFilePath={w}/oauth.properties\n\
         davmail.userWhiteList={white}\n\
         davmail.oauth.tenantId={tenant}\n\
         davmail.oauth.scope={SCOPE}\n\
         davmail.logFilePath={w}/davmail.log\n\
         davmail.logFileSize=1MB\n\
         log4j.rootLogger=WARN\n\
         log4j.logger.davmail=INFO\n\
         log4j.logger.httpclient.wire=WARN\n\
         log4j.logger.httpclient=WARN\n"
    ))
}

/// Eigene log4j-Einstellung des Anmeldeprozesses: DEBUG nur für `O365Token`.
/// `davmail=DEBUG` ist verboten, andere Logger schreiben sonst Anmeldecodes ins Log.
const LOG4J_SIGNIN: &str = "log4j.rootLogger=WARN, ConsoleAppender\n\
log4j.logger.davmail=INFO\n\
log4j.logger.davmail.exchange.auth.O365Token=DEBUG\n\
log4j.logger.httpclient.wire=WARN\n\
log4j.logger.org.apache.http=WARN\n\
log4j.appender.ConsoleAppender=org.apache.log4j.ConsoleAppender\n\
log4j.appender.ConsoleAppender.layout=org.apache.log4j.PatternLayout\n\
log4j.appender.ConsoleAppender.layout.ConversionPattern=%d{ISO8601} %-5p [%t] %c %x - %m%n\n";

/// Das Skript für `/run`: Einstellungen und Token-Datei auf das tmpfs, DavMail starten, warten,
/// solange `run` besteht, danach Token-Datei löschen. `tokens` ist schon geprüft (`format_token_file`).
pub fn script(
    t: &Tool,
    signin: Option<&str>,
    tid: &str,
    tokens: &str,
    xmx: &str,
) -> Result<String, String> {
    let w = &t.workdir;
    let props = props(t, signin, tid)?;
    let log4j = if signin.is_some() { LOG4J_SIGNIN } else { "" };
    let log4j_opt = if signin.is_some() {
        format!(" -Dlog4j.configuration=file:{w}/log4j.properties")
    } else {
        String::new()
    };
    // Gequotete Heredocs (keine Ersetzung in der Shell); eine Zeile darf nur nicht ihr Ende sein.
    // Die Token-Datei kommt nur aus `format_token_file` und besteht deren Muster noch einmal.
    if props
        .lines()
        .chain(tokens.lines())
        .any(|l| l.trim() == "PZEOF")
    {
        return Err("Wert passt nicht in die Vorlage".into());
    }
    let pairs = parse_token_file(tokens)?;
    if format_token_file(&pairs)? != *tokens && !(pairs.is_empty() && tokens.trim().is_empty()) {
        return Err("Token-Datei passt nicht in die Vorlage".into());
    }
    if !w.starts_with('/')
        || !w
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-".contains(c))
    {
        return Err("Arbeitsverzeichnis ungültig".into());
    }
    let davmail = &t.davmail;
    if !davmail.starts_with('/')
        || !davmail
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-".contains(c))
    {
        return Err("Startbefehl von DavMail ungültig".into());
    }
    if !xmx.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err("Speichergrenze ungültig".into());
    }
    // Nach dem Schreiben ersetzt sich die Hülle durch eine feste Schleife: die
    // Token stehen dann nicht mehr in den Prozessargumenten (`ps`, /proc/*/cmdline).
    let rest = format!(
            "trap \"rm -f {w}/oauth.properties {w}/run\" EXIT; \
             JAVA_OPT_USER=\"-Xmx{xmx}{log4j_opt}\" DAVMAIL_PROPERTIES={w}/davmail.properties {davmail} {w}/davmail.properties -notray > {w}/stdout.log 2>&1 & \
             pid=$!; \
             while [ -f {w}/run ] && kill -0 $pid 2>/dev/null; do sleep 2; done; \
             kill $pid 2>/dev/null; sleep 3; kill -9 $pid 2>/dev/null; \
             rm -f {w}/oauth.properties {w}/run {w}/davmail.log {w}/stdout.log; exit 0"
    );
    Ok(format!(
        "set -u\n\
         umask 077\n\
         trap 'rm -f {w}/oauth.properties {w}/run' EXIT\n\
         rm -f {w}/davmail.log {w}/stdout.log\n\
         cat > {w}/davmail.properties <<'PZEOF'\n{props}PZEOF\n\
         cat > {w}/log4j.properties <<'PZEOF'\n{log4j}PZEOF\n\
         cat > {w}/oauth.properties <<'PZEOF'\n{tokens}PZEOF\n\
         : > {w}/run\n\
         exec /bin/sh -c '{rest}'\n",
    ))
}

impl Tool {
    /// Startet das Skript und blockiert, bis die Hülle endet.
    pub fn run(&self, script: String) -> Result<String, String> {
        let w = &self.workdir;
        let task = json!({
            "cmd": "/bin/sh",
            "args": ["-c", script],
            "cwd": w,
            "env": {"HOME": w},
            "timeout_s": 24.0 * 3600.0,
            "max_output": 1024,
            "list_files": false
        });
        match agent()
            .post(&format!("{}/run", self.runner))
            .timeout(Duration::from_secs(25 * 3600))
            .send_json(task)
        {
            Ok(r) => {
                let v: Value = r.into_json().map_err(|e| e.to_string())?;
                if let Some(e) = v.get("error").and_then(Value::as_str) {
                    return Err(format!(
                        "Runner: {}",
                        e.chars().take(100).collect::<String>()
                    ));
                }
                Ok(format!(
                    "Exit {}",
                    v.get("exit_code")
                        .map(|x| x.to_string())
                        .unwrap_or_default()
                ))
            }
            Err(ureq::Error::Status(409, _)) => Err("Runner belegt".into()),
            Err(e) => Err(format!("Runner: {e}")),
        }
    }

    pub fn busy(&self) -> Result<bool, String> {
        let v: Value = agent()
            .get(&format!("{}/health", self.runner))
            .timeout(Duration::from_secs(10))
            .call()
            .map_err(|e| format!("Runner {} nicht erreichbar: {e}", self.name))?
            .into_json()
            .map_err(|e| e.to_string())?;
        Ok(v.get("busy").and_then(Value::as_bool).unwrap_or(true))
    }

    pub fn wait_idle(&self, max: Duration) -> Result<(), String> {
        let t = Instant::now();
        loop {
            if !self.busy()? {
                return Ok(());
            }
            if t.elapsed() > max {
                return Err(format!("Runner {} wird nicht frei", self.name));
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    }

    fn remove(&self, path: &str) {
        let _ = agent()
            .post(&format!("{}/remove", self.runner))
            .timeout(Duration::from_secs(10))
            .send_json(json!({ "path": path }));
    }

    /// DavMail beenden und warten, bis der Runner frei ist; danach das Arbeitsverzeichnis leeren.
    pub fn stop(&self) -> Result<(), String> {
        self.remove(&format!("{}/run", self.workdir));
        let r = self.wait_idle(Duration::from_secs(60));
        self.remove(&self.workdir);
        r
    }

    /// Eine Datei des Arbeitsverzeichnisses (höchstens 4 MiB). `Ok(None)`, wenn sie fehlt.
    pub fn file(&self, name: &str) -> Result<Option<String>, String> {
        let r = agent()
            .get(&format!("{}/file", self.runner))
            .query("path", &format!("{}/{name}", self.workdir))
            .timeout(Duration::from_secs(10))
            .call();
        let r = match r {
            Ok(r) => r,
            Err(ureq::Error::Status(404, _)) => return Ok(None),
            Err(e) => return Err(format!("{}/{name}: {e}", self.name)),
        };
        let mut s = String::new();
        use std::io::Read;
        r.into_reader()
            .take((4 << 20) + 1)
            .read_to_string(&mut s)
            .map_err(|e| e.to_string())?;
        if s.len() > 4 << 20 {
            // nicht still abschneiden: ein Teil der Datei ist kein Ergebnis
            return Err(format!("{}/{name}: größer als 4 MiB", self.name));
        }
        Ok(Some(s))
    }

    /// Das Log von DavMail. Im Container schreibt DavMail auf die Konsole (`stdout.log`), nicht in
    /// `davmail.log`; gelesen wird genau eine der beiden Dateien, damit keine Zeile doppelt zählt.
    pub fn log(&self) -> String {
        self.log_checked().unwrap_or_default()
    }

    /// Wie `log`, aber ein unlesbares Log (etwa über 4 MiB) ist ein Fehler, kein leeres Log.
    pub fn log_checked(&self) -> Result<String, String> {
        match self.file("stdout.log")? {
            Some(s) if !s.is_empty() => Ok(s),
            _ => Ok(self.file("davmail.log")?.unwrap_or_default()),
        }
    }

    /// Wartet, bis DavMail auf IMAP grüßt. Jeder Gruß zählt (`* OK`, aber auch `* BYE
    /// [NetworkDown]`, wenn Microsoft gerade nicht erreichbar ist): DavMail läuft dann.
    pub fn wait_imap(&self, max: Duration, alive: impl Fn() -> bool) -> bool {
        use std::io::{BufRead, BufReader};
        let t = Instant::now();
        while t.elapsed() < max {
            if !alive() {
                return false;
            }
            let greeted = std::net::ToSocketAddrs::to_socket_addrs(self.imap.as_str())
                .ok()
                .and_then(|mut a| a.next())
                .and_then(|a| std::net::TcpStream::connect_timeout(&a, Duration::from_secs(3)).ok())
                .and_then(|s| {
                    // DavMail grüßt erst nach seiner Netzprüfung; die kann bei langsamem Ausgang dauern
                    s.set_read_timeout(Some(Duration::from_secs(30))).ok()?;
                    let mut line = String::new();
                    BufReader::new(s).read_line(&mut line).ok()?;
                    Some(line.starts_with("* "))
                });
            if greeted == Some(true) {
                return true;
            }
            std::thread::sleep(Duration::from_secs(1));
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool() -> Tool {
        Tool {
            name: "signin",
            runner: "http://x".into(),
            imap: "x:1143".into(),
            workdir: "/work/pz".into(),
            davmail: "/davmail/entrypoint.sh".into(),
        }
    }

    #[test]
    fn davmail_speaks_to_microsoft_only() {
        let tid = "11111111-2222-3333-4444-555555555555";
        for signin in [None, Some("anna@firma.de")] {
            let p = props(&tool(), signin, tid).unwrap();
            // else DavMail asks its project page for a new version at every start
            assert!(p.lines().any(|l| l == "davmail.disableUpdateCheck=true"));
        }
    }

    #[test]
    fn address_pattern() {
        assert!(valid_address("anna.b+x@firma-1.de"));
        assert!(!valid_address("Anna@firma.de"));
        assert!(!valid_address("a@b"));
        assert!(!valid_address("a'b@c.de"));
        assert!(!valid_address("a@c.de\nX=1"));
        assert!(!valid_address("a@@c.de"));
    }

    #[test]
    fn token_file_roundtrip_and_rejects() {
        let f = "#Oauth tokens\n#Thu Dec 04 10:00:00 UTC 2026\nanna@firma.de={AES}QUJDREVGR0hJSktMTU5PUA\\=\\=\n";
        let p = parse_token_file(f).unwrap();
        assert_eq!(
            p,
            vec![(
                "anna@firma.de".to_string(),
                "{AES}QUJDREVGR0hJSktMTU5PUA\\=\\=".to_string()
            )]
        );
        assert!(format_token_file(&p)
            .unwrap()
            .contains("anna@firma.de={AES}"));
        assert!(parse_token_file("anna@firma.de={AES}abc'; rm -rf /\n").is_err());
        assert!(
            parse_token_file("anna@firma.de={AES}QUJD").is_err(),
            "zu kurz"
        );
        assert!(
            format_token_file(&[("x@y.de".into(), "{AES}QUJDREVGR0hJSktMTU5PUA$(id)".into())])
                .is_err()
        );
    }

    #[test]
    fn claims_from_log() {
        let log = "2026-12-04 10:00:01,000 DEBUG [ImapConnection-1] davmail.exchange.auth.O365Token  - Obtained token for scopes: openid profile email https://graph.microsoft.com/Mail.ReadWrite\n\
                   2026-12-04 10:00:01,001 DEBUG [ImapConnection-1] davmail.exchange.auth.O365Token  - Token: {\"tid\":\"AAAAAAAA-1111-2222-3333-444444444444\",\"oid\":\"o-1\",\"preferred_username\":\"Anna@Firma.de\",\"iss\":\"https://login.microsoftonline.com/x/v2.0\"}\n";
        let c = parse_claims(log).unwrap();
        assert_eq!(c.name, "anna@firma.de");
        assert_eq!(c.tid, "aaaaaaaa-1111-2222-3333-444444444444");
        assert!(scopes_ok(&c.scopes, &format!("{SCOPE} email")));
        assert!(!scopes_ok(&["Mail.ReadWrite.Shared".to_string()], SCOPE));
        assert!(!scopes_ok(&["Mail.Send".to_string()], SCOPE));
        let two = format!("{log}{}", log.lines().nth(1).unwrap());
        assert_eq!(parse_claims(&two).unwrap_err(), "pz.claims_count_2");
        // eine Token-Zeile eines anderen Loggers zählt nicht
        assert!(parse_claims("INFO davmail.imap - Token: {\"tid\":\"x\"}").is_err());
        // fremder Logger mit dem Namen nur im Text
        assert!(parse_claims("2026 DEBUG [t] davmail.imap - davmail.exchange.auth.O365Token - Token: {\"tid\":\"t\",\"oid\":\"o\",\"unique_name\":\"a@x.de\"}").is_err());
        // Privatkonten-Verzeichnis
        assert_eq!(parse_claims("DEBUG [t] davmail.exchange.auth.O365Token - Token: {\"tid\":\"9188040d-6c67-4c5b-b112-36a304b66dad\",\"oid\":\"o\",\"unique_name\":\"a@x.de\"}").unwrap_err(), "pz.personal_account");
        // Java-Properties-Fallen im Wert
        assert!(valid_aes("{AES}QUJDREVGR0hJSktMTU5PUA\\=\\="));
        assert!(!valid_aes("{AES}QUJDREVGR0hJSktMTU5PUA\\"));
        assert!(!valid_aes("{AES}QUJDREVGR0hJ\\nSktMTU5PUA"));
        assert!(!valid_aes("{AES}QUJDREVGR0hJSktMTU5PUA="));
    }

    #[test]
    fn unique_name_wins() {
        let log = "DEBUG [t] davmail.exchange.auth.O365Token - Token: {\"tid\":\"t\",\"oid\":\"o\",\"unique_name\":\"a@x.de\",\"preferred_username\":\"b@x.de\"}";
        assert_eq!(parse_claims(log).unwrap().name, "a@x.de");
    }

    #[test]
    fn scripts_only_with_valid_values() {
        let t = tool();
        let s = script(&t, Some("anna@firma.de"), "", "#Oauth tokens\n", "256m").unwrap();
        assert!(s.contains("davmail.userWhiteList=anna@firma.de"));
        assert!(s.contains("davmail.oauth.tenantId=organizations"));
        assert!(s.contains("O365Token=DEBUG"));
        assert!(!s.contains("log4j.logger.davmail=DEBUG"));
        assert!(script(&t, Some("anna@firma.de\ndavmail.x=1"), "", "", "256m").is_err());
        let tid = "aaaaaaaa-1111-2222-3333-444444444444";
        let w = script(
            &t,
            None,
            tid,
            "#Oauth tokens\nanna@firma.de={AES}QUJDREVGR0hJSktMTU5PUA\\=\\=\n",
            "384m",
        )
        .unwrap();
        assert!(w.contains("O365StoredTokenAuthenticator"));
        assert!(w.contains("davmail.userWhiteList=\n"));
        assert!(!w.contains("DEBUG"));
        assert!(script(&t, None, "common", "", "384m").is_err());
        // nach dem Schreiben keine Token mehr in der Befehlszeile der laufenden Hülle
        let tail = w.split("exec /bin/sh -c").nth(1).unwrap();
        assert!(!tail.contains("{AES}"));
        assert_eq!(
            tail.matches('\'').count(),
            2,
            "innere Schleife ohne weitere Hochkommas"
        );
    }
}
