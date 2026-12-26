//! A small mail server that keeps what it gets, and can refuse, wait and break off.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair};
use rustls::ServerConfig;
use rustls::pki_types::PrivateKeyDer;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Speaks {
    Plain,
    StartTls,
    Tls,
}

#[derive(Clone)]
pub enum Answer {
    Say(&'static str),
    /// Only this one time.
    Once(&'static str),
    /// Never.
    Wait,
    /// The usual, but not before [`Mailbox::recover`].
    Hold,
    BreakOff,
}

/// An email as it arrived.
#[derive(Clone, Debug, Default)]
pub struct Arrived {
    pub hello: String,
    pub encrypted: bool,
    /// Who signed in.
    pub username: String,
    pub from: String,
    pub to: Vec<String>,
    pub email: String,
    pub at: Option<Instant>,
}

#[derive(Default)]
struct State {
    answers: HashMap<String, Answer>,
    arrived: Vec<Arrived>,
    /// Every line a client said, outside of emails.
    heard: Vec<String>,
    /// How often a client connected.
    calls: usize,
}

/// An authority, and certificates made by it.
pub struct Authority {
    params: CertificateParams,
    key: KeyPair,
    pub pem: String,
}

impl Authority {
    pub fn new(name: &str) -> Self {
        let mut params = CertificateParams::default();
        params.distinguished_name.push(DnType::CommonName, name);
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let key = KeyPair::generate().unwrap();
        let pem = params.self_signed(&key).unwrap().pem();
        Self { params, key, pem }
    }

    /// Certificate and key for a server.
    pub fn issue(&self, host: &str) -> (rcgen::Certificate, KeyPair) {
        let issuer = Issuer::from_params(&self.params, &self.key);
        let params = CertificateParams::new(vec![host.to_string()]).unwrap();
        let key = KeyPair::generate().unwrap();
        (params.signed_by(&key, &issuer).unwrap(), key)
    }
}

#[derive(Clone)]
pub struct Mailbox {
    pub port: u16,
    speaks: Speaks,
    tls: TlsAcceptor,
    state: Arc<Mutex<State>>,
}

pub const USERNAME: &str = "campaigns";
pub const PASSWORD: &str = " p@ss wörd ";

impl Mailbox {
    /// Its certificate is for `localhost`.
    pub async fn start(speaks: Speaks, authority: &Authority) -> Self {
        Self::named("localhost", speaks, authority).await
    }

    pub async fn named(host: &str, speaks: Speaks, authority: &Authority) -> Self {
        let (certificate, key) = authority.issue(host);
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let key = PrivateKeyDer::try_from(key.serialize_der()).unwrap();
        let config = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![certificate.der().clone()], key)
            .unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mailbox = Self {
            port: listener.local_addr().unwrap().port(),
            speaks,
            tls: TlsAcceptor::from(Arc::new(config)),
            state: Arc::default(),
        };
        let serving = mailbox.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let mailbox = serving.clone();
                mailbox.state.lock().unwrap().calls += 1;
                tokio::spawn(async move {
                    if mailbox.speaks == Speaks::Tls {
                        if let Ok(stream) = mailbox.tls.accept(stream).await {
                            mailbox.talk(stream, true, true).await;
                        }
                    } else if let Some(stream) = mailbox.talk(stream, false, true).await
                        && let Ok(stream) = mailbox.tls.accept(stream).await
                    {
                        mailbox.talk(stream, true, false).await;
                    }
                });
            }
        });
        mailbox
    }

    /// From now on answers everything that starts with `said` like this. `connect` is the first
    /// word to a client, `.` the end of an email.
    pub fn answer(&self, said: &str, answer: Answer) {
        let mut state = self.state.lock().unwrap();
        state.answers.insert(said.to_uppercase(), answer);
    }

    /// Answers as usual again to everything that starts with `said`.
    pub fn usual(&self, said: &str) {
        let mut state = self.state.lock().unwrap();
        state.answers.remove(&said.to_uppercase());
    }

    /// Answers as usual again.
    pub fn recover(&self) {
        self.state.lock().unwrap().answers.clear();
    }

    pub fn arrived(&self) -> Vec<Arrived> {
        self.state.lock().unwrap().arrived.clone()
    }

    pub fn heard(&self) -> Vec<String> {
        self.state.lock().unwrap().heard.clone()
    }

    pub fn calls(&self) -> usize {
        self.state.lock().unwrap().calls
    }

    fn planned(&self, said: &str) -> Option<Answer> {
        let said = said.to_uppercase();
        let state = self.state.lock().unwrap();
        let mut answers = state.answers.iter();
        answers
            .find(|(start, _)| said.starts_with(*start))
            .map(|(_, a)| a.clone())
    }

    /// Returns the connection when it is to be encrypted now.
    async fn talk<S: AsyncRead + AsyncWrite + Unpin>(
        &self,
        stream: S,
        encrypted: bool,
        greets: bool,
    ) -> Option<S> {
        let mut stream = BufReader::new(stream);
        let mut now = Arrived {
            encrypted,
            ..Default::default()
        };
        if greets && !self.reply(&mut stream, "connect", "220 mail").await {
            return None;
        }
        loop {
            let line = read_line(&mut stream).await?;
            self.state.lock().unwrap().heard.push(line.clone());
            let upper = line.to_uppercase();
            let usual = if let Some(name) = upper.strip_prefix("EHLO ") {
                now.hello = name.to_lowercase();
                match self.speaks {
                    Speaks::StartTls if !encrypted => "250-mail\r\n250-STARTTLS\r\n250 8BITMIME",
                    _ => "250-mail\r\n250-AUTH PLAIN LOGIN\r\n250 8BITMIME",
                }
            } else if upper == "STARTTLS" {
                if !self.reply(&mut stream, &line, "220 go on").await {
                    return None;
                }
                return Some(stream.into_inner());
            } else if let Some(sent) = line.strip_prefix("AUTH PLAIN ") {
                let sent = String::from_utf8(STANDARD.decode(sent).unwrap()).unwrap();
                now.username = sent.split('\0').nth(1).unwrap().to_string();
                match sent == format!("\0{USERNAME}\0{PASSWORD}") {
                    true => "235 welcome",
                    false => "535 5.7.8 Wrong username or password",
                }
            } else if let Some(from) = line.strip_prefix("MAIL FROM:") {
                now.from = address(from);
                "250 ok"
            } else if let Some(to) = line.strip_prefix("RCPT TO:") {
                now.to.push(address(to));
                "250 ok"
            } else if upper == "DATA" {
                "354 go on"
            } else if upper == "RSET" {
                (now.from, now.to) = Default::default();
                "250 ok"
            } else if upper == "QUIT" {
                "221 bye"
            } else {
                "500 what?"
            };
            let went_well =
                !matches!(self.planned(&line), Some(Answer::Say(s)) if s.starts_with(['4', '5']));
            if !self.reply(&mut stream, &line, usual).await || upper == "QUIT" {
                return None;
            }
            if upper.starts_with("RCPT") && !went_well {
                now.to.pop();
            }
            if upper == "DATA" && went_well {
                now.email = read_email(&mut stream).await?;
                now.at = Some(Instant::now());
                if !matches!(self.planned("."), Some(Answer::Say(_))) {
                    self.state.lock().unwrap().arrived.push(now.clone());
                }
                (now.from, now.to) = Default::default();
                if !self.reply(&mut stream, ".", "250 taken").await {
                    return None;
                }
            }
        }
    }

    /// Whether the connection goes on.
    async fn reply(&self, stream: &mut (impl AsyncWrite + Unpin), to: &str, usual: &str) -> bool {
        while matches!(self.planned(to), Some(Answer::Hold)) {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        let text = match self.planned(to) {
            Some(Answer::Say(text)) => text,
            Some(Answer::Once(text)) => {
                let mut state = self.state.lock().unwrap();
                let said = to.to_uppercase();
                state.answers.retain(|start, _| !said.starts_with(start));
                text
            }
            Some(Answer::Wait) => std::future::pending().await,
            Some(Answer::BreakOff) => return false,
            Some(Answer::Hold) | None => usual,
        };
        stream
            .write_all(format!("{text}\r\n").as_bytes())
            .await
            .is_ok()
            && stream.flush().await.is_ok()
    }
}

fn address(said: &str) -> String {
    let inner = said.trim_start().trim_start_matches('<');
    inner.split('>').next().unwrap_or_default().to_string()
}

async fn read_line(stream: &mut (impl AsyncBufReadExt + Unpin)) -> Option<String> {
    let mut line = String::new();
    let read = stream.read_line(&mut line).await.ok()?;
    (read > 0).then(|| line.trim_end().to_string())
}

async fn read_email(stream: &mut (impl AsyncReadExt + Unpin)) -> Option<String> {
    let mut bytes = Vec::new();
    while !bytes.ends_with(b"\r\n.\r\n") {
        bytes.push(stream.read_u8().await.ok()?);
    }
    bytes.truncate(bytes.len() - 3);
    // A dot at the start of a line is sent twice.
    Some(String::from_utf8(bytes).unwrap().replace("\r\n..", "\r\n."))
}
