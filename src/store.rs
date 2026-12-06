//! Ablage der Token bei der Drohne.
//!
//! Je Verbindung ein Eintrag: Verbindungs-ID, `generation`, `address`, `oid`, `tid` und DavMails
//! `{AES}`-Zeichenkette (das Refresh-Token, von DavMail mit dem IMAP-Passwort verschlüsselt). Die
//! ganze Ablage ist mit AES-256-GCM verschlüsselt und liegt im Volume der Drohne.
//!
//! Schlüssel: Aus dem Docker-Secret leitet HKDF-SHA256 den Schlüssel `gcm` ab. Der Schlüssel
//! `imap` für die IMAP-Passwörter liegt verschlüsselt in der Ablage selbst: beim ersten Anlegen
//! zufällig erzeugt (nicht aus dem Secret abgeleitet), danach fest. So lässt sich das Secret wechseln
//! (neues Secret in `PZ_SECRET_FILE`, altes in `PZ_SECRET_OLD_FILE`; beim nächsten Schreiben wird
//! umgeschlüsselt), ohne dass alle Personen sich neu anmelden müssen. Einen neuen `imap`-Schlüssel
//! gibt es nur im Notfall, durch Löschen der Ablage.

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::io::Write;

const MAGIC: &[u8; 4] = b"PZS1";

#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct Entry {
    pub connection: String,
    pub generation: i64,
    pub address: String,
    pub oid: String,
    pub tid: String,
    /// DavMails Wert aus der Token-Datei, `{AES}…` (mit dem IMAP-Passwort verschlüsselt)
    pub aes: String,
    /// Unix-Sekunden der Anmeldung
    pub created: u64,
    /// `signInDone` hat der Kern angenommen
    pub confirmed: bool,
    /// `ownerId` der Verbindung bei der Anmeldung: ein später umgeschriebener Inhaber (etwa mit
    /// einem Token des Trägers) legt nicht über dieses Token ab
    #[serde(default)]
    pub owner: String,
    /// erster `404` der Verbindung beim Abgleich (Unix-Sekunden)
    #[serde(default)]
    pub missing_since: Option<u64>,
    /// das `mail:Mailbox` der Verbindung, wie mail es angelegt hat: nur dorthin wird geholt und
    /// abgelegt
    #[serde(default)]
    pub mailbox: Option<String>,
}

/// Ausgabe ohne den Token-Wert
impl std::fmt::Debug for Entry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Entry")
            .field("connection", &self.connection)
            .field("generation", &self.generation)
            .field("address", &self.address)
            .field("tid", &self.tid)
            .field("confirmed", &self.confirmed)
            .field("aes", &"…")
            .finish()
    }
}

#[derive(Serialize, Deserialize, Default)]
struct Plain {
    imap_key: String,
    entries: Vec<Entry>,
}

pub struct Store {
    path: String,
    gcm: [u8; 32],
    old_gcm: Option<[u8; 32]>,
    imap: [u8; 32],
    pub entries: Vec<Entry>,
    /// Sperre `<Ablage>.lock` für die Lebenszeit des Prozesses: ein zweiter Prozess
    /// (alter Container, Testbausatz neben der Schleife) schreibt kein vergessenes Token zurück
    _lock: std::fs::File,
}

fn hkdf(secret: &[u8], info: &[u8]) -> [u8; 32] {
    let h = hkdf::Hkdf::<Sha256>::new(Some(b"i3cm-postzugang"), secret);
    let mut out = [0u8; 32];
    h.expand(info, &mut out).expect("32 Byte aus HKDF");
    out
}

fn random<const N: usize>() -> [u8; N] {
    use std::io::Read;
    let mut b = [0u8; N];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut b))
        .expect("/dev/urandom");
    b
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex32(s: &str) -> Option<[u8; 32]> {
    if s.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).ok()?;
    }
    Some(out)
}

fn seal(key: &[u8; 32], plain: &[u8]) -> Vec<u8> {
    let nonce = random::<12>();
    let c = Aes256Gcm::new_from_slice(key)
        .expect("Schlüssel 32 Byte")
        .encrypt(Nonce::from_slice(&nonce), plain)
        .expect("AES-GCM");
    let mut out = MAGIC.to_vec();
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&c);
    out
}

fn open(key: &[u8; 32], data: &[u8]) -> Option<Vec<u8>> {
    if data.len() < 4 + 12 + 16 || &data[..4] != MAGIC {
        return None;
    }
    Aes256Gcm::new_from_slice(key)
        .ok()?
        .decrypt(Nonce::from_slice(&data[4..16]), &data[16..])
        .ok()
}

impl Store {
    /// Öffnet die Ablage oder legt sie an. Fehler, wenn sie besteht und sich mit keinem der
    /// Secrets öffnen lässt: dann nichts überschreiben. Fehlt sie, obwohl es sie schon gab
    /// (Merker `<Ablage>.angelegt`), ebenfalls Fehler: sonst setzte der erste Abgleich
    /// alle Verbindungen auf `abgelaufen`. Neu anlegen dann nur mit `allow_new`.
    #[cfg(test)]
    pub fn open(path: &str, secret: &[u8], old_secret: Option<&[u8]>) -> Result<Store, String> {
        Self::open_with(path, secret, old_secret, false)
    }

    pub fn open_with(
        path: &str,
        secret: &[u8],
        old_secret: Option<&[u8]>,
        allow_new: bool,
    ) -> Result<Store, String> {
        if secret.len() < 32 {
            return Err("Secret der Drohne zu kurz (mindestens 32 Byte)".into());
        }
        let gcm = hkdf(secret, b"gcm");
        let old_gcm = old_secret.map(|s| hkdf(s, b"gcm"));
        let lock = {
            use std::os::unix::{fs::OpenOptionsExt, io::AsRawFd};
            let f = std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .mode(0o600)
                .open(format!("{path}.lock"))
                .map_err(|e| format!("Ablage: {e}"))?;
            if unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } != 0 {
                return Err("Ablage wird von einem anderen Prozess benutzt".into());
            }
            f
        };
        let mut st = Store {
            path: path.into(),
            gcm,
            old_gcm,
            imap: random::<32>(),
            entries: Vec::new(),
            _lock: lock,
        };
        match std::fs::read(path) {
            Ok(data) => {
                let (plain, with_old) = match open(&st.gcm, &data) {
                    Some(p) => (p, false),
                    None => (
                        st.old_gcm
                            .as_ref()
                            .and_then(|k| open(k, &data))
                            .ok_or("Ablage lässt sich nicht öffnen (falsches Secret?)")?,
                        true,
                    ),
                };
                let p: Plain = serde_json::from_slice(&plain).map_err(|_| "Ablage unlesbar")?;
                st.imap = unhex32(&p.imap_key).ok_or("Ablage ohne IMAP-Schlüssel")?;
                st.entries = p.entries;
                if with_old {
                    st.save()?; // umschlüsseln mit dem neuen Secret
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                let marker = format!("{path}.angelegt");
                if std::path::Path::new(&marker).exists() && !allow_new {
                    return Err("Ablage fehlt, obwohl sie angelegt war (Volume verloren?); neu anlegen nur mit PZ_STORE_NEW=1".into());
                }
                st.save()?;
                std::fs::write(&marker, b"").map_err(|e| format!("Ablage: {e}"))?;
            }
            Err(e) => return Err(format!("Ablage: {e}")),
        }
        Ok(st)
    }

    /// Schreibt atomar: neue Datei, fsync, umbenennen.
    pub fn save(&self) -> Result<(), String> {
        let plain = serde_json::to_vec(&Plain {
            imap_key: hex(&self.imap),
            entries: self.entries.clone(),
        })
        .map_err(|e| e.to_string())?;
        let data = seal(&self.gcm, &plain);
        let tmp = format!("{}.neu", self.path);
        {
            use std::os::unix::fs::OpenOptionsExt;
            let mut f = std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o600)
                .custom_flags(libc::O_NOFOLLOW)
                .open(&tmp)
                .map_err(|e| format!("Ablage: {e}"))?;
            f.write_all(&data).map_err(|e| format!("Ablage: {e}"))?;
            f.sync_all().map_err(|e| format!("Ablage: {e}"))?;
        }
        std::fs::rename(&tmp, &self.path).map_err(|e| format!("Ablage: {e}"))?;
        // das Umbenennen selbst dauerhaft machen
        if let Some(dir) = std::path::Path::new(&self.path)
            .parent()
            .filter(|d| !d.as_os_str().is_empty())
        {
            std::fs::File::open(dir)
                .and_then(|d| d.sync_all())
                .map_err(|e| format!("Ablage: {e}"))?;
        }
        Ok(())
    }

    /// IMAP-Passwort einer Verbindung je Anmeldung: HMAC-SHA256(imap, ID ‖ 0x00 ‖ generation), 64 Zeichen Hex.
    pub fn password(&self, connection: &str, generation: i64) -> String {
        let mut m = <Hmac<Sha256> as Mac>::new_from_slice(&self.imap).expect("HMAC");
        m.update(connection.as_bytes());
        m.update(&[0]);
        m.update(generation.to_string().as_bytes());
        hex(&m.finalize().into_bytes())
    }

    pub fn get(&self, connection: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.connection == connection)
    }

    /// Setzt den Eintrag der Verbindung (ersetzt einen älteren).
    /// Legt den Eintrag einer Verbindung ab und ersetzt nur einen Eintrag derselben Verbindung. Ein
    /// Eintrag einer anderen Verbindung mit derselben Adresse bleibt unberührt: dann Fehler.
    pub fn put(&mut self, e: Entry) -> Result<(), String> {
        if self
            .entries
            .iter()
            .any(|x| x.connection != e.connection && x.address == e.address)
        {
            return Err("Adresse gehört einer anderen Verbindung".into());
        }
        self.entries.retain(|x| x.connection != e.connection);
        self.entries.push(e);
        Ok(())
    }

    /// Hat eine andere Verbindung schon einen Eintrag für diese Adresse?
    pub fn address_taken(&self, address: &str, connection: &str) -> bool {
        self.entries
            .iter()
            .any(|x| x.connection != connection && x.address == address)
    }

    /// Datei mit dem Stand des Holens einer Verbindung (keine Inhalte, kein Geheimnis).
    pub fn import_state_path(&self, connection: &str) -> std::path::PathBuf {
        let safe: String = connection
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
            .take(80)
            .collect();
        std::path::PathBuf::from(format!("{}.import/{safe}.json", self.path))
    }

    pub fn remove(&mut self, connection: &str) -> bool {
        let n = self.entries.len();
        self.entries.retain(|x| x.connection != connection);
        n != self.entries.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> String {
        let d = std::env::temp_dir().join(format!("pz-store-{}-{name}", std::process::id()));
        let _ = std::fs::remove_file(&d);
        let _ = std::fs::remove_file(format!("{}.angelegt", d.display()));
        let _ = std::fs::remove_file(format!("{}.lock", d.display()));
        d.to_string_lossy().into_owned()
    }

    fn entry(c: &str) -> Entry {
        Entry {
            connection: c.into(),
            generation: 1,
            address: format!("{c}@x.de"),
            oid: "o".into(),
            tid: "t".into(),
            aes: "{AES}abc\\=".into(),
            created: 1,
            confirmed: true,
            owner: "acc".into(),
            missing_since: None,
            mailbox: None,
        }
    }

    #[test]
    fn roundtrip_and_password_stable() {
        let p = tmp("a");
        let secret = [7u8; 32];
        let mut s = Store::open(&p, &secret, None).unwrap();
        let pw = s.password("c1", 1);
        s.put(entry("c1")).unwrap();
        s.save().unwrap();
        let raw = std::fs::read(&p).unwrap();
        assert!(
            !String::from_utf8_lossy(&raw).contains("AES"),
            "Klartext in der Datei"
        );
        drop(s);
        let s2 = Store::open(&p, &secret, None).unwrap();
        assert_eq!(s2.entries, vec![entry("c1")]);
        assert_eq!(s2.password("c1", 1), pw);
        assert_ne!(s2.password("c1", 2), pw);
        assert_eq!(pw.len(), 64);
    }

    #[test]
    fn wrong_secret_refuses_and_keeps_file() {
        let p = tmp("b");
        drop(Store::open(&p, &[1u8; 32], None).unwrap());
        let before = std::fs::read(&p).unwrap();
        assert!(Store::open(&p, &[2u8; 32], None).is_err());
        assert_eq!(std::fs::read(&p).unwrap(), before);
    }

    #[test]
    fn second_process_is_refused() {
        let p = tmp("f");
        let a = Store::open(&p, &[1u8; 32], None).unwrap();
        // flock gilt je geöffneter Datei: ein zweites Öffnen verhält sich wie ein zweiter Prozess
        assert!(Store::open(&p, &[1u8; 32], None).is_err());
        drop(a);
        assert!(Store::open(&p, &[1u8; 32], None).is_ok());
    }

    #[test]
    fn lost_store_is_not_recreated_silently() {
        let p = tmp("e");
        drop(Store::open(&p, &[1u8; 32], None).unwrap());
        std::fs::remove_file(&p).unwrap();
        assert!(Store::open(&p, &[1u8; 32], None).is_err());
        assert!(Store::open_with(&p, &[1u8; 32], None, true).is_ok());
    }

    #[test]
    fn rotation_keeps_passwords() {
        let p = tmp("c");
        let mut s = Store::open(&p, &[1u8; 32], None).unwrap();
        let pw = s.password("c1", 3);
        s.put(entry("c1")).unwrap();
        s.save().unwrap();
        drop(s);
        let s2 = Store::open(&p, &[9u8; 32], Some(&[1u8; 32])).unwrap();
        assert_eq!(s2.password("c1", 3), pw);
        drop(s2);
        // jetzt mit dem neuen Secret allein lesbar
        let s3 = Store::open(&p, &[9u8; 32], None).unwrap();
        assert_eq!(s3.entries.len(), 1);
    }

    #[test]
    fn put_replaces_only_the_same_connection() {
        let p = tmp("d");
        let mut s = Store::open(&p, &[1u8; 32], None).unwrap();
        s.put(entry("c1")).unwrap();
        let mut e = entry("c1");
        e.generation = 2;
        s.put(e).unwrap();
        assert_eq!(s.entries.len(), 1);
        assert_eq!(s.entries[0].generation, 2);
        // eine andere Verbindung mit derselben Adresse zerstört den Eintrag nicht
        let mut other = entry("c2");
        other.address = "c1@x.de".into();
        assert!(s.put(other).is_err());
        assert!(s.address_taken("c1@x.de", "c2"));
        assert!(!s.address_taken("c1@x.de", "c1"));
        assert_eq!(s.entries.len(), 1);
        assert_eq!(s.entries[0].connection, "c1");
        assert!(s.remove("c1"));
        assert!(!s.remove("c1"));
    }
}
