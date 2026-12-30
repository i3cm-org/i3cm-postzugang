//! Testbausatz (nur mit `--features testkit`, nie im Betrieb): Einzelschritte der Drohne in einer
//! Testumgebung, ohne Microsoft. Gibt keine Token und keine Passwörter aus.
//!
//! - `inject CONN GENERATION ADDRESS OWNER TID`: Eintrag mit wertlosem `{AES}`-Wert
//! - `list`: Einträge ohne Token
//! - `probe CONN`: einspielen (erzwungen), anmelden, Fehler einordnen, zurückholen
//! - `reconcile`, `forget`: ein Abgleich, ein Trennlauf
//! - `stop`: Arbeitsprozess anhalten (mit Rückholen); `remove CONN`: Eintrag entfernen
//! - `fetch MAILBOX CONN [SINCE]`: ein Durchgang des Holens aus einem Testpostfach
//!   (`imap-password`, Zugang aus der Umgebung) in das `mail:Mailbox` MAILBOX

use crate::store::Entry;
use crate::tenant::Tenant;
use base64::Engine;

pub fn main(t: Tenant, args: Vec<String>) {
    let a = |i: usize| args.get(i).cloned().unwrap_or_default();
    let mut log = Vec::new();
    match a(0).as_str() {
        "inject" => {
            let fake = base64::engine::general_purpose::STANDARD
                .encode(crate::random_hex(48).as_bytes())
                .replace('=', "\\=");
            let e = Entry {
                connection: a(1),
                generation: a(2).parse().expect("generation"),
                address: a(3),
                oid: "test-oid".into(),
                tid: a(5),
                aes: format!("{{AES}}{fake}"),
                created: crate::now(),
                confirmed: true,
                owner: a(4),
                missing_since: None,
                mailbox: std::env::var("PZ_TEST_MAILBOX").ok(),
            };
            let mut st = t.store.lock().unwrap();
            st.put(e).expect("Adresse frei");
            st.save().expect("Ablage");
            println!("eingetragen");
        }
        "list" => {
            for e in &t.store.lock().unwrap().entries {
                println!(
                    "{} gen={} {} owner={} confirmed={} missing={:?}",
                    e.connection, e.generation, e.address, e.owner, e.confirmed, e.missing_since
                );
            }
        }
        "probe" => {
            let e = t
                .store
                .lock()
                .unwrap()
                .get(&a(1))
                .cloned()
                .expect("kein Eintrag");
            let mut w = t.w.lock().unwrap();
            let started = std::time::Instant::now();
            match t.ensure(&mut w, &e.connection, e.generation, true) {
                Ok(()) => println!("eingespielt nach {} s", started.elapsed().as_secs()),
                Err(r) => println!("einspielen: {}", refusal(&r)),
            }
            match t.login_work(&mut w, &e) {
                Ok(s) => {
                    println!("ANMELDUNG GELUNGEN (unerwartet)");
                    s.logout();
                }
                Err(r) => println!("anmelden: {}", refusal(&r)),
            }
            match t.fetch_back(&mut w) {
                Ok(()) => println!("zurückgeholt"),
                Err(e) => println!("zurückholen: {e}"),
            }
        }
        "remove" => {
            let mut st = t.store.lock().unwrap();
            let r = st.remove(&a(1));
            st.save().expect("Ablage");
            println!("{}", if r { "entfernt" } else { "nicht vorhanden" });
        }
        "start" => {
            let mut w = t.w.lock().unwrap();
            let t0 = std::time::Instant::now();
            println!(
                "{:?} nach {} s",
                t.start_work(&mut w),
                t0.elapsed().as_secs()
            );
        }
        "script" => {
            // nur mit einem Dummy-Eintrag, nie mit Einträgen der Ablage
            let tokens = crate::tool::format_token_file(&[(
                "dummy@test.invalid".into(),
                "{AES}RFVNTVlEVU1NWURVTU1Z".into(),
            )])
            .unwrap();
            print!(
                "{}",
                crate::tool::script(
                    &t.work,
                    None,
                    "11111111-2222-3333-4444-555555555555",
                    &tokens,
                    "384m"
                )
                .unwrap()
            );
        }
        "stop" => {
            let mut w = t.w.lock().unwrap();
            println!("{:?}", t.stop_work(&mut w, true));
        }
        "fetch" => {
            let mb = a(1);
            let mut target = t.k.attributes(&mb, "mail:Mailbox").expect("Postfach");
            target["access"] = serde_json::json!("imap-password");
            let opened = crate::deposit::open_password(&target)
                .unwrap_or_else(|r| panic!("öffnen: {}", refusal(&r)));
            let mut sess = opened.sess;
            let path = t.store.lock().unwrap().import_state_path(&a(2));
            let mut st = crate::fetch::State::load(&path).expect("Stand");
            let lim = crate::fetch::Limits {
                messages: 50,
                bytes: 64 << 20,
                deadline: std::time::Instant::now() + std::time::Duration::from_secs(60),
            };
            let since = Some(a(3)).filter(|x| !x.is_empty());
            let mut save = |s: &crate::fetch::State| s.save(&path);
            let p = crate::fetch::pass(
                &mut sess,
                &t.k,
                &a(2),
                &mb,
                target["account"].as_str().unwrap_or_default(),
                since.as_deref(),
                &mut st,
                &lim,
                crate::now(),
                &|| false,
                &mut save,
                &mut |l| println!("log: {l}"),
            );
            sess.logout();
            println!("neu={} schon_da={} uebersprungen={} spaeter={} komplett={} stop={:?} infra={:?} offen={}", p.imported, p.duplicates, p.skipped, p.retried, p.complete, p.stop, p.infra, st.open_retries());
        }
        "reconcile" => println!("{:?}", t.reconcile(&mut log)),
        "forget" => t.forget_pending(false, &mut log),
        x => println!("unbekannt: {x}"),
    }
    for l in log {
        println!("log: {l}");
    }
}

fn refusal(r: &crate::deposit::Refusal) -> String {
    match r {
        crate::deposit::Refusal::Retry(c, code) => format!("retry {c}/{code}"),
        crate::deposit::Refusal::Fail(c, code) => format!("failed {c}/{code}"),
    }
}
