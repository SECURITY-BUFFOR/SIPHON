//! The plugin for AXIOM. Its pages run in AXIOM, which passes their requests on to SIPHON and signs
//! them with the name of its user.

pub mod connections;
mod counting;
pub mod design;
pub mod findings;
pub mod language;
mod markdown;
pub mod numbers;
mod polish;
pub mod projects;
mod scenarios;
pub mod setup;
pub mod signature;
pub mod texts;

use uuid::{Uuid, uuid};

use crate::AppContext;

/// How AXIOM knows the plugin, wherever it is installed.
pub const PLUGIN: Uuid = uuid!("b6d1f0a4-7c1e-4e0f-9a53-2e8d3c5f7a10");

/// The key that AXIOM and SIPHON share. Without one there is no plugin.
pub fn secret(ctx: &AppContext) -> Option<String> {
    let secret = ctx.config.get_str("AXIOM_PLUGIN_SECRET")?;
    let secret = secret.trim();
    (!secret.is_empty()).then(|| secret.to_string())
}
