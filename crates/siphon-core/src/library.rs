//! The library: scenarios that belong to no company. Operators of all companies use them, library
//! editors change them.

use serde_json::{Value, json};
use uuid::Uuid;

use crate::access::{Caller, CompanyAccess, CompanyRole};
use crate::companies::{Company, DEFAULT_COLOUR};
use crate::pages::Brand;
use crate::scenarios;
use crate::{ApiError, AppContext, example};

/// Somebody who may see the library.
#[derive(Clone, Debug)]
pub struct LibraryAccess {
    pub caller: Caller,
    pub can_change: bool,
}

/// "Not found" for everybody else: people of a client can have accounts, and entries can come from
/// work for others.
pub async fn access(ctx: &AppContext, caller: &Caller) -> Result<LibraryAccess, ApiError> {
    let can_change = caller.is_admin() || caller.user.is_library_editor;
    let operator = CompanyRole::Operator.as_str();
    if !can_change && !siphon_db::companies::has_role(&ctx.db.pool, caller.id(), operator).await? {
        return Err(ApiError::not_found());
    }
    Ok(LibraryAccess {
        caller: caller.clone(),
        can_change,
    })
}

/// Where a scenario is, for somebody who may see it there.
#[derive(Clone, Debug)]
pub enum Place {
    Company(CompanyAccess),
    Library(LibraryAccess),
}

impl Place {
    pub fn caller(&self) -> &Caller {
        match self {
            Self::Company(access) => &access.caller,
            Self::Library(access) => &access.caller,
        }
    }

    pub fn company(&self) -> Option<&Company> {
        match self {
            Self::Company(access) => Some(&access.company),
            Self::Library(_) => None,
        }
    }

    pub fn company_id(&self) -> Option<Uuid> {
        self.company().map(|c| c.id)
    }

    /// Operators change the scenarios of their company, library editors those of the library.
    pub fn require_change(&self) -> Result<(), ApiError> {
        match self {
            Self::Company(access) => access.require(CompanyRole::Operator),
            Self::Library(access) if access.can_change => Ok(()),
            Self::Library(_) => Err(ApiError::permission_denied(
                "Only library editors change the library. Use the scenario for a company, and \
                 change it there.",
            )),
        }
    }

    /// Whose name and colours the pages show.
    pub async fn brand(&self, ctx: &AppContext) -> Result<Brand, ApiError> {
        match self.company() {
            Some(company) => scenarios::brand(ctx, company).await,
            None => Ok(Brand {
                name: "Example Company".into(),
                support_address: "support@example.com".into(),
                colour: DEFAULT_COLOUR.into(),
                logo: None,
            }),
        }
    }

    /// Says in an audit entry where it happened.
    pub(crate) fn note(&self, details: &mut Value) {
        match self.company() {
            Some(company) => {
                details["company"] = json!(company.name());
                details["company_id"] = json!(company.id);
            }
            None => details["library"] = json!(true),
        }
    }

    /// The two parts of a scenario that say where it is.
    pub(crate) fn json(&self) -> (Value, Value) {
        match self {
            Self::Company(access) => {
                let company = json!({
                    "id": access.company.id,
                    "name": access.company.name(),
                    "roles": access.role_names(),
                });
                (company, Value::Null)
            }
            Self::Library(access) => (Value::Null, json!({"can_change": access.can_change})),
        }
    }
}

pub async fn list(ctx: &AppContext, _: &LibraryAccess) -> Result<Vec<Value>, ApiError> {
    scenarios::list_of(ctx, siphon_db::scenarios::library(&ctx.db.pool).await?).await
}

/// Puts the example into a new library, once: whoever deletes it does not want it back.
pub async fn begin(ctx: &AppContext) -> Result<(), ApiError> {
    Ok(siphon_db::scenarios::begin_library(&ctx.db.pool, &example::whole()).await?)
}
