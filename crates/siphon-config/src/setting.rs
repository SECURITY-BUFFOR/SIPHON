//! The dynamic settings: what they are called, what they hold and what they mean.

use serde_json::{Value, json};

/// What a setting holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingKind {
    Boolean,
    Text,
    /// Text that must be valid JSON.
    Json,
    /// The key that AXIOM made for its plugin.
    AxiomKey,
}

impl SettingKind {
    pub fn as_str(self) -> &'static str {
        match self {
            SettingKind::Boolean => "boolean",
            SettingKind::Text | SettingKind::AxiomKey => "text",
            SettingKind::Json => "json",
        }
    }

    /// Checks a value for this kind; the problem as a sentence.
    pub fn check(self, value: &Value) -> Result<(), String> {
        match (self, value) {
            (SettingKind::Boolean, Value::Bool(_)) | (SettingKind::Text, Value::String(_)) => {
                Ok(())
            }
            (SettingKind::Json, Value::String(s)) if s.trim().is_empty() => Ok(()),
            (SettingKind::Json, Value::String(s)) => serde_json::from_str::<Value>(s)
                .map(|_| ())
                .map_err(|e| format!("This is not valid JSON: {e}")),
            (SettingKind::AxiomKey, Value::String(s)) => {
                let key = s.trim();
                let is_one = key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit());
                match key.is_empty() || is_one {
                    true => Ok(()),
                    false => Err("This is not a key of AXIOM: 64 digits and letters from a to f. On the server of AXIOM, “axiom plugin secret siphon” prints it.".into()),
                }
            }
            (SettingKind::Boolean, _) => Err("This must be true or false.".into()),
            (SettingKind::Text | SettingKind::Json | SettingKind::AxiomKey, _) => {
                Err("This must be text.".into())
            }
        }
    }
}

/// One dynamic setting.
#[derive(Clone, Debug, PartialEq)]
pub struct Setting {
    pub id: &'static str,
    pub kind: SettingKind,
    pub label: &'static str,
    pub help: &'static str,
    pub default: Value,
    /// The value is never returned by the API (a placeholder is shown when it is set).
    pub secret: bool,
}

/// Every dynamic setting, in the order of the settings page.
pub fn all() -> Vec<Setting> {
    use SettingKind::{AxiomKey, Boolean, Json, Text};
    let setting = |id, kind, label, default, help| Setting {
        id,
        kind,
        label,
        help,
        default,
        secret: false,
    };
    vec![
        setting(
            "LOCAL_USER_AUTH_ENABLED",
            Boolean,
            "Sign-in with password",
            json!(true),
            "Allows signing in with user name and password. Before turning it off, make sure every user has a single sign-on identity.",
        ),
        setting(
            "FORGOT_PASSWORD_ENABLED",
            Boolean,
            "Password reset by email",
            json!(false),
            "Offers a password reset by email on the sign-in page. Needs a mail server, password sign-in, and ALLOWED_HOSTS set to the real host name.",
        ),
        setting(
            "DEFAULT_AUTH_PROVIDER",
            Text,
            "Default sign-in method",
            Value::Null,
            "Sign-in method used without asking when several are available; the sign-in page sends users straight to it.",
        ),
        setting(
            "DEFAULT_REAUTH_PROVIDER",
            Text,
            "Default method to confirm identity",
            Value::Null,
            "Sign-in method used when a user must confirm their identity again before a sensitive action.",
        ),
        Setting {
            secret: true,
            ..setting(
                "OIDC_AUTHLIB_OAUTH_CLIENTS",
                Json,
                "Single sign-on providers",
                Value::Null,
                "OpenID Connect providers as a JSON object keyed by provider id (client id, client secret, metadata URL and options).",
            )
        },
        setting(
            "REMOTE_USER_AUTH_ENABLED",
            Boolean,
            "Sign-in by reverse proxy",
            json!(false),
            "Signs users in from a header set by an authenticating reverse proxy. Only safe when the proxy removes that header from client requests.",
        ),
        setting(
            "REMOTE_USER_AUTH_HEADER",
            Text,
            "Reverse proxy header",
            json!("Remote-User"),
            "Name of the request header that carries the user name for proxy sign-in.",
        ),
        Setting {
            secret: true,
            ..setting(
                "AXIOM_PLUGIN_SECRET",
                AxiomKey,
                "Key of AXIOM",
                Value::Null,
                "Lets the plugin in AXIOM ask for results. “axiom plugin secret siphon” prints it on the server of AXIOM.",
            )
        },
    ]
}
