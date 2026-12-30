//! Steuerung des DavMail-Tool-Containers über den i3cm-runner (Port A, HTTP).
//!
//! Der Runner führt eine Aufgabe zur Zeit aus und hat keinen Abbruch-Endpunkt.
//! DavMail läuft deshalb unter einer kleinen Hülle: Sie startet DavMail und
//! wartet, solange die Datei `run` im Arbeitsverzeichnis besteht. Die Drohne
//! beendet DavMail, indem sie `run` über `POST /remove` löscht; die Hülle löscht
//! danach die Token-Datei. Alles liegt auf dem tmpfs des Containers.

use crate::Config;
use std::time::{Duration, Instant};

fn agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(5))
        .build()
}

fn props(cfg: &Config, mailbox: &str) -> String {
    let w = &cfg.workdir;
    // Mandant aus der Domain der Mailbox: schließt private Microsoft-Konten gleicher Adresse aus
    let tenant = mailbox.rsplit('@').next().unwrap_or("common");
    let mut p = format!(
        "davmail.server=true\n\
         davmail.mode=O365Graph\n\
         davmail.authentication=O365DeviceCode\n\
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
         davmail.userWhiteList={mailbox}\n\
         davmail.oauth.tenantId={tenant}\n\
         davmail.logFilePath={w}/davmail.log\n\
         davmail.logFileSize=1MB\n\
         log4j.rootLogger=WARN\n\
         log4j.logger.davmail=INFO\n\
         log4j.logger.httpclient.wire=WARN\n\
         log4j.logger.org.apache.http=WARN\n\
         log4j.logger.org.apache.http.wire=WARN\n"
    );
    // Engste Rechte, mit denen DavMail im Graph-Modus arbeitet (O365Token.java:145):
    // kein Mail.Send, keine Kalender, Kontakte oder Aufgaben. PZ_SCOPE=davmail nimmt DavMails Vorgabe.
    match cfg.scope.as_deref() {
        Some("davmail") => {}
        Some(s) => p.push_str(&format!("davmail.oauth.scope={s}\n")),
        None => p.push_str("davmail.oauth.scope=openid profile offline_access Mail.ReadWrite\n"),
    }
    p
}

/// Startet DavMail und blockiert, bis die Hülle endet. Antwortet eine kurze
/// Beschreibung des Endes (ohne Ausgabe, die Codes oder Konten enthalten kann).
pub fn run_davmail(cfg: &Config, mailbox: &str) -> Result<String, String> {
    let w = &cfg.workdir;
    let script = format!(
        "set -u\n\
         umask 077\n\
         trap 'rm -f {w}/oauth.properties {w}/run' EXIT\n\
         cat > {w}/davmail.properties <<'EOF'\n{props}EOF\n\
         : > {w}/run\n\
         /davmail/entrypoint.sh {w}/davmail.properties -notray > {w}/stdout.log 2>&1 &\n\
         pid=$!\n\
         while [ -f {w}/run ] && kill -0 $pid 2>/dev/null; do sleep 2; done\n\
         kill $pid 2>/dev/null; sleep 3; kill -9 $pid 2>/dev/null\n\
         rm -f {w}/oauth.properties {w}/run\n\
         exit 0\n",
        props = props(cfg, mailbox)
    );
    let task = serde_json::json!({
        "cmd": "/bin/sh",
        "args": ["-c", script],
        "cwd": w,
        "env": {"HOME": w, "DAVMAIL_PROPERTIES": format!("{w}/davmail.properties"), "JAVA_OPT_USER": "-Xmx384m"},
        "timeout_s": 24.0 * 3600.0,
        "max_output": 4096,
        "list_files": false
    });
    let resp = agent()
        .post(&format!("{}/run", cfg.runner))
        .timeout(Duration::from_secs(25 * 3600))
        .send_json(task);
    match resp {
        Ok(r) => {
            let v: serde_json::Value = r.into_json().map_err(|e| e.to_string())?;
            if let Some(e) = v.get("error").and_then(|e| e.as_str()) {
                return Err(format!("Runner: {e}"));
            }
            Ok(format!(
                "Exit {}, Zeitlimit {}",
                v.get("exit_code")
                    .map(|x| x.to_string())
                    .unwrap_or_default(),
                v.get("timed_out")
                    .and_then(|x| x.as_bool())
                    .unwrap_or(false)
            ))
        }
        Err(ureq::Error::Status(409, _)) => Err("Runner belegt".into()),
        Err(e) => Err(format!("Runner: {e}")),
    }
}

pub fn busy(cfg: &Config) -> Result<bool, String> {
    let v: serde_json::Value = agent()
        .get(&format!("{}/health", cfg.runner))
        .timeout(Duration::from_secs(10))
        .call()
        .map_err(|e| format!("Runner nicht erreichbar: {e}"))?
        .into_json()
        .map_err(|e| e.to_string())?;
    Ok(v.get("busy").and_then(|b| b.as_bool()).unwrap_or(true))
}

pub fn wait_idle(cfg: &Config, max: Duration) -> Result<(), String> {
    let t = Instant::now();
    loop {
        if !busy(cfg)? {
            return Ok(());
        }
        if t.elapsed() > max {
            return Err("Runner wird nicht frei".into());
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

fn remove(cfg: &Config, path: &str) {
    let _ = agent()
        .post(&format!("{}/remove", cfg.runner))
        .timeout(Duration::from_secs(10))
        .send_json(serde_json::json!({ "path": path }));
}

/// Beendet einen laufenden DavMail (die Hülle sieht `run` nicht mehr).
pub fn stop(cfg: &Config) {
    remove(cfg, &format!("{}/run", cfg.workdir));
}

/// Löscht das ganze Arbeitsverzeichnis (Token-Datei, Logs, Einstellungen).
pub fn wipe(cfg: &Config) {
    remove(cfg, &cfg.workdir);
}

fn file(cfg: &Config, name: &str) -> Result<String, String> {
    let r = agent()
        .get(&format!("{}/file", cfg.runner))
        .query("path", &format!("{}/{name}", cfg.workdir))
        .timeout(Duration::from_secs(10))
        .call()
        .map_err(|e| format!("{name}: {e}"))?;
    let mut s = String::new();
    use std::io::Read;
    r.into_reader()
        .take(4 << 20)
        .read_to_string(&mut s)
        .map_err(|e| e.to_string())?;
    Ok(s)
}

/// Sucht im DavMail-Log die Gerätecode-Aufforderung (Adresse, Code, Restsekunden) und
/// zählt die verschiedenen Codes. Mehr als ein Code heißt:
/// Jemand anderes hat einen zweiten Anmeldeablauf gestartet; dann bricht die Drohne ab.
/// Gerätecode-Aufforderung: Adresse, Code, Restsekunden.
pub type Prompt = (String, String, Option<u64>);

pub fn read_prompts(cfg: &Config) -> Option<(Option<Prompt>, usize)> {
    let log = file(cfg, "stdout.log")
        .or_else(|_| file(cfg, "davmail.log"))
        .ok()?;
    let mut codes: Vec<String> = Vec::new();
    for l in log.lines() {
        if let Some((_, c, _)) = parse_prompt(l) {
            if !codes.contains(&c) {
                codes.push(c);
            }
        }
    }
    Some((parse_prompt(&log), codes.len()))
}

pub fn parse_prompt(log: &str) -> Option<(String, String, Option<u64>)> {
    for line in log.lines().rev() {
        // „… N seconds remaining, sign in at <uri> with code <code>“
        if let Some(i) = line.find("sign in at ") {
            let rest = &line[i + 11..];
            let mut it = rest.split_whitespace();
            let uri = it.next()?.trim_end_matches(',').to_string();
            if it.next()? != "with" || it.next()? != "code" {
                continue;
            }
            let code = it.next()?.trim_end_matches(['.', ',']).to_string();
            let secs = line.find(" seconds remaining").and_then(|j| {
                line[..j]
                    .rsplit(|c: char| !c.is_ascii_digit())
                    .next()?
                    .parse()
                    .ok()
            });
            if ok(&uri, &code) {
                return Some((uri, code, secs));
            }
        }
        // erste Meldung von Microsoft: „… open the page <uri> and enter the code <code> …“
        if let Some(i) = line.find("open the page ") {
            let rest = &line[i + 14..];
            let mut it = rest.split_whitespace();
            let uri = it.next()?.to_string();
            let tail: Vec<&str> = it.collect();
            if let Some(k) = tail.windows(2).position(|w| w == ["the", "code"]) {
                let code = tail.get(k + 2)?.trim_end_matches(['.', ',']).to_string();
                let secs = line
                    .find("expires in ")
                    .and_then(|j| line[j + 11..].split_whitespace().next()?.parse().ok());
                if ok(&uri, &code) {
                    return Some((uri, code, secs));
                }
            }
        }
    }
    None
}

/// Nur Adressen von Microsoft und schlichte Codes werden je angezeigt.
fn ok(uri: &str, code: &str) -> bool {
    let allowed = [
        "https://microsoft.com/devicelogin",
        "https://login.microsoft.com/device",
        "https://www.microsoft.com/link",
    ];
    allowed.iter().any(|a| uri.trim_end_matches('/') == *a)
        && (4..=16).contains(&code.len())
        && code.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// Kontonamen in der Token-Datei. Die Werte (verschlüsselte Token) werden verworfen.
pub fn token_accounts(cfg: &Config) -> Result<Vec<String>, String> {
    let s = file(cfg, "oauth.properties")?;
    let mut keys = Vec::new();
    for line in s.lines() {
        let l = line.trim_start();
        if l.is_empty() || l.starts_with('#') || l.starts_with('!') {
            continue;
        }
        let mut key = String::new();
        let mut esc = false;
        for c in l.chars() {
            if esc {
                key.push(c);
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else if c == '=' || c == ':' {
                break;
            } else {
                key.push(c);
            }
        }
        keys.push(key.trim().to_lowercase());
    }
    Ok(keys)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_pending_line() {
        let log = "x\n2026-12-04 INFO Device code authorization pending, 840 seconds remaining, sign in at https://microsoft.com/devicelogin with code ABCD1234\n";
        let (u, c, s) = parse_prompt(log).unwrap();
        assert_eq!(u, "https://microsoft.com/devicelogin");
        assert_eq!(c, "ABCD1234");
        assert_eq!(s, Some(840));
    }

    #[test]
    fn prompt_first_message() {
        let log = "INFO Waiting for device code authorization. To sign in, use a web browser to open the page https://microsoft.com/devicelogin and enter the code XY12ZZ34 to authenticate. Code expires in 900 seconds, checking every 5 seconds";
        let (u, c, s) = parse_prompt(log).unwrap();
        assert_eq!(u, "https://microsoft.com/devicelogin");
        assert_eq!(c, "XY12ZZ34");
        assert_eq!(s, Some(900));
    }

    #[test]
    fn prompt_foreign_uri_ignored() {
        let log = "sign in at https://evil.example/devicelogin with code ABCD1234";
        assert!(parse_prompt(log).is_none());
    }
}
