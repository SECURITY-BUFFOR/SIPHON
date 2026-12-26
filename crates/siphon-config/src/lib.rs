//! Configuration.
//!
//! * [`Settings`]: static process settings read from the environment once at startup.
//! * [`Configuration`]: dynamic settings resolved from environment variables, then values stored
//!   in the database, then defaults. Editable at runtime through the API; values set in the
//!   environment are read-only there.

pub mod dynamic;
pub mod setting;
pub mod settings;

pub use dynamic::{Change, ConfigError, Configuration, SECRET_PLACEHOLDER, Source, UpdateErrors};
pub use setting::{Setting, SettingKind};
pub use settings::Settings;
