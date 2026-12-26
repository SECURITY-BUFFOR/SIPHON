//! Reads a mailbox. It says only commands that change nothing there: the folder is opened with
//! EXAMINE and emails are fetched with PEEK, so they do not even count as read. Nothing that a
//! server says about emails gets into an error or the log.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::{STANDARD, STANDARD_NO_PAD};
use chrono::{DateTime, NaiveDate, Utc};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, ServerName};
use rustls::{ClientConfig, RootCertStore};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::time::Instant;
use tokio_rustls::TlsConnector;

use crate::senders::tls_problem;

/// The beginning of an email is enough: links stand in its text.
const EMAIL_MAX: usize = 10 * 1024 * 1024;
/// All lines of an answer together. A list of 200,000 emails fits in it.
const LINES_MAX: usize = 2 * 1024 * 1024;
/// An answer may take so many times as long as a sign of life.
const ANSWER: u32 = 12;

/// Why a mailbox cannot be read, in words for operators.
#[derive(Clone, Debug)]
pub enum Trouble {
    /// Until somebody changes something.
    Wrong(String),
    /// Perhaps it is only for a moment.
    Away(String),
}

impl fmt::Display for Trouble {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (Self::Wrong(text) | Self::Away(text)) = self;
        f.write_str(text)
    }
}

pub struct Place<'a> {
    pub host: &'a str,
    pub port: u16,
    /// `starttls`, `tls` or `none`.
    pub encryption: &'a str,
    /// PEM.
    pub authority: Option<&'a str>,
    /// How long to wait for a sign of life.
    pub patience: Duration,
}

trait Stream: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Stream for T {}

/// A piece of what a server says.
#[derive(Debug, PartialEq, Eq)]
enum Token {
    Open,
    Close,
    Word(String),
    Data(Vec<u8>),
}

/// Something that a server says.
struct Said {
    /// Its first line.
    line: String,
    tokens: Vec<Token>,
}

/// How a command ended when it did not work.
enum Failed {
    /// With what the server said about it.
    Refused(String),
    Trouble(Trouble),
}

impl From<Trouble> for Failed {
    fn from(trouble: Trouble) -> Self {
        Self::Trouble(trouble)
    }
}

pub struct Email {
    /// When it came into the mailbox.
    pub at: Option<DateTime<Utc>>,
    pub data: Vec<u8>,
}

pub struct Inbox {
    stream: BufReader<Box<dyn Stream>>,
    /// The server, for operators.
    place: String,
    patience: Duration,
    commands: u32,
    room: Room,
}

/// What is left for the answer to a command: no server can keep us forever or fill the memory.
struct Room {
    until: Instant,
    lines: usize,
    texts: usize,
}

impl Room {
    fn new(patience: Duration) -> Self {
        Self {
            until: Instant::now() + patience * ANSWER,
            lines: LINES_MAX,
            texts: EMAIL_MAX,
        }
    }
}

fn too_much() -> Trouble {
    Trouble::Away("The mail server sent more than it was asked for.".into())
}

/// Whether a server repeats a part of what it must not tell others.
fn repeats(why: &str, secrets: &[&str]) -> bool {
    let letters = |c: char| c.is_ascii_alphanumeric() || "+/=".contains(c);
    let mut words = why.split(|c| !letters(c)).filter(|w| w.len() >= 4);
    let whole = secrets.iter().any(|s| !s.is_empty() && why.contains(s));
    whole || words.any(|w| secrets.iter().any(|s| s.contains(w)))
}

fn broke_off() -> Trouble {
    Trouble::Away("The connection to the mail server broke off.".into())
}

fn tls(place: &Place<'_>) -> Result<TlsConnector, Trouble> {
    let wrong = |e: &dyn fmt::Display| Trouble::Wrong(format!("The encryption cannot start: {e}."));
    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let own = place.authority.unwrap_or_default().as_bytes();
    for der in CertificateDer::pem_slice_iter(own) {
        let der = der.map_err(|e| wrong(&e))?;
        roots.add(der).map_err(|e| wrong(&e))?;
    }
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| wrong(&e))?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(TlsConnector::from(Arc::new(config)))
}

/// The name of a folder as IMAP wants it: other letters as UTF-16 in a kind of base64.
fn folder_name(name: &str) -> String {
    let mut done = String::new();
    let mut others = String::new();
    let flush = |others: &mut String, done: &mut String| {
        if !others.is_empty() {
            let bytes: Vec<u8> = others.encode_utf16().flat_map(u16::to_be_bytes).collect();
            let text = STANDARD_NO_PAD.encode(bytes).replace('/', ",");
            done.push_str(&format!("&{text}-"));
            others.clear();
        }
    };
    for c in name.chars() {
        if !matches!(c, ' '..='~') {
            others.push(c);
            continue;
        }
        flush(&mut others, &mut done);
        match c {
            '&' => done.push_str("&-"),
            '"' | '\\' => done.extend(['\\', c]),
            c => done.push(c),
        }
    }
    flush(&mut others, &mut done);
    done
}

fn tokens(line: &[u8]) -> Vec<Token> {
    let mut all = Vec::new();
    let mut rest = line.iter().copied().peekable();
    while let Some(byte) = rest.next() {
        match byte {
            b' ' => {}
            b'(' => all.push(Token::Open),
            b')' => all.push(Token::Close),
            b'"' => {
                let mut text = Vec::new();
                while let Some(byte) = rest.next().filter(|b| *b != b'"') {
                    text.push(match byte {
                        b'\\' => rest.next().unwrap_or(byte),
                        byte => byte,
                    });
                }
                all.push(Token::Data(text));
            }
            byte => {
                let mut word = vec![byte];
                while let Some(byte) = rest.next_if(|b| !b" ()".contains(b)) {
                    word.push(byte);
                }
                all.push(Token::Word(String::from_utf8_lossy(&word).into_owned()));
            }
        }
    }
    all
}

/// How many bytes follow a line that ends like this.
fn follows(tokens: &[Token]) -> Option<usize> {
    let Token::Word(last) = tokens.last()? else {
        return None;
    };
    last.strip_prefix('{')?.strip_suffix('}')?.parse().ok()
}

impl Said {
    /// What the command with this name came to, if this says it.
    fn result(&self, command: &str) -> Option<Result<(), Failed>> {
        let rest = self.line.strip_prefix(command)?.strip_prefix(' ')?;
        let (word, text) = rest.split_once(' ').unwrap_or((rest, ""));
        Some(match word.eq_ignore_ascii_case("OK") {
            true => Ok(()),
            false => Err(Failed::Refused(text.to_string())),
        })
    }

    /// The words behind `* NAME`.
    fn words(&self, name: &str) -> Option<impl Iterator<Item = &str>> {
        let mut words = self.tokens.iter().filter_map(|t| match t {
            Token::Word(word) => Some(word.as_str()),
            _ => None,
        });
        let is = words.next() == Some("*");
        (is && words.next()?.eq_ignore_ascii_case(name)).then_some(words)
    }

    /// What it says about an email: `* 12 FETCH (NAME value NAME value)`.
    fn email(self, number: u32) -> Option<Email> {
        let mut tokens = self.tokens.into_iter();
        let mut word = || match tokens.next() {
            Some(Token::Word(word)) => Some(word),
            _ => None,
        };
        if (word()?, word()?.parse::<u32>().is_ok()) != ("*".into(), true)
            || !word()?.eq_ignore_ascii_case("FETCH")
        {
            return None;
        }
        let (mut is_it, mut at, mut data) = (false, None, None);
        let mut depth = 0;
        let mut name: Option<String> = None;
        for token in tokens {
            match token {
                Token::Open => depth += 1,
                Token::Close => {
                    depth -= 1;
                    if depth == 1 {
                        name = None;
                    }
                }
                _ if depth != 1 => {}
                token => match (name.take(), token) {
                    (None, Token::Word(word)) => name = Some(word.to_uppercase()),
                    (Some(name), Token::Word(word)) if name == "UID" => {
                        is_it = word.parse() == Ok(number);
                    }
                    (Some(name), Token::Data(text)) if name == "INTERNALDATE" => {
                        let text = String::from_utf8_lossy(&text).into_owned();
                        let time = DateTime::parse_from_str(text.trim(), "%d-%b-%Y %H:%M:%S %z");
                        at = time.ok().map(|t| t.with_timezone(&Utc));
                    }
                    (Some(name), Token::Data(text)) if name.starts_with("BODY[]") => {
                        data = Some(text);
                    }
                    _ => {}
                },
            }
        }
        let data = data.filter(|_| is_it)?;
        Some(Email { at, data })
    }
}

impl Inbox {
    pub async fn connect(place: Place<'_>) -> Result<Self, Trouble> {
        let name = format!("{} on port {}", place.host, place.port);
        let silent = || {
            let seconds = place.patience.as_secs();
            Trouble::Away(format!(
                "{name} did not answer in {seconds} seconds. Check port and encryption."
            ))
        };
        let unreachable = |e: std::io::Error| {
            let inner = e.get_ref().and_then(|e| e.downcast_ref::<rustls::Error>());
            match inner {
                Some(tls) => Trouble::Wrong(tls_problem(tls, place.host)),
                None => {
                    // The number of an error of the system says nothing to operators.
                    let text = e.to_string();
                    let text = text.split(" (os error").next().unwrap_or_default();
                    Trouble::Away(format!("{name} cannot be reached: {text}."))
                }
            }
        };
        let patience = place.patience;
        let encrypt = async |stream: Box<dyn Stream>| -> Result<Box<dyn Stream>, Trouble> {
            let wrong = |_| Trouble::Wrong(format!("“{}” is no name of a server.", place.host));
            let to = ServerName::try_from(place.host.to_string()).map_err(wrong)?;
            let encrypting = tls(&place)?.connect(to, stream);
            let stream = tokio::time::timeout(patience, encrypting).await;
            let stream = stream.map_err(|_| silent())?.map_err(unreachable)?;
            let stream: Box<dyn Stream> = Box::new(stream);
            Ok(stream)
        };
        let connecting = TcpStream::connect((place.host, place.port));
        let stream = tokio::time::timeout(patience, connecting).await;
        let stream = stream.map_err(|_| silent())?.map_err(unreachable)?;
        // Commands are short, and the next one waits for the answer.
        stream.set_nodelay(true).map_err(unreachable)?;
        let mut stream: Box<dyn Stream> = Box::new(stream);
        if place.encryption == "tls" {
            stream = encrypt(stream).await?;
        }
        let mut inbox = Self {
            stream: BufReader::new(stream),
            place: name.clone(),
            patience,
            commands: 0,
            room: Room::new(patience),
        };
        let greeting = inbox.hear().await.map_err(|_| silent())?;
        if !greeting.line.to_uppercase().starts_with("* OK") {
            return Err(Trouble::Away(format!("{name} is not ready.")));
        }
        if place.encryption == "starttls" {
            if let Err(e) = inbox.command("STARTTLS").await {
                return Err(match e {
                    Failed::Refused(_) => Trouble::Wrong(format!(
                        "{name} offers no encryption. Nothing was sent. Try TLS or another port."
                    )),
                    Failed::Trouble(trouble) => trouble,
                });
            }
            // What came before the encryption is not believed.
            inbox.stream = BufReader::new(encrypt(inbox.stream.into_inner()).await?);
        }
        Ok(inbox)
    }

    // ---- talking ----

    async fn say(&mut self, line: &str) -> Result<(), Trouble> {
        let line = format!("{line}\r\n");
        let saying = async {
            self.stream.write_all(line.as_bytes()).await?;
            self.stream.flush().await
        };
        let said = tokio::time::timeout(self.patience, saying).await;
        said.map_err(|_| broke_off())?.map_err(|_| broke_off())
    }

    /// Reads until the end of a line or, with `length`, so many bytes.
    async fn read(&mut self, length: Option<usize>) -> Result<Vec<u8>, Trouble> {
        let mut data = Vec::new();
        while length != Some(data.len()) {
            let until = self.room.until.min(Instant::now() + self.patience);
            let more = tokio::time::timeout_at(until, self.stream.fill_buf()).await;
            let more = more.map_err(|_| {
                Trouble::Away(match until == self.room.until {
                    true => "The mail server takes too long for an answer.".into(),
                    false => format!("{} stopped answering.", self.place),
                })
            })?;
            let more = more.map_err(|_| broke_off())?;
            if more.is_empty() {
                return Err(broke_off());
            }
            let end = match length {
                Some(length) => Some(length - data.len()),
                None => more.iter().position(|b| *b == b'\n').map(|n| n + 1),
            };
            let part = &more[..end.unwrap_or(more.len()).min(more.len())];
            let room = match length {
                Some(_) => &mut self.room.texts,
                None => &mut self.room.lines,
            };
            *room = room.checked_sub(part.len()).ok_or_else(too_much)?;
            data.extend_from_slice(part);
            let read = part.len();
            self.stream.consume(read);
            if length.is_none() && end.is_some() {
                break;
            }
        }
        Ok(data)
    }

    async fn hear(&mut self) -> Result<Said, Trouble> {
        if Instant::now() >= self.room.until {
            let text = "The mail server takes too long for an answer.";
            return Err(Trouble::Away(text.into()));
        }
        let mut line = String::new();
        let mut all = Vec::new();
        // An email has a size and a text. More than that nobody asks for.
        for part in 0..10 {
            let text = self.read(None).await?;
            let text = text.trim_ascii_end();
            if part == 0 {
                line = String::from_utf8_lossy(text).into_owned();
            }
            all.extend(tokens(text));
            let Some(length) = follows(&all) else {
                return Ok(Said { line, tokens: all });
            };
            if length > self.room.texts {
                break;
            }
            all.pop();
            all.push(Token::Data(self.read(Some(length)).await?));
        }
        Err(too_much())
    }

    /// Returns the name that the answer has.
    async fn begin(&mut self, command: &str) -> Result<String, Trouble> {
        self.commands += 1;
        self.room = Room::new(self.patience);
        let name = format!("A{}", self.commands);
        self.say(&format!("{name} {command}")).await?;
        Ok(name)
    }

    /// Returns everything that was said until the command was done.
    async fn command(&mut self, command: &str) -> Result<Vec<Said>, Failed> {
        let name = self.begin(command).await?;
        let mut all = Vec::new();
        loop {
            let said = self.hear().await?;
            match said.result(&name) {
                Some(result) => return result.map(|()| all),
                None => all.push(said),
            }
        }
    }

    // ---- signing in ----

    async fn abilities(&mut self) -> Result<Vec<String>, Failed> {
        let said = self.command("CAPABILITY").await?;
        let words = said.iter().filter_map(|s| s.words("CAPABILITY"));
        Ok(words.flatten().map(str::to_uppercase).collect())
    }

    async fn authenticate(&mut self, way: &str, what: &str, can: &[String]) -> Result<(), Failed> {
        let what = STANDARD.encode(what);
        let mut given = can.iter().any(|c| c == "SASL-IR");
        let command = match given {
            true => format!("AUTHENTICATE {way} {what}"),
            false => format!("AUTHENTICATE {way}"),
        };
        let name = self.begin(&command).await?;
        loop {
            let said = self.hear().await?;
            if said.line.starts_with('+') {
                // The second time it says what is wrong, and waits for an answer to that.
                self.say(if given { "" } else { &what }).await?;
                given = true;
            } else if let Some(result) = said.result(&name) {
                return result;
            }
        }
    }

    async fn login(&mut self, username: &str, password: &str) -> Result<(), Failed> {
        let name = self.begin(&format!("LOGIN {{{}}}", username.len())).await?;
        // Each text goes on its own, so that it can hold any letter.
        let mut texts = [
            format!("{username} {{{}}}", password.len()),
            password.to_string(),
        ]
        .into_iter();
        loop {
            let said = self.hear().await?;
            if said.line.starts_with('+') {
                self.say(&texts.next().unwrap_or_default()).await?;
            } else if let Some(result) = said.result(&name) {
                return result;
            }
        }
    }

    pub async fn sign_in(&mut self, username: &str, password: &str) -> Result<(), Trouble> {
        let what = format!("\0{username}\0{password}");
        let sent = STANDARD.encode(&what);
        let done = async {
            let can = self.abilities().await?;
            if can.iter().any(|c| c == "AUTH=PLAIN") {
                return self.authenticate("PLAIN", &what, &can).await;
            }
            if can.iter().any(|c| c == "LOGINDISABLED") {
                return Err(Failed::Trouble(Trouble::Wrong(format!(
                    "{} takes no password this way. Try another encryption.",
                    self.place
                ))));
            }
            self.login(username, password).await
        };
        done.await.map_err(|e| match e {
            // Everybody in the company can read this.
            Failed::Refused(why) if repeats(&why, &[password, &sent]) => {
                Trouble::Wrong("The mail server refuses the sign-in.".into())
            }
            Failed::Refused(why) => {
                let why: String = why
                    .replace(char::is_control, " ")
                    .chars()
                    .take(300)
                    .collect();
                Trouble::Wrong(format!(
                    "The mail server refuses the sign-in: {}",
                    why.trim()
                ))
            }
            Failed::Trouble(trouble) => trouble,
        })
    }

    /// With a token instead of a password. `false` when the server does not take it.
    pub async fn sign_in_with(&mut self, address: &str, token: &str) -> Result<bool, Trouble> {
        let done = async {
            let can = self.abilities().await?;
            let what = format!("user={address}\x01auth=Bearer {token}\x01\x01");
            self.authenticate("XOAUTH2", &what, &can).await
        };
        match done.await {
            Ok(()) => Ok(true),
            Err(Failed::Refused(_)) => Ok(false),
            Err(Failed::Trouble(trouble)) => Err(trouble),
        }
    }

    // ---- reading ----

    /// Returns the number of the folder. When it has another one, all its emails have, too.
    pub async fn open(&mut self, folder: &str) -> Result<i64, Trouble> {
        let command = format!("EXAMINE \"{}\"", folder_name(folder));
        let said = self.command(&command).await.map_err(|e| match e {
            Failed::Refused(_) => Trouble::Wrong(format!(
                "There is no folder “{folder}” in this mailbox, or this account may not open it."
            )),
            Failed::Trouble(trouble) => trouble,
        })?;
        let mut numbers = said.iter().filter_map(|s| {
            let (_, rest) = s.line.split_once("[UIDVALIDITY ")?;
            rest.split(']').next()?.parse().ok()
        });
        Ok(numbers.next().unwrap_or(0))
    }

    /// The numbers of the emails after this one that came on this day or later.
    pub async fn after(&mut self, last: i64, since: NaiveDate) -> Result<Vec<u32>, Trouble> {
        let from = last + 1;
        let command = format!("UID SEARCH UID {from}:* SINCE {}", since.format("%d-%b-%Y"));
        let said = self.command(&command).await.map_err(|e| match e {
            Failed::Refused(_) => {
                Trouble::Away("The mail server does not say which emails there are.".into())
            }
            Failed::Trouble(trouble) => trouble,
        })?;
        let numbers = said.iter().filter_map(|s| s.words("SEARCH")).flatten();
        let mut all: Vec<u32> = numbers
            .filter_map(|n| n.parse().ok())
            // The last email always belongs to `*`.
            .filter(|n| i64::from(*n) >= from)
            .collect();
        all.sort_unstable();
        all.dedup();
        Ok(all)
    }

    /// `None` when it is not there any more.
    pub async fn email(&mut self, number: u32) -> Result<Option<Email>, Trouble> {
        let command = format!("UID FETCH {number} (UID INTERNALDATE BODY.PEEK[]<0.{EMAIL_MAX}>)");
        let said = self.command(&command).await.map_err(|e| match e {
            Failed::Refused(_) => {
                Trouble::Away("The mail server does not hand over an email.".into())
            }
            Failed::Trouble(trouble) => trouble,
        })?;
        Ok(said.into_iter().find_map(|s| s.email(number)))
    }

    pub async fn close(mut self) {
        let _ = tokio::time::timeout(self.patience, self.command("LOGOUT")).await;
    }
}
