//! The settings the web interface needs before and after signing in
//! (`/api/public/utils/settings`): sign-in providers and enabled features; signed-in users also
//! get the tags of the installation.

use serde_json::{Value, json};

use crate::users::User;
use crate::{AppContext, sso};

fn non_empty(v: Option<String>) -> Value {
    match v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
        Some(s) => json!(s),
        None => Value::Null,
    }
}

pub fn auth_providers(ctx: &AppContext) -> Vec<Value> {
    let mut out = Vec::new();
    if ctx.config.get_bool("LOCAL_USER_AUTH_ENABLED") {
        out.push(json!({"type": "local", "id": "local", "name": "Local User"}));
    }
    for p in sso::oidc_providers(ctx) {
        out.push(json!({"type": "oidc", "id": p.id, "name": p.label}));
    }
    if ctx.config.get_bool("REMOTE_USER_AUTH_ENABLED") {
        out.push(json!({"type": "remoteuser", "id": sso::REMOTE_USER, "name": "Remote User"}));
    }
    out
}

/// The payload; `user` adds the parts for signed-in users.
pub fn build(ctx: &AppContext, user: Option<&User>) -> Value {
    let c = &ctx.config;
    let mut v = json!({
        "auth_providers": auth_providers(ctx),
        "default_auth_provider": non_empty(c.get_str("DEFAULT_AUTH_PROVIDER")),
        "default_reauth_provider": non_empty(c.get_str("DEFAULT_REAUTH_PROVIDER")),
        "features": {
            "forgot_password": crate::reset::available(ctx),
            "backup": ctx.settings.backup_key.is_some(),
        },
    });
    if user.is_some() {
        v["instance_tags"] = json!(ctx.settings.instance_tags);
    }
    v
}
