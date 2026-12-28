//! The design for reports about campaigns. AXIOM imports it, and then has fields for all the numbers
//! that the plugin brings.

use std::io::Write;

use flate2::Compression;
use flate2::write::GzEncoder;
use serde_json::{Value, json};

use crate::ApiError;

const DESIGN: &str = include_str!("design/design.json");
const TEMPLATE: &str = include_str!("design/template.html");
const STYLES: &str = include_str!("design/styles.css");

macro_rules! assets {
    ($($name:literal),* $(,)?) => {
        &[$(($name, include_bytes!(concat!("design/assets/", $name)))),*]
    };
}

/// Fonts and pictures, the licences of the fonts, and the screenshots of the example.
const ASSETS: &[(&str, &[u8])] = assets![
    "cover-computer.png",
    "end-computer.png",
    "example-email.png",
    "example-explanation.png",
    "example-questionnaire.png",
    "example-sign-in.png",
    "IBM-VGA-9x16.woff2",
    "IBM-VGA-CREDITS.txt",
    "IBMPlex-OFL.txt",
    "IBMPlexMono-Regular.woff2",
    "IBMPlexSans-Italic.woff2",
    "IBMPlexSans-Regular.woff2",
    "IBMPlexSans-SemiBold.woff2",
    "IBMPlexSans-SemiBoldItalic.woff2",
    "sb-computer.png",
    "top-bar.svg",
];

fn design() -> Value {
    let mut design: Value = serde_json::from_str(DESIGN).expect("the design is valid JSON");
    design["report_template"] = json!(TEMPLATE);
    design["report_styles"] = json!(STYLES);
    design
}

/// The design as AXIOM exports and imports one.
pub fn archive() -> Result<Vec<u8>, ApiError> {
    let design = design();
    let id = design["id"].as_str().unwrap_or_default();
    let mut archive = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::default()));
    let mut add = |path: String, data: &[u8]| {
        let mut header = tar::Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_mode(0o644);
        archive.append_data(&mut header, path, data)
    };
    let text = serde_json::to_vec_pretty(&design).map_err(ApiError::internal)?;
    add(format!("{id}.json"), &text).map_err(ApiError::internal)?;
    for (name, data) in ASSETS {
        add(format!("{id}-assets/{name}"), data).map_err(ApiError::internal)?;
    }
    let mut zipped = archive.into_inner().map_err(ApiError::internal)?;
    zipped.flush().map_err(ApiError::internal)?;
    zipped.finish().map_err(ApiError::internal)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::axiom::numbers::{FIELDS, Part};

    /// Whether `there` are the fields that these parts want, also those within them.
    fn has(there: &Value, id: &str, parts: &[Part]) {
        let inner = match there["type"].as_str().unwrap() {
            "list" => &there["items"],
            _ => there,
        };
        let inner = inner["properties"].as_array().unwrap();
        let known = |p: &Value| (p["id"].clone(), p["type"].clone());
        let known: Vec<_> = inner.iter().map(known).collect();
        let expected: Vec<_> = parts.iter().map(|p| (json!(p.id), json!(p.kind))).collect();
        assert_eq!(known, expected, "{id}");
        for (part, there) in parts.iter().zip(inner).filter(|(p, _)| p.kind == "list") {
            has(there, part.id, part.parts);
        }
    }

    #[test]
    fn it_has_a_field_for_every_number() {
        let design = design();
        let sections = design["report_sections"].as_array().unwrap();
        let fields = sections
            .iter()
            .flat_map(|s| s["fields"].as_array().unwrap());
        for field in FIELDS {
            let there = fields.clone().find(|f| f["id"] == field.id);
            let there = there.unwrap_or_else(|| panic!("{}", field.id));
            has(there, field.id, field.parts);
        }
    }

    #[test]
    fn every_file_that_it_uses_is_there() {
        let used = format!("{TEMPLATE}{STYLES}{DESIGN}");
        for (name, data) in ASSETS {
            assert!(!data.is_empty(), "{name}");
            // The licences of the fonts are for people.
            let licence = name.ends_with(".txt");
            let used = used.contains(&format!("/assets/name/{name}"));
            assert!(licence || used, "{name}");
        }
        for part in used.split("/assets/name/").skip(1) {
            let name = part.split(['"', ')']).next().unwrap();
            assert!(ASSETS.iter().any(|(n, _)| *n == name), "{name}");
        }
    }

    #[test]
    fn it_is_in_english_and_nobodys_own() {
        let all = format!("{TEMPLATE}{STYLES}{DESIGN}");
        for word in ["Krzysztof", "h4mr3r", "ą", "ę", "ł", "ś", "ż"] {
            assert!(!all.contains(word), "{word}");
        }
    }
}
