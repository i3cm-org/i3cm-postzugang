//! i3cm-postzugang: Postzugangs-Drohne für Microsoft 365 mit DavMail als Tool.
//!
//! Betriebsart `tenant` (Vorgabe): Verbindungen, Anmeldungen per Gerätecode, Holen und Ablage
//! über die Module `postzugang` und `mail` im Kern. Die ältere Betriebsart `lan` (`PZ_MODE=lan`)
//! zeigt eine einfache Seite ohne Anmeldung, nur unter der eigenen Adresse `PZ_LISTEN`; sie gehört
//! nicht in den Betrieb.
//!
//! Geheimnisse: Das lokale IMAP-Passwort entsteht zufällig und liegt nur im Speicher
//! dieses Prozesses. DavMail verschlüsselt das Refresh-Token damit und legt es auf das
//! tmpfs seines Containers. Die Drohne liest aus der Token-Datei nur die Schlüssel
//! (Kontonamen), nie die Werte weiter, und schreibt keine Token in Logs oder Seiten.

mod deposit;
mod fetch;
mod gate;
mod imap;
mod page;
mod runner;
mod store;
mod tenant;
#[cfg(feature = "testkit")]
mod testkit;
mod tool;

use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, serde::Serialize)]
#[serde(tag = "state")]
pub enum Status {
    Getrennt,
    Startet {
        mailbox: String,
        seit: u64,
    },
    Anmeldung {
        mailbox: String,
        uri: String,
        code: String,
        bis: u64,
    },
    Pruefung {
        mailbox: String,
    },
    Verbunden {
        mailbox: String,
        seit: u64,
        ordner: Vec<imap::Folder>,
        posteingang: u64,
        geprueft: u64,
    },
    Fehler {
        mailbox: String,
        text: String,
        at: u64,
    },
}

pub struct Shared {
    pub status: Status,
    /// lokales Passwort der aktuellen Verbindung; nie ausgeben
    pub password: Option<String>,
    /// erhöht sich mit jedem Verbinden und Trennen; ältere Threads hören damit auf
    pub generation: u64,
}

pub struct Config {
    pub listen: String,
    pub runner: String,
    pub imap: String,
    pub scope: Option<String>,
    pub workdir: String,
    pub mailbox_hint: Option<String>,
    /// zufälliger Formularwert je Prozess (gegen Formulare fremder Seiten)
    pub form_token: String,
}

pub type State = Arc<Mutex<Shared>>;

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn env(k: &str, d: &str) -> String {
    std::env::var(k).unwrap_or_else(|_| d.to_string())
}

fn random_password() -> String {
    random_hex(24)
}

/// `n` Zufallsbytes als Hex.
pub fn random_hex(n: usize) -> String {
    use std::io::Read;
    let mut b = vec![0u8; n];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut b))
        .expect("/dev/urandom");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// Jahr, Monat, Tag aus Tagen seit 1970 (Howard Hinnant, civil_from_days).
fn civil(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

fn parts(t: u64) -> (i64, u32, u32, u64, u64, u64) {
    let (y, m, d) = civil((t / 86400) as i64);
    (y, m, d, t % 86400 / 3600, t % 3600 / 60, t % 60)
}

/// `2026-12-04T10:00:00Z`
pub fn rfc3339(t: u64) -> String {
    let (y, m, d, h, mi, s) = parts(t);
    format!("{y:04}-{m:02}-{d:02}T{h:02}:{mi:02}:{s:02}Z")
}

/// `04.12.2026 10:00` (UTC), für Texte an Personen
pub fn page_time(t: u64) -> String {
    let (y, m, d, h, mi, _) = parts(t);
    format!("{d:02}.{m:02}.{y:04} {h:02}:{mi:02}")
}

/// `Fri, 04 Dec 2026 10:00:00 +0000`
pub fn rfc2822(t: u64) -> String {
    let (y, m, d, h, mi, s) = parts(t);
    let wd = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][((t / 86400) % 7) as usize];
    let mo = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ][(m - 1) as usize];
    format!("{wd}, {d:02} {mo} {y:04} {h:02}:{mi:02}:{s:02} +0000")
}

pub fn valid_mailbox(s: &str) -> bool {
    let s = s.trim();
    s.len() <= 254
        && s.matches('@').count() == 1
        && !s.starts_with('@')
        && !s.ends_with('@')
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "@.-_+".contains(c))
}

fn set(state: &State, gen: u64, st: Status) -> bool {
    let mut g = state.lock().unwrap();
    if g.generation != gen {
        return false;
    }
    g.status = st;
    true
}

/// Startet DavMail im Tool-Container und meldet die Mailbox per Gerätecode an.
pub fn connect(cfg: Arc<Config>, state: State, mailbox: String) {
    let mailbox = mailbox.trim().to_lowercase();
    let password = random_password();
    let gen = {
        let mut g = state.lock().unwrap();
        g.generation += 1;
        g.password = Some(password.clone());
        g.status = Status::Startet {
            mailbox: mailbox.clone(),
            seit: now(),
        };
        g.generation
    };
    // alten DavMail-Lauf beenden, falls einer läuft
    runner::stop(&cfg);
    let r = runner::wait_idle(&cfg, Duration::from_secs(60));
    if let Err(e) = r {
        fail(&cfg, &state, gen, &mailbox, e);
        return;
    }

    // 1. DavMail als Aufgabe des Runners (blockiert, bis gestoppt)
    {
        let cfg = cfg.clone();
        let state = state.clone();
        let mailbox = mailbox.clone();
        thread::spawn(move || {
            if state.lock().unwrap().generation != gen {
                return; // inzwischen getrennt: nicht mehr starten
            }
            let res = runner::run_davmail(&cfg, &mailbox);
            let mut g = state.lock().unwrap();
            if g.generation == gen && !matches!(g.status, Status::Getrennt) {
                g.status = Status::Fehler {
                    mailbox,
                    text: format!("DavMail beendet: {}", res.unwrap_or_else(|e| e)),
                    at: now(),
                };
                g.password = None;
            }
        });
    }

    // 2. auf den IMAP-Port warten
    let mut ready = false;
    for _ in 0..90 {
        if state.lock().unwrap().generation != gen {
            return;
        }
        // Der Docker-Proxy nimmt Verbindungen schon an, bevor DavMail lauscht:
        // bereit ist erst, wer den IMAP-Gruß „* OK“ schickt.
        if let Ok(s) = imap::Session::connect(&cfg.imap, Duration::from_secs(3)) {
            drop(s);
            ready = true;
            break;
        }
        thread::sleep(Duration::from_secs(1));
    }
    if !ready {
        fail(
            &cfg,
            &state,
            gen,
            &mailbox,
            "DavMail-IMAP nicht erreichbar".into(),
        );
        return;
    }

    // 3. Aufforderung aus dem Log lesen, solange die Anmeldung läuft
    {
        let cfg = cfg.clone();
        let state = state.clone();
        let mailbox = mailbox.clone();
        thread::spawn(move || {
            let started = now();
            loop {
                thread::sleep(Duration::from_secs(2));
                {
                    let g = state.lock().unwrap();
                    if g.generation != gen
                        || !matches!(g.status, Status::Startet { .. } | Status::Anmeldung { .. })
                    {
                        return;
                    }
                }
                if now() > started + 20 * 60 {
                    return;
                }
                if let Some((prompt, n)) = runner::read_prompts(&cfg) {
                    if n > 1 {
                        // zweiter Anmeldeablauf (fremder LOGIN): sofort abbrechen
                        fail(&cfg, &state, gen, &mailbox, "Ein zweiter Anmeldeablauf wurde erkannt; aus Vorsicht abgebrochen. Bitte neu verbinden.".into());
                        return;
                    }
                    let Some((uri, code, secs)) = prompt else {
                        continue;
                    };
                    let mut g = state.lock().unwrap();
                    if g.generation != gen {
                        return;
                    }
                    if let Status::Startet { .. } = g.status {
                        g.status = Status::Anmeldung {
                            mailbox: mailbox.clone(),
                            uri,
                            code,
                            bis: now() + secs.unwrap_or(900),
                        };
                    }
                }
            }
        });
    }

    // 4. LOGIN; blockiert, bis der Benutzer sich angemeldet hat
    let res = (|| -> Result<(Vec<imap::Folder>, u64), String> {
        let mut s = imap::Session::connect(&cfg.imap, Duration::from_secs(20 * 60))?;
        s.login(&mailbox, &password)?;
        set(
            &state,
            gen,
            Status::Pruefung {
                mailbox: mailbox.clone(),
            },
        );
        // Bindung: Das Token muss unter genau dieser Mailbox liegen (Kontoname aus dem ID-Token)
        match runner::token_accounts(&cfg) {
            Ok(keys) if keys.iter().all(|k| k == &mailbox) && !keys.is_empty() => {}
            Ok(keys) => {
                s.logout();
                return Err(format!(
                    "Angemeldet wurde ein anderes Konto ({} Eintrag/Einträge, erwartet {mailbox}); Verbindung verworfen",
                    keys.len()
                ));
            }
            Err(e) => {
                s.logout();
                return Err(e);
            }
        }
        let folders = s.list()?;
        let inbox = s.examine_count("INBOX")?;
        s.logout();
        Ok((folders, inbox))
    })();
    match res {
        Ok((ordner, posteingang)) => {
            set(
                &state,
                gen,
                Status::Verbunden {
                    mailbox,
                    seit: now(),
                    ordner,
                    posteingang,
                    geprueft: now(),
                },
            );
        }
        Err(e) => fail(&cfg, &state, gen, &mailbox, e),
    }
}

/// Fehler der laufenden Verbindung: DavMail beenden, Token-Datei löschen, Passwort vergessen,
/// Fehler anzeigen. Gilt nur, solange niemand inzwischen neu verbunden oder getrennt hat.
fn fail(cfg: &Config, state: &State, gen: u64, mailbox: &str, text: String) {
    {
        let mut g = state.lock().unwrap();
        if g.generation != gen {
            return;
        }
        g.generation += 1;
        g.password = None;
        g.status = Status::Fehler {
            mailbox: mailbox.to_string(),
            text,
            at: now(),
        };
    }
    runner::stop(cfg);
    let _ = runner::wait_idle(cfg, Duration::from_secs(30));
    runner::wipe(cfg);
}

/// Erneut nur lesend prüfen (Ordner, Anzahl im Posteingang).
pub fn recheck(cfg: Arc<Config>, state: State) {
    let (gen, mailbox, password, seit) = {
        let g = state.lock().unwrap();
        match (&g.status, &g.password) {
            (Status::Verbunden { mailbox, seit, .. }, Some(p)) => {
                (g.generation, mailbox.clone(), p.clone(), *seit)
            }
            _ => return,
        }
    };
    let res = (|| -> Result<(Vec<imap::Folder>, u64), String> {
        let mut s = imap::Session::connect(&cfg.imap, Duration::from_secs(20 * 60))?;
        s.login(&mailbox, &password)?;
        let f = s.list()?;
        let n = s.examine_count("INBOX")?;
        s.logout();
        Ok((f, n))
    })();
    match res {
        Ok((ordner, posteingang)) => {
            set(
                &state,
                gen,
                Status::Verbunden {
                    mailbox,
                    seit,
                    ordner,
                    posteingang,
                    geprueft: now(),
                },
            );
        }
        Err(e) => {
            set(
                &state,
                gen,
                Status::Fehler {
                    mailbox,
                    text: e,
                    at: now(),
                },
            );
        }
    }
}

/// Trennen: DavMail beenden (Token im Speicher weg), Token-Datei löschen, Passwort vergessen.
pub fn disconnect(cfg: &Config, state: &State) {
    {
        let mut g = state.lock().unwrap();
        g.generation += 1;
        g.password = None;
        g.status = Status::Getrennt;
    }
    runner::stop(cfg);
    let _ = runner::wait_idle(cfg, Duration::from_secs(30));
    runner::wipe(cfg);
}

/// Vorgabe: eine Drohne je Mandant mit den Werkzeugen `signin` und `work`, ohne Seite.
fn tenant_from_env() -> tenant::Tenant {
    let die = |m: &str| -> ! {
        eprintln!("i3cm-postzugang: {m}");
        std::process::exit(2)
    };
    let k =
        deposit::Kern::from_env().unwrap_or_else(|| die("PZ_KERN und PZ_KERN_TOKEN_FILE fehlen"));
    let read = |var: &str| {
        std::env::var(var)
            .ok()
            .filter(|p| !p.is_empty())
            .map(|p| std::fs::read(&p).unwrap_or_else(|e| die(&format!("{var}: {e}"))))
    };
    let secret = read("PZ_SECRET_FILE").unwrap_or_else(|| die("PZ_SECRET_FILE fehlt"));
    let old = read("PZ_SECRET_OLD_FILE");
    let store = store::Store::open_with(
        &env("PZ_STORE", "/data/pz-store"),
        &secret,
        old.as_deref(),
        env("PZ_STORE_NEW", "") == "1",
    )
    .unwrap_or_else(|e| die(&e));
    let davmail = env("PZ_DAVMAIL", "/davmail/entrypoint.sh");
    let tool = |name: &'static str, runner: &str, imap: &str| tool::Tool {
        name,
        runner: env(runner, ""),
        imap: env(imap, ""),
        workdir: env("PZ_WORKDIR", "/work/pz"),
        davmail: davmail.clone(),
    };
    let signin = tool("signin", "PZ_SIGNIN_RUNNER", "PZ_SIGNIN_IMAP");
    let work = tool("work", "PZ_WORK_RUNNER", "PZ_WORK_IMAP");
    if signin.runner.is_empty()
        || work.runner.is_empty()
        || signin.imap.is_empty()
        || work.imap.is_empty()
    {
        die("PZ_SIGNIN_RUNNER, PZ_SIGNIN_IMAP, PZ_WORK_RUNNER und PZ_WORK_IMAP setzen");
    }
    // Leerlauf: Vorgabe 20 Minuten, 0 = nie, höchstens PZ_IDLE_MAX (Vorgabe 240)
    let max: u64 = env("PZ_IDLE_MAX", "240").parse().unwrap_or(240);
    let idle: u64 = env("PZ_IDLE_MINUTES", "20").parse().unwrap_or(20);
    let idle = (idle > 0).then(|| Duration::from_secs(idle.min(max) * 60));
    let deposit = gate::deposit_setting(&env("PZ_DEPOSIT", "")).unwrap_or_else(|e| die(&e));
    let name = k
        .get("/v1/me")
        .ok()
        .and_then(|v| {
            v.get("_tenant")
                .and_then(|t| t.get("name"))
                .and_then(|n| n.as_str())
                .map(String::from)
        })
        .unwrap_or_default();
    tenant::Tenant::new(k, signin, work, store, idle, name, deposit)
}

/// SIGTERM/SIGINT: die Schleife holt zurück, hält die Werkzeuge an und endet.
pub static STOP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

extern "C" fn on_signal(_: libc::c_int) {
    STOP.store(true, std::sync::atomic::Ordering::SeqCst);
}

fn main_tenant() {
    unsafe {
        libc::signal(libc::SIGTERM, on_signal as *const () as libc::sighandler_t);
        libc::signal(libc::SIGINT, on_signal as *const () as libc::sighandler_t);
    }
    let t = tenant_from_env();
    let poll = Duration::from_secs(env("PZ_POLL", "15").parse().unwrap_or(15));
    let kit = if cfg!(feature = "testkit") {
        " (TESTBAUSATZ, nicht für den Betrieb)"
    } else {
        ""
    };
    eprintln!(
        "i3cm-postzugang {}{kit}, Mandant {}",
        env!("CARGO_PKG_VERSION"),
        tenant::clean_name(&t.tenant_name)
    );
    if !t.deposit {
        eprintln!("i3cm-postzugang: PZ_DEPOSIT=off, no drafts are deposited");
    }
    Arc::new(t).run(poll);
}

fn main() {
    #[cfg(feature = "testkit")]
    if std::env::args().nth(1).as_deref() == Some("testkit") {
        return testkit::main(tenant_from_env(), std::env::args().skip(2).collect());
    }
    if env("PZ_MODE", "tenant") != "lan" {
        return main_tenant();
    }
    let cfg = Arc::new(Config {
        listen: env("PZ_LISTEN", "127.0.0.1:18760"),
        runner: env("PZ_RUNNER", "http://127.0.0.1:18761"),
        imap: env("PZ_IMAP", "127.0.0.1:18763"),
        scope: std::env::var("PZ_SCOPE").ok().filter(|s| !s.is_empty()),
        workdir: env("PZ_WORKDIR", "/work/pz"),
        mailbox_hint: std::env::var("PZ_MAILBOX")
            .ok()
            .filter(|s| valid_mailbox(s)),
        form_token: random_password(),
    });
    let state: State = Arc::new(Mutex::new(Shared {
        status: Status::Getrennt,
        password: None,
        generation: 0,
    }));
    // Start mit sauberem Container: alter Lauf aus, Arbeitsverzeichnis leer
    runner::stop(&cfg);
    let _ = runner::wait_idle(&cfg, Duration::from_secs(30));
    runner::wipe(&cfg);
    eprintln!(
        "i3cm-postzugang {} hört auf {}",
        env!("CARGO_PKG_VERSION"),
        cfg.listen
    );
    {
        let (c, s) = (cfg.clone(), state.clone());
        thread::spawn(move || deposit::run(c, s));
    }
    page::serve(cfg, state);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mailbox_check() {
        assert!(valid_mailbox("anna@example.com"));
        assert!(!valid_mailbox("a@b@c"));
        assert!(!valid_mailbox("x\" y@z"));
        assert!(!valid_mailbox("@x"));
    }

    #[test]
    fn times() {
        assert_eq!(rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(rfc3339(1796378400), "2026-12-04T10:00:00Z");
        assert_eq!(rfc2822(1796378400), "Fri, 04 Dec 2026 10:00:00 +0000");
        assert_eq!(page_time(1796378400), "04.12.2026 10:00");
        assert_eq!(
            tenant::parse_rfc3339(&rfc3339(1796378400)),
            Some(1796378400)
        );
    }
}
