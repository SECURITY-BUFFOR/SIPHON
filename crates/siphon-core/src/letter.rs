//! An email in the form in which mail servers take it.

use std::collections::BTreeSet;

use chrono::Utc;
use chrono_tz::Tz;
use lettre::message::header::{ContentTransferEncoding, ContentType};
use lettre::message::{Attachment, Body, Mailbox, MultiPart, SinglePart};
use lettre::{Address, Message};
use siphon_crypto::hash::random_hex;
use siphon_db::emails::EmailContent;
use siphon_protocol::text;

use crate::attachments::{Made, Reader, Ready};
use crate::companies::Company;
use crate::emails::{self, Email, Links, SAMPLE_SENDER, Values};
use crate::headers::{self, Header};
use crate::page_files::{self, Owner};
use crate::pages::{self, Attached, Brand, Files};
use crate::preview::sample;
use crate::scenarios::{aside, brand};
use crate::{ApiError, AppContext, code};

/// Who writes to whom.
pub struct Letter<'a> {
    pub from: Mailbox,
    pub to: Mailbox,
    /// The header of the engagement.
    pub mark: Option<&'a Header>,
    /// Those of the sender.
    pub headers: &'a [Header],
    /// Whether it has the invisible picture that tells when it is opened.
    pub picture: bool,
    /// For the time in an invitation.
    pub zone: Tz,
}

/// An email that only lacks what is different for everybody. It is made once.
pub struct Prepared {
    content: EmailContent,
    html: String,
    pictures: Vec<SinglePart>,
    /// It has a QR code, which is different for everybody.
    has_code: bool,
    attachments: Vec<Ready>,
    brand: Brand,
}

fn picture(a: Attached) -> Result<SinglePart, ApiError> {
    let kind = ContentType::parse(&a.content_type).map_err(ApiError::internal)?;
    Ok(Attachment::new_inline_with_name(a.id, a.name).body(a.data, kind))
}

/// A file that comes with the email. As Base64, no server on the way changes a letter of it.
fn attached(made: Made) -> Result<SinglePart, ApiError> {
    let kind = ContentType::parse(&made.content_type).map_err(ApiError::internal)?;
    let body = Body::new_with_encoding(made.data, ContentTransferEncoding::Base64);
    let body = body.map_err(|_| ApiError::internal("a file cannot be written as Base64"))?;
    Ok(Attachment::new(made.name).body(body, kind))
}

/// Puts it behind everything that people see.
fn with_picture(mut html: String, address: &str) -> String {
    let img = format!(
        "<img src=\"{}\" width=\"1\" height=\"1\" alt=\"\">",
        text::escaped(address)
    );
    let end = html.to_ascii_lowercase().rfind("</body");
    html.insert_str(end.unwrap_or(html.len()), &img);
    html
}

impl Prepared {
    pub async fn of(ctx: &AppContext, email: Email, company: &Company) -> Result<Self, ApiError> {
        let files = page_files::read_all(ctx, Owner::Email(email.id)).await?;
        let brand = brand(ctx, company).await?;
        aside(move || Self::from(email.content, &files, brand)).await?
    }

    fn from(content: EmailContent, files: &Files, brand: Brand) -> Result<Self, ApiError> {
        let (html, attached) = pages::render_email(&content.html, files, &brand)?;
        let pictures = attached.into_iter().map(picture);
        let attachments = content.attachments.iter().cloned();
        let attachments = attachments.map(|a| Ready::of(a, files, &brand));
        Ok(Self {
            attachments: attachments.collect::<Result<_, _>>()?,
            pictures: pictures.collect::<Result<_, _>>()?,
            has_code: emails::has_code(&html),
            content,
            html,
            brand,
        })
    }

    /// The names of the placeholders in it, also in files that somebody made.
    pub fn names(&self) -> BTreeSet<String> {
        let mut names = emails::names(&self.content);
        names.extend(self.attachments.iter().flat_map(Ready::names));
        names
    }

    /// The whole email as one person gets it.
    pub fn compose(&self, values: &Values<'_>, letter: Letter<'_>) -> Result<Message, ApiError> {
        let code = self.has_code.then(|| Attached {
            id: format!("code@{}", random_hex(8)),
            name: "qrcode.png".into(),
            content_type: "image/png".into(),
            data: code::png(&values.links.code()),
        });
        let shown = code.as_ref().map(|c| format!("cid:{}", c.id));
        let shown = shown.unwrap_or_default();
        let done = emails::fill(&self.content, &self.html, &self.brand, values, &shown);
        let html = SinglePart::html(match letter.picture {
            true => with_picture(done.html, &values.links.picture()),
            false => done.html,
        });
        let code = code.map(picture).transpose()?;
        let pictures: Vec<SinglePart> = self.pictures.iter().cloned().chain(code).collect();
        let both = MultiPart::alternative().singlepart(SinglePart::plain(done.text));
        let body = if pictures.is_empty() {
            both.singlepart(html)
        } else {
            let whole = MultiPart::related().singlepart(html);
            both.multipart(pictures.into_iter().fold(whole, MultiPart::singlepart))
        };
        let reader = Reader {
            values,
            brand: &self.brand,
            from: (
                letter.from.name.clone().unwrap_or_default(),
                letter.from.email.to_string(),
            ),
            now: Utc::now(),
            zone: letter.zone,
        };
        let files = self.attachments.iter().map(|a| attached(a.make(&reader)?));
        let files: Vec<SinglePart> = files.collect::<Result<_, _>>()?;
        let body = if files.is_empty() {
            body
        } else {
            let whole = MultiPart::mixed().multipart(body);
            files.into_iter().fold(whole, MultiPart::singlepart)
        };
        // The library would name this computer in it.
        let id = format!("<{}@{}>", random_hex(16), letter.from.email.domain());
        let message = Message::builder()
            .message_id(Some(id))
            .from(letter.from)
            .to(letter.to)
            .subject(done.subject);
        headers::write(message, letter.mark, letter.headers)?
            .multipart(body)
            .map_err(ApiError::internal)
    }
}

/// How many bytes mail servers get when a made-up person gets this email.
pub(crate) fn size_of(c: &EmailContent, files: &Files, brand: &Brand) -> Result<usize, ApiError> {
    let prepared = Prepared::from(c.clone(), files, brand.clone())?;
    let mut person = sample();
    emails::name_columns(prepared.names(), &mut person);
    let links = Links::sample();
    let values = Values {
        person,
        links: &links,
    };
    let letter = Letter {
        from: mailbox(&brand.name, SAMPLE_SENDER)?,
        to: mailbox("", SAMPLE_SENDER)?,
        mark: None,
        headers: &[],
        picture: true,
        zone: Tz::UTC,
    };
    Ok(prepared.compose(&values, letter)?.formatted().len())
}

/// An address as mail servers take it. The name is empty when nobody knows it.
pub fn mailbox(name: &str, address: &str) -> Result<Mailbox, ApiError> {
    let address: Address = address.parse().map_err(|_| {
        ApiError::bad_request(format!("“{address}” is no address that emails can go to."))
    })?;
    let name = name.trim();
    Ok(Mailbox::new(
        (!name.is_empty()).then(|| name.into()),
        address,
    ))
}
