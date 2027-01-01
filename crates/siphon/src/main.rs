//! `siphon` command line: serve | migrate | user | backup | restore | keygen | local-ca | check

use std::path::PathBuf;

use anyhow::{Context, bail};
use clap::{Parser, Subcommand};
use siphon_config::Settings;
use siphon_core::audit::{self, Event, Subject};
use siphon_core::users::{CreateUserInput, PasswordChange, UserService};
use siphon_core::{ApiError, AppContext, backup, library, local_ca, results};
use siphon_protocol::message::logs_messages;
use tracing::{Level, Subscriber};
use tracing_subscriber::filter::filter_fn;
use tracing_subscriber::registry::LookupSpan;
use tracing_subscriber::{EnvFilter, fmt, prelude::*};

#[derive(Parser)]
#[command(name = "siphon", version, about = "SIPHON campaign server")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run the server
    Serve {
        /// Override BIND_ADDRESS (host:port)
        #[arg(long)]
        bind: Option<String>,
        /// Apply pending migrations before serving
        #[arg(long)]
        migrate: bool,
    },
    /// Apply database migrations
    Migrate,
    /// Manage accounts
    User {
        #[command(subcommand)]
        cmd: UserCmd,
    },
    /// Write an encrypted backup of the database and all files
    Backup {
        /// Output file, or - for standard output (default: a new file in BACKUP_DIR)
        #[arg(long, short)]
        output: Option<PathBuf>,
    },
    /// Replace ALL data of this installation by a backup (stop the server first)
    Restore {
        /// Backup file, or - for standard input
        #[arg(long, short)]
        input: PathBuf,
        /// Confirm that all existing data is replaced
        #[arg(long)]
        yes: bool,
    },
    /// Generate secrets for app.env (SECRET_KEY, ENCRYPTION_KEYS, BACKUP_KEY)
    Keygen,
    /// Print the certificate of SIPHON's own authority, to add it to a browser
    LocalCa,
    /// Validate configuration and connectivity
    Check,
}

#[derive(Subcommand)]
enum UserCmd {
    /// Create an account. Password from --password, SIPHON_PASSWORD, or an interactive prompt.
    Create {
        #[arg(long)]
        username: String,
        #[arg(long, env = "SIPHON_PASSWORD", hide_env_values = true)]
        password: Option<String>,
        #[arg(long)]
        email: Option<String>,
        /// Administrator of the whole installation
        #[arg(long)]
        superuser: bool,
        /// May change the scenario library
        #[arg(long)]
        library_editor: bool,
        /// May create companies
        #[arg(long)]
        manager: bool,
        /// Force a password change at first login
        #[arg(long)]
        must_change_password: bool,
    },
    /// Set the password of an account (ends its sessions, and unlocks it after wrong codes)
    SetPassword {
        #[arg(long)]
        username: String,
        #[arg(long, env = "SIPHON_PASSWORD", hide_env_values = true)]
        password: Option<String>,
    },
}

/// Everything `wanted` lets through, except whole messages to and from agents.
fn log(wanted: EnvFilter) -> impl Subscriber + for<'a> LookupSpan<'a> {
    let harmless =
        filter_fn(|about| *about.level() != Level::TRACE || !logs_messages(about.target()));
    tracing_subscriber::registry().with(wanted).with(harmless)
}

fn init_tracing() {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info,sqlx=warn,tower_http=info"));
    let json = std::env::var("LOG_FORMAT")
        .map(|v| v == "json")
        .unwrap_or(false);
    let registry = log(filter);
    // Logs go to stderr: stdout carries command output (`siphon backup --output -`).
    if json {
        registry
            .with(fmt::layer().json().with_writer(std::io::stderr))
            .init();
    } else {
        registry
            .with(fmt::layer().with_writer(std::io::stderr))
            .init();
    }
}

fn read_password(provided: Option<String>) -> anyhow::Result<String> {
    if let Some(p) = provided {
        return Ok(p);
    }
    let p1 = rpassword::prompt_password("Password: ").context("reading password")?;
    let p2 = rpassword::prompt_password("Password (again): ").context("reading password")?;
    if p1 != p2 {
        bail!("passwords do not match");
    }
    Ok(p1)
}

/// The text of a refusal, for the terminal.
fn plain(e: ApiError) -> anyhow::Error {
    anyhow::anyhow!("{}", e.message())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    init_tracing();
    let cli = Cli::parse();
    if let Command::Keygen = cli.command {
        keygen();
        return Ok(());
    }
    let mut settings = Settings::from_env()?;

    match cli.command {
        Command::Serve { bind, migrate } => {
            if let Some(b) = bind {
                settings.bind = b.parse().context("invalid --bind")?;
            }
            if let Some(err) = settings.fatal_misconfiguration() {
                bail!("{err}");
            }
            if migrate {
                let db = siphon_db::Db::connect(&settings.database_url, 1).await?;
                db.migrate().await?;
                db.pool.close().await;
            }
            let ctx = AppContext::init(settings).await?;
            if !ctx.db.migrations_applied().await? {
                tracing::warn!("database has pending migrations; run `siphon migrate`");
            } else if let Err(e) = library::begin(&ctx).await {
                tracing::error!("the library did not get its example: {e}");
            }
            if !ctx.settings.disable_periodic_tasks {
                siphon_core::tasks::spawn_scheduler(
                    ctx.clone(),
                    std::time::Duration::from_secs(30),
                );
            }
            let bind = ctx.settings.bind;
            let end = tokio_util::sync::CancellationToken::new();
            let sending = tokio::spawn(siphon_core::sending::run(ctx.clone(), end.clone()));
            let opening = tokio::spawn(siphon_core::results::run(ctx.clone(), end.clone()));
            let reading = siphon_core::reports::worker::run(ctx.clone(), end.clone());
            let reading = tokio::spawn(reading);
            let served = siphon_http::serve(ctx, bind).await;
            // An email that is on its way still arrives.
            end.cancel();
            sending.await?;
            opening.await?;
            reading.await?;
            served
        }
        Command::Migrate => {
            let db = siphon_db::Db::connect(&settings.database_url, 1).await?;
            db.migrate().await?;
            println!("migrations applied");
            Ok(())
        }
        Command::User { cmd } => user_command(&AppContext::init(settings).await?, cmd).await,
        Command::Backup { output } => {
            backup_command(&AppContext::init(settings).await?, output).await
        }
        Command::Restore { input, yes } => {
            if !yes {
                bail!(
                    "this REPLACES all data of this installation; stop the server and run it again with --yes"
                );
            }
            let ctx = AppContext::init(settings).await?;
            let key = backup::check_key(&ctx, None).map_err(plain)?;
            let folder = tempfile::tempdir()?;
            let input = if input.as_os_str() == "-" {
                let copy = folder.path().join("backup");
                std::io::copy(
                    &mut std::io::stdin().lock(),
                    &mut std::fs::File::create(&copy)?,
                )
                .context("reading the backup from standard input")?;
                copy
            } else {
                input
            };
            let summary = backup::restore(&ctx, &input, &key).await.map_err(plain)?;
            println!(
                "restored {} rows and {} files (backup from {})",
                summary["rows"], summary["files"], summary["created"]
            );
            if summary["missing_files"] != 0 {
                println!(
                    "WARNING: {} files were missing already when the backup was made",
                    summary["missing_files"]
                );
            }
            Ok(())
        }
        Command::LocalCa => {
            let ctx = AppContext::init(settings).await?;
            print!("{}", local_ca::certificate(&ctx).await.map_err(plain)?);
            Ok(())
        }
        Command::Check => {
            for w in settings.warnings() {
                println!("WARNING: {w}");
            }
            // Exit status 1 when anything needs attention (scripts rely on it).
            let mut failed = false;
            if let Some(err) = settings.fatal_misconfiguration() {
                println!("ERROR: {err}");
                failed = true;
            }
            let redis_configured = settings.redis_url.is_some();
            let ctx = match AppContext::init(settings).await {
                Ok(ctx) => ctx,
                Err(e) => {
                    println!("database: FAILED ({e})");
                    std::process::exit(1);
                }
            };
            for w in ctx.cipher.ring().warnings() {
                println!("WARNING: {w}");
            }
            let db_ok = ctx.db.ping().await;
            println!("database: {}", if db_ok { "ok" } else { "FAILED" });
            let migrated = ctx.db.migrations_applied().await?;
            println!(
                "migrations: {}",
                if migrated { "applied" } else { "PENDING" }
            );
            let redis = match &ctx.redis {
                Some(_) if ctx.redis_ping().await => "ok",
                Some(_) => "FAILED",
                None if redis_configured => "FAILED (unreachable)",
                None => "not configured",
            };
            println!("redis: {redis}");
            failed |= !db_ok || !migrated || redis.starts_with("FAILED");
            if migrated {
                let chain = siphon_db::audit::verify(&ctx.db.pool).await?;
                match chain.first_bad {
                    None => println!("Audit log: {} entries, unbroken", chain.entries),
                    Some(n) => println!("Audit log: changed at entry {n}"),
                }
                failed |= chain.first_bad.is_some();
                failed |= !answers_are_fine(&ctx).await?;
                let (files, missing) = siphon_core::files::missing(&ctx).await?;
                if missing.is_empty() {
                    println!("Stored files: {files}, all there");
                } else {
                    println!("Stored files: {} of {files} missing", missing.len());
                    for key in &missing {
                        println!("  {key}");
                    }
                    println!(
                        "How to get them out of a backup: \
                         https://siphon.securitybuffor.com/docs/setup/backups/"
                    );
                }
                failed |= !missing.is_empty();
                match siphon_db::backups::latest(&ctx.db.pool, "backup").await? {
                    Some(t) => println!("Newest backup: {}", t.format("%Y-%m-%d %H:%M UTC")),
                    None => println!("Newest backup: none"),
                }
            }
            println!(
                "Keep app.env in a different place than the backups. Without ENCRYPTION_KEYS and BACKUP_KEY the evidence cannot be read."
            );
            if failed {
                std::process::exit(1);
            }
            Ok(())
        }
        Command::Keygen => unreachable!("handled before the settings are read"),
    }
}

/// Prints whether what people typed is as it arrived. A damaged result alone is no reason to fail:
/// nobody can repair it.
async fn answers_are_fine(ctx: &AppContext) -> anyhow::Result<bool> {
    let v = results::verify(ctx).await.map_err(plain)?;
    let fine = v.changed.is_empty() && v.lost.is_empty();
    if fine && v.unchecked == 0 {
        println!("Answers: {}, all as they arrived", v.submissions);
    } else if fine {
        println!("Answers: {}, none seen to have changed", v.submissions);
    } else {
        let (changed, lost) = (v.changed.len(), v.lost.len());
        println!("Answers: {changed} changed after they arrived, {lost} missing");
        for id in v.changed.iter().chain(&v.lost) {
            println!("  {id}");
        }
    }
    if v.unchecked > 0 {
        println!(
            "Answers that could not be compared: {}. The key of their engagement cannot be read. \
             Check ENCRYPTION_KEYS in app.env. If they are right, an older backup may still have \
             that key.",
            v.unchecked
        );
    }
    if !v.unreadable.is_empty() {
        println!("Results that cannot be used: {}", v.unreadable.len());
        for u in &v.unreadable {
            let (time, why) = (
                u.at.format("%Y-%m-%d %H:%M UTC"),
                results::explained(&u.problem),
            );
            println!(
                "  {} from {} ({}), {time}. {why}",
                u.id, u.agent, u.engagement
            );
        }
    }
    Ok(fine && v.unchecked == 0)
}

async fn user_command(ctx: &AppContext, cmd: UserCmd) -> anyhow::Result<()> {
    match cmd {
        UserCmd::Create {
            username,
            password,
            email,
            superuser,
            library_editor,
            manager,
            must_change_password,
        } => {
            let password = read_password(password)?;
            let user = UserService::create(
                ctx,
                CreateUserInput {
                    username,
                    password: Some(password),
                    email,
                    must_change_password,
                    is_active: true,
                    is_superuser: superuser,
                    is_library_editor: library_editor,
                    is_manager: manager,
                    can_login_local: true,
                    ..Default::default()
                },
            )
            .await
            .map_err(plain)?;
            let how = serde_json::json!({"command_line": true, "is_superuser": user.is_superuser});
            audit::record(
                ctx,
                Event::UserCreated,
                None,
                Some(Subject::user(&user)),
                how,
            )
            .await;
            println!("created user {} ({})", user.username, user.id);
        }
        UserCmd::SetPassword { username, password } => {
            let user = UserService::by_username(ctx, &username)
                .await
                .map_err(plain)?
                .context("user not found")?;
            let password = read_password(password)?;
            let new = PasswordChange {
                unlock: true,
                ..PasswordChange::to(&password)
            };
            UserService::set_password(ctx, &user, new)
                .await
                .map_err(plain)?;
            println!("password updated for {}", user.username);
        }
    }
    Ok(())
}

async fn backup_command(ctx: &AppContext, output: Option<PathBuf>) -> anyhow::Result<()> {
    match output {
        None => {
            let file = backup::create_in_dir(ctx, "manual").await.map_err(plain)?;
            println!("backup written to {}", file.display());
        }
        Some(path) if path.as_os_str() == "-" => {
            let folder = tempfile::tempdir()?;
            let path = folder.path().join("backup");
            backup::create(ctx, &path, None).await.map_err(plain)?;
            let mut out = std::io::stdout().lock();
            std::io::copy(&mut std::fs::File::open(&path)?, &mut out)
                .context("writing the backup to standard output")?;
            std::io::Write::flush(&mut out)?;
        }
        Some(path) => {
            let (rows, files) = backup::create(ctx, &path, None).await.map_err(plain)?;
            println!(
                "backup written to {} ({rows} rows, {files} files)",
                path.display()
            );
        }
    }
    Ok(())
}

fn keygen() {
    use siphon_crypto::hash::{ALPHANUMERIC, random_hex, random_string};
    let id = random_hex(8);
    let key = siphon_crypto::EncryptionKey::generate(&id).to_config_json();
    println!(
        "# Add these to deploy/app.env (keep them secret; losing ENCRYPTION_KEYS makes data unrecoverable)"
    );
    println!("SECRET_KEY={}", random_string(64, ALPHANUMERIC));
    // Single quotes: a reader of .env files would otherwise strip the double quotes in the JSON.
    println!("ENCRYPTION_KEYS='[{key}]'");
    println!("DEFAULT_ENCRYPTION_KEY_ID={id}");
    println!("BACKUP_KEY={}", random_string(48, ALPHANUMERIC));
}

#[cfg(test)]
mod tests {
    use tracing::enabled;

    use super::*;

    #[test]
    fn whole_messages_are_never_logged() {
        let everything = EnvFilter::new("trace,tungstenite::protocol=trace");
        tracing::subscriber::with_default(log(everything), || {
            assert!(enabled!(target: "siphon_core", Level::TRACE));
            assert!(enabled!(target: "tungstenite::protocol", Level::DEBUG));
            assert!(!enabled!(target: "tungstenite::protocol", Level::TRACE));
            assert!(!enabled!(target: "tokio_tungstenite", Level::TRACE));
        });
    }
}
