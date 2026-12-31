//! Files that come with an email, as they are stored with it.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// What kind of file comes with an email.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AttachmentKind {
    Docx,
    Xlsx,
    Pptx,
    Pdf,
    Html,
    Svg,
    /// An invitation for a calendar.
    Ics,
    /// Somebody made it themselves. It is one of the files of the email.
    Own,
}

impl AttachmentKind {
    /// Whether people design it in SIPHON.
    pub fn is_designed(self) -> bool {
        !matches!(self, Self::Ics | Self::Own)
    }
}

/// The size of a page.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaperSize {
    #[default]
    A4,
    A5,
    Letter,
    /// A slide of 16 to 9.
    Wide,
    /// A slide of 4 to 3.
    Slide,
}

/// Fonts that look the same in every kind of file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaperFont {
    Arial,
    #[default]
    Calibri,
    Times,
    Courier,
}

/// What all pages of a file have in common.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Paper {
    pub size: PaperSize,
    pub sideways: bool,
    /// The empty edge, in millimetres.
    pub margin: f64,
    pub colour: String,
    pub font: PaperFont,
    /// The size of the text, in points.
    pub text: f64,
    /// The colour of the text.
    pub ink: String,
}

impl Default for Paper {
    fn default() -> Self {
        Self {
            size: PaperSize::A4,
            sideways: false,
            margin: 20.0,
            colour: "#ffffff".into(),
            font: PaperFont::Calibri,
            text: 11.0,
            ink: "#1f2933".into(),
        }
    }
}

impl Paper {
    /// What a new file of this kind has.
    pub fn of(kind: AttachmentKind) -> Self {
        match kind {
            AttachmentKind::Pptx => Self {
                size: PaperSize::Wide,
                text: 18.0,
                ..Self::default()
            },
            _ => Self::default(),
        }
    }
}

/// A file that comes with an email. Everybody gets one of their own, with their link in it.
/// Every text can have placeholders.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "Stored")]
pub struct Attachment {
    /// Agents tell with it which file was opened.
    pub id: Uuid,
    pub kind: AttachmentKind,
    /// Of the file.
    pub name: String,
    /// What stands in a file that people design here: HTML with few elements and styles.
    pub html: String,
    pub paper: Paper,
    /// Of an invitation: its title, its text and what the link in it is called.
    pub title: String,
    pub text: String,
    pub button: String,
    /// It has a QR code with the link.
    pub qrcode: bool,
    /// The path of a file that somebody made themselves.
    pub file: String,
    /// Of an invitation: so many working days after the email, when it begins, and how long it is.
    pub days: u16,
    pub time: String,
    pub minutes: u16,
}

/// An attachment as it is read. The first ones had no HTML, but a title, a text, and a link and a
/// QR code below them.
#[derive(Deserialize)]
struct Stored {
    id: Uuid,
    kind: AttachmentKind,
    #[serde(default)]
    name: String,
    #[serde(default)]
    html: String,
    paper: Option<Paper>,
    #[serde(default)]
    title: String,
    #[serde(default)]
    text: String,
    #[serde(default)]
    button: String,
    #[serde(default)]
    qrcode: bool,
    #[serde(default)]
    logo: bool,
    #[serde(default)]
    file: String,
    #[serde(default)]
    days: u16,
    #[serde(default)]
    time: String,
    #[serde(default)]
    minutes: u16,
}

impl From<Stored> for Attachment {
    fn from(s: Stored) -> Self {
        let html = match s.kind.is_designed() && s.html.trim().is_empty() {
            true => designed(&s),
            false => s.html,
        };
        Self {
            id: s.id,
            kind: s.kind,
            name: s.name,
            html,
            paper: s.paper.unwrap_or_else(|| Paper::of(s.kind)),
            title: s.title,
            text: s.text,
            button: s.button,
            qrcode: s.qrcode,
            file: s.file,
            days: s.days,
            time: s.time,
            minutes: s.minutes,
        }
    }
}

const BUTTON: &str = "display: inline-block; padding: 8pt 18pt; background-color: \
                      {{company.colour}}; font-weight: bold; text-decoration: none";

fn escaped(text: &str) -> String {
    let text = text.replace('&', "&amp;");
    text.replace('<', "&lt;").replace('>', "&gt;")
}

/// What stood in the parts of the first ones, as HTML.
fn designed(s: &Stored) -> String {
    let mut html = String::from("<section>\n");
    if s.logo {
        html += "<img src=\"{{ company.logo }}\" alt=\"\" style=\"width: 40mm\">\n";
    }
    if !s.title.trim().is_empty() {
        html += &format!("<h1>{}</h1>\n", escaped(s.title.trim()));
    }
    let lines: Vec<&str> = s.text.lines().map(str::trim).collect();
    // In a table of Excel, a `|` began the next column.
    let is_row = |line: &str| s.kind == AttachmentKind::Xlsx && line.contains('|');
    for some in lines.chunk_by(|one, next| is_row(one) == is_row(next)) {
        if is_row(some[0]) {
            html += &table(some);
            continue;
        }
        for line in some.iter().filter(|line| !line.is_empty()) {
            html += &format!("<p>{}</p>\n", escaped(line));
        }
    }
    if !s.button.trim().is_empty() {
        let name = escaped(s.button.trim());
        html += &format!("<p><a href=\"{{{{ link }}}}\" style=\"{BUTTON}\">{name}</a></p>\n");
    }
    if s.qrcode {
        html += "<img src=\"{{ qrcode }}\" alt=\"QR code\" style=\"width: 40mm\">\n";
    }
    html + "</section>\n"
}

fn table(lines: &[&str]) -> String {
    let rows: Vec<Vec<&str>> = lines
        .iter()
        .map(|line| line.split('|').map(str::trim).collect())
        .collect();
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let mut html = String::from("<table>\n");
    for (number, row) in rows.iter().enumerate() {
        let tag = if number == 0 { "th" } else { "td" };
        let cells = (0..columns).map(|at| {
            let text = escaped(row.get(at).copied().unwrap_or_default());
            format!("<{tag}>{text}</{tag}>")
        });
        html += &format!("<tr>{}</tr>\n", cells.collect::<String>());
    }
    html + "</table>\n"
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn read(value: Value) -> Attachment {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn attachments_of_the_first_form_are_carried_over() {
        let id = Uuid::from_u128(7);
        let a = read(json!({
            "id": id, "kind": "xlsx", "name": "List.xlsx", "title": "Hours & <rules>",
            "text": "Hello {{ first_name }},\r\n\nName | Days\nAnn | 3 | x\nsee {{ link }}",
            "button": "Open", "qrcode": true, "logo": true, "file": "", "days": 0, "time": "",
            "minutes": 0,
        }));
        assert_eq!(a.paper, Paper::default());
        assert!(a.qrcode);
        assert_eq!(
            a.html,
            format!(
                "<section>\n<img src=\"{{{{ company.logo }}}}\" alt=\"\" style=\"width: 40mm\">\n\
                 <h1>Hours &amp; &lt;rules&gt;</h1>\n<p>Hello {{{{ first_name }}}},</p>\n<table>\n\
                 <tr><th>Name</th><th>Days</th><th></th></tr>\n\
                 <tr><td>Ann</td><td>3</td><td>x</td></tr>\n</table>\n<p>see {{{{ link }}}}</p>\n\
                 <p><a href=\"{{{{ link }}}}\" style=\"{BUTTON}\">Open</a></p>\n\
                 <img src=\"{{{{ qrcode }}}}\" alt=\"QR code\" style=\"width: 40mm\">\n</section>\n"
            )
        );
        // Once it is written, it is read as it is.
        let again = read(serde_json::to_value(&a).unwrap());
        assert_eq!(again, a);
    }

    #[test]
    fn a_design_is_read_as_it_is() {
        let id = Uuid::from_u128(7);
        let a = read(json!({
            "id": id, "kind": "pptx", "name": "x", "html": "<section></section>",
            "paper": {"size": "slide", "margin": 12.5},
        }));
        assert_eq!(a.html, "<section></section>");
        assert_eq!(a.paper.size, PaperSize::Slide);
        assert_eq!((a.paper.margin, a.paper.text), (12.5, 11.0));
        // An invitation has no design.
        let a = read(json!({"id": id, "kind": "ics", "name": "x", "title": "Meeting"}));
        assert_eq!((a.html.as_str(), a.title.as_str()), ("", "Meeting"));
        let a = read(json!({"id": id, "kind": "pptx", "name": "x"}));
        assert_eq!((a.paper.size, a.paper.text), (PaperSize::Wide, 18.0));
        assert_eq!(a.html, "<section>\n</section>\n");
    }
}
