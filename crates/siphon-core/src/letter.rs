//! An email in the form in which mail servers take it.

use lettre::message::header::ContentType;
use lettre::message::{Attachment, Mailbox, MultiPart, SinglePart};
use lettre::{Address, Message};
use siphon_crypto::hash::random_hex;
use siphon_db::emails::EmailContent;
use siphon_protocol::text;

use crate::companies::Company;
use crate::emails::{self, Email, Values};
use crate::headers::{self, Header};
use crate::page_files::{self, Owner};
use crate::pages::{self, Attached, Brand};
use crate::scenarios::{aside, brand};
use crate::{ApiError, AppContext};

/// Who writes to whom.
pub struct Letter<'a> {
    pub from: Mailbox,
    pub to: Mailbox,
    /// The header of the engagement.
    pub mark: Option<&'a Header>,
    /// Those of the sender.
    pub headers: &'a [Header],
    /// The address of the invisible picture that tells when the email is opened.
    pub picture: Option<&'a str>,
}

/// An email that only lacks what is different for everybody. It is made once.
pub struct Prepared {
    content: EmailContent,
    html: String,
    pictures: Vec<SinglePart>,
    brand: Brand,
}

fn picture(a: Attached) -> Result<SinglePart, ApiError> {
    let kind = ContentType::parse(&a.content_type).map_err(ApiError::internal)?;
    Ok(Attachment::new_inline_with_name(a.id, a.name).body(a.data, kind))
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
        aside(move || {
            let content = email.content;
            let (html, attached) = pages::render_email(&content.html, &files, &brand)?;
            let pictures = attached.into_iter().map(picture);
            Ok(Self {
                pictures: pictures.collect::<Result<_, _>>()?,
                content,
                html,
                brand,
            })
        })
        .await?
    }

    /// The whole email as one person gets it.
    pub fn compose(&self, values: &Values<'_>, letter: Letter<'_>) -> Result<Message, ApiError> {
        let done = emails::fill(&self.content, &self.html, &self.brand, values);
        let html = SinglePart::html(match letter.picture {
            Some(address) => with_picture(done.html, address),
            None => done.html,
        });
        let both = MultiPart::alternative().singlepart(SinglePart::plain(done.text));
        let body = if self.pictures.is_empty() {
            both.singlepart(html)
        } else {
            let whole = MultiPart::related().singlepart(html);
            let pictures = self.pictures.iter().cloned();
            both.multipart(pictures.fold(whole, MultiPart::singlepart))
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
