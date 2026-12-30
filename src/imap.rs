//! Minimal IMAP client for DavMail: LOGIN, LIST, EXAMINE, UID SEARCH, UID FETCH (only with
//! BODY.PEEK, so no flag changes) and APPEND. Only APPEND writes, and only for drafts and the
//! notice (see `deposit` and `tenant`). DavMail itself talks HTTPS to Microsoft.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::time::Duration;

/// Warum ein APPEND nicht mit OK endete.
#[derive(Debug, PartialEq)]
pub enum AppendError {
    /// Die Leitung brach ab, bevor die Nachricht hinausging: Es liegt nichts da.
    NotSent,
    /// Der Server wollte die Nachricht nicht annehmen, sie ging nicht hinaus; der Text ist seine
    /// Antwort (`NO …`, `BAD …`).
    Refused(String),
    /// Der Server hat nach der Nachricht abgelehnt. Er kann sie trotzdem angelegt haben.
    RefusedAfter(String),
    /// Die Nachricht war unterwegs, die Antwort fehlt: offen, ob sie daliegt.
    Open,
}

pub struct Session {
    r: BufReader<TcpStream>,
    w: TcpStream,
    tag: u32,
    /// Given up in the middle of an answer: nothing more is read.
    broken: bool,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct Folder {
    pub name: String,
    pub attrs: Vec<String>,
}

fn quote(s: &str) -> String {
    let mut q = String::with_capacity(s.len() + 2);
    q.push('"');
    for c in s.chars() {
        if c == '"' || c == '\\' {
            q.push('\\');
        }
        q.push(c);
    }
    q.push('"');
    q
}

impl Session {
    /// Connects and reads the greeting. `read_timeout` must cover a device
    /// code login, which blocks LOGIN until the user has signed in.
    pub fn connect(addr: &str, read_timeout: Duration) -> Result<Session, String> {
        use std::net::ToSocketAddrs;
        let sa = addr
            .to_socket_addrs()
            .map_err(|e| format!("IMAP-Adresse {addr}: {e}"))?
            .next()
            .ok_or_else(|| format!("IMAP-Adresse {addr}: keine"))?;
        let s = TcpStream::connect_timeout(&sa, Duration::from_secs(15))
            .map_err(|e| format!("IMAP-Verbindung zu {addr}: {e}"))?;
        s.set_read_timeout(Some(read_timeout)).ok();
        s.set_write_timeout(Some(Duration::from_secs(30))).ok();
        let w = s.try_clone().map_err(|e| e.to_string())?;
        let mut sess = Session {
            r: BufReader::new(s),
            w,
            tag: 0,
            broken: false,
        };
        let greet = sess.line()?;
        if !greet.starts_with("* OK") {
            return Err(format!(
                "unerwarteter Gruß: {}",
                greet.chars().take(80).collect::<String>()
            ));
        }
        Ok(sess)
    }

    /// How long a read may wait. DavMail loads a message as a whole before its first byte comes.
    pub fn set_read_timeout(&self, t: Duration) {
        self.w.set_read_timeout(Some(t)).ok();
    }

    fn line(&mut self) -> Result<String, String> {
        if self.broken {
            return Err("IMAP-Verbindung aufgegeben".into());
        }
        let mut l = String::new();
        let n = self
            .r
            .read_line(&mut l)
            .map_err(|e| format!("IMAP lesen: {e}"))?;
        if n == 0 {
            return Err("IMAP-Verbindung geschlossen".into());
        }
        // A literal {n} at the end of a line: read the n bytes and the rest of the line.
        let trimmed = l.trim_end_matches(['\r', '\n']).to_string();
        if let Some(open) = trimmed.rfind('{') {
            if trimmed.ends_with('}') {
                if let Ok(n) = trimmed[open + 1..trimmed.len() - 1]
                    .trim_end_matches('+')
                    .parse::<usize>()
                {
                    let mut buf = vec![0u8; n];
                    self.r
                        .read_exact(&mut buf)
                        .map_err(|e| format!("IMAP-Literal: {e}"))?;
                    let rest = self.line()?;
                    let lit = String::from_utf8_lossy(&buf);
                    return Ok(format!("{}{}{}", &trimmed[..open], quote(&lit), rest));
                }
            }
        }
        Ok(trimmed)
    }

    /// Sends one command and collects untagged lines until the tagged answer.
    /// `secret` marks commands whose text must never appear in an error.
    fn cmd(&mut self, text: &str, secret: bool) -> Result<Vec<String>, String> {
        if text.contains(['\r', '\n', '\0']) {
            return Err("Steuerzeichen im Befehl".into());
        }
        self.tag += 1;
        let tag = format!("p{}", self.tag);
        self.w
            .write_all(format!("{tag} {text}\r\n").as_bytes())
            .map_err(|e| format!("IMAP schreiben: {e}"))?;
        let mut untagged = Vec::new();
        loop {
            let l = self.line()?;
            if let Some(rest) = l.strip_prefix(&format!("{tag} ")) {
                if rest.starts_with("OK") {
                    return Ok(untagged);
                }
                let what = if secret {
                    "LOGIN".to_string()
                } else {
                    text.split(' ').next().unwrap_or("").to_string()
                };
                return Err(format!(
                    "{what}: {}",
                    rest.chars().take(200).collect::<String>()
                ));
            }
            untagged.push(l);
        }
    }

    pub fn login(&mut self, user: &str, password: &str) -> Result<(), String> {
        self.cmd(&format!("LOGIN {} {}", quote(user), quote(password)), true)
            .map(|_| ())
    }

    pub fn list(&mut self) -> Result<Vec<Folder>, String> {
        let lines = self.cmd("LIST \"\" \"*\"", false)?;
        let mut out = Vec::new();
        for l in lines {
            let Some(rest) = l.strip_prefix("* LIST ") else {
                continue;
            };
            let Some(close) = rest.find(')') else {
                continue;
            };
            if !rest.starts_with('(') {
                continue;
            }
            let attrs: Vec<String> = rest[1..close]
                .split_whitespace()
                .map(str::to_string)
                .collect();
            // after the attributes: delimiter, then the name
            let tail = rest[close + 1..].trim_start();
            let after_delim = if let Some(t) = tail.strip_prefix("NIL") {
                t
            } else if let Some(quoted) = tail.strip_prefix('"') {
                match quoted.find('"') {
                    Some(i) => &quoted[i + 1..],
                    None => continue,
                }
            } else {
                continue;
            };
            out.push(Folder {
                name: unquote(after_delim.trim()),
                attrs,
            });
        }
        Ok(out)
    }

    /// EXAMINE opens a folder read-only and answers the number of messages.
    pub fn examine_count(&mut self, folder: &str) -> Result<u64, String> {
        let lines = self.cmd(&format!("EXAMINE {}", quote(folder)), false)?;
        for l in lines {
            if let Some(n) = l.strip_prefix("* ").and_then(|r| r.strip_suffix(" EXISTS")) {
                return n.trim().parse().map_err(|_| "EXISTS unlesbar".to_string());
            }
        }
        Err("keine EXISTS-Antwort".into())
    }

    /// EXAMINE (nur lesend) und UIDVALIDITY des Ordners.
    pub fn examine_uidvalidity(&mut self, folder: &str) -> Result<u64, String> {
        let lines = self.cmd(&format!("EXAMINE {}", quote(folder)), false)?;
        for l in lines {
            if let Some(i) = l.find("[UIDVALIDITY ") {
                let rest = &l[i + 13..];
                let n: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
                return n.parse().map_err(|_| "UIDVALIDITY unlesbar".to_string());
            }
        }
        Err("keine UIDVALIDITY".into())
    }

    /// UID SEARCH nach einer Kopfzeile im gerade geöffneten Ordner.
    pub fn uid_search_header(&mut self, name: &str, value: &str) -> Result<Vec<u64>, String> {
        let lines = self.cmd(
            &format!("UID SEARCH HEADER {} {}", quote(name), quote(value)),
            false,
        )?;
        let mut out = Vec::new();
        for l in lines {
            if let Some(rest) = l.strip_prefix("* SEARCH") {
                out.extend(
                    rest.split_whitespace()
                        .filter_map(|x| x.parse::<u64>().ok()),
                );
            }
        }
        Ok(out)
    }

    /// APPEND mit synchronem Literal. Antwortet (UIDVALIDITY, UID) aus APPENDUID, falls der
    /// Server es liefert (RFC 4315). Der Fehler sagt, ob die Nachricht schon unterwegs war.
    pub fn append(
        &mut self,
        folder: &str,
        flags: &[String],
        msg: &[u8],
    ) -> Result<Option<(u64, u64)>, AppendError> {
        self.tag += 1;
        let tag = format!("p{}", self.tag);
        let fl = flags.join(" ");
        if folder.contains(['\r', '\n', '\0']) || fl.contains(['\r', '\n', '\0']) {
            return Err(AppendError::NotSent);
        }
        self.w
            .write_all(
                format!(
                    "{tag} APPEND {} ({fl}) {{{}}}\r\n",
                    quote(folder),
                    msg.len()
                )
                .as_bytes(),
            )
            .map_err(|_| AppendError::NotSent)?;
        // auf die Fortsetzung „+“ warten
        loop {
            let l = self.line().map_err(|_| AppendError::NotSent)?;
            if l.starts_with('+') {
                break;
            }
            if let Some(rest) = l.strip_prefix(&format!("{tag} ")) {
                return Err(AppendError::Refused(rest.chars().take(200).collect()));
            }
        }
        self.w.write_all(msg).map_err(|_| AppendError::Open)?;
        self.w.write_all(b"\r\n").map_err(|_| AppendError::Open)?;
        loop {
            let l = self.line().map_err(|_| AppendError::Open)?;
            if let Some(rest) = l.strip_prefix(&format!("{tag} ")) {
                if !rest.starts_with("OK") {
                    return Err(AppendError::RefusedAfter(rest.chars().take(200).collect()));
                }
                if let Some(i) = rest.find("[APPENDUID ") {
                    let mut it = rest[i + 11..].split([' ', ']']);
                    let v = it.next().and_then(|x| x.parse().ok());
                    let u = it.next().and_then(|x| x.parse().ok());
                    if let (Some(v), Some(u)) = (v, u) {
                        return Ok(Some((v, u)));
                    }
                }
                return Ok(None);
            }
        }
    }

    /// UID SEARCH im gerade geöffneten Ordner: UIDs ab `from` (einschließlich), auf Wunsch nur
    /// Nachrichten ab einem Tag (`since` im IMAP-Format, etwa `1-Dec-2026`). Aufsteigend.
    pub fn uid_search_from(&mut self, from: u64, since: Option<&str>) -> Result<Vec<u64>, String> {
        let crit = match since {
            Some(d) if d.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') => {
                format!("UID SEARCH SINCE {d} UID {from}:*")
            }
            Some(_) => return Err("SINCE unlesbar".into()),
            None => format!("UID SEARCH UID {from}:*"),
        };
        let lines = self.cmd(&crit, false)?;
        let mut out = Vec::new();
        for l in lines {
            if let Some(rest) = l.strip_prefix("* SEARCH") {
                // `n:*` liefert immer die höchste UID, auch wenn sie kleiner als `from` ist
                out.extend(
                    rest.split_whitespace()
                        .filter_map(|x| x.parse::<u64>().ok())
                        .filter(|u| *u >= from),
                );
            }
        }
        out.sort_unstable();
        out.dedup();
        Ok(out)
    }

    /// Größen der Nachrichten (`RFC822.SIZE`) zu einer Menge von UIDs, nur lesend. Ein `NO`/`BAD`
    /// des Servers ist `Msg` (die Leitung bleibt brauchbar), alles andere `Line`.
    pub fn uid_sizes(&mut self, uids: &[u64]) -> Result<Vec<(u64, u64)>, FetchError> {
        if uids.is_empty() {
            return Ok(Vec::new());
        }
        let set: Vec<String> = uids.iter().map(u64::to_string).collect();
        // cmd nennt bei einer getaggten Ablehnung das erste Wort des Befehls, sonst den Leitungsfehler
        let lines = self
            .cmd(
                &format!("UID FETCH {} (UID RFC822.SIZE)", set.join(",")),
                false,
            )
            .map_err(|e| {
                if e.starts_with("UID: ") {
                    FetchError::Msg(e)
                } else {
                    FetchError::Line(e)
                }
            })?;
        let mut out = Vec::new();
        for l in lines {
            if !l.starts_with("* ") || !l.contains(" FETCH ") {
                continue;
            }
            if let (Some(u), Some(z)) = (item_num(&l, "UID"), item_num(&l, "RFC822.SIZE")) {
                out.push((u, z));
            }
        }
        Ok(out)
    }

    /// Eine Nachricht ganz holen, ohne sie zu verändern (`BODY.PEEK[]` setzt kein `\Seen`).
    /// Antwortet Rohbytes, INTERNALDATE und Flags; `None`, wenn der Server zu der UID nichts
    /// sagt (gelöscht). Fehler der Nachricht (`NO`/`BAD`, kein Inhalt) sind `Msg`, die
    /// Leitung bleibt dann brauchbar; Fehler der Leitung `Line`.
    ///
    /// A content over `MAX_IN_MEMORY` goes to `sink` in chunks of `CHUNK` bytes (the last one is
    /// shorter) instead of `raw`; `streamed` then says so. When `sink` answers false, the rest is not
    /// read: the answer is `Line`, and the session is of no more use.
    pub fn uid_fetch_peek(
        &mut self,
        uid: u64,
        sink: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<Option<Fetched>, FetchError> {
        self.tag += 1;
        let tag = format!("p{}", self.tag);
        self.w
            .write_all(
                format!("{tag} UID FETCH {uid} (UID INTERNALDATE FLAGS BODY.PEEK[])\r\n")
                    .as_bytes(),
            )
            .map_err(|e| FetchError::Line(format!("IMAP schreiben: {e}")))?;
        let mut found: Option<Fetched> = None;
        let mut answered = false;
        let mut large = false;
        loop {
            let (text, lits, streamed) = self.raw_line(sink).map_err(FetchError::Line)?;
            if streamed.is_some() && std::mem::replace(&mut large, true) {
                // the sink holds one message; two of them in one answer would be mixed up
                self.broken = true;
                return Err(FetchError::Line("zweiter großer Inhalt".into()));
            }
            if let Some(rest) = text.strip_prefix(&format!("{tag} ")) {
                if !rest.starts_with("OK") {
                    return Err(FetchError::Msg(format!(
                        "FETCH: {}",
                        rest.chars().take(200).collect::<String>()
                    )));
                }
                if found.is_none() && answered {
                    return Err(FetchError::Msg("FETCH ohne Inhalt".into()));
                }
                return Ok(found);
            }
            if !text.starts_with("* ")
                || !text.contains(" FETCH ")
                || item_num(&text, "UID") != Some(uid)
            {
                continue;
            }
            answered = true;
            // Der Inhalt ist das Literal nach `BODY[]`; andere Literale (selten) zählen nicht.
            let Some(pos) = text.find("BODY[] \u{0}") else {
                continue;
            };
            let idx = text[..pos].matches('\u{0}').count();
            let Some(body) = lits.into_iter().nth(idx) else {
                continue;
            };
            let date = text
                .find("INTERNALDATE \"")
                .and_then(|i| text[i + 14..].split('"').next().map(str::to_string));
            let flags = text
                .find("FLAGS (")
                .and_then(|i| text[i + 7..].split(')').next())
                .map(|f| f.split_whitespace().map(str::to_string).collect())
                .unwrap_or_default();
            found = Some(Fetched {
                raw: body,
                streamed: streamed == Some(idx),
                internal_date: date,
                flags,
            });
        }
    }

    /// Eine Antwortzeile mit Literalen als Bytes: Text mit `\0` an der Stelle jedes Literals.
    /// A literal over `MAX_IN_MEMORY` goes to `sink` and stays empty here; the third value is its
    /// index. More than one of them in a line is not an answer to a fetch of one message.
    #[allow(clippy::type_complexity)]
    fn raw_line(
        &mut self,
        sink: &mut dyn FnMut(&[u8]) -> bool,
    ) -> Result<(String, Vec<Vec<u8>>, Option<usize>), String> {
        let mut text = String::new();
        let mut lits = Vec::new();
        let mut streamed = None;
        loop {
            let mut buf = Vec::new();
            let n = self
                .r
                .read_until(b'\n', &mut buf)
                .map_err(|e| format!("IMAP lesen: {e}"))?;
            if n == 0 {
                return Err("IMAP-Verbindung geschlossen".into());
            }
            while matches!(buf.last(), Some(b'\n' | b'\r')) {
                buf.pop();
            }
            let part = String::from_utf8_lossy(&buf).replace('\0', "");
            // Literal `{n}` am Zeilenende: n Bytes lesen, dann geht die Zeile weiter
            let lit = part
                .rfind('{')
                .filter(|_| part.ends_with('}'))
                .and_then(|o| {
                    part[o + 1..part.len() - 1]
                        .parse::<usize>()
                        .ok()
                        .map(|n| (o, n))
                });
            match lit {
                Some((o, len)) => {
                    let b = if len > MAX_IN_MEMORY {
                        if streamed.is_some() {
                            self.broken = true;
                            return Err("IMAP-Literal: zweiter großer Inhalt".into());
                        }
                        streamed = Some(lits.len());
                        let mut buf = vec![0u8; CHUNK];
                        let mut left = len;
                        while left > 0 {
                            let part = &mut buf[..left.min(CHUNK)];
                            self.r
                                .read_exact(part)
                                .map_err(|e| format!("IMAP-Literal: {e}"))?;
                            if !sink(part) {
                                self.broken = true;
                                return Err("Inhalt nicht weiter gelesen".into());
                            }
                            left -= part.len();
                        }
                        Vec::new()
                    } else {
                        let mut b = vec![0u8; len];
                        self.r
                            .read_exact(&mut b)
                            .map_err(|e| format!("IMAP-Literal: {e}"))?;
                        b
                    };
                    text.push_str(&part[..o]);
                    text.push('\u{0}');
                    lits.push(b);
                }
                None => {
                    text.push_str(&part);
                    return Ok((text, lits, streamed));
                }
            }
        }
    }

    pub fn logout(mut self) {
        let _ = self.cmd("LOGOUT", false);
    }
}

/// Fehler beim Holen: `Msg` betrifft nur diese Nachricht (die Leitung bleibt brauchbar),
/// `Line` die Leitung.
#[derive(Debug, PartialEq)]
pub enum FetchError {
    Msg(String),
    Line(String),
}

impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FetchError::Msg(e) | FetchError::Line(e) => f.write_str(e),
        }
    }
}

/// A content up to this size is held in memory; a larger one passes through in chunks.
pub const MAX_IN_MEMORY: usize = 16 << 20;
/// Size of the chunks, and of the parts of an upload session.
pub const CHUNK: usize = 8 << 20;

/// Eine geholte Nachricht.
pub struct Fetched {
    pub raw: Vec<u8>,
    /// The content went to the sink, `raw` is empty.
    pub streamed: bool,
    pub internal_date: Option<String>,
    pub flags: Vec<String>,
}

/// Zahl hinter einem Namen in einer FETCH-Antwort (`UID 12`, `RFC822.SIZE 3456`).
fn item_num(line: &str, name: &str) -> Option<u64> {
    let pat = format!("{name} ");
    let mut from = 0;
    while let Some(i) = line[from..].find(&pat) {
        let at = from + i;
        let before = line[..at].chars().last();
        if matches!(before, Some(' ') | Some('(')) {
            let n: String = line[at + pat.len()..]
                .chars()
                .take_while(|c| c.is_ascii_digit())
                .collect();
            return n.parse().ok();
        }
        from = at + pat.len();
    }
    None
}

fn unquote(s: &str) -> String {
    if s.len() >= 2 && s.starts_with('"') && s.ends_with('"') {
        let mut out = String::new();
        let mut esc = false;
        for c in s[1..s.len() - 1].chars() {
            if esc {
                out.push(c);
                esc = false;
            } else if c == '\\' {
                esc = true;
            } else {
                out.push(c);
            }
        }
        out
    } else {
        s.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fetch_items() {
        let l = "* 3 FETCH (UID 17 RFC822.SIZE 4096 FLAGS (\\Seen))";
        assert_eq!(item_num(l, "UID"), Some(17));
        assert_eq!(item_num(l, "RFC822.SIZE"), Some(4096));
        assert_eq!(item_num("* 3 FETCH (XUID 9 UID 4)", "UID"), Some(4));
    }

    #[test]
    fn quoting_roundtrip() {
        assert_eq!(quote("a\"b\\c"), "\"a\\\"b\\\\c\"");
        assert_eq!(unquote("\"a\\\"b\\\\c\""), "a\"b\\c");
        assert_eq!(unquote("INBOX"), "INBOX");
    }
}
