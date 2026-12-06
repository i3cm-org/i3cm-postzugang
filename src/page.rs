//! Einfache Seite im LAN (Ausweichweg nach Bauauftrag): Status, Gerätecode,
//! „Mit Microsoft verbinden“, „Neu prüfen“, „Trennen“. Keine Zugangsdaten auf
//! der Seite außer Adresse und Code der Microsoft-Anmeldung.

use crate::{connect, disconnect, now, recheck, valid_mailbox, Config, State, Status};
use std::io::Read;
use std::sync::Arc;
use std::thread;
use tiny_http::{Header, Method, Request, Response, Server};

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}

fn ts(t: u64) -> String {
    // UTC, ohne Abhängigkeit
    let s = t % 86400;
    let days = (t / 86400) as i64;
    let (y, m, d) = civil(days);
    format!(
        "{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02} UTC",
        s / 3600,
        (s / 60) % 60,
        s % 60
    )
}

fn civil(z: i64) -> (i64, u32, u32) {
    let z = z + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

fn render(cfg: &Config, st: &Status) -> String {
    let refresh = matches!(
        st,
        Status::Startet { .. } | Status::Anmeldung { .. } | Status::Pruefung { .. }
    );
    let tok = format!(
        "<input type=\"hidden\" name=\"t\" value=\"{}\">",
        esc(&cfg.form_token)
    );
    let mut b = String::new();
    b.push_str("<!DOCTYPE html><html lang=\"de\"><head><meta charset=\"utf-8\">");
    b.push_str("<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">");
    if refresh {
        b.push_str("<meta http-equiv=\"refresh\" content=\"3\">");
    }
    b.push_str("<title>i3cm Postzugang</title><style>body{font-family:system-ui,sans-serif;max-width:42rem;margin:2rem auto;padding:0 1rem;color:#222}\
        .code{font-size:2.2rem;letter-spacing:.2rem;font-family:monospace;background:#f3f3f3;padding:.4rem .8rem;display:inline-block}\
        .ok{color:#176b2c}.err{color:#a11}.muted{color:#666;font-size:.9rem}button{font-size:1rem;padding:.4rem .9rem}\
        input{font-size:1rem;padding:.35rem;width:20rem}table{border-collapse:collapse}td{padding:.15rem .6rem;border-bottom:1px solid #eee}\
        .drafts{font-weight:bold}</style></head><body>");
    b.push_str("<h1>Postzugang – Microsoft 365</h1><p class=\"muted\">Testinstanz: DavMail als Tool, Anmeldung bei Microsoft per Gerätecode. Bei i3cm wird kein Passwort eingegeben.</p>");
    match st {
        Status::Getrennt => {
            let hint = cfg.mailbox_hint.clone().unwrap_or_default();
            b.push_str("<p>Status: <b>nicht verbunden</b></p>");
            b.push_str(&format!(
                "<form method=\"post\" action=\"/verbinden\">{tok}<p><label>Ihr Microsoft-365-Anmeldename (UPN, meist die Mail-Adresse)<br>\
                 <input name=\"mailbox\" type=\"email\" required value=\"{}\" autocomplete=\"email\"></label></p>\
                 <p><button>Mit Microsoft verbinden</button></p></form>",
                esc(&hint)
            ));
        }
        Status::Startet { mailbox, .. } => {
            b.push_str(&format!("<p>Status: <b>DavMail startet</b> für {} …</p><p class=\"muted\">Die Seite lädt sich selbst neu.</p>", esc(mailbox)));
        }
        Status::Anmeldung {
            mailbox,
            uri,
            code,
            bis,
        } => {
            let rest = bis.saturating_sub(now());
            b.push_str(&format!(
                "<p>Status: <b>wartet auf Ihre Anmeldung</b> für {}</p>\
                 <ol><li>Öffnen Sie <a href=\"{u}\" target=\"_blank\" rel=\"noopener noreferrer\">{u}</a> (Seite von Microsoft).</li>\
                 <li>Geben Sie diesen Code ein:<br><span class=\"code\">{}</span></li>\
                 <li>Melden Sie sich mit <b>{}</b> an und bestätigen Sie den zweiten Faktor bei Microsoft.</li>\
                 <li>Microsoft fragt nach der Zustimmung für die App <b>„DavMail“</b>.</li></ol>\
                 <p class=\"muted\">Der Code gilt noch etwa {} Minuten. Geben Sie ihn niemandem weiter.</p>",
                esc(mailbox),
                esc(code),
                esc(mailbox),
                rest / 60 + 1,
                u = esc(uri)
            ));
            b.push_str(
                "<form method=\"post\" action=\"/trennen\">{tok}<button>Abbrechen</button></form>",
            );
        }
        Status::Pruefung { mailbox } => {
            b.push_str(&format!(
                "<p>Status: <b>angemeldet, prüfe lesend</b> {} …</p>",
                esc(mailbox)
            ));
        }
        Status::Verbunden {
            mailbox,
            seit,
            ordner,
            posteingang,
            geprueft,
        } => {
            b.push_str(&format!(
                "<p class=\"ok\">Status: <b>verbunden</b> mit {}</p>\
                 <p>Verbunden seit {} · zuletzt geprüft {}<br>Posteingang: <b>{}</b> Nachrichten</p>",
                esc(mailbox),
                ts(*seit),
                ts(*geprueft),
                posteingang
            ));
            let drafts: Vec<_> = ordner
                .iter()
                .filter(|f| f.attrs.iter().any(|a| a.eq_ignore_ascii_case("\\Drafts")))
                .collect();
            b.push_str(&match drafts.first() {
                Some(f) => format!("<p>Entwurfsordner (SPECIAL-USE <code>\\Drafts</code>): <b>{}</b></p>", esc(&f.name)),
                None => "<p class=\"err\">Kein Ordner mit SPECIAL-USE <code>\\Drafts</code> gemeldet.</p>".into(),
            });
            b.push_str(&format!(
                "<details><summary>Ordnerliste ({})</summary><table>",
                ordner.len()
            ));
            for f in ordner {
                let d = f.attrs.iter().any(|a| a.eq_ignore_ascii_case("\\Drafts"));
                b.push_str(&format!(
                    "<tr><td{}>{}</td><td class=\"muted\">{}</td></tr>",
                    if d { " class=\"drafts\"" } else { "" },
                    esc(&f.name),
                    esc(&f.attrs.join(" "))
                ));
            }
            b.push_str("</table></details>");
            b.push_str("<p class=\"muted\">Nur lesend geprüft (LIST, EXAMINE). Es wird nichts importiert und nichts ins Postfach geschrieben.</p>");
            b.push_str("<form method=\"post\" action=\"/pruefen\" style=\"display:inline\">{tok}<button>Neu prüfen</button></form> ");
            b.push_str("<form method=\"post\" action=\"/trennen\" style=\"display:inline\">{tok}<button>Trennen</button></form>");
            b.push_str("<p class=\"muted\">Trennen beendet DavMail und löscht das Token im Container. Die Zustimmung für „DavMail“ entziehen Sie zusätzlich bei Microsoft unter <a href=\"https://myapps.microsoft.com\" target=\"_blank\" rel=\"noopener noreferrer\">myapps.microsoft.com</a>.</p>");
        }
        Status::Fehler { mailbox, text, at } => {
            b.push_str(&format!(
                "<p class=\"err\">Status: <b>Fehler</b>{} ({})</p><pre style=\"white-space:pre-wrap\">{}</pre>",
                if mailbox.is_empty() { String::new() } else { format!(" bei {}", esc(mailbox)) },
                ts(*at),
                esc(text)
            ));
            b.push_str("<form method=\"post\" action=\"/trennen\">{tok}<button>Zurücksetzen</button></form>");
        }
    }
    b.push_str("</body></html>");
    b.replace("{tok}", &tok)
}

fn html(s: String) -> Response<std::io::Cursor<Vec<u8>>> {
    Response::from_string(s)
        .with_header(Header::from_bytes("Content-Type", "text/html; charset=utf-8").unwrap())
        .with_header(Header::from_bytes("Cache-Control", "no-store").unwrap())
        .with_header(Header::from_bytes("X-Frame-Options", "DENY").unwrap())
        .with_header(Header::from_bytes("Referrer-Policy", "same-origin").unwrap())
        .with_header(
            Header::from_bytes(
                "Content-Security-Policy",
                "default-src 'none'; style-src 'unsafe-inline'; form-action 'self'",
            )
            .unwrap(),
        )
}

fn redirect() -> Response<std::io::Empty> {
    Response::empty(303).with_header(Header::from_bytes("Location", "/").unwrap())
}

fn header<'a>(req: &'a Request, name: &'static str) -> Option<&'a str> {
    req.headers()
        .iter()
        .find(|h| h.field.equiv(name))
        .map(|h| h.value.as_str())
}

/// Nur Anfragen an die eigene Adresse (gegen DNS-Rebinding) und, wenn der Browser
/// eine Herkunft mitschickt, nur von dieser Seite selbst.
fn own_host(cfg: &Config, req: &Request) -> bool {
    let Some(host) = header(req, "Host") else {
        return false;
    };
    if host != cfg.listen {
        return false;
    }
    origin_ok(header(req, "Origin"), host)
}

/// Fehlt die Herkunft oder ist sie `null` (Firefox schickt bei Formular-POSTs `Origin: null`,
/// wenn die Seite keinen Referrer erlaubt), entscheidet bei POST der Formularwert `t`.
/// Eine andere Herkunft als die Seite selbst wird abgelehnt.
fn origin_ok(origin: Option<&str>, host: &str) -> bool {
    match origin {
        None | Some("null") => true,
        Some(o) => o == format!("http://{host}"),
    }
}

fn form_value(body: &str, key: &str) -> Option<String> {
    for pair in body.split('&') {
        let mut kv = pair.splitn(2, '=');
        if kv.next()? == key {
            let raw = kv.next().unwrap_or("").replace('+', " ");
            let mut out = Vec::new();
            let b = raw.as_bytes();
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'%' && i + 2 < b.len() {
                    if let Ok(x) = u8::from_str_radix(&raw[i + 1..i + 3], 16) {
                        out.push(x);
                        i += 3;
                        continue;
                    }
                }
                out.push(b[i]);
                i += 1;
            }
            return String::from_utf8(out).ok();
        }
    }
    None
}

pub fn serve(cfg: Arc<Config>, state: State) {
    let server = Server::http(&cfg.listen).expect("Seite kann nicht lauschen");
    for mut req in server.incoming_requests() {
        let path = req.url().split('?').next().unwrap_or("").to_string();
        match (req.method().clone(), path.as_str()) {
            _ if !own_host(&cfg, &req) => {
                let _ = req.respond(Response::empty(421));
            }
            (Method::Get, "/") => {
                let st = state.lock().unwrap().status.clone();
                let _ = req.respond(html(render(&cfg, &st)));
            }
            (Method::Get, "/status.json") => {
                let st = state.lock().unwrap().status.clone();
                let _ = req.respond(
                    Response::from_string(serde_json::to_string(&st).unwrap_or_default())
                        .with_header(
                            Header::from_bytes("Content-Type", "application/json").unwrap(),
                        ),
                );
            }
            (Method::Post, p) if own_host(&cfg, &req) => {
                let mut body = String::new();
                let _ = req.as_reader().take(4096).read_to_string(&mut body);
                // Formularwert prüfen: nur Formulare, die diese Seite selbst ausgeliefert hat
                if form_value(&body, "t").as_deref() != Some(cfg.form_token.as_str()) {
                    let _ = req.respond(Response::empty(403));
                    continue;
                }
                match p {
                    "/verbinden" => {
                        let busy = !matches!(
                            state.lock().unwrap().status,
                            Status::Getrennt | Status::Fehler { .. }
                        );
                        match form_value(&body, "mailbox") {
                            Some(m) if valid_mailbox(&m) && !busy => {
                                let (c, s) = (cfg.clone(), state.clone());
                                thread::spawn(move || connect(c, s, m));
                                // kurz warten, damit die Seite schon „startet“ zeigt
                                thread::sleep(std::time::Duration::from_millis(300));
                            }
                            _ => {}
                        }
                    }
                    "/trennen" => {
                        let (c, s) = (cfg.clone(), state.clone());
                        thread::spawn(move || disconnect(&c, &s));
                        thread::sleep(std::time::Duration::from_millis(300));
                    }
                    "/pruefen" => {
                        let (c, s) = (cfg.clone(), state.clone());
                        thread::spawn(move || recheck(c, s));
                        thread::sleep(std::time::Duration::from_millis(300));
                    }
                    _ => {
                        let _ = req.respond(Response::empty(404));
                        continue;
                    }
                }
                let _ = req.respond(redirect());
            }
            _ => {
                let _ = req.respond(Response::empty(404));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn form_decoding() {
        assert_eq!(
            form_value("mailbox=a%40b.de", "mailbox").as_deref(),
            Some("a@b.de")
        );
        assert_eq!(
            form_value("x=1&mailbox=c@d.de", "mailbox").as_deref(),
            Some("c@d.de")
        );
    }
    #[test]
    fn origin() {
        let h = "192.0.2.10:18760";
        assert!(origin_ok(None, h));
        assert!(origin_ok(Some("null"), h));
        assert!(origin_ok(Some("http://192.0.2.10:18760"), h));
        assert!(!origin_ok(Some("http://evil.example"), h));
        assert!(!origin_ok(Some("https://192.0.2.10:18760"), h));
    }
    #[test]
    fn escaping() {
        assert_eq!(esc("<a href=\"x\">"), "&lt;a href=&quot;x&quot;&gt;");
    }
    #[test]
    fn date() {
        assert_eq!(ts(0), "1970-01-01 00:00:00 UTC");
        assert_eq!(ts(1_796_256_000), "2026-12-03 00:00:00 UTC");
    }
}
