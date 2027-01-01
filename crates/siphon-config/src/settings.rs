use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

pub const SECRET_KEY_PLACEHOLDER: &str = "TODO-change-me-generate-a-random-secret-key";

/// The branch that `deploy/update.sh` gets.
const NEWEST_VERSION: &str =
    "https://raw.githubusercontent.com/SECURITY-BUFFOR/SIPHON/main/Cargo.toml";

#[derive(Clone, Debug)]
pub struct Settings {
    pub secret_key: String,
    pub debug: bool,
    pub allow_insecure_defaults: bool,
    pub bind: SocketAddr,
    pub allowed_hosts: Vec<String>,
    pub secure_cookies: bool,
    /// Answer HTTPS with a certificate of SIPHON's own authority, without a reverse proxy.
    pub local_tls: bool,
    /// See [`Settings::public_url`].
    pub configured_url: Option<String>,
    pub use_x_forwarded_host: bool,
    /// Take the client address from the last `X-Forwarded-For` entry (set by the reverse proxy).
    pub use_x_forwarded_for: bool,
    pub database_url: String,
    pub database_pool_max: u32,
    pub redis_url: Option<String>,
    /// Uploaded files, encrypted.
    pub media_root: PathBuf,
    pub frontend_dir: PathBuf,
    /// The agent's programs for each processor, which the machines of agents download.
    pub agent_dir: PathBuf,
    pub session_cookie_age: Duration,
    pub mfa_server_name: String,
    pub mfa_fido2_rp_id: Option<String>,
    pub mfa_max_failed_attempts: u32,
    pub mfa_login_timeout: Duration,
    pub sensitive_operation_timeout: Duration,
    /// Do not run periodic maintenance in `siphon serve`.
    pub disable_periodic_tasks: bool,
    /// Where the version of the newest release is written; `None`: nobody looks for one.
    pub update_check_url: Option<String>,
    /// The image that runs, when SIPHON was installed from one.
    pub image: Option<String>,
    pub encryption_keys_json: Option<String>,
    pub default_encryption_key_id: Option<String>,
    pub encryption_plaintext_fallback: bool,
    pub backup_key: Option<String>,
    /// Where backups made on the server are kept.
    pub backup_dir: PathBuf,
    /// How many of them are kept.
    pub backup_keep: usize,
    pub email: EmailSettings,
    pub microsoft: MicrosoftSettings,
    pub instance_tags: Vec<String>,
    pub load_configurations_from_db: bool,
}

#[derive(Clone, Debug, Default)]
pub struct EmailSettings {
    pub host: Option<String>,
    pub port: u16,
    pub user: String,
    pub password: String,
    pub use_tls: bool,
    pub use_ssl: bool,
    pub timeout: Duration,
    pub from: String,
}

/// Where Microsoft 365 is. Its clouds for some countries and authorities have other addresses.
#[derive(Clone, Debug)]
pub struct MicrosoftSettings {
    /// Where apps sign in, such as `https://login.microsoftonline.com`.
    pub login: String,
    /// The server that hands out emails, and its port.
    pub mail: (String, u16),
}

#[derive(Debug, thiserror::Error)]
pub enum SettingsError {
    #[error("invalid value for {0}: {1}")]
    Invalid(&'static str, String),
    #[error("{0}")]
    Message(String),
}

fn env(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

fn env_bool(name: &'static str, default: bool) -> Result<bool, SettingsError> {
    match env(name) {
        None => Ok(default),
        Some(v) => parse_bool(&v).ok_or(SettingsError::Invalid(name, v)),
    }
}

/// Python `strtobool` semantics.
pub fn parse_bool(v: &str) -> Option<bool> {
    match v.trim().to_ascii_lowercase().as_str() {
        "y" | "yes" | "t" | "true" | "on" | "1" => Some(true),
        "n" | "no" | "f" | "false" | "off" | "0" | "" => Some(false),
        _ => None,
    }
}

fn env_csv(name: &str, default: &[&str]) -> Vec<String> {
    match env(name) {
        None => default.iter().map(|s| s.to_string()).collect(),
        Some(v) => v
            .split(',')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect(),
    }
}

/// A positive whole number (`0` and garbage are refused).
fn env_number<T>(name: &'static str, default: T) -> Result<T, SettingsError>
where
    T: std::str::FromStr + PartialOrd + From<u8>,
{
    match env(name) {
        None => Ok(default),
        Some(v) => match v.parse::<T>() {
            Ok(n) if n > T::from(0) => Ok(n),
            _ => Err(SettingsError::Invalid(name, v)),
        },
    }
}

fn env_secs(name: &'static str, default_secs: u64) -> Result<Duration, SettingsError> {
    env_number(name, default_secs).map(Duration::from_secs)
}

/// `https://siphon.example.com:8100`: scheme, name and perhaps a port, nothing else.
fn origin(name: &'static str, v: &str) -> Result<String, SettingsError> {
    let url = v.trim_end_matches('/');
    let host = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"));
    match host {
        Some(n) if !n.is_empty() && !n.contains(['/', '?', '#', '@', ' ']) => Ok(url.into()),
        _ => Err(SettingsError::Invalid(
            name,
            format!("{v} (expected for example https://siphon.example.com)"),
        )),
    }
}

/// People write a host as they open it. Browsers name the port apart, so it would match nothing.
fn without_port(host: &str) -> &str {
    match host.rsplit_once(':') {
        // An address of IPv6 has colons of its own, inside brackets.
        Some((name, port))
            if port.parse::<u16>().is_ok() && (name.ends_with(']') || !name.contains(':')) =>
        {
            name
        }
        _ => host,
    }
}

/// `outlook.office365.com`, or with a port behind it.
fn mail_server(v: &str) -> Result<(String, u16), SettingsError> {
    let (host, port) = v.split_once(':').unwrap_or((v, "993"));
    let fine = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '.';
    match port.parse() {
        Ok(port) if !host.is_empty() && host.chars().all(fine) => Ok((host.into(), port)),
        _ => Err(SettingsError::Invalid("MICROSOFT_MAIL_HOST", v.into())),
    }
}

/// Describes a `.env` error without the text of the line: it usually holds a secret.
fn dotenv_error(e: &dotenvy::Error) -> String {
    match e {
        dotenvy::Error::LineParse(line, _) => {
            let name = line.split('=').next().unwrap_or("").trim();
            let name = name.strip_prefix("export ").unwrap_or(name).trim();
            // Setting names are upper case; anything else may be part of a value.
            if name.len() <= 64
                && name.starts_with(|c: char| c.is_ascii_uppercase())
                && name
                    .chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
            {
                format!("the value of {name} cannot be parsed")
            } else {
                "a line cannot be parsed".into()
            }
        }
        dotenvy::Error::Io(e) => e.to_string(),
        other => other.to_string(),
    }
}

fn database_address(user: &str, password: &str, host: &str, port: &str, name: &str) -> String {
    let [user, password, name] = [user, password, name].map(urlencoding::encode);
    format!("postgres://{user}:{password}@{host}:{port}/{name}")
}

impl Settings {
    /// Load `.env` (if present) and the process environment.
    pub fn from_env() -> Result<Self, SettingsError> {
        // A missing .env is fine; one that cannot be read must not be ignored silently, or the
        // server would start with defaults (wrong database, no encryption keys).
        if let Err(e) = dotenvy::dotenv()
            && !e.not_found()
        {
            return Err(SettingsError::Message(format!(
                ".env could not be read: {}. Values with spaces or double quotes (such as \
                 ENCRYPTION_KEYS from older `siphon keygen` output) must be in single quotes: \
                 ENCRYPTION_KEYS='[...]'",
                dotenv_error(&e)
            )));
        }

        let database_url = match env("DATABASE_URL") {
            Some(u) => u,
            None => {
                let host = env("DATABASE_HOST").unwrap_or_else(|| "localhost".into());
                let port = env("DATABASE_PORT").unwrap_or_else(|| "5432".into());
                let name = env("DATABASE_NAME").unwrap_or_else(|| "siphon".into());
                let user = env("DATABASE_USER").unwrap_or_else(|| "siphon".into());
                let password = env("DATABASE_PASSWORD").unwrap_or_default();
                database_address(&user, &password, &host, &port, &name)
            }
        };
        let bind: SocketAddr = env("BIND_ADDRESS")
            .unwrap_or_else(|| "127.0.0.1:8100".into())
            .parse()
            .map_err(|e: std::net::AddrParseError| {
                SettingsError::Invalid("BIND_ADDRESS", e.to_string())
            })?;
        let media_root = PathBuf::from(env("MEDIA_ROOT").unwrap_or_else(|| "./data".into()));
        let secure = env_bool("SECURE_SSL_REDIRECT", false)?;

        let mut allowed_hosts = env_csv("ALLOWED_HOSTS", &["*"]);
        for h in ["localhost", "127.0.0.1", "[::1]"] {
            if !allowed_hosts.iter().any(|x| x == h) {
                allowed_hosts.push(h.to_string());
            }
        }
        let mfa_fido2_rp_id = env("MFA_FIDO2_RP_ID").or_else(|| {
            let configured: Vec<&String> = allowed_hosts
                .iter()
                .filter(|h| !matches!(h.as_str(), "localhost" | "127.0.0.1" | "[::1]"))
                .collect();
            // Security keys belong to one name.
            if configured.len() == 1
                && !configured[0].contains('*')
                && !configured[0].starts_with('.')
            {
                Some(without_port(configured[0]).to_string())
            } else {
                None
            }
        });

        Ok(Self {
            secret_key: env("SECRET_KEY").unwrap_or_else(|| SECRET_KEY_PLACEHOLDER.into()),
            debug: env_bool("DEBUG", false)?,
            allow_insecure_defaults: env_bool("SIPHON_ALLOW_INSECURE_DEFAULTS", false)?,
            bind,
            allowed_hosts,
            secure_cookies: secure,
            local_tls: env_bool("LOCAL_TLS", false)?,
            configured_url: env("PUBLIC_URL")
                .map(|v| origin("PUBLIC_URL", &v))
                .transpose()?,
            use_x_forwarded_host: env_bool("USE_X_FORWARDED_HOST", false)?,
            use_x_forwarded_for: env_bool("USE_X_FORWARDED_FOR", false)?,
            database_url,
            database_pool_max: env_number("DATABASE_POOL_MAX", 8)?,
            redis_url: env("REDIS_URL"),
            frontend_dir: PathBuf::from(env("FRONTEND_DIR").unwrap_or_else(|| "./web/dist".into())),
            agent_dir: PathBuf::from(env("AGENT_DIR").unwrap_or_else(|| "./dist/agent".into())),
            backup_dir: env("BACKUP_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| media_root.join("backups")),
            backup_keep: env_number("BACKUP_KEEP", 30)?,
            media_root,
            session_cookie_age: env_secs("SESSION_COOKIE_AGE", 14 * 3600)?,
            mfa_server_name: env("MFA_SERVER_NAME").unwrap_or_else(|| "SIPHON".into()),
            mfa_fido2_rp_id,
            mfa_max_failed_attempts: 30,
            mfa_login_timeout: Duration::from_secs(5 * 60),
            sensitive_operation_timeout: Duration::from_secs(15 * 60),
            disable_periodic_tasks: env_bool("DISABLE_PERIODIC_TASKS", false)?,
            update_check_url: env_bool("UPDATE_CHECK", true)?
                .then(|| env("UPDATE_CHECK_URL").unwrap_or_else(|| NEWEST_VERSION.into())),
            image: env("SIPHON_IMAGE"),
            encryption_keys_json: env("ENCRYPTION_KEYS"),
            default_encryption_key_id: env("DEFAULT_ENCRYPTION_KEY_ID"),
            encryption_plaintext_fallback: env_bool("ENCRYPTION_PLAINTEXT_FALLBACK", false)?,
            backup_key: env("BACKUP_KEY"),
            email: EmailSettings {
                host: env("EMAIL_HOST"),
                port: env_number("EMAIL_PORT", 25)?,
                user: env("EMAIL_HOST_USER").unwrap_or_default(),
                password: env("EMAIL_HOST_PASSWORD").unwrap_or_default(),
                use_tls: env_bool("EMAIL_USE_TLS", false)?,
                use_ssl: env_bool("EMAIL_USE_SSL", false)?,
                timeout: env_secs("EMAIL_TIMEOUT", 10)?,
                from: env("DEFAULT_FROM_EMAIL").unwrap_or_default(),
            },
            microsoft: MicrosoftSettings {
                login: origin(
                    "MICROSOFT_LOGIN_URL",
                    &env("MICROSOFT_LOGIN_URL")
                        .unwrap_or_else(|| "https://login.microsoftonline.com".into()),
                )?,
                mail: mail_server(
                    &env("MICROSOFT_MAIL_HOST").unwrap_or_else(|| "outlook.office365.com".into()),
                )?,
            },
            instance_tags: env("INSTANCE_TAGS")
                .map(|v| {
                    v.split(';')
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty())
                        .collect()
                })
                .unwrap_or_else(|| vec!["on-premise".into()]),
            load_configurations_from_db: env_bool("LOAD_CONFIGURATIONS_FROM_DB", true)?,
        })
    }

    /// Do people reach SIPHON over HTTPS, by a reverse proxy or directly?
    pub fn https(&self) -> bool {
        self.secure_cookies || self.local_tls
    }

    /// Where people and agents reach SIPHON, such as `https://siphon.example.com`: `PUBLIC_URL`,
    /// or the first name in `ALLOWED_HOSTS` that is not this machine. Never taken from a request,
    /// because a request can name any host.
    pub fn public_url(&self) -> Option<String> {
        self.configured_url.clone().or_else(|| {
            let host = self.allowed_hosts.iter().map(|h| h.trim()).find(|h| {
                !h.is_empty()
                    && !h.contains('*')
                    && !h.starts_with('.')
                    && !matches!(*h, "localhost" | "127.0.0.1" | "[::1]")
            })?;
            let scheme = if self.https() { "https" } else { "http" };
            Some(format!("{scheme}://{host}"))
        })
    }

    pub fn secret_key_is_placeholder(&self) -> bool {
        self.secret_key == SECRET_KEY_PLACEHOLDER || self.secret_key.len() < 32
    }

    fn has_encryption_keys(&self) -> bool {
        let none = |json: &str| serde_json::from_str::<[(); 0]>(json).is_ok();
        self.encryption_keys_json
            .as_deref()
            .is_some_and(|k| !none(k))
    }

    pub fn allowed_hosts_wildcard(&self) -> bool {
        self.allowed_hosts.iter().any(|h| h == "*")
    }

    /// `ALLOWED_HOSTS` without ports.
    pub fn host_names(&self) -> impl Iterator<Item = &str> {
        self.allowed_hosts.iter().map(|h| without_port(h.trim()))
    }

    /// Host header allowed? Supports exact names and leading-dot wildcards (`.example.com`).
    pub fn host_allowed(&self, host: &str) -> bool {
        // The address of IPv6 has colons of its own: `[::1]:8100`.
        let end = host.find(']').map_or(0, |at| at + 1);
        let end = host[end..].find(':').map_or(host.len(), |at| end + at);
        let host = host[..end].to_ascii_lowercase();
        self.host_names().any(|h| {
            let h = h.to_ascii_lowercase();
            h == "*" || h == host || (h.starts_with('.') && (host.ends_with(&h) || host == h[1..]))
        })
    }

    /// Operator-facing warnings (printed by `siphon check` and at startup).
    pub fn warnings(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.secret_key_is_placeholder() {
            out.push("SECRET_KEY is not configured or too short. Set a random value of at least 50 characters.".into());
        }
        if self.allowed_hosts_wildcard() {
            out.push("ALLOWED_HOSTS is a wildcard. Set it to the hostname of this instance to enable origin checks, FIDO2 and forgot-password.".into());
        }
        if !self.https() {
            out.push("SECURE_SSL_REDIRECT is off: session cookies are not marked Secure. Enable it behind TLS.".into());
        }
        if !self.has_encryption_keys() {
            out.push(
                "ENCRYPTION_KEYS is empty: captured data, files and secrets are stored unencrypted. \
                 Create keys with `siphon keygen`."
                    .into(),
            );
        }
        out
    }

    /// Hard errors that stop the server unless `SIPHON_ALLOW_INSECURE_DEFAULTS=1`.
    pub fn fatal_misconfiguration(&self) -> Option<String> {
        if self.allow_insecure_defaults {
            return None;
        }
        if self.secret_key_is_placeholder() {
            return Some("Refusing to start with the placeholder SECRET_KEY. Set SECRET_KEY or SIPHON_ALLOW_INSECURE_DEFAULTS=1 for development.".into());
        }
        if !self.has_encryption_keys() && !self.encryption_plaintext_fallback {
            return Some("ENCRYPTION_KEYS is empty and ENCRYPTION_PLAINTEXT_FALLBACK is off, so no data could be stored. Create keys with `siphon keygen`, or allow unencrypted storage with ENCRYPTION_PLAINTEXT_FALLBACK=true (not recommended).".into());
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::{Settings, database_address, dotenv_error, mail_server, origin};

    #[test]
    fn database_passwords_may_have_any_character() {
        let url = database_address("me@work", "a/b#c%d@e:f?g", "db", "5432", "my db");
        assert_eq!(
            url,
            "postgres://me%40work:a%2Fb%23c%25d%40e%3Af%3Fg@db:5432/my%20db"
        );
    }

    #[test]
    fn the_public_address_never_points_to_this_machine_by_itself() {
        let mut s = Settings::from_env().unwrap();
        s.configured_url = None;
        s.allowed_hosts = ["*", ".example.org", "localhost"].map(String::from).into();
        assert_eq!(s.public_url(), None);
        s.allowed_hosts.push("siphon.example.com".into());
        assert_eq!(s.public_url().unwrap(), "http://siphon.example.com");
        s.local_tls = true;
        assert_eq!(s.public_url().unwrap(), "https://siphon.example.com");
        s.configured_url = Some("https://localhost:8100".into());
        assert_eq!(s.public_url().unwrap(), "https://localhost:8100");
    }

    #[test]
    fn hosts_are_allowed_with_and_without_a_port() {
        let mut s = Settings::from_env().unwrap();
        s.allowed_hosts = ["siphon.example.com", ".example.org", "[::1]"]
            .map(String::from)
            .into();
        for host in [
            "siphon.example.com",
            "SIPHON.example.com:8100",
            "a.example.org:443",
            "example.org",
            "[::1]",
            "[::1]:8100",
        ] {
            assert!(s.host_allowed(host), "{host}");
        }
        // People write a host as they open it.
        s.allowed_hosts = ["siphon.test:8100", "[::1]:8100"].map(String::from).into();
        for host in ["siphon.test", "siphon.test:8100", "[::1]:8100"] {
            assert!(s.host_allowed(host), "{host}");
        }
        assert_eq!(s.public_url().unwrap(), "http://siphon.test:8100");
        s.allowed_hosts = ["siphon.example.com", ".example.org", "[::1]"]
            .map(String::from)
            .into();
        for host in [
            "example.com",
            "badexample.org",
            "[::2]:8100",
            "[::1",
            "[",
            "",
        ] {
            assert!(!s.host_allowed(host), "{host}");
        }
    }

    #[test]
    fn a_public_url_is_only_an_origin() {
        assert_eq!(
            origin("X", "https://s.example/").unwrap(),
            "https://s.example"
        );
        for bad in [
            "s.example",
            "https://",
            "https://s.example/x",
            "ftp://s.example",
        ] {
            assert!(origin("X", bad).is_err(), "{bad}");
        }
        let server = |v| mail_server(v).ok();
        assert_eq!(server("mail.example"), Some(("mail.example".into(), 993)));
        assert_eq!(server("mail.example:9"), Some(("mail.example".into(), 9)));
        assert_eq!((server("https://mail.example"), server(":1")), (None, None));
    }

    #[test]
    fn dotenv_errors_do_not_show_values() {
        let secret = "c2VjcmV0LWtleS1tYXRlcmlhbC0xMjM0NTY3ODkwYWI=";
        let line = format!(r#"ENCRYPTION_KEYS=[{{"id": "k1", "key": "{secret}"}}]"#);
        let msg = dotenv_error(&dotenvy::Error::LineParse(line, 20));
        assert_eq!(msg, "the value of ENCRYPTION_KEYS cannot be parsed");
        let msg = dotenv_error(&dotenvy::Error::LineParse(secret.to_string(), 3));
        assert!(!msg.contains(secret), "{msg}");
    }
}
