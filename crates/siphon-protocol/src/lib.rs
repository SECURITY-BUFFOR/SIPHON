//! Everything the SIPHON server and its agents must agree on. Nothing in here exists a second
//! time elsewhere, so the two programs cannot drift apart.

mod bytes;
pub mod identity;
pub mod link;
pub mod masked;
pub mod message;
pub mod rules;
pub mod seal;
pub mod state;
pub mod text;
pub mod visitors;
