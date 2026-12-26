//! A small IMAP server with one folder. It writes down what it is told, knows no command that
//! changes anything, and can refuse, wait and break off.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use chrono::{DateTime, NaiveDate, Utc};
use rustls::ServerConfig;
use rustls::pki_types::PrivateKeyDer;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

use super::common::mailbox::{Authority, PASSWORD, Speaks, USERNAME};

#[derive(Clone)]
struct Letter {
    number: u32,
    at: DateTime<Utc>,
    text: Vec<u8>,
    /// So many more bytes come behind it.
    more: usize,
}

struct State {
    /// The number of the folder.
    folder_number: u32,
    folder: String,
    letters: Vec<Letter>,
    heard: Vec<String>,
    calls: usize,
    /// What it answers to commands that start like this, instead of the usual.
    answers: HashMap<String, String>,
    capabilities: &'static str,
    /// The token that opens the mailbox.
    token: Option<String>,
    /// The connection ends when this letter is asked for.
    breaks_at: Option<u32>,
    /// Letters are not handed over as long as this is set.
    holds: bool,
    /// Only this one is not.
    holds_at: Option<u32>,
    /// It takes the password with any name.
    any_user: bool,
}

#[derive(Clone)]
pub struct Inbox {
    pub port: u16,
    speaks: Speaks,
    tls: TlsAcceptor,
    state: Arc<Mutex<State>>,
}

impl Inbox {
    /// Its certificate is for `localhost`.
    pub async fn start(speaks: Speaks, authority: &Authority) -> Self {
        let (certificate, key) = authority.issue("localhost");
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let key = PrivateKeyDer::try_from(key.serialize_der()).unwrap();
        let config = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![certificate.der().clone()], key)
            .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let state = State {
            folder_number: 7,
            folder: "INBOX".into(),
            letters: Vec::new(),
            heard: Vec::new(),
            calls: 0,
            answers: HashMap::new(),
            capabilities: "IMAP4rev1 SASL-IR AUTH=PLAIN AUTH=XOAUTH2",
            token: None,
            breaks_at: None,
            holds: false,
            holds_at: None,
            any_user: false,
        };
        let inbox = Self {
            port: listener.local_addr().unwrap().port(),
            speaks,
            tls: TlsAcceptor::from(Arc::new(config)),
            state: Arc::new(Mutex::new(state)),
        };
        let serving = inbox.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                stream.set_nodelay(true).unwrap();
                let inbox = serving.clone();
                inbox.state().calls += 1;
                tokio::spawn(async move {
                    if inbox.speaks == Speaks::Tls {
                        if let Ok(stream) = inbox.tls.accept(stream).await {
                            inbox.talk(stream, true, true).await;
                        }
                    } else if let Some(stream) = inbox.talk(stream, false, true).await
                        && let Ok(stream) = inbox.tls.accept(stream).await
                    {
                        inbox.talk(stream, true, false).await;
                    }
                });
            }
        });
        inbox
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    /// An email arrives. Returns its number.
    pub fn arrives(&self, at: DateTime<Utc>, text: impl Into<Vec<u8>>) -> u32 {
        self.arrives_with(at, text, 0)
    }

    /// The same with so many more bytes behind it.
    pub fn arrives_with(&self, at: DateTime<Utc>, text: impl Into<Vec<u8>>, more: usize) -> u32 {
        let mut state = self.state();
        let number = state.letters.last().map_or(1, |l| l.number + 1);
        state.letters.push(Letter {
            number,
            at,
            text: text.into(),
            more,
        });
        number
    }

    /// The folder is made anew: all emails get other numbers.
    pub fn numbers_anew(&self) {
        let mut state = self.state();
        state.folder_number += 1;
        for letter in &mut state.letters {
            letter.number += 100;
        }
    }

    pub fn folder(&self, name: &str) {
        self.state().folder = name.into();
    }

    pub fn answer(&self, said: &str, answer: &str) {
        self.state().answers.insert(said.into(), answer.into());
    }

    pub fn recover(&self) {
        let mut state = self.state();
        state.answers.clear();
        state.breaks_at = None;
        state.holds = false;
        state.holds_at = None;
    }

    pub fn can(&self, capabilities: &'static str) {
        self.state().capabilities = capabilities;
    }

    pub fn opens_with(&self, token: &str) {
        self.state().token = Some(token.into());
    }

    pub fn breaks_at(&self, number: u32) {
        self.state().breaks_at = Some(number);
    }

    pub fn hold(&self) {
        self.state().holds = true;
    }

    pub fn hold_at(&self, number: u32) {
        self.state().holds_at = Some(number);
    }

    pub fn any_user(&self) {
        self.state().any_user = true;
    }

    /// As another account sees it: a folder with the same number and other emails.
    pub fn empty(&self) {
        self.state().letters.clear();
    }

    pub fn calls(&self) -> usize {
        self.state().calls
    }

    /// Every command so far, without its number.
    pub fn heard(&self) -> Vec<String> {
        self.state().heard.clone()
    }

    /// Those since the last time that start with this.
    pub fn heard_now(&self, start: &str) -> Vec<String> {
        let all = std::mem::take(&mut self.state().heard);
        all.into_iter().filter(|c| c.starts_with(start)).collect()
    }

    /// Returns the connection when it is to be encrypted now.
    async fn talk<S: AsyncRead + AsyncWrite + Unpin>(
        &self,
        stream: S,
        encrypted: bool,
        greets: bool,
    ) -> Option<S> {
        let mut stream = BufReader::new(stream);
        if greets {
            say(&mut stream, "* OK ready").await?;
        }
        let mut signed_in = false;
        loop {
            let line = read_line(&mut stream).await?;
            let (tag, command) = line.split_once(' ')?;
            let (tag, mut command) = (tag.to_string(), command.to_string());
            // A text of which only the length is there comes after we say so.
            while let Some(length) = literal(&command) {
                say(&mut stream, "+ go on").await?;
                let mut text = vec![0; length];
                stream.read_exact(&mut text).await.ok()?;
                let rest = read_line(&mut stream).await?;
                let start = command.rfind('{').unwrap();
                command.truncate(start);
                command.push_str(&format!("\"{}\"{rest}", String::from_utf8(text).unwrap()));
            }
            self.state().heard.push(command.clone());
            let planned = self
                .state()
                .answers
                .iter()
                .find_map(|(start, answer)| command.starts_with(start).then(|| answer.clone()));
            if let Some(answer) = planned {
                say(&mut stream, &answer.replace("{tag}", &tag)).await?;
                continue;
            }
            let word = command.split(' ').next().unwrap_or_default();
            let no = |why: &str| format!("{tag} NO {why}");
            let ok = format!("{tag} OK done");
            let answer = match word {
                "CAPABILITY" => {
                    let more = match self.speaks {
                        Speaks::StartTls if !encrypted => "IMAP4rev1 STARTTLS LOGINDISABLED",
                        _ => self.state().capabilities,
                    };
                    format!("* CAPABILITY {more}\r\n{ok}")
                }
                "STARTTLS" => {
                    say(&mut stream, &ok).await?;
                    return Some(stream.into_inner());
                }
                "LOGIN" => {
                    signed_in = command == format!("LOGIN \"{USERNAME}\" \"{PASSWORD}\"");
                    match signed_in {
                        true => ok,
                        false => no("[AUTHENTICATIONFAILED] Authentication failed."),
                    }
                }
                "AUTHENTICATE" => {
                    let mut words = command.split(' ').skip(1);
                    let way = words.next().unwrap_or_default().to_string();
                    let sent = match words.next() {
                        Some(sent) => sent.to_string(),
                        None => {
                            say(&mut stream, "+ ").await?;
                            read_line(&mut stream).await?
                        }
                    };
                    let sent = String::from_utf8(STANDARD.decode(sent).unwrap()).unwrap();
                    let token = self.state().token.clone();
                    signed_in = match way.as_str() {
                        "PLAIN" => {
                            sent == format!("\0{USERNAME}\0{PASSWORD}")
                                || self.state().any_user && sent.ends_with(PASSWORD)
                        }
                        _ => token.is_some_and(|token| {
                            sent == format!("user=phishing@acme.com\x01auth=Bearer {token}\x01\x01")
                        }),
                    };
                    if !signed_in && way == "XOAUTH2" {
                        // It says why, and then waits for an empty answer.
                        say(&mut stream, "+ eyJzdGF0dXMiOiI0MDEifQ==").await?;
                        assert_eq!(read_line(&mut stream).await?, "");
                    }
                    match signed_in {
                        true => ok,
                        false => no("AUTHENTICATE failed."),
                    }
                }
                "EXAMINE" if signed_in => {
                    let state = self.state();
                    match command == format!("EXAMINE \"{}\"", state.folder) {
                        true => format!(
                            "* {} EXISTS\r\n* OK [UIDVALIDITY {}] number\r\n{tag} OK [READ-ONLY] done",
                            state.letters.len(),
                            state.folder_number
                        ),
                        false => no("[NONEXISTENT] No such folder"),
                    }
                }
                "UID" if signed_in && command.starts_with("UID SEARCH ") => {
                    format!("* SEARCH{}\r\n{ok}", self.search(&command))
                }
                "UID" if signed_in && command.starts_with("UID FETCH ") => {
                    let number: u32 = command.split(' ').nth(2)?.parse().ok()?;
                    while self.state().holds || self.state().holds_at == Some(number) {
                        tokio::time::sleep(Duration::from_millis(5)).await;
                    }
                    if self.state().breaks_at == Some(number) {
                        // In the middle of it.
                        let half = format!("* 1 FETCH (UID {number} BODY[]<0> {{500}}\r\nSubject:");
                        stream.write_all(half.as_bytes()).await.ok()?;
                        return None;
                    }
                    let letters = self.state().letters.clone();
                    let place = letters.iter().position(|l| l.number == number);
                    if let Some(place) = place {
                        let most = command.split("BODY.PEEK[]<0.").nth(1)?;
                        let most: usize = most.split('>').next()?.parse().ok()?;
                        hand_over(&mut stream, place + 1, &letters[place], most).await?;
                    }
                    ok
                }
                "LOGOUT" => {
                    say(&mut stream, &format!("* BYE\r\n{ok}")).await?;
                    return None;
                }
                _ => format!("{tag} BAD what?"),
            };
            say(&mut stream, &answer).await?;
        }
    }

    /// `UID SEARCH UID 5:* SINCE 3-Nov-2026`
    fn search(&self, command: &str) -> String {
        let words: Vec<&str> = command.split(' ').collect();
        assert_eq!((words[2], words[4]), ("UID", "SINCE"), "{command}");
        let from: u32 = words[3].strip_suffix(":*").unwrap().parse().unwrap();
        let since = NaiveDate::parse_from_str(words[5], "%d-%b-%Y").unwrap();
        let state = self.state();
        let last = state.letters.last().map_or(0, |l| l.number);
        // `*` is the last one, also when that is smaller.
        let wanted =
            |l: &&Letter| (l.number >= from || l.number == last) && l.at.date_naive() >= since;
        let found = state.letters.iter().filter(wanted);
        found.map(|l| format!(" {}", l.number)).collect()
    }
}

async fn hand_over(
    stream: &mut (impl AsyncWrite + Unpin),
    place: usize,
    letter: &Letter,
    most: usize,
) -> Option<()> {
    let length = (letter.text.len() + letter.more).min(most);
    let at = letter.at.format("%d-%b-%Y %H:%M:%S +0000");
    let head = format!(
        "* {place} FETCH (FLAGS (\\Seen) UID {} INTERNALDATE \"{at}\" BODY[]<0> {{{length}}}\r\n",
        letter.number
    );
    stream.write_all(head.as_bytes()).await.ok()?;
    let text = &letter.text[..letter.text.len().min(length)];
    stream.write_all(text).await.ok()?;
    let rest = vec![b'a'; length - text.len()];
    stream.write_all(&rest).await.ok()?;
    stream.write_all(b")\r\n").await.ok()
}

fn literal(command: &str) -> Option<usize> {
    let (_, length) = command.strip_suffix('}')?.rsplit_once('{')?;
    length.parse().ok()
}

async fn say(stream: &mut (impl AsyncWrite + Unpin), text: &str) -> Option<()> {
    let line = format!("{text}\r\n");
    stream.write_all(line.as_bytes()).await.ok()?;
    stream.flush().await.ok()
}

async fn read_line(stream: &mut (impl AsyncBufReadExt + Unpin)) -> Option<String> {
    let mut line = String::new();
    let read = stream.read_line(&mut line).await.ok()?;
    (read > 0).then(|| line.trim_end_matches(['\r', '\n']).to_string())
}

/// A server that begins its answer to a search with this again and again, and never ends it.
/// Returns its port and how many bytes it got rid of.
pub async fn endless(says: Vec<u8>, pause: Duration) -> (u16, Arc<Mutex<usize>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let said = Arc::new(Mutex::new(0));
    let count = said.clone();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            let (says, count) = (says.clone(), count.clone());
            tokio::spawn(async move {
                let mut stream = BufReader::new(stream);
                say(&mut stream, "* OK ready").await?;
                loop {
                    let line = read_line(&mut stream).await?;
                    let (tag, command) = line.split_once(' ')?;
                    while command.starts_with("UID SEARCH") {
                        stream.write_all(&says).await.ok()?;
                        *count.lock().unwrap() += says.len();
                        tokio::time::sleep(pause).await;
                    }
                    if command == "CAPABILITY" {
                        say(&mut stream, "* CAPABILITY IMAP4rev1 SASL-IR AUTH=PLAIN").await?;
                    }
                    say(&mut stream, &format!("{tag} OK done")).await?;
                }
                #[allow(unreachable_code)]
                Some(())
            });
        }
    });
    (port, said)
}
