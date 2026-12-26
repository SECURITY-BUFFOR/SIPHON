//! The dynamic configuration: typed settings resolved from the environment, then values
//! stored in the database, then defaults.

use std::collections::HashMap;
use std::fmt;
use std::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};

use serde_json::{Map, Value};

use crate::setting::{self, Setting, SettingKind};

/// Shown instead of the value of a secret setting; sending it back leaves the value unchanged.
pub const SECRET_PLACEHOLDER: &str = "********";

/// Where the current value of a setting comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Environment,
    Database,
    Default,
}

/// A rejected change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfigError {
    UnknownSetting(String),
    /// The value comes from the environment, so it cannot be changed here.
    SetInEnvironment(String),
    /// The value does not fit the setting's kind.
    InvalidValue {
        id: String,
        message: String,
    },
}

impl ConfigError {
    /// The setting the error is about.
    pub fn setting_id(&self) -> &str {
        match self {
            ConfigError::UnknownSetting(id)
            | ConfigError::SetInEnvironment(id)
            | ConfigError::InvalidValue { id, .. } => id,
        }
    }
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::UnknownSetting(id) => write!(f, "{id}: there is no such setting"),
            ConfigError::SetInEnvironment(id) => write!(
                f,
                "{id}: the value is set in the environment; change it there"
            ),
            ConfigError::InvalidValue { id, message } => write!(f, "{id}: {message}"),
        }
    }
}

impl std::error::Error for ConfigError {}

/// Several rejected changes (one per setting at most).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateErrors(pub Vec<ConfigError>);

impl UpdateErrors {
    /// `{"<setting id>": ["message"]}`, the field error shape of the API.
    pub fn to_field_errors(&self) -> Value {
        let mut m = Map::new();
        for e in &self.0 {
            let msg = match e {
                ConfigError::UnknownSetting(_) => "There is no such setting.".to_string(),
                ConfigError::SetInEnvironment(_) => {
                    "The value is set in the environment and cannot be changed here.".to_string()
                }
                ConfigError::InvalidValue { message, .. } => message.clone(),
            };
            let entry = m
                .entry(e.setting_id().to_string())
                .or_insert_with(|| Value::Array(Vec::new()));
            if let Value::Array(a) = entry {
                a.push(Value::String(msg));
            }
        }
        Value::Object(m)
    }
}

impl fmt::Display for UpdateErrors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, e) in self.0.iter().enumerate() {
            if i > 0 {
                f.write_str("; ")?;
            }
            write!(f, "{e}")?;
        }
        Ok(())
    }
}

impl std::error::Error for UpdateErrors {}

/// One accepted change: store `Some(value)`, or remove the stored value with `None` (the
/// setting falls back to its default).
#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub id: String,
    pub value: Option<Value>,
}

struct State {
    /// All settings in display order.
    settings: Vec<Setting>,
    /// Values from the environment.
    env: HashMap<String, Value>,
    /// Environment values that could not be used, by setting id.
    env_problems: HashMap<String, String>,
    /// Values stored in the database.
    db: HashMap<String, Value>,
}

impl State {
    fn get(&self, id: &str) -> Option<&Setting> {
        self.settings.iter().find(|s| s.id == id)
    }

    fn resolve(&self, s: &Setting) -> (Value, Source) {
        if let Some(v) = self.env.get(s.id) {
            return (v.clone(), Source::Environment);
        }
        // A stored value that does not fit is ignored and reported by `problems`.
        if let Some(v) = self.db.get(s.id).filter(|v| s.kind.check(v).is_ok()) {
            return (v.clone(), Source::Database);
        }
        (s.default.clone(), Source::Default)
    }
}

/// The dynamic configuration of one process. Cheap to read; values change through
/// [`Configuration::set_db_values`] (reload) and [`Configuration::apply`].
pub struct Configuration {
    state: RwLock<State>,
}

impl fmt::Debug for Configuration {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Configuration")
            .field("settings", &self.read().settings.len())
            .finish()
    }
}

impl Default for Configuration {
    fn default() -> Self {
        Configuration::with_env(std::iter::empty::<(String, String)>())
    }
}

impl Configuration {
    /// Settings with environment values from the current process. Variables that are not valid
    /// UTF-8 are passed over (`std::env::vars` would panic).
    pub fn from_env() -> Self {
        Configuration::with_env(
            std::env::vars_os()
                .filter_map(|(k, v)| Some((k.into_string().ok()?, v.into_string().ok()?))),
        )
    }

    /// Settings with the given environment instead of the process environment.
    pub fn with_env<K, V>(vars: impl IntoIterator<Item = (K, V)>) -> Self
    where
        K: Into<String>,
        V: Into<String>,
    {
        let settings = setting::all();
        let mut env = HashMap::new();
        let mut env_problems = HashMap::new();
        for (id, raw) in vars {
            let (id, raw) = (id.into(), raw.into());
            let Some(s) = settings.iter().find(|s| s.id == id) else {
                continue;
            };
            if raw.trim().is_empty() {
                continue;
            }
            match parse_env_value(s.kind, &raw) {
                Ok(v) => env.insert(id, v).map(|_| ()),
                Err(e) => env_problems.insert(id, e).map(|_| ()),
            };
        }
        Configuration {
            state: RwLock::new(State {
                settings,
                env,
                env_problems,
                db: HashMap::new(),
            }),
        }
    }

    fn read(&self) -> RwLockReadGuard<'_, State> {
        self.state.read().unwrap_or_else(|e| e.into_inner())
    }

    fn write(&self) -> RwLockWriteGuard<'_, State> {
        self.state.write().unwrap_or_else(|e| e.into_inner())
    }

    /// Replaces all values loaded from the database (at startup, and when another process
    /// announces a change).
    pub fn set_db_values<K: Into<String>>(&self, values: impl IntoIterator<Item = (K, Value)>) {
        let mut state = self.write();
        state.db = values.into_iter().map(|(k, v)| (k.into(), v)).collect();
    }

    /// Applies accepted changes to the database layer of this process (after they are stored).
    pub fn apply(&self, changes: &[Change]) {
        let mut state = self.write();
        for c in changes {
            match &c.value {
                Some(v) => state.db.insert(c.id.clone(), v.clone()),
                None => state.db.remove(&c.id),
            };
        }
    }

    /// Checks a change request (`{"ID": value, …}`, `null` resets to the default) as sent by
    /// the settings page. Returns the changes to store, or every problem found. A secret sent
    /// back as [`SECRET_PLACEHOLDER`] is left unchanged.
    pub fn validate_update(
        &self,
        request: &Map<String, Value>,
    ) -> Result<Vec<Change>, UpdateErrors> {
        let state = self.read();
        let mut changes = Vec::new();
        let mut errors = Vec::new();
        for (id, value) in request {
            let Some(s) = state.get(id) else {
                errors.push(ConfigError::UnknownSetting(id.clone()));
                continue;
            };
            if s.secret && value.as_str() == Some(SECRET_PLACEHOLDER) {
                continue;
            }
            if state.env.contains_key(id) {
                errors.push(ConfigError::SetInEnvironment(id.clone()));
                continue;
            }
            if value.is_null() {
                changes.push(Change {
                    id: id.clone(),
                    value: None,
                });
                continue;
            }
            match s.kind.check(value) {
                Ok(()) => changes.push(Change {
                    id: id.clone(),
                    value: Some(value.clone()),
                }),
                Err(message) => errors.push(ConfigError::InvalidValue {
                    id: id.clone(),
                    message,
                }),
            }
        }
        if errors.is_empty() {
            Ok(changes)
        } else {
            Err(UpdateErrors(errors))
        }
    }

    /// The current value (`null` for unknown settings and unset values without default).
    pub fn get(&self, id: &str) -> Value {
        let state = self.read();
        state
            .get(id)
            .map(|s| state.resolve(s).0)
            .unwrap_or(Value::Null)
    }

    /// The value when nothing is set.
    pub fn default_value(&self, id: &str) -> Value {
        let state = self.read();
        state.get(id).map_or(Value::Null, |s| s.default.clone())
    }

    /// The current value and where it comes from.
    pub fn get_with_source(&self, id: &str) -> Option<(Value, Source)> {
        let state = self.read();
        state.get(id).map(|s| state.resolve(s))
    }

    /// Where the current value comes from (`None` for unknown settings).
    pub fn source(&self, id: &str) -> Option<Source> {
        self.get_with_source(id).map(|(_, s)| s)
    }

    /// True when the environment provides the value (the settings page shows it read-only).
    pub fn is_set_in_env(&self, id: &str) -> bool {
        self.read().env.contains_key(id)
    }

    /// A boolean setting (`false` when unset or not a boolean).
    pub fn get_bool(&self, id: &str) -> bool {
        self.get(id).as_bool().unwrap_or(false)
    }

    /// A text setting (`None` when unset).
    pub fn get_str(&self, id: &str) -> Option<String> {
        match self.get(id) {
            Value::String(s) => Some(s),
            _ => None,
        }
    }

    /// A `json` setting as a JSON value: text is parsed, other values are returned as they
    /// are. `None` when unset, empty or not valid JSON.
    pub fn get_json(&self, id: &str) -> Option<Value> {
        match self.get(id) {
            Value::Null => None,
            Value::String(s) if s.trim().is_empty() => None,
            Value::String(s) => serde_json::from_str(&s).ok(),
            other => Some(other),
        }
    }

    /// The settings for the settings page, in display order.
    pub fn definition_json(&self) -> Value {
        let state = self.read();
        state
            .settings
            .iter()
            .map(|s| {
                serde_json::json!({
                    "id": s.id,
                    "type": s.kind.as_str(),
                    "label": s.label,
                    "help": s.help,
                    "default": s.default,
                    "secret": s.secret,
                    // Set in the environment, so it can only be changed there.
                    "read_only": state.env.contains_key(s.id),
                })
            })
            .collect()
    }

    /// Current values for the settings page. Secrets that have a value are replaced by
    /// [`SECRET_PLACEHOLDER`].
    pub fn values_json(&self) -> Map<String, Value> {
        let state = self.read();
        state
            .settings
            .iter()
            .map(|s| {
                let (v, _) = state.resolve(s);
                let shown = if s.secret && !is_blank(&v) {
                    Value::String(SECRET_PLACEHOLDER.into())
                } else {
                    v
                };
                (s.id.to_string(), shown)
            })
            .collect()
    }

    /// Problems with values from the environment or the database that were ignored, for
    /// startup warnings.
    pub fn problems(&self) -> Vec<String> {
        let state = self.read();
        let mut out: Vec<String> = state
            .settings
            .iter()
            .filter_map(|s| {
                state
                    .env_problems
                    .get(s.id)
                    .map(|e| format!("{}: environment value ignored: {e}", s.id))
            })
            .collect();
        for s in &state.settings {
            if state.env.contains_key(s.id) {
                continue;
            }
            if let Some(v) = state.db.get(s.id).filter(|v| !v.is_null())
                && let Err(e) = s.kind.check(v)
            {
                out.push(format!("{}: stored value ignored: {e}", s.id));
            }
        }
        out
    }
}

fn is_blank(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::String(s) => s.is_empty(),
        _ => false,
    }
}

/// Reads an environment value: booleans as `true/false`, `1/0`, `yes/no` or `on/off` in any
/// case, everything else as the text itself.
fn parse_env_value(kind: SettingKind, raw: &str) -> Result<Value, String> {
    let raw = raw.trim();
    let value = match kind {
        SettingKind::Boolean => match raw.to_ascii_lowercase().as_str() {
            "true" | "1" | "yes" | "on" => Value::Bool(true),
            "false" | "0" | "no" | "off" => Value::Bool(false),
            _ => return Err(format!("\"{raw}\" is not a boolean (use true or false)")),
        },
        SettingKind::Text | SettingKind::Json | SettingKind::AxiomKey => {
            Value::String(raw.to_string())
        }
    };
    kind.check(&value)?;
    Ok(value)
}
