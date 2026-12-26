//! What administrators need to set the plugin up: its files, and whether AXIOM gets through to here.

use std::io::{Cursor, Write};

use serde_json::{Value, json};
use siphon_db::axiom as db;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use crate::{ApiError, AppContext};

/// The folder in the ZIP. AXIOM looks for one for each plugin.
const FOLDER: &str = "siphon";
const MANIFEST: &str = include_str!("plugin/plugin.toml");

const PAGES: [(&str, &str); 8] = [
    ("api.js", include_str!("plugin/static/api.js")),
    ("dom.js", include_str!("plugin/static/dom.js")),
    ("findings.js", include_str!("plugin/static/findings.js")),
    ("numbers.js", include_str!("plugin/static/numbers.js")),
    ("index.html", include_str!("plugin/static/index.html")),
    ("index.js", include_str!("plugin/static/index.js")),
    ("page.css", include_str!("plugin/static/page.css")),
    ("plugin.js", include_str!("plugin/static/plugin.js")),
];

/// Where AXIOM finds the plugin's side of SIPHON.
fn address(ctx: &AppContext) -> Option<String> {
    let url = ctx.settings.public_url()?;
    Some(format!("{}/api/axiom", url.trim_end_matches('/')))
}

/// The plugin as a ZIP. It has the address of this SIPHON in it, and no secrets.
pub fn plugin(ctx: &AppContext) -> Result<Vec<u8>, ApiError> {
    let address = address(ctx).ok_or_else(|| {
        ApiError::conflict(
            "The plugin needs the address of SIPHON. Set PUBLIC_URL in app.env, restart SIPHON and try again.",
        )
    })?;
    // A text in JSON is one in TOML, too.
    let address = Value::from(address).to_string();
    let manifest = MANIFEST
        .replace("{{version}}", env!("CARGO_PKG_VERSION"))
        .replace("{{url}}", &address);
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    let first = (format!("{FOLDER}/plugin.toml"), manifest.as_str());
    let pages = PAGES.map(|(name, content)| (format!("{FOLDER}/static/{name}"), content));
    for (place, content) in std::iter::once(first).chain(pages) {
        // AXIOM can run as another user than the one who unpacks it.
        let options = SimpleFileOptions::default()
            .unix_permissions(0o644)
            .last_modified_time(zip::DateTime::default());
        zip.start_file(place, options).map_err(ApiError::internal)?;
        zip.write_all(content.as_bytes())
            .map_err(ApiError::internal)?;
    }
    let done = zip.finish().map_err(ApiError::internal)?;
    Ok(done.into_inner())
}

pub async fn state(ctx: &AppContext) -> Result<Value, ApiError> {
    let state = db::state(&ctx.db.pool).await?;
    Ok(json!({
        "url": address(ctx),
        "has_key": super::secret(ctx).is_some(),
        "read_only": ctx.config.is_set_in_env("AXIOM_PLUGIN_SECRET"),
        "last_call": state.last_call,
        "problem": state.problem,
        "problem_at": state.problem_at,
    }))
}

/// Notes that a request of AXIOM was in order.
pub async fn called(ctx: &AppContext) {
    // Whoever asked gets an answer all the same.
    if let Err(e) = db::called(&ctx.db.pool).await {
        tracing::error!("a request of AXIOM could not be noted: {e}");
    }
}

/// Notes why one was refused.
pub async fn refused(ctx: &AppContext, why: &str) {
    if let Err(e) = db::refused(&ctx.db.pool, why).await {
        tracing::error!("a refused request of AXIOM could not be noted: {e}");
    }
}

/// With another key nothing is known yet.
pub async fn begin_anew(ctx: &AppContext) {
    if let Err(e) = db::forget_state(&ctx.db.pool).await {
        tracing::error!("what was noted about requests of AXIOM could not be deleted: {e}");
    }
}
