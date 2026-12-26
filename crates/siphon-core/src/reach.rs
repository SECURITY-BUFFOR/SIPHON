//! Opens a web address from the server, as somebody with a link would.

use std::fmt;
use std::time::Duration;

use reqwest::StatusCode;
use reqwest::header::LOCATION;

use crate::web_addresses::WebAddress;

const PATIENCE: Duration = Duration::from_secs(5);

/// Why an address does not lead to its agent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    /// Something else answers there.
    Elsewhere,
    /// The server gets no answer. Other people may, from where they are.
    Unreachable(String),
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Elsewhere => f.write_str("something else answers there"),
            Self::Unreachable(reason) => f.write_str(reason),
        }
    }
}

fn unreachable(e: &reqwest::Error) -> Problem {
    let reason = if e.is_timeout() {
        "there is no answer"
    } else if e.is_connect() {
        "its name is not known there, or nothing answers"
    } else {
        "the answer cannot be read"
    };
    Problem::Unreachable(reason.into())
}

/// Asks for the test link of the address without the name of a page. Its agent leads on to the page
/// where the last visit ended, or to `end` after the last one; that is no visit yet. Nobody else
/// can know where to lead to.
pub async fn opens(address: &WebAddress, end: Option<&str>) -> Result<(), Problem> {
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(PATIENCE)
        .no_proxy()
        // Browsers decide whom they trust. Here the answer itself shows who gave it.
        .tls_danger_accept_invalid_certs(true)
        .build();
    let failed = |e: reqwest::Error| {
        tracing::warn!("{} cannot be opened from here: {e:?}", address.origin());
        unreachable(&e)
    };
    // The link itself is in no log.
    let link = format!("{}/{}", address.origin(), address.test_token);
    let answer = client
        .map_err(|e| failed(e.without_url()))?
        .get(link)
        .send()
        .await
        .map_err(|e| failed(e.without_url()))?;
    let to = answer
        .headers()
        .get(LOCATION)
        .and_then(|to| to.to_str().ok());
    let leads_on = to
        .is_some_and(|to| to.starts_with(&format!("/{}/", address.test_token)) || end == Some(to));
    match answer.status() == StatusCode::SEE_OTHER && leads_on {
        true => Ok(()),
        false => Err(Problem::Elsewhere),
    }
}
