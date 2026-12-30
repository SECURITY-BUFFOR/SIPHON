//! Periodic maintenance.
//!
//! Tasks are claimed through a row in `periodic_tasks`, so any number of processes can run the
//! scheduler and each task still runs once per interval. None of them deletes evidence.

use std::time::Duration;

use chrono::Utc;
use serde_json::{Value, json};

use crate::{ApiError, AppContext};

/// `(id, interval in seconds)`; [`run_task`] has a branch for each.
pub const PERIODIC_TASKS: &[(&str, i64)] = &[
    ("clear_sessions", 3600),
    ("cleanup_notifications", 86_400),
    // The reminder comes after the backup, so a new installation does not start with one.
    ("nightly_backup", 86_400),
    ("backup_reminder", 86_400),
    ("renew_certificates", 3600),
    // Last: without a connection it takes a while.
    ("check_updates", 86_400),
];

/// A run that did not finish within this time is considered crashed and may be retried.
const STALE_SECS: i64 = 3600;
/// Read notifications are kept this long.
const NOTIFICATION_RETENTION_DAYS: i64 = 90;

/// Run one periodic task now. Returns a short summary.
pub async fn run_task(ctx: &AppContext, id: &str) -> Result<String, ApiError> {
    let pool = &ctx.db.pool;
    Ok(match id {
        "clear_sessions" => format!(
            "{} expired sessions removed",
            siphon_db::sessions::delete_expired(pool).await?
        ),
        "cleanup_notifications" => format!(
            "{} notifications removed",
            siphon_db::notifications::cleanup(
                pool,
                Utc::now() - chrono::Duration::days(NOTIFICATION_RETENTION_DAYS)
            )
            .await?
        ),
        "nightly_backup" => {
            let file = crate::backup::create_in_dir(ctx, "nightly").await?;
            format!("{} written", file.display())
        }
        "backup_reminder" => crate::backup::remind(ctx).await?,
        "check_updates" => crate::updates::check(ctx).await?,
        "renew_certificates" => {
            format!("{} renewed", crate::certificates::renew_due(ctx).await?)
        }
        other => return Err(ApiError::bad_request(format!("Unknown task {other}"))),
    })
}

/// Runs a claimed task and writes down how it went.
async fn run_claimed(ctx: &AppContext, id: &str) {
    let res = run_task(ctx, id).await.map_err(|e| e.message());
    match &res {
        Ok(summary) => tracing::info!("periodic task {id}: {summary}"),
        Err(e) => tracing::warn!("periodic task {id} failed: {e}"),
    }
    let error = res.as_ref().err().map(String::as_str);
    if let Err(e) = siphon_db::periodic::finish(&ctx.db.pool, id, error).await {
        tracing::warn!("periodic task {id}: result not stored: {e}");
    }
}

/// Run every periodic task that is due (claimed atomically).
pub async fn run_due(ctx: &AppContext) {
    for (id, interval) in PERIODIC_TASKS {
        match siphon_db::periodic::try_claim(&ctx.db.pool, id, *interval, STALE_SECS).await {
            Ok(true) => run_claimed(ctx, id).await,
            Ok(false) => {}
            Err(e) => tracing::warn!("periodic task {id}: cannot claim: {e}"),
        }
    }
}

/// Scheduler loop: checks for due tasks every `tick`.
pub fn spawn_scheduler(ctx: AppContext, tick: Duration) {
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(tick);
        loop {
            interval.tick().await;
            run_due(&ctx).await;
        }
    });
}

pub async fn status_json(ctx: &AppContext) -> Result<Vec<Value>, ApiError> {
    let rows = siphon_db::periodic::list(&ctx.db.pool).await?;
    Ok(PERIODIC_TASKS
        .iter()
        .map(|(id, interval)| {
            let r = rows.iter().find(|r| r.id == *id);
            json!({
                "id": id,
                "interval_seconds": interval,
                "status": r.map(|r| r.status.as_str()).unwrap_or("idle"),
                "started": r.and_then(|r| r.started),
                "completed": r.and_then(|r| r.completed),
                "last_success": r.and_then(|r| r.last_success),
                "last_error": r.and_then(|r| r.last_error.clone()),
            })
        })
        .collect())
}

/// Runs a periodic task now, in the background. Unknown ids are refused.
pub async fn run_now(ctx: &AppContext, id: &str) -> Result<(), ApiError> {
    let Some((id, _)) = PERIODIC_TASKS.iter().find(|(t, _)| *t == id) else {
        return Err(ApiError::not_found());
    };
    if !siphon_db::periodic::try_claim(&ctx.db.pool, id, 0, STALE_SECS).await? {
        return Err(ApiError::conflict("The task is running already."));
    }
    let ctx = ctx.clone();
    tokio::spawn(async move { run_claimed(&ctx, id).await });
    Ok(())
}
