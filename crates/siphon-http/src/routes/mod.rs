//! The route table.
//!
//! Conventions: paths are written without the trailing slash (requests with and without it
//! reach the same route, see `serve_router`); `{name}` is a path parameter. One `.route()`
//! call per path, with the handler written as `module::function`: `openapi.rs` reads this
//! file to describe the API, so routes registered elsewhere do not appear in the OpenAPI
//! description.

pub mod agents;
pub mod auth;
pub mod axiom;
pub mod backup;
pub mod blocks;
pub mod campaigns;
pub mod companies;
pub mod countries;
pub mod emails;
pub mod engagements;
pub mod export;
pub mod library;
pub mod mailbox;
pub mod people;
pub mod progress;
pub mod review;
pub mod scenarios;
pub mod senders;
pub mod spa;
pub mod support;
pub mod users;
pub mod usersub;
pub mod utils;
pub mod web_addresses;

use axum::Router;
use axum::extract::DefaultBodyLimit;
use axum::routing::{delete, get, patch, post, put};
use siphon_core::AppContext;
use siphon_core::countries::FILE_MAX as COUNTRIES_MAX;
use siphon_core::engagements::AUTHORIZATION_MAX_BYTES;
use siphon_core::pages::bundle::BUNDLE_MAX;
use siphon_core::pages::{EMAIL_FILES_SIZE_MAX, FILE_MAX, HTML_MAX, ZIP_MAX};
use siphon_core::people::FILE_MAX as LIST_MAX;
use siphon_core::reports::files::UPLOAD_MAX as REPORTS_MAX_BYTES;
use tower_http::services::ServeDir;

/// Every route of the application (state supplied by the caller).
pub fn router(ctx: AppContext) -> Router<AppContext> {
    let static_dir = ctx.settings.frontend_dir.join("static");
    Router::new()
        .merge(public_routes())
        .merge(auth_routes())
        .merge(user_routes())
        .merge(company_routes())
        .merge(people_routes())
        .merge(sender_routes())
        .merge(engagement_routes())
        .merge(campaign_routes())
        .merge(scenario_routes())
        .merge(agent_routes())
        .merge(utility_routes())
        .nest_service("/static", ServeDir::new(static_dir))
        .fallback(spa::fallback)
        .method_not_allowed_fallback(spa::method_not_allowed)
}

fn public_routes() -> Router<AppContext> {
    Router::new()
        .route("/api/public", get(utils::public_index))
        .route("/api/public/utils", get(utils::public_index))
        .route("/api/public/utils/healthcheck", get(utils::healthcheck))
        .route("/api/public/utils/settings", get(utils::settings))
        .route("/api/public/utils/local-ca.pem", get(utils::local_ca))
        .route("/api/public/utils/openapi", get(crate::openapi::openapi))
        .route(
            "/api/public/utils/swagger-ui",
            get(crate::openapi::overview),
        )
}

fn auth_routes() -> Router<AppContext> {
    Router::new()
        .route("/api/v1/auth/login", post(auth::login))
        .route("/api/v1/auth/login/code", post(auth::login_code))
        .route(
            "/api/v1/auth/login/change-password",
            post(auth::login_change_password),
        )
        .route(
            "/api/v1/auth/login/fido2/begin",
            post(auth::login_fido2_begin),
        )
        .route(
            "/api/v1/auth/login/fido2/complete",
            post(auth::login_fido2_complete),
        )
        .route(
            "/api/v1/auth/login/remoteuser",
            post(auth::login_remoteuser),
        )
        .route(
            "/api/v1/auth/login/oidc/{provider}/begin",
            get(auth::login_oidc_begin),
        )
        .route(
            "/api/v1/auth/login/oidc/{provider}/complete",
            get(auth::login_oidc_complete),
        )
        .route("/api/v1/auth/logout", post(auth::logout))
        .route("/api/v1/auth/forgot-password", post(auth::forgot_password))
        .route(
            "/api/v1/auth/forgot-password/check",
            post(auth::forgot_password_check),
        )
        .route(
            "/api/v1/auth/forgot-password/reset",
            post(auth::forgot_password_reset),
        )
}

fn user_routes() -> Router<AppContext> {
    Router::new()
        .route("/api/v1/users", get(users::list).post(users::create))
        .route(
            "/api/v1/users/self",
            get(users::get_self)
                .put(users::update_self)
                .patch(users::update_self),
        )
        .route(
            "/api/v1/users/self/change-password",
            post(users::change_password),
        )
        .route("/api/v1/users/self/admin/enable", post(users::admin_enable))
        .route(
            "/api/v1/users/self/admin/disable",
            post(users::admin_disable),
        )
        .route(
            "/api/v1/users/{id}",
            get(users::detail)
                .put(users::update)
                .patch(users::update)
                .delete(users::delete),
        )
        .route(
            "/api/v1/users/{id}/reset-password",
            post(users::reset_password),
        )
        // second factors
        .route("/api/v1/users/{uid}/mfa", get(usersub::mfa_list))
        .route(
            "/api/v1/users/{uid}/mfa/register/totp/begin",
            post(usersub::mfa_totp_begin),
        )
        .route(
            "/api/v1/users/{uid}/mfa/register/totp/complete",
            post(usersub::mfa_totp_complete),
        )
        .route(
            "/api/v1/users/{uid}/mfa/register/backup/begin",
            post(usersub::mfa_backup_begin),
        )
        .route(
            "/api/v1/users/{uid}/mfa/register/backup/complete",
            post(usersub::mfa_backup_complete),
        )
        .route(
            "/api/v1/users/{uid}/mfa/register/fido2/begin",
            post(usersub::mfa_fido2_begin),
        )
        .route(
            "/api/v1/users/{uid}/mfa/register/fido2/complete",
            post(usersub::mfa_fido2_complete),
        )
        .route(
            "/api/v1/users/{uid}/mfa/{id}",
            get(usersub::mfa_detail)
                .put(usersub::mfa_update)
                .patch(usersub::mfa_update)
                .delete(usersub::mfa_delete),
        )
        // API tokens
        .route(
            "/api/v1/users/{uid}/apitokens",
            get(usersub::apitoken_list).post(usersub::apitoken_create),
        )
        .route(
            "/api/v1/users/{uid}/apitokens/{id}",
            get(usersub::apitoken_detail).delete(usersub::apitoken_delete),
        )
        // AXIOM
        .route("/api/v1/users/{uid}/axiom", get(usersub::axiom_list))
        .route("/api/v1/users/{uid}/axiom/code", post(usersub::axiom_code))
        .route(
            "/api/v1/users/{uid}/axiom/{id}",
            delete(usersub::axiom_delete),
        )
        // sign-in identities
        .route(
            "/api/v1/users/{uid}/identities",
            get(usersub::identity_list).post(usersub::identity_create),
        )
        .route(
            "/api/v1/users/{uid}/identities/{id}",
            get(usersub::identity_detail).delete(usersub::identity_delete),
        )
        // notifications
        .route(
            "/api/v1/users/{uid}/notifications",
            get(usersub::notification_list),
        )
        .route(
            "/api/v1/users/{uid}/notifications/readall",
            post(usersub::notification_readall),
        )
        .route(
            "/api/v1/users/{uid}/notifications/{id}",
            get(usersub::notification_detail)
                .put(usersub::notification_update)
                .patch(usersub::notification_update),
        )
}

fn company_routes() -> Router<AppContext> {
    Router::new()
        .route(
            "/api/v1/companies",
            get(companies::list).post(companies::create),
        )
        .route(
            "/api/v1/companies/{id}",
            get(companies::detail)
                .patch(companies::update)
                .delete(companies::delete),
        )
        .route(
            "/api/v1/companies/{id}/logo",
            get(companies::logo).put(companies::set_logo),
        )
        .route("/api/v1/companies/{id}/results", get(export::comparison))
        .route(
            "/api/v1/companies/{id}/results/export",
            post(export::save_comparison),
        )
        .route("/api/v1/companies/{id}/members", get(companies::members))
        .route(
            "/api/v1/companies/{id}/members/find",
            get(companies::find_others),
        )
        .route(
            "/api/v1/companies/{id}/members/{user_id}",
            put(companies::set_member),
        )
        .route(
            "/api/v1/companies/{id}/services",
            get(companies::services).post(companies::create_service),
        )
        .route(
            "/api/v1/companies/{id}/services/{service_id}",
            patch(companies::update_service).delete(companies::delete_service),
        )
}

fn sender_routes() -> Router<AppContext> {
    Router::new()
        .route(
            "/api/v1/companies/{id}/senders",
            get(senders::list).post(senders::create),
        )
        .route(
            "/api/v1/senders/{id}",
            get(senders::detail)
                .patch(senders::update)
                .delete(senders::delete),
        )
        .route("/api/v1/senders/{id}/check", post(senders::check))
        .route(
            "/api/v1/companies/{id}/mailbox",
            get(mailbox::detail)
                .put(mailbox::put)
                .delete(mailbox::delete),
        )
        .route("/api/v1/companies/{id}/mailbox/check", post(mailbox::check))
}

fn people_routes() -> Router<AppContext> {
    let upload = DefaultBodyLimit::max(LIST_MAX + 1024 * 1024);
    Router::new()
        .route(
            "/api/v1/companies/{id}/lists",
            get(people::lists).post(people::create),
        )
        .route("/api/v1/companies/{id}/groups", get(people::groups))
        .route(
            "/api/v1/lists/{id}",
            get(people::detail)
                .patch(people::rename)
                .delete(people::delete),
        )
        .route(
            "/api/v1/lists/{id}/people",
            get(people::people).post(people::add),
        )
        .route(
            "/api/v1/lists/{id}/people/{person_id}",
            put(people::change).delete(people::take_off),
        )
        .route("/api/v1/lists/{id}/export", post(people::export))
        .route(
            "/api/v1/lists/{id}/import",
            post(people::import).layer(upload),
        )
}

fn engagement_routes() -> Router<AppContext> {
    // Room for the largest file and the form around it.
    let upload = DefaultBodyLimit::max(AUTHORIZATION_MAX_BYTES + 1024 * 1024);
    Router::new()
        .route(
            "/api/v1/companies/{id}/engagements",
            get(engagements::list).post(engagements::create),
        )
        .route(
            "/api/v1/engagements/{id}",
            get(engagements::detail)
                .patch(engagements::update)
                .delete(engagements::delete),
        )
        .route("/api/v1/engagements/{id}/stop", post(engagements::stop))
        .route("/api/v1/engagements/{id}/resume", post(engagements::resume))
        .route("/api/v1/engagements/{id}/mark", put(engagements::set_mark))
        .route(
            "/api/v1/engagements/{id}/visitors",
            put(engagements::set_visitors),
        )
        .route(
            "/api/v1/engagements/{id}/visitors/check",
            get(engagements::check_visitor),
        )
        .route(
            "/api/v1/engagements/{id}/scope",
            put(engagements::set_scope),
        )
        .route(
            "/api/v1/engagements/{id}/authorizations",
            get(engagements::authorizations)
                .post(engagements::add_authorization)
                .layer(upload),
        )
        .route(
            "/api/v1/engagements/{id}/authorizations/{authorization_id}",
            delete(engagements::remove_authorization),
        )
        .route(
            "/api/v1/engagements/{id}/authorizations/{authorization_id}/file",
            get(engagements::authorization_file),
        )
}

fn campaign_routes() -> Router<AppContext> {
    Router::new()
        .route(
            "/api/v1/engagements/{id}/campaigns",
            get(campaigns::list).post(campaigns::create),
        )
        .route(
            "/api/v1/campaigns/{id}",
            get(campaigns::detail)
                .patch(campaigns::update)
                .delete(campaigns::delete),
        )
        .route("/api/v1/campaigns/{id}/check", post(campaigns::check))
        .route("/api/v1/campaigns/{id}/start", post(campaigns::start))
        .route("/api/v1/campaigns/{id}/pause", post(campaigns::pause))
        .route("/api/v1/campaigns/{id}/continue", post(campaigns::go_on))
        .route("/api/v1/campaigns/{id}/end", post(campaigns::end))
        .route("/api/v1/campaigns/{id}/problems", get(campaigns::problems))
        .route(
            "/api/v1/participations/{id}/send_again",
            post(campaigns::send_again),
        )
        .route("/api/v1/campaigns/{id}/results", get(progress::results))
        .route("/api/v1/campaigns/{id}/pace", get(progress::pace))
        .route("/api/v1/campaigns/{id}/choices", get(progress::choices))
        .route("/api/v1/campaigns/{id}/people", get(progress::people))
        .route("/api/v1/campaigns/{id}/export", post(export::campaign))
        .route("/api/v1/participations/{id}", get(progress::person))
        .route(
            "/api/v1/campaigns/{id}/reports/look",
            post(progress::look_for_reports)
                .layer(DefaultBodyLimit::max(REPORTS_MAX_BYTES + 1024 * 1024)),
        )
        .route(
            "/api/v1/campaigns/{id}/reports",
            // Room for some thousand people.
            post(progress::enter_reports).layer(DefaultBodyLimit::max(16 * 1024 * 1024)),
        )
        .route(
            "/api/v1/participations/{id}/reported",
            post(progress::report).delete(progress::take_back),
        )
        .route("/api/v1/campaigns/{id}/review", get(review::show))
        .route("/api/v1/campaigns/{id}/review/close", post(review::close))
        .route("/api/v1/campaigns/{id}/review/reopen", post(review::reopen))
        .route(
            "/api/v1/participations/{id}/verdicts/{service}",
            put(review::decide),
        )
        .route("/api/v1/submissions/{id}/password", post(review::password))
        .route("/api/v1/campaigns/{id}/test", get(campaigns::test))
        .route(
            "/api/v1/campaigns/{id}/test_email",
            post(campaigns::test_email),
        )
        .route("/api/v1/campaigns/{id}/versions", get(campaigns::versions))
        .route(
            "/api/v1/campaigns/{id}/versions/{number}",
            get(campaigns::version),
        )
        .route(
            "/api/v1/campaigns/{id}/versions/{number}/files/{file_id}",
            get(campaigns::version_file),
        )
        .route(
            "/api/v1/campaigns/{id}/versions/{number}/email/preview",
            get(campaigns::version_email),
        )
        .route(
            "/api/v1/campaigns/{id}/versions/{number}/stages/{stage_id}/preview",
            get(campaigns::version_page),
        )
}

fn scenario_routes() -> Router<AppContext> {
    const MB: usize = 1024 * 1024;
    // Room for a page a little too large, so that people get a sentence about it. In JSON, a
    // character can take six.
    let page = DefaultBodyLimit::max(6 * HTML_MAX + MB);
    let import = DefaultBodyLimit::max(ZIP_MAX + MB);
    let file = DefaultBodyLimit::max(FILE_MAX + MB);
    let of_email = DefaultBodyLimit::max(2 * EMAIL_FILES_SIZE_MAX);
    let whole = DefaultBodyLimit::max(BUNDLE_MAX + 2 * MB);
    Router::new()
        .route("/api/v1/library", get(library::list).post(library::create))
        .route("/api/v1/library/tags", get(library::tags))
        .route("/api/v1/library/import", post(library::import).layer(whole))
        .route(
            "/api/v1/companies/{id}/scenarios/import",
            post(scenarios::import_scenario).layer(whole),
        )
        .route(
            "/api/v1/companies/{id}/scenarios/tags",
            get(scenarios::tags),
        )
        .route("/api/v1/scenarios/{id}/export", get(scenarios::export))
        .route(
            "/api/v1/companies/{id}/scenarios",
            get(scenarios::list).post(scenarios::create),
        )
        .route(
            "/api/v1/scenarios/{id}",
            get(scenarios::detail)
                .patch(scenarios::update)
                .delete(scenarios::delete),
        )
        .route("/api/v1/scenarios/{id}/copy", post(scenarios::copy))
        .route(
            "/api/v1/scenarios/{id}/mentions",
            get(scenarios::show_mentions),
        )
        .route("/api/v1/scenarios/{id}/order", put(scenarios::reorder))
        .route("/api/v1/scenarios/{id}/preview", post(scenarios::preview))
        .route("/frame", get(crate::frame::show))
        .route("/frame/fonts/{name}", get(crate::frame::font))
        .route(
            "/api/v1/scenarios/{id}/stages",
            post(scenarios::create_page),
        )
        .route(
            "/api/v1/scenarios/{id}/import",
            post(scenarios::import).layer(import),
        )
        .route(
            "/api/v1/scenarios/{id}/stages/{stage_id}",
            get(scenarios::page)
                .patch(scenarios::update_page)
                .delete(scenarios::delete_page)
                .layer(page),
        )
        .route(
            "/api/v1/scenarios/{id}/stages/{stage_id}/view",
            post(scenarios::view).layer(page),
        )
        .route(
            "/api/v1/scenarios/{id}/stages/{stage_id}/files",
            get(scenarios::files).post(scenarios::put_file).layer(file),
        )
        .route(
            "/api/v1/scenarios/{id}/stages/{stage_id}/files/{file_id}",
            get(scenarios::file).delete(scenarios::delete_file),
        )
        .route(
            "/api/v1/scenarios/{id}/email",
            get(emails::detail).put(emails::save).layer(page),
        )
        .route(
            "/api/v1/scenarios/{id}/email/import",
            post(emails::import).layer(import),
        )
        .route(
            "/api/v1/scenarios/{id}/email/view",
            post(emails::view).layer(page),
        )
        .route(
            "/api/v1/scenarios/{id}/email/links",
            post(emails::point_links).layer(page),
        )
        .route("/api/v1/scenarios/{id}/email/preview", get(emails::preview))
        .route(
            "/api/v1/scenarios/{id}/email/attachment/view",
            post(emails::view_attachment),
        )
        .route(
            "/api/v1/scenarios/{id}/email/attachment/preview",
            post(emails::preview_attachment),
        )
        .route("/api/v1/scenarios/{id}/email/sample", post(emails::sample))
        .route(
            "/api/v1/scenarios/{id}/email/files",
            get(emails::files).post(emails::put_file).layer(of_email),
        )
        .route(
            "/api/v1/scenarios/{id}/email/files/{file_id}",
            get(emails::file).delete(emails::delete_file),
        )
        .route("/api/v1/scenarios/{id}/blocks", get(blocks::list))
        .route(
            "/api/v1/scenarios/{id}/blocks/{block_id}",
            patch(blocks::rename).delete(blocks::delete),
        )
        .route(
            "/api/v1/scenarios/{id}/stages/{stage_id}/blocks",
            post(blocks::keep_of_page).layer(page),
        )
        .route(
            "/api/v1/scenarios/{id}/stages/{stage_id}/blocks/{block_id}/use",
            post(blocks::use_in_page),
        )
        .route(
            "/api/v1/scenarios/{id}/email/blocks",
            post(blocks::keep_of_email).layer(page),
        )
        .route(
            "/api/v1/scenarios/{id}/email/blocks/{block_id}/use",
            post(blocks::use_in_email),
        )
}

fn agent_routes() -> Router<AppContext> {
    Router::new()
        .route(
            "/api/v1/engagements/{id}/addresses",
            get(web_addresses::list).post(web_addresses::create),
        )
        .route(
            "/api/v1/engagements/{id}/addresses/{address_id}",
            patch(web_addresses::update).delete(web_addresses::delete),
        )
        .route(
            "/api/v1/engagements/{id}/addresses/{address_id}/neutral",
            get(web_addresses::neutral),
        )
        .route(
            "/api/v1/engagements/{id}/addresses/{address_id}/test",
            get(web_addresses::test),
        )
        .route(
            "/api/v1/engagements/{id}/addresses/{address_id}/test_email",
            post(web_addresses::test_email),
        )
        .route(
            "/api/v1/engagements/{id}/addresses/{address_id}/certificate",
            put(web_addresses::put_certificate),
        )
        .route("/api/v1/agents", get(agents::list).post(agents::create))
        .route(
            "/api/v1/agents/{id}",
            get(agents::detail)
                .patch(agents::update)
                .delete(agents::delete),
        )
        .route("/api/v1/agents/{id}/code", post(agents::new_code))
        .route("/api/v1/agents/update-command", get(agents::update_command))
        .route("/api/v1/companies/{id}/agents", get(agents::of_company))
        .route("/agent/{name}", get(agents::download))
        .route("/api/agent/v1/enroll", post(agents::enroll))
        .route("/api/agent/v1/connect", get(crate::agent_socket::connect))
}

fn utility_routes() -> Router<AppContext> {
    Router::new()
        .route("/api/v1", get(utils::api_index))
        .route("/api/v1/utils", get(utils::api_index))
        .route("/api/v1/utils/healthcheck", get(utils::healthcheck))
        .route(
            "/api/v1/utils/configuration",
            get(utils::configuration)
                .post(utils::configuration_update)
                .patch(utils::configuration_update),
        )
        .route(
            "/api/v1/utils/configuration/definition",
            get(utils::configuration_definition),
        )
        .route("/api/v1/utils/auditlog", get(utils::auditlog))
        .route("/api/v1/utils/auditlog/verify", get(utils::auditlog_verify))
        .route(
            "/api/v1/utils/backup",
            get(backup::status).post(backup::create),
        )
        .route("/api/v1/utils/axiom", get(utils::axiom))
        .route("/api/v1/utils/axiom/plugin.zip", post(utils::axiom_plugin))
        .route(
            "/api/v1/utils/axiom/design.tar.gz",
            get(utils::axiom_design),
        )
        .route(
            "/api/v1/utils/countries",
            get(countries::show)
                .put(countries::upload)
                .delete(countries::reset)
                .layer(DefaultBodyLimit::max(COUNTRIES_MAX + 1024 * 1024)),
        )
        .route("/api/v1/utils/backuplogs", get(backup::logs))
        .route("/api/v1/utils/periodictasks", get(utils::periodictasks))
        .route(
            "/api/v1/utils/periodictasks/{id}/run",
            post(utils::periodictask_run),
        )
}
