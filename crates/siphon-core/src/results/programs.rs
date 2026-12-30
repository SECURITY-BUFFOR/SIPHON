//! What a program says about itself when it opens a page.

/// Parts of the names of programs that open links without a person, in lower case, and what they
/// are called.
const AUTOMATIC: &[(&str, &str)] = &[
    // Security gateways and checks of links.
    ("barracuda", "Barracuda"),
    ("proofpoint", "Proofpoint"),
    ("urldefense", "Proofpoint"),
    ("mimecast", "Mimecast"),
    ("safelinks", "Microsoft Safe Links"),
    ("forcepoint", "Forcepoint"),
    ("fireeye", "FireEye"),
    ("paloalto", "Palo Alto Networks"),
    ("virustotal", "VirusTotal"),
    ("urlscan", "urlscan.io"),
    ("zscaler", "Zscaler"),
    ("trendmicro", "Trend Micro"),
    ("symantec", "Symantec"),
    ("sophos", "Sophos"),
    // Programs that load pictures and previews for others.
    ("googleimageproxy", "Google's picture proxy"),
    ("yahoomailproxy", "Yahoo's picture proxy"),
    ("office existence discovery", "Microsoft Office"),
    ("bingpreview", "Bing preview"),
    ("skypeuripreview", "preview of Teams or Skype"),
    ("slackbot", "preview of Slack"),
    ("facebookexternalhit", "preview of Facebook"),
    ("whatsapp", "preview of WhatsApp"),
    ("telegrambot", "preview of Telegram"),
    // Tools.
    ("headlesschrome", "Chrome without a window"),
    ("phantomjs", "PhantomJS"),
    ("puppeteer", "Puppeteer"),
    ("playwright", "Playwright"),
    ("selenium", "Selenium"),
    ("curl/", "curl"),
    ("wget/", "Wget"),
    ("libwww", "libwww"),
    ("python", "a Python program"),
    ("go-http-client", "a Go program"),
    ("java/", "a Java program"),
    ("okhttp", "a Java program"),
    ("powershell", "PowerShell"),
    // Whatever else says what it is.
    ("crawler", "a crawler"),
    ("spider", "a crawler"),
    ("scanner", "a scanner"),
    ("bot", "a bot"),
];

/// Phones whose names look like one of these.
const NOT_AUTOMATIC: &[&str] = &["cubot"];

/// The name of a program that opens links by itself; `None` for a browser. A program without any
/// name is none that people use.
pub fn automatic(user_agent: &str) -> Option<&'static str> {
    let mut text = user_agent.to_lowercase();
    if text.trim().is_empty() {
        return Some("a program without a name");
    }
    for phone in NOT_AUTOMATIC {
        text = text.replace(phone, "");
    }
    let mut known = AUTOMATIC.iter();
    let found = known.find(|(part, _)| text.contains(part));
    found.map(|(_, name)| *name)
}

/// In this order: many browsers name others, too.
const BROWSERS: &[(&str, &str)] = &[
    ("Edg", "Edge"),
    ("OPR/", "Opera"),
    ("SamsungBrowser/", "Samsung Internet"),
    ("Firefox/", "Firefox"),
    ("FxiOS/", "Firefox"),
    ("CriOS/", "Chrome"),
    ("Chrome/", "Chrome"),
    ("Thunderbird/", "Thunderbird"),
    ("Outlook", "Outlook"),
    // It loads the pictures in files by itself, while somebody has them open.
    ("ms-office", "Microsoft Office"),
    ("MSOffice", "Microsoft Office"),
    ("Microsoft Office", "Microsoft Office"),
    ("Safari/", "Safari"),
    ("AppleWebKit/", "Apple Mail"),
    ("Trident/", "Internet Explorer"),
];

const SYSTEMS: &[(&str, &str)] = &[
    ("iPhone", "iPhone"),
    ("iPad", "iPad"),
    ("Android", "Android"),
    ("Windows", "Windows"),
    ("CrOS", "ChromeOS"),
    ("Mac OS X", "macOS"),
    ("Linux", "Linux"),
];

/// Such as "Firefox on Windows". Without a version, so an update changes nothing.
pub fn name(user_agent: &str) -> String {
    if let Some(name) = automatic(user_agent) {
        return name.into();
    }
    let find = |all: &[(&str, &'static str)]| {
        let found = all.iter().find(|(part, _)| user_agent.contains(part));
        found.map(|(_, name)| *name)
    };
    match (find(BROWSERS), find(SYSTEMS)) {
        (Some(browser), Some(system)) => format!("{browser} on {system}"),
        (Some(one), None) | (None, Some(one)) => one.into(),
        (None, None) => "an unknown program".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn office_programs_load_pictures_in_files() {
        for user_agent in [
            "Mozilla/4.0 (compatible; ms-office; MSOffice 16)",
            "Microsoft Office Word 2014",
            "Microsoft Office/16.0 (Windows NT 10.0; Microsoft Word 16.0.17328; Pro)",
        ] {
            assert_eq!(automatic(user_agent), None, "{user_agent}");
            assert!(
                name(user_agent).starts_with("Microsoft Office"),
                "{}",
                name(user_agent)
            );
        }
    }

    #[test]
    fn browsers_have_names() {
        let chrome = "AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0.0.0";
        for (user_agent, expected) in [
            (
                "Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0"
                    .to_string(),
                "Firefox on Linux",
            ),
            (
                format!("Mozilla/5.0 (Windows NT 10.0; Win64; x64) {chrome} Safari/537.36"),
                "Chrome on Windows",
            ),
            (
                format!(
                    "Mozilla/5.0 (Windows NT 10.0; Win64; x64) {chrome} Safari/537.36 Edg/140.0"
                ),
                "Edge on Windows",
            ),
            (
                format!("Mozilla/5.0 (Linux; Android 14; SM-S911B) {chrome} Mobile Safari/537.36"),
                "Chrome on Android",
            ),
            (
                "Mozilla/5.0 (iPhone; CPU iPhone OS 18_5 like Mac OS X) AppleWebKit/605.1.15 \
                 (KHTML, like Gecko) Version/18.5 Mobile/15E148 Safari/604.1"
                    .into(),
                "Safari on iPhone",
            ),
            (
                format!("Mozilla/5.0 (Linux; Android 13; CUBOT P80) {chrome} Mobile Safari/537.36"),
                "Chrome on Android",
            ),
            ("Something".into(), "an unknown program"),
        ] {
            assert_eq!(name(&user_agent), expected);
            assert_eq!(automatic(&user_agent), None, "{user_agent}");
        }
    }

    #[test]
    fn programs_are_known_by_their_names() {
        for (user_agent, expected) in [
            ("curl/8.23.0", "curl"),
            ("Python-urllib/3.14", "a Python program"),
            ("python-requests/2.32", "a Python program"),
            (
                "Mozilla/5.0 (Windows NT 5.1; rv:11.0) Gecko Firefox/11.0 (via ggpht.com GoogleImageProxy)",
                "Google's picture proxy",
            ),
            (
                "Slackbot-LinkExpanding 1.0 (+https://api.slack.com/robots)",
                "preview of Slack",
            ),
            (
                "Mozilla/5.0 (compatible; bingbot/2.0; +http://www.bing.com/bingbot.htm)",
                "a bot",
            ),
            ("", "a program without a name"),
        ] {
            assert_eq!(automatic(user_agent), Some(expected), "{user_agent}");
            assert_eq!(name(user_agent), expected);
        }
    }
}
