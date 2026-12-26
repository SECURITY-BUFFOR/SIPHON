//! Talks to a mail server, one command at a time, so that for every refusal it is known whom it
//! concerns.

use std::error::Error as _;
use std::fmt;
use std::time::Duration;

use lettre::Address;
use lettre::transport::smtp::Error as SmtpError;
use lettre::transport::smtp::authentication::{Credentials, Mechanism};
use lettre::transport::smtp::client::{
    AsyncSmtpConnection, Certificate, TlsParameters, TlsParametersBuilder,
};
use lettre::transport::smtp::commands::{Data, Mail, Rcpt, Rset};
use lettre::transport::smtp::extension::{ClientId, Extension, MailBodyParameter, MailParameter};
use rustls::CertificateError;

use super::Sender;
use crate::AppContext;

/// Why an email did not go out, in words for operators.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SendError {
    /// This person does not get this email. Trying again does not help.
    Address(String),
    /// Not now. The same email can be sent later.
    Later(String),
    /// Nobody gets an email this way until somebody changes something.
    Server(String),
    /// The server does not answer. Perhaps it does later.
    Unreachable(String),
    /// The server had the whole email, but never said whether it takes it.
    Unclear(String),
}

impl fmt::Display for SendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (Self::Address(s)
        | Self::Later(s)
        | Self::Server(s)
        | Self::Unreachable(s)
        | Self::Unclear(s)) = self;
        f.write_str(s)
    }
}

/// How a step went wrong.
enum Problem {
    /// No answer in time.
    Silent,
    Smtp(SmtpError),
}

async fn within<T>(
    patience: Duration,
    step: impl Future<Output = Result<T, SmtpError>>,
) -> Result<T, Problem> {
    match tokio::time::timeout(patience, step).await {
        Ok(done) => done.map_err(Problem::Smtp),
        Err(_) => Err(Problem::Silent),
    }
}

/// What the server said, short enough to show.
fn reply(e: &SmtpError) -> String {
    let code = e.status().map(|c| format!("{c} ")).unwrap_or_default();
    let text = e.source().map(ToString::to_string).unwrap_or_default();
    // The number of an error of the system says nothing to operators.
    let text = text.split(" (os error").next().unwrap_or_default();
    let line = text.replace(char::is_control, " ");
    format!("{code}{}", line.trim()).chars().take(300).collect()
}

fn closes(e: &SmtpError) -> bool {
    e.status().is_some_and(|code| code.to_string() == "421")
}

/// The reason for a failed encryption, if that is what went wrong.
fn tls_error(e: &SmtpError) -> Option<&rustls::Error> {
    let mut next: Option<&(dyn std::error::Error + 'static)> = Some(e);
    while let Some(now) = next {
        // An I/O error does not name the one inside it as its source.
        let inside = now.downcast_ref::<std::io::Error>();
        let inside = inside.and_then(|e| e.get_ref());
        let found = inside
            .and_then(|e| e.downcast_ref())
            .or_else(|| now.downcast_ref());
        if found.is_some() {
            return found;
        }
        next = now.source();
    }
    None
}

pub(crate) fn tls_problem(e: &rustls::Error, host: &str) -> String {
    use rustls::Error::{InvalidCertificate, InvalidMessage};
    match e {
        InvalidCertificate(CertificateError::UnknownIssuer) => {
            "The certificate of the mail server was made by an authority that is not known here. \
             If it is the client's own, upload the certificate of that authority."
                .into()
        }
        InvalidCertificate(CertificateError::Expired | CertificateError::ExpiredContext { .. }) => {
            "The certificate of the mail server has expired.".into()
        }
        InvalidCertificate(
            CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. },
        ) => format!(
            "The certificate of the mail server is not for {host}. Enter the name that is in it."
        ),
        InvalidMessage(_) => {
            "The mail server does not start with encryption on this port. Try STARTTLS.".into()
        }
        other => format!("The encryption with the mail server failed: {other}."),
    }
}

/// A connection to the server of a sender, signed in.
pub struct Connection {
    smtp: AsyncSmtpConnection,
    patience: Duration,
    /// Whether the server has answered everything, so that its next answer belongs to what is said
    /// next.
    ready: bool,
}

/// As long as an email is checked by a server before it says whether it takes it, in steps.
const CHECKING: u32 = 10;

fn tls_parameters(sender: &Sender) -> Result<TlsParameters, SendError> {
    let wrong = |e: SmtpError| SendError::Server(format!("The encryption cannot start: {e}."));
    let f = &sender.row.fields;
    let mut tls: TlsParametersBuilder = TlsParameters::builder(f.host.clone());
    if let Some(pem) = &f.authority {
        tls = tls.add_root_certificate(Certificate::from_pem(pem.as_bytes()).map_err(wrong)?);
    }
    tls.build_rustls().map_err(wrong)
}

pub async fn connect(ctx: &AppContext, sender: &Sender) -> Result<Connection, SendError> {
    let f = &sender.row.fields;
    let patience = ctx.settings.email.timeout;
    let place = format!("{} on port {}", f.host, f.port);
    let failed = |p: Problem| {
        let e = match p {
            Problem::Silent => {
                return SendError::Unreachable(format!(
                    "{place} did not answer in {} seconds. Check port and encryption.",
                    patience.as_secs()
                ));
            }
            Problem::Smtp(e) => e,
        };
        if e.is_transient() {
            return SendError::Later(format!("The mail server is not ready: {}", reply(&e)));
        }
        if e.is_permanent() {
            return SendError::Server(format!("The mail server refuses us: {}", reply(&e)));
        }
        match tls_error(&e) {
            Some(tls) => SendError::Server(tls_problem(tls, &f.host)),
            None => SendError::Unreachable(format!("{place} cannot be reached: {}", reply(&e))),
        }
    };

    let port = u16::try_from(f.port).unwrap_or_default();
    // Received emails show this name.
    let domain = f.from_address.rsplit('@').next().unwrap_or_default();
    let hello = ClientId::Domain(domain.to_string());
    let tls = match f.encryption.as_str() {
        "none" => None,
        _ => Some(tls_parameters(sender)?),
    };
    let from_the_start = tls.clone().filter(|_| f.encryption == "tls");
    let server = (f.host.as_str(), port);
    let connecting =
        AsyncSmtpConnection::connect_tokio1(server, None, &hello, from_the_start, None);
    let mut smtp = within(patience, connecting).await.map_err(failed)?;
    if let Some(tls) = tls.filter(|_| f.encryption == "starttls") {
        if !smtp.can_starttls() {
            return Err(SendError::Server(format!(
                "{place} offers no encryption. Nothing was sent. Try TLS or another port."
            )));
        }
        let starting = smtp.starttls(tls, &hello);
        within(patience, starting).await.map_err(failed)?;
    }
    if let Some(s) = &sender.sign_in {
        let credentials = Credentials::new(s.username.clone(), s.password.clone());
        let ways = [Mechanism::Plain, Mechanism::Login];
        if smtp.server_info().get_auth_mechanism(&ways).is_none() {
            return Err(SendError::Server(format!(
                "{place} offers no sign-in with a password."
            )));
        }
        within(patience, smtp.auth(&ways, &credentials))
            .await
            .map_err(|p| match p {
                Problem::Smtp(e) if e.is_permanent() => SendError::Server(format!(
                    "The mail server refused the sign-in: {}",
                    reply(&e)
                )),
                other => failed(other),
            })?;
    }
    Ok(Connection {
        smtp,
        patience,
        ready: true,
    })
}

impl Connection {
    /// Whether another email can follow after [`SendError::Address`].
    pub fn is_ready(&self) -> bool {
        self.ready
    }

    /// Sends one email to one person.
    pub async fn send(
        &mut self,
        from: &Address,
        to: &Address,
        email: &[u8],
    ) -> Result<(), SendError> {
        let sent = self.transaction(from, to, email).await;
        if matches!(sent, Err(SendError::Address(_))) {
            let reset = self.smtp.command(Rset);
            self.ready = within(self.patience, reset).await.is_ok();
        }
        sent
    }

    async fn transaction(
        &mut self,
        from: &Address,
        to: &Address,
        email: &[u8],
    ) -> Result<(), SendError> {
        /// Before the server has the whole email it cannot deliver it.
        fn failed(p: Problem, permanent: fn(String) -> SendError) -> SendError {
            match p {
                Problem::Silent => SendError::Unreachable("The mail server did not answer.".into()),
                Problem::Smtp(e) if e.is_permanent() => {
                    permanent(format!("The mail server refused it: {}", reply(&e)))
                }
                // 421: it ends the connection, whatever was asked.
                Problem::Smtp(e) if e.is_transient() && !closes(&e) => {
                    SendError::Later(format!("The mail server asks to wait: {}", reply(&e)))
                }
                Problem::Smtp(e) => {
                    SendError::Unreachable(format!("The connection broke off: {}", reply(&e)))
                }
            }
        }

        let patience = self.patience;
        let server = self.smtp.server_info();
        let mut options = Vec::new();
        if ![from, to].iter().all(|a| a.to_string().is_ascii()) {
            if !server.supports_feature(Extension::SmtpUtfEight) {
                return Err(SendError::Address(
                    "The mail server cannot send to addresses with such letters.".into(),
                ));
            }
            options.push(MailParameter::SmtpUtfEight);
        }
        if !email.is_ascii() && server.supports_feature(Extension::EightBitMime) {
            options.push(MailParameter::Body(MailBodyParameter::EightBitMime));
        }
        let mail = self.smtp.command(Mail::new(Some(from.clone()), options));
        within(patience, mail)
            .await
            // It would refuse this sender for everybody.
            .map_err(|p| failed(p, SendError::Server))?;
        let recipient = self.smtp.command(Rcpt::new(to.clone(), Vec::new()));
        within(patience, recipient)
            .await
            .map_err(|p| failed(p, SendError::Address))?;
        within(patience, self.smtp.command(Data))
            .await
            .map_err(|p| failed(p, SendError::Address))?;
        let content = self.smtp.message(email);
        match within(patience * CHECKING, content).await {
            Ok(_) => Ok(()),
            Err(Problem::Smtp(e)) if e.is_permanent() || e.is_transient() => {
                Err(failed(Problem::Smtp(e), SendError::Address))
            }
            Err(_) => Err(SendError::Unclear(
                "The connection broke off after the email, before the mail server answered.".into(),
            )),
        }
    }

    pub async fn close(mut self) {
        let _ = within(self.patience, self.smtp.quit()).await;
    }
}
