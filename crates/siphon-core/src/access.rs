//! Who is calling, and what they may do in a company.

use std::collections::BTreeSet;

use serde_json::json;
use uuid::Uuid;

use crate::companies::Company;
use crate::users::User;
use crate::{ApiError, AppContext};

/// The caller of a service.
#[derive(Clone, Debug)]
pub struct Caller {
    pub user: User,
    /// Admin mode (session) or an admin API token; only matters for administrators.
    pub admin_enabled: bool,
}

impl Caller {
    pub fn new(user: User, admin_enabled: bool) -> Self {
        Caller {
            user,
            admin_enabled,
        }
    }

    pub fn id(&self) -> Uuid {
        self.user.id
    }

    /// Administrator rights in effect.
    pub fn is_admin(&self) -> bool {
        self.user.is_admin(self.admin_enabled)
    }

    pub fn require_admin(&self) -> Result<(), ApiError> {
        if self.is_admin() {
            Ok(())
        } else {
            Err(ApiError::denied())
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CompanyRole {
    /// Looks after the company itself and says who does what in it.
    Manager,
    Operator,
    Reviewer,
    Viewer,
}

impl CompanyRole {
    pub const ALL: [CompanyRole; 4] = [Self::Manager, Self::Operator, Self::Reviewer, Self::Viewer];

    /// As stored and shown.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Manager => "manager",
            Self::Operator => "operator",
            Self::Reviewer => "reviewer",
            Self::Viewer => "viewer",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.as_str() == s)
    }
}

/// A company the caller may see. Having one is the proof that they have a role in it or are an
/// administrator in admin mode, which is all it takes to read.
#[derive(Clone, Debug)]
pub struct CompanyAccess {
    pub company: Company,
    pub caller: Caller,
    pub roles: BTreeSet<CompanyRole>,
}

/// "Not found" for everybody who has no business in the company.
pub async fn company(
    ctx: &AppContext,
    caller: &Caller,
    company_id: Uuid,
) -> Result<CompanyAccess, ApiError> {
    let pool = &ctx.db.pool;
    let roles = siphon_db::companies::roles(pool, company_id, caller.id()).await?;
    let roles: BTreeSet<_> = roles.iter().filter_map(|r| CompanyRole::parse(r)).collect();
    if roles.is_empty() && !caller.is_admin() {
        return Err(ApiError::not_found());
    }
    let row = siphon_db::companies::get(pool, company_id)
        .await?
        .ok_or_else(ApiError::not_found)?;
    Ok(CompanyAccess {
        company: Company::try_from(row)?,
        caller: caller.clone(),
        roles,
    })
}

impl CompanyAccess {
    /// Needs the role itself: being an administrator is not enough. Reviewers also need a second
    /// factor.
    pub fn require(&self, role: CompanyRole) -> Result<(), ApiError> {
        if !self.roles.contains(&role) {
            return Err(ApiError::permission_denied(format!(
                "You need the role {} in this company.",
                role.as_str()
            )));
        }
        if role == CompanyRole::Reviewer && !self.caller.user.is_mfa_enabled {
            return Err(ApiError::permission_denied_code(
                "Reviewers need a second factor. Add one under Profile, Security.",
                "mfa-required",
            ));
        }
        Ok(())
    }

    pub fn is_manager(&self) -> bool {
        self.caller.is_admin() || self.roles.contains(&CompanyRole::Manager)
    }

    /// For the company itself and its members, which administrators look after as well.
    pub fn require_manager(&self) -> Result<(), ApiError> {
        if self.is_manager() {
            Ok(())
        } else {
            self.require(CompanyRole::Manager)
        }
    }

    pub fn role_names(&self) -> Vec<&'static str> {
        self.roles.iter().map(|r| r.as_str()).collect()
    }

    pub fn json(&self) -> serde_json::Value {
        let mut v = self.company.json();
        v["roles"] = json!(self.role_names());
        v
    }
}
