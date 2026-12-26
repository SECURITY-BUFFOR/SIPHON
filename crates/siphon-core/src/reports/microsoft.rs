//! Signs in at Microsoft 365 as an app that the client's administrator registered. Mailboxes take
//! no passwords there.

use std::time::Duration;

use serde_json::Value;

use super::imap::Trouble;
use crate::AppContext;

/// What the app may do is said in Exchange, and not here.
fn scope(ctx: &AppContext) -> String {
    format!("https://{}/.default", ctx.settings.microsoft.mail.0)
}

/// What to do about a refusal, by the number in what Microsoft says.
fn refusal(description: &str) -> String {
    let number = description.strip_prefix("AADSTS").unwrap_or_default();
    let number = number.split(|c: char| !c.is_ascii_digit()).next();
    match number.unwrap_or_default() {
        "7000222" => "The secret of the app has expired. Ask the client's administrator for a new \
                      one and enter it here."
            .into(),
        "7000215" => "This is not the right secret of the app. Enter its “Value”, not its \
                      “Secret ID”."
            .into(),
        "700016" => "Microsoft 365 does not know this app in this tenant. Check both IDs.".into(),
        "90002" | "900021" | "900023" => {
            "Microsoft 365 does not know this tenant. Check its ID.".into()
        }
        _ => {
            let text = description.split(" Trace ID").next().unwrap_or_default();
            let text = text.lines().next().unwrap_or_default();
            let text: String = text
                .replace(char::is_control, " ")
                .chars()
                .take(300)
                .collect();
            format!("Microsoft 365 refuses the sign-in: {text}")
        }
    }
}

/// A token that opens mailboxes for about an hour. Each connection gets a new one.
pub async fn token(
    ctx: &AppContext,
    tenant: &str,
    app: &str,
    secret: &str,
    authority: Option<&str>,
    patience: Duration,
) -> Result<String, Trouble> {
    let login = &ctx.settings.microsoft.login;
    let away = |_| {
        Trouble::Away(format!(
            "{login} cannot be reached. SIPHON needs it to sign in."
        ))
    };
    let wrong = |e| Trouble::Wrong(format!("The encryption cannot start: {e}."));
    let mut client = reqwest::Client::builder()
        .timeout(patience)
        .redirect(reqwest::redirect::Policy::none());
    if let Some(pem) = authority {
        let own = reqwest::Certificate::from_pem_bundle(pem.as_bytes()).map_err(wrong)?;
        client = client.tls_certs_merge(own);
    }
    let client = client.build().map_err(wrong)?;
    let scope = scope(ctx);
    let form = [
        ("client_id", app),
        ("client_secret", secret),
        ("grant_type", "client_credentials"),
        ("scope", &scope),
    ];
    let url = format!("{login}/{tenant}/oauth2/v2.0/token");
    let answer = client.post(url).form(&form).send().await.map_err(away)?;
    let answer = answer.json::<Value>().await.map_err(away)?;
    match answer["access_token"].as_str() {
        Some(token) => Ok(token.to_string()),
        None => {
            let why = answer["error_description"]
                .as_str()
                .unwrap_or("no reason given.");
            Err(Trouble::Wrong(refusal(why)))
        }
    }
}
