//! Accounts, roles and user administration.
//!
//! Two rights belong to the whole installation: administrator (`is_superuser`) and library
//! editor. Administrator rights count only while admin mode is on for the session (or the API
//! token carries them): see [`User::is_admin`]. Rights in a company are separate, see
//! `crate::access`.

use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use uuid::Uuid;

use siphon_db::users::{Profile, UserRow};

use crate::audit::{self, Event, Subject};
use crate::pagination::{Page, PageRequest};
use crate::{ApiError, AppContext};

/// An account as the services see it.
#[derive(Clone)]
pub struct User {
    pub id: Uuid,
    pub created: DateTime<Utc>,
    pub updated: DateTime<Utc>,
    pub username: String,
    pub email: Option<String>,
    pub title_before: Option<String>,
    pub first_name: Option<String>,
    pub middle_name: Option<String>,
    pub last_name: Option<String>,
    pub title_after: Option<String>,
    pub phone: Option<String>,
    pub mobile: Option<String>,
    pub color: String,
    pub is_active: bool,
    pub is_superuser: bool,
    pub is_library_editor: bool,
    /// May create companies.
    pub is_manager: bool,
    pub must_change_password: bool,
    /// Password sign-in allowed for this account.
    pub can_login_local: bool,
    pub last_login: Option<DateTime<Utc>>,
    pub mfa_failures: i32,
    /// Asked for a second step when they sign in.
    pub is_mfa_enabled: bool,
    /// With an app or a key, and not only with backup codes that an older version gave them.
    pub has_factor: bool,
    /// At least one SSO identity is linked.
    pub has_identity: bool,
    /// Stored hash in hasher notation (never serialised).
    pub(crate) password_hash: Option<String>,
}

impl std::fmt::Debug for User {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("User")
            .field("id", &self.id)
            .field("username", &self.username)
            .finish_non_exhaustive()
    }
}

impl From<UserRow> for User {
    fn from(r: UserRow) -> Self {
        User {
            id: r.id,
            created: r.created,
            updated: r.updated,
            username: r.username,
            email: r.email,
            title_before: r.title_before,
            first_name: r.first_name,
            middle_name: r.middle_name,
            last_name: r.last_name,
            title_after: r.title_after,
            phone: r.phone,
            mobile: r.mobile,
            color: r.color,
            is_active: r.is_active,
            is_superuser: r.is_superuser,
            is_library_editor: r.is_library_editor,
            is_manager: r.is_manager,
            must_change_password: r.must_change_password,
            can_login_local: r.local_login_allowed,
            last_login: r.last_login,
            mfa_failures: r.mfa_failures,
            is_mfa_enabled: r.has_mfa,
            has_factor: r.has_factor,
            has_identity: r.has_identity,
            password_hash: r.password_hash,
        }
    }
}

impl User {
    /// Display name from the name parts, or the username when there are none.
    pub fn name(&self) -> String {
        let parts: Vec<&str> = [
            &self.title_before,
            &self.first_name,
            &self.middle_name,
            &self.last_name,
            &self.title_after,
        ]
        .into_iter()
        .filter_map(|p| p.as_deref().map(str::trim).filter(|s| !s.is_empty()))
        .collect();
        if parts.is_empty() {
            self.username.clone()
        } else {
            parts.join(" ")
        }
    }

    pub fn has_password(&self) -> bool {
        self.password_hash.is_some()
    }

    /// Administrator rights in effect (admin mode on, or an admin API token).
    pub fn is_admin(&self, admin_enabled: bool) -> bool {
        self.is_superuser && admin_enabled
    }

    /// May create, see and edit other accounts.
    pub fn can_manage_users(&self, admin_enabled: bool) -> bool {
        self.is_admin(admin_enabled)
    }

    /// Effective rights for the web interface. In admin mode an administrator has all of them.
    pub fn scope(&self, admin_enabled: bool) -> Vec<&'static str> {
        let admin = self.is_admin(admin_enabled);
        [
            (admin, "admin"),
            (admin || self.is_library_editor, "library_editor"),
            (admin || self.is_manager, "manager"),
        ]
        .into_iter()
        .filter_map(|(on, name)| on.then_some(name))
        .collect()
    }

    /// The public part of an account (member lists, authors, assignees).
    pub fn short_json(&self) -> Value {
        json!({
            "id": self.id,
            "username": self.username,
            "name": self.name(),
            "color": self.color,
            "title_before": self.title_before,
            "first_name": self.first_name,
            "middle_name": self.middle_name,
            "last_name": self.last_name,
            "title_after": self.title_after,
            "is_active": self.is_active,
        })
    }

    /// The full account; `admin_enabled` only affects `scope`.
    pub fn json(&self, admin_enabled: bool) -> Value {
        let mut v = self.short_json();
        let extra = json!({
            "created": self.created,
            "updated": self.updated,
            "last_login": self.last_login,
            "email": self.email,
            "phone": self.phone,
            "mobile": self.mobile,
            "must_change_password": self.must_change_password,
            "scope": self.scope(admin_enabled),
            "is_superuser": self.is_superuser,
            "is_library_editor": self.is_library_editor,
            "is_manager": self.is_manager,
            "is_mfa_enabled": self.is_mfa_enabled,
            "has_password": self.has_password(),
            "can_login_local": self.can_login_local,
            "can_login_sso": self.has_identity,
        });
        if let (Value::Object(m), Value::Object(e)) = (&mut v, extra) {
            m.extend(e);
        }
        v
    }

    /// Values a new password must not resemble.
    pub fn password_context(&self) -> Vec<&str> {
        let mut v = vec![self.username.as_str()];
        for p in [&self.email, &self.first_name, &self.last_name] {
            if let Some(s) = p.as_deref() {
                v.push(s);
            }
        }
        if let Some(local) = self.email.as_deref().and_then(|e| e.split('@').next()) {
            v.push(local);
        }
        v
    }
}

/// Input for creating an account (CLI, tests and the admin API).
#[derive(Clone, Debug, Default)]
pub struct CreateUserInput {
    pub username: String,
    /// `None`: the account has no password (SSO only, or set later).
    pub password: Option<String>,
    pub email: Option<String>,
    pub title_before: Option<String>,
    pub first_name: Option<String>,
    pub middle_name: Option<String>,
    pub last_name: Option<String>,
    pub title_after: Option<String>,
    pub phone: Option<String>,
    pub mobile: Option<String>,
    pub color: Option<String>,
    pub must_change_password: bool,
    pub is_active: bool,
    pub is_superuser: bool,
    pub is_library_editor: bool,
    /// May create companies.
    pub is_manager: bool,
    pub can_login_local: bool,
}

/// Changes to an account; `None` leaves a value as it is. For text fields
/// `Some(None)` clears the value.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct UserPatch {
    pub username: Option<String>,
    #[serde(deserialize_with = "nullable")]
    pub email: Option<Option<String>>,
    #[serde(deserialize_with = "nullable")]
    pub title_before: Option<Option<String>>,
    #[serde(deserialize_with = "nullable")]
    pub first_name: Option<Option<String>>,
    #[serde(deserialize_with = "nullable")]
    pub middle_name: Option<Option<String>>,
    #[serde(deserialize_with = "nullable")]
    pub last_name: Option<Option<String>>,
    #[serde(deserialize_with = "nullable")]
    pub title_after: Option<Option<String>>,
    #[serde(deserialize_with = "nullable")]
    pub phone: Option<Option<String>>,
    #[serde(deserialize_with = "nullable")]
    pub mobile: Option<Option<String>>,
    pub color: Option<String>,
    pub is_active: Option<bool>,
    pub is_superuser: Option<bool>,
    pub is_library_editor: Option<bool>,
    pub is_manager: Option<bool>,
    pub must_change_password: Option<bool>,
    pub can_login_local: Option<bool>,
}

/// Present-but-null becomes `Some(None)`; absent stays `None` (with `#[serde(default)]`).
fn nullable<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Option<String>>, D::Error> {
    Ok(Some(Option::<String>::deserialize(d)?))
}

impl UserPatch {
    /// True when the patch touches a role or the active flag (administration only).
    pub fn touches_roles(&self) -> bool {
        self.is_active.is_some()
            || self.is_superuser.is_some()
            || self.is_library_editor.is_some()
            || self.is_manager.is_some()
            || self.must_change_password.is_some()
            || self.can_login_local.is_some()
    }

    /// Whether the patch changes how `user` signs in or gets back into the account: the
    /// username, or the address that receives password-reset links.
    pub fn changes_sign_in(&self, user: &User) -> bool {
        self.username
            .as_deref()
            .is_some_and(|u| u.trim() != user.username)
            || self
                .email
                .clone()
                .is_some_and(|e| clean_opt(e) != user.email)
    }

    /// Only the personal fields (what users may change on themselves).
    pub fn personal_only(self) -> Self {
        UserPatch {
            username: self.username,
            email: self.email,
            title_before: self.title_before,
            first_name: self.first_name,
            middle_name: self.middle_name,
            last_name: self.last_name,
            title_after: self.title_after,
            phone: self.phone,
            mobile: self.mobile,
            color: self.color,
            ..Default::default()
        }
    }
}

/// A short palette for user colours (avatars, collaboration cursors).
const COLORS: &[&str] = &[
    "#64b5f6", "#4db6ac", "#81c784", "#ffb74d", "#e57373", "#ba68c8", "#7986cb", "#4dd0e1",
    "#aed581", "#ff8a65", "#f06292", "#9575cd",
];

fn pick_color(id: Uuid) -> String {
    COLORS[(id.as_bytes()[0] as usize) % COLORS.len()].to_string()
}

fn clean_opt(v: Option<String>) -> Option<String> {
    v.map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

pub(crate) const MAX_USERNAME: usize = 150;

pub(crate) fn check_username(name: &str) -> Result<String, ApiError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(ApiError::field("username", "This field may not be blank."));
    }
    if name.chars().count() > MAX_USERNAME {
        return Err(ApiError::field(
            "username",
            "Usernames can have at most 150 characters.",
        ));
    }
    if !name
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, '.' | '@' | '+' | '-' | '_'))
    {
        return Err(ApiError::field(
            "username",
            "Use only letters, digits and the characters . @ + - _",
        ));
    }
    Ok(name.to_string())
}

fn check_color(c: &str) -> Result<String, ApiError> {
    let ok = c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|ch| ch.is_ascii_hexdigit());
    if ok {
        Ok(c.to_ascii_lowercase())
    } else {
        Err(ApiError::field("color", "Use a colour like #64b5f6."))
    }
}

/// Looks like an email address (only a delivery shows whether it is one).
pub fn is_email(addr: &str) -> bool {
    addr.len() <= 254
        && addr
            .split_once('@')
            .is_some_and(|(l, d)| !l.is_empty() && d.contains('.') && !d.starts_with('.'))
        && !addr.chars().any(char::is_whitespace)
}

fn check_email(e: Option<String>) -> Result<Option<String>, ApiError> {
    let e = clean_opt(e);
    if e.as_deref().is_some_and(|addr| !is_email(addr)) {
        return Err(ApiError::field("email", "Enter a valid email address."));
    }
    Ok(e)
}

/// Filter for [`UserService::list`].
#[derive(Clone, Debug, Default)]
pub struct ListQuery {
    pub search: Option<String>,
    pub ordering: Option<String>,
    pub is_active: Option<bool>,
}

/// A new password for an account.
#[derive(Clone, Copy, Debug)]
pub struct PasswordChange<'a> {
    pub password: &'a str,
    /// Another one must be chosen at the next sign-in.
    pub must_change: bool,
    /// Gives new tries for the second factor to an account that is locked.
    pub unlock: bool,
    /// Lookup digest of the session that made the change. It goes on.
    pub keep_session: Option<&'a [u8]>,
    pub actor: Option<&'a User>,
}

impl<'a> PasswordChange<'a> {
    pub fn to(password: &'a str) -> Self {
        Self {
            password,
            must_change: false,
            unlock: false,
            keep_session: None,
            actor: None,
        }
    }
}

pub struct UserService;

impl UserService {
    pub async fn get(ctx: &AppContext, id: Uuid) -> Result<Option<User>, ApiError> {
        Ok(siphon_db::users::get(&ctx.db.pool, id)
            .await?
            .map(User::from))
    }

    pub async fn get_many(ctx: &AppContext, ids: &[Uuid]) -> Result<Vec<User>, ApiError> {
        Ok(siphon_db::users::get_many(&ctx.db.pool, ids)
            .await?
            .into_iter()
            .map(User::from)
            .collect())
    }

    /// Case-insensitive lookup by username.
    pub async fn by_username(ctx: &AppContext, username: &str) -> Result<Option<User>, ApiError> {
        Ok(siphon_db::users::by_username(&ctx.db.pool, username.trim())
            .await?
            .map(User::from))
    }

    /// Create an account. Validates the username, email and (when given) the password.
    pub async fn create(ctx: &AppContext, input: CreateUserInput) -> Result<User, ApiError> {
        let username = check_username(&input.username)?;
        let email = check_email(input.email)?;
        if siphon_db::users::username_taken(&ctx.db.pool, &username, None).await? {
            return Err(ApiError::field(
                "username",
                "A user with that username already exists.",
            ));
        }
        let id = Uuid::new_v4();
        let profile = Profile {
            username,
            email,
            title_before: clean_opt(input.title_before),
            first_name: clean_opt(input.first_name),
            middle_name: clean_opt(input.middle_name),
            last_name: clean_opt(input.last_name),
            title_after: clean_opt(input.title_after),
            phone: clean_opt(input.phone),
            mobile: clean_opt(input.mobile),
            color: match input.color {
                Some(c) => check_color(&c)?,
                None => pick_color(id),
            },
            is_active: input.is_active,
            is_superuser: input.is_superuser,
            is_library_editor: input.is_library_editor,
            is_manager: input.is_manager,
            must_change_password: input.must_change_password,
            local_login_allowed: input.can_login_local,
        };
        let hash = match input.password.as_deref().filter(|p| !p.is_empty()) {
            Some(pw) => {
                let mut related = vec![profile.username.as_str()];
                if let Some(e) = profile.email.as_deref() {
                    related.push(e);
                }
                crate::password::validate(pw, &related, "password")?;
                Some(crate::password::hash_async(pw.to_string()).await?)
            }
            None => None,
        };
        let row = siphon_db::users::insert(&ctx.db.pool, id, &profile, hash.as_deref())
            .await
            .map_err(|e| {
                if e.is_unique_violation() {
                    ApiError::field("username", "A user with that username already exists.")
                } else {
                    e.into()
                }
            })?;
        Ok(User::from(row))
    }

    /// Apply a patch. Permission checks are the caller's job; this validates values.
    pub async fn update(ctx: &AppContext, user: &User, patch: UserPatch) -> Result<User, ApiError> {
        let username = patch.username.as_deref().map(check_username).transpose()?;
        if let Some(u) = &username
            && !u.eq_ignore_ascii_case(&user.username)
            && siphon_db::users::username_taken(&ctx.db.pool, u, Some(user.id)).await?
        {
            return Err(ApiError::field(
                "username",
                "A user with that username already exists.",
            ));
        }
        let email = patch.email.map(check_email).transpose()?;
        let color = patch.color.as_deref().map(check_color).transpose()?;
        // `user` may be out of date by now, so only what the patch names is written.
        let apply = |p: &mut Profile| {
            fn set<T>(field: &mut T, value: Option<T>) {
                if let Some(value) = value {
                    *field = value;
                }
            }
            set(&mut p.username, username);
            set(&mut p.email, email);
            set(&mut p.color, color);
            set(&mut p.title_before, patch.title_before.map(clean_opt));
            set(&mut p.first_name, patch.first_name.map(clean_opt));
            set(&mut p.middle_name, patch.middle_name.map(clean_opt));
            set(&mut p.last_name, patch.last_name.map(clean_opt));
            set(&mut p.title_after, patch.title_after.map(clean_opt));
            set(&mut p.phone, patch.phone.map(clean_opt));
            set(&mut p.mobile, patch.mobile.map(clean_opt));
            set(&mut p.is_active, patch.is_active);
            set(&mut p.is_superuser, patch.is_superuser);
            set(&mut p.is_library_editor, patch.is_library_editor);
            set(&mut p.is_manager, patch.is_manager);
            set(&mut p.must_change_password, patch.must_change_password);
            set(&mut p.local_login_allowed, patch.can_login_local);
        };
        let ways = crate::sso::ways(ctx);
        let row = siphon_db::users::change(&ctx.db.pool, user.id, &ways, apply)
            .await
            .map_err(|e| {
                if e.is_unique_violation() {
                    ApiError::field("username", "A user with that username already exists.")
                } else {
                    e.into()
                }
            })?
            .ok_or_else(ApiError::not_found)?;
        Ok(User::from(row))
    }

    /// Set a new password after checking the password rules. Ends every session of the user
    /// except `keep_session` (lookup digest of the session that made the change).
    pub async fn set_password(
        ctx: &AppContext,
        user: &User,
        new: PasswordChange<'_>,
    ) -> Result<(), ApiError> {
        crate::password::validate(new.password, &user.password_context(), "password")?;
        let hash = crate::password::hash_async(new.password.to_string()).await?;
        let stored = siphon_db::users::NewPassword {
            hash: &hash,
            must_change: new.must_change,
            unlock: new.unlock,
            keep_session: new.keep_session,
        };
        siphon_db::users::set_password(&ctx.db.pool, user.id, stored).await?;
        audit::record(
            ctx,
            Event::PasswordChanged,
            new.actor,
            Some(Subject::user(user)),
            json!({}),
        )
        .await;
        Ok(())
    }

    /// Users visible to `viewer`, paginated: everybody for an administrator, otherwise only
    /// the viewer.
    pub async fn list(
        ctx: &AppContext,
        viewer: &User,
        admin_enabled: bool,
        query: &ListQuery,
        page: PageRequest,
    ) -> Result<Page<User>, ApiError> {
        let only = (!viewer.can_manage_users(admin_enabled)).then(|| vec![viewer.id]);
        let order = match query.ordering.as_deref() {
            Some(o) => siphon_db::users::Order::parse(o)
                .ok_or_else(|| ApiError::field("ordering", "Unknown ordering."))?,
            None => Default::default(),
        };
        let filter = siphon_db::users::Filter {
            search: query.search.clone(),
            only,
            is_active: query.is_active,
            order,
        };
        let rows = siphon_db::users::list(&ctx.db.pool, &filter, page.offset, page.limit).await?;
        Ok(page.finish(rows).map(User::from))
    }

    /// Delete an account. Refused for the acting user itself and for the last active
    /// administrator.
    pub async fn delete(ctx: &AppContext, target: &User, actor: &User) -> Result<(), ApiError> {
        if target.id == actor.id {
            return Err(ApiError::bad_request("You cannot delete your own account."));
        }
        match siphon_db::users::delete(&ctx.db.pool, target.id, &crate::sso::ways(ctx)).await {
            Ok(true) => {}
            Ok(false) => return Err(ApiError::not_found()),
            Err(e) if e.is_foreign_key_violation() => {
                return Err(ApiError::bad_request(
                    "This user is still referenced and cannot be deleted.",
                ));
            }
            Err(e) => return Err(e.into()),
        }
        audit::record(
            ctx,
            Event::UserDeleted,
            Some(actor),
            Some(Subject::user(target)),
            json!({}),
        )
        .await;
        Ok(())
    }
}

/// Parse the JSON body of an account creation request (admin API).
pub fn create_input_from_json(body: &Map<String, Value>) -> Result<CreateUserInput, ApiError> {
    let text = |k: &str| -> Result<Option<String>, ApiError> {
        match body.get(k) {
            None | Some(Value::Null) => Ok(None),
            Some(Value::String(s)) => Ok(Some(s.clone())),
            Some(_) => Err(ApiError::field(k, "Not a valid string.")),
        }
    };
    let flag = |k: &str, default: bool| -> Result<bool, ApiError> {
        match body.get(k) {
            None | Some(Value::Null) => Ok(default),
            Some(Value::Bool(b)) => Ok(*b),
            Some(_) => Err(ApiError::field(k, "Must be a valid boolean.")),
        }
    };
    let username = text("username")?.unwrap_or_default();
    if username.trim().is_empty() {
        return Err(ApiError::field("username", "This field is required."));
    }
    Ok(CreateUserInput {
        username,
        password: text("password")?,
        email: text("email")?,
        title_before: text("title_before")?,
        first_name: text("first_name")?,
        middle_name: text("middle_name")?,
        last_name: text("last_name")?,
        title_after: text("title_after")?,
        phone: text("phone")?,
        mobile: text("mobile")?,
        color: text("color")?,
        must_change_password: flag("must_change_password", false)?,
        is_active: flag("is_active", true)?,
        is_superuser: flag("is_superuser", false)?,
        is_library_editor: flag("is_library_editor", false)?,
        is_manager: flag("is_manager", false)?,
        can_login_local: flag("can_login_local", true)?,
    })
}

// ---- administration ----

impl UserService {
    /// Create an account through the admin API.
    pub async fn admin_create(
        ctx: &AppContext,
        actor: &User,
        admin_enabled: bool,
        body: &Map<String, Value>,
    ) -> Result<User, ApiError> {
        if !actor.can_manage_users(admin_enabled) {
            return Err(ApiError::denied());
        }
        let input = create_input_from_json(body)?;
        let user = Self::create(ctx, input).await?;
        audit::record(
            ctx,
            Event::UserCreated,
            Some(actor),
            Some(Subject::user(&user)),
            json!({"scope": user.scope(false)}),
        )
        .await;
        Ok(user)
    }

    /// Change an account through the admin API.
    pub async fn admin_update(
        ctx: &AppContext,
        actor: &User,
        admin_enabled: bool,
        target: &User,
        patch: UserPatch,
    ) -> Result<User, ApiError> {
        if !actor.can_manage_users(admin_enabled) {
            return Err(ApiError::denied());
        }
        if target.id == actor.id && patch.is_active == Some(false) {
            return Err(ApiError::field(
                "is_active",
                "You cannot deactivate your own account.",
            ));
        }
        let roles_changed = patch.touches_roles();
        let updated = Self::update(ctx, target, patch).await?;
        if target.is_active && !updated.is_active {
            siphon_db::sessions::remove_for_user(&ctx.db.pool, target.id, None).await?;
        }
        let event = if roles_changed
            && (updated.scope(false) != target.scope(false)
                || updated.is_superuser != target.is_superuser
                || updated.is_active != target.is_active)
        {
            Event::UserRolesChanged
        } else {
            Event::UserUpdated
        };
        audit::record(
            ctx,
            event,
            Some(actor),
            Some(Subject::user(&updated)),
            json!({"scope": updated.scope(false), "is_superuser": updated.is_superuser, "is_active": updated.is_active}),
        )
        .await;
        Ok(updated)
    }

    /// Change one's own personal data (roles and flags in the request are ignored).
    pub async fn update_self(
        ctx: &AppContext,
        user: &User,
        patch: UserPatch,
    ) -> Result<User, ApiError> {
        let updated = Self::update(ctx, user, patch.personal_only()).await?;
        audit::record(
            ctx,
            Event::UserUpdated,
            Some(user),
            Some(Subject::user(&updated)),
            json!({}),
        )
        .await;
        Ok(updated)
    }

    /// Set another user's password (admin API). The user must change it at the next sign-in
    /// unless `must_change` is false.
    pub async fn admin_set_password(
        ctx: &AppContext,
        actor: &User,
        admin_enabled: bool,
        target: &User,
        password: &str,
        must_change: bool,
    ) -> Result<User, ApiError> {
        if !actor.can_manage_users(admin_enabled) {
            return Err(ApiError::denied());
        }
        let new = PasswordChange {
            must_change,
            unlock: true,
            actor: Some(actor),
            ..PasswordChange::to(password)
        };
        Self::set_password(ctx, target, new).await?;
        Self::get(ctx, target.id)
            .await?
            .ok_or_else(ApiError::not_found)
    }

    /// Delete an account through the admin API.
    pub async fn admin_delete(
        ctx: &AppContext,
        actor: &User,
        admin_enabled: bool,
        target: &User,
    ) -> Result<(), ApiError> {
        if !actor.can_manage_users(admin_enabled) {
            return Err(ApiError::denied());
        }
        Self::delete(ctx, target, actor).await
    }
}
