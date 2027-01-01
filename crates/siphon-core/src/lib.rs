//! The rules of SIPHON. Knows nothing about HTTP: the HTTP layer and the command line program both
//! call into here.

pub mod access;
pub mod agents;
pub mod apitoken;
pub mod attachments;
pub mod audit;
pub mod axiom;
pub mod backup;
pub mod blocks;
pub mod campaigns;
pub mod certificates;
pub mod code;
pub mod companies;
pub mod configuration;
pub mod copies;
pub mod countries;
pub mod emails;
pub mod engagements;
pub mod error;
mod example;
pub mod export;
pub mod files;
pub mod finished;
mod flow;
pub mod headers;
pub mod identities;
pub mod input;
pub mod letter;
pub mod library;
pub mod local_ca;
pub mod login;
pub mod mail;
pub mod mentions;
pub mod mfa;
pub mod neutral;
pub mod notifications;
pub mod page_files;
pub mod pages;
pub mod pagination;
pub mod password;
pub mod people;
pub mod preview;
pub mod public_settings;
pub mod reach;
pub mod reports;
pub mod reset;
pub mod results;
pub mod scenarios;
pub mod senders;
pub mod sending;
pub mod services;
pub mod session;
pub mod sso;
pub mod storage;
pub mod tasks;
pub mod test_email;
pub mod testpage;
pub mod throttle;
pub mod transfer;
pub mod updates;
pub mod users;
pub mod visitors;
pub mod web_addresses;

use std::sync::Arc;

use siphon_config::{Configuration, Settings};
use siphon_crypto::KeyRing;
use siphon_db::instance::{self, Kept};
use siphon_db::{Cipher, Db};

pub use error::ApiError;
pub use session::SessionData;

/// Shared application context handed to every service call.
#[derive(Clone)]
pub struct AppContext {
    pub settings: Arc<Settings>,
    pub config: Arc<Configuration>,
    pub db: Db,
    pub cipher: Cipher,
    pub redis: Option<redis::aio::ConnectionManager>,
    /// Uploaded files, encrypted.
    pub files: storage::Storage,
    /// The agents connected to this process.
    pub agents: Arc<agents::hub::Hub>,
    /// Where addresses belong to.
    pub countries: Arc<countries::Countries>,
    /// What mail servers and web addresses of campaigns answered last.
    pub asked: Arc<campaigns::readiness::Asked>,
    /// Told whenever an agent delivered something.
    pub arrived: Arc<tokio::sync::Notify>,
}

impl AppContext {
    /// Connect to the database (and Redis if configured), build the key ring, load dynamic
    /// configuration and start listening for configuration changes of other processes.
    pub async fn init(settings: Settings) -> anyhow::Result<Self> {
        let ring = KeyRing::from_env(
            settings.encryption_keys_json.as_deref(),
            settings.default_encryption_key_id.clone(),
            settings.encryption_plaintext_fallback,
        )?;
        for w in ring.warnings().into_iter().chain(settings.warnings()) {
            tracing::warn!("{w}");
        }
        let cipher = Cipher::new(ring);
        let config = Arc::new(Configuration::from_env());
        if let Some(problem) = config.env_problems().first() {
            anyhow::bail!("invalid value for {problem}");
        }
        let db = Db::connect(&settings.database_url, settings.database_pool_max).await?;
        let redis = match &settings.redis_url {
            Some(url) => connect_redis(url).await?,
            None => None,
        };
        let files = storage::Storage::open(&settings.media_root, cipher.ring_arc())?;
        let ctx = Self {
            settings: Arc::new(settings),
            config,
            db,
            cipher,
            redis,
            files,
            agents: Arc::default(),
            countries: Arc::default(),
            asked: Arc::default(),
            arrived: Arc::default(),
        };
        if ctx.settings.load_configurations_from_db {
            if let Err(e) = configuration::reload(&ctx).await {
                tracing::warn!(
                    "could not load configuration from the database (not migrated yet?): {}",
                    e.message()
                );
            }
            for problem in ctx.config.problems() {
                tracing::warn!("configuration: {problem}");
            }
            configuration::spawn_reload_listener(&ctx);
        }
        Ok(ctx)
    }

    pub async fn redis_ping(&self) -> bool {
        let Some(cm) = &self.redis else { return false };
        let mut cm = cm.clone();
        redis::cmd("PING")
            .query_async::<String>(&mut cm)
            .await
            .map(|r| r == "PONG")
            .unwrap_or(false)
    }
}

/// A secret of this installation, made by `new` the first time it is needed.
pub(crate) async fn kept_secret(
    ctx: &AppContext,
    which: Kept,
    new: impl FnOnce() -> Result<Vec<u8>, ApiError>,
) -> Result<Vec<u8>, ApiError> {
    let sealed = match instance::get(&ctx.db.pool, which).await? {
        Some(sealed) => sealed,
        None => {
            let sealed = ctx.cipher.enc_bytes(&new()?)?;
            instance::keep(&ctx.db.pool, which, &sealed).await?
        }
    };
    Ok(ctx.cipher.dec_bytes(&sealed)?)
}

/// Redis may still be starting (containers): retry for about 30 seconds, then run without it.
async fn connect_redis(url: &str) -> anyhow::Result<Option<redis::aio::ConnectionManager>> {
    let client = redis::Client::open(url)?;
    let mut attempt = 0;
    loop {
        match redis::aio::ConnectionManager::new(client.clone()).await {
            Ok(cm) => return Ok(Some(cm)),
            Err(e) if attempt < 15 => {
                attempt += 1;
                tracing::info!("redis not reachable yet ({e}), retrying");
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            }
            Err(e) => {
                tracing::warn!("redis not reachable at startup: {e}; running without it");
                return Ok(None);
            }
        }
    }
}
