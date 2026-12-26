//! Reading pages, and putting them into one piece.

use siphon_core::pages::{
    self, Brand, File, Files, Inspection, StageField, View, check, inspect, render,
};
use siphon_protocol::rules::Handling;

const QUESTIONNAIRE: &str = include_str!("pages/questionnaire.html");
const SIGN_IN: &str = include_str!("pages/sign-in.html");
const SCRIPTED: &str = include_str!("pages/scripted.html");
const OLD: &str = include_str!("pages/old.html");
const HIDDEN: &str = include_str!("pages/hidden.html");
const ALL: [&str; 5] = [QUESTIONNAIRE, SIGN_IN, SCRIPTED, OLD, HIDDEN];

fn brand() -> Brand {
    Brand {
        name: "Example & Works".into(),
        support_address: "help@example.com".into(),
        colour: "#6a3fc4".into(),
        logo: Some(file("image/png", b"logo")),
    }
}

fn file(content_type: &str, data: &[u8]) -> File {
    File {
        content_type: content_type.into(),
        data: data.to_vec(),
    }
}

fn data(content_type: &str, data: &[u8]) -> String {
    use base64::Engine;
    let text = base64::engine::general_purpose::STANDARD.encode(data);
    format!("data:{content_type};base64,{text}")
}

fn page(html: &str) -> String {
    render(html, &Files::new(), &brand(), View::Page).unwrap()
}

/// Name, kind and label of every input.
fn inputs(html: &str) -> Vec<(String, String, String)> {
    let inputs = inspect(html).inputs.into_iter();
    inputs.map(|i| (i.name, i.kind, i.label)).collect()
}

fn suggested(html: &str, name: &str) -> Handling {
    let found = inspect(html).inputs.into_iter().find(|i| i.name == name);
    found.unwrap_or_else(|| panic!("no {name}")).handling
}

#[test]
fn every_kind_of_input_is_found() {
    let wanted = [
        ("name", "text", "Imię i nazwisko"),
        ("email", "email", "E-mail"),
        ("years", "number", "Lata pracy"),
        ("since", "date", "Od kiedy"),
        ("more", "textarea", "Uwagi"),
        ("team", "select", "Dział"),
        ("tools", "select-multiple", "tools"),
        ("often", "radio", "Jak często?"),
        ("agree", "checkbox", "Zgadzam się"),
        ("photo", "file", "Zdjęcie"),
    ]
    .map(|(n, k, l)| (n.to_string(), k.to_string(), l.to_string()));
    assert_eq!(inputs(QUESTIONNAIRE), wanted);
    let found = inspect(QUESTIONNAIRE);
    assert!(found.has_form);
    assert_eq!(found.inputs[0].line, 18);
    assert_eq!(found.inputs[7].line, 26);
    assert_eq!(found.problems, []);
    // Old pages name nothing.
    let old = [("uzytkownik", "text"), ("haslo", "password")]
        .map(|(n, k)| (n.to_string(), k.to_string(), n.to_string()));
    assert_eq!(inputs(OLD), old);
    // An unknown kind is text for a browser, too.
    let odd = "<form><input type=nonsense name=a><input type='' name='b&amp;c'></form>";
    let kinds: Vec<_> = inputs(odd).into_iter().map(|i| (i.0, i.1)).collect();
    let text = |name: &str| (name.to_string(), "text".to_string());
    assert_eq!(kinds, [text("a"), text("b&c")]);
}

/// Value and text of everything that can be chosen for this name.
fn options(html: &str, name: &str) -> Vec<(String, String)> {
    let found = inspect(html).inputs.into_iter().find(|i| i.name == name);
    let options = found.unwrap_or_else(|| panic!("no {name}")).options;
    options.into_iter().map(|o| (o.value, o.text)).collect()
}

fn pairs(all: &[(&str, &str)]) -> Vec<(String, String)> {
    all.iter()
        .map(|(v, t)| (v.to_string(), t.to_string()))
        .collect()
}

#[test]
fn what_people_can_choose_is_known() {
    let html = "<form><label>Days <select name=days><option value=''>Choose one\n\
        <option>None<option value=2>Two &amp; a\n  half</option>\n\
        <optgroup label=More><option value=3 label='Three days'>3</option>\n\
        <option disabled>Never</option></optgroup></select> a week</label>\n\
        <fieldset><legend>Where?</legend>\n\
        <label><input type=radio name=where value=home> At home</label>\n\
        <input type=radio name=where value=office id=o><label for=o>In the office:</label>\n\
        <input type=radio name=where value=other aria-label=Elsewhere>\n\
        <input type=radio name=where value=nowhere></fieldset>\n\
        <label><input type=checkbox name=agree> I agree</label>\n\
        <button name=vpn value=yes>Yes</button>\n\
        <input type=submit name=vpn value=no><button name=vpn value=maybe><b>Not</b> sure</button>\n\
        <input name=text list=known><datalist id=known><option>One</option></datalist>\n\
        <select name=empty></select></form>";
    let days = [("None", "None"), ("2", "Two & a half"), ("3", "Three days")];
    assert_eq!(options(html, "days"), pairs(&days));
    let places = [
        ("home", "At home"),
        ("office", "In the office"),
        ("other", "Elsewhere"),
        ("nowhere", "nowhere"),
    ];
    assert_eq!(options(html, "where"), pairs(&places));
    // Browsers send this for a box without a value.
    assert_eq!(options(html, "agree"), pairs(&[("on", "I agree")]));
    let buttons = [("yes", "Yes"), ("no", "no"), ("maybe", "Not sure")];
    assert_eq!(options(html, "vpn"), pairs(&buttons));
    // Whoever gets suggestions can still type anything.
    assert_eq!(options(html, "text"), []);
    assert_eq!(options(html, "empty"), []);
    // The questions keep their names.
    let labels: Vec<_> = inputs(html).into_iter().map(|i| i.2).collect();
    assert_eq!(
        labels,
        ["Days", "Where?", "I agree", "vpn", "text", "empty"]
    );
}

#[test]
fn buttons_can_be_the_answer() {
    let html = "<form><fieldset><legend>Do you use the VPN?</legend>\n\
                <button name=\"vpn\" value=\"yes\">Yes</button>\n\
                <button name=\"vpn\" value=\"no\">No</button></fieldset>\n\
                <input name=\"more\">\n\
                <input type=\"submit\" name=\"when\" value=\"Now\">\n\
                <input type=\"submit\" name=\"when\" value=\"Later\"></form>";
    let found = inspect(html);
    assert_eq!(problems(&found.problems), [""; 0]);
    let fields = found.inputs.iter();
    let fields = fields.map(|i| (i.name.as_str(), i.kind.as_str(), i.label.as_str(), i.line));
    let expected = [
        ("vpn", "button", "Do you use the VPN?", 2),
        ("more", "text", "more", 4),
        ("when", "button", "when", 5),
    ];
    assert_eq!(fields.collect::<Vec<_>>(), expected);
    assert!(found.inputs.iter().all(|i| i.handling == Handling::Keep));
    // Such a page can only be saved when somebody said what happens with the answer.
    assert_eq!(check(html, &[]).len(), 3);
    assert_eq!(check(html, &pages::suggested(html)), []);

    // These say nothing that the form does not say anyway, or cannot be sent.
    for button in [
        "<button name=\"go\" value=\"1\">Go</button>",
        "<button name=\"go\" value=\"1\">Go</button><button name=\"go\" value=\"1\">Go</button>",
        "<button name=\"go\">Go</button><button name=\"go\">Stop</button>",
        "<button value=\"1\">Go</button><button value=\"2\">Stop</button>",
        "<button type=\"button\" name=\"go\" value=\"1\">Go</button><button name=\"go\">Stop</button>",
        "<input type=\"image\" name=\"go\" value=\"1\"><button name=\"go\">Stop</button>",
        "</form><button name=\"go\" value=\"1\">Go</button><button name=\"go\" value=\"2\">Stop</button>",
    ] {
        assert_eq!(inputs(&format!("<form>{button}</form>")), [], "{button}");
    }
}

#[test]
fn suggestions_fit_the_page() {
    use Handling::*;
    for (name, handling) in [
        ("company", Keep),
        ("login", Username),
        ("pass", Password),
        ("otp_value", OneTimeCode),
    ] {
        assert_eq!(suggested(SIGN_IN, name), handling, "{name}");
    }
    assert_eq!(suggested(OLD, "uzytkownik"), Username);
    for (html, handling) in [
        ("<input name=x autocomplete='one-time-code'>", OneTimeCode),
        ("<input name=x autocomplete='section-a username'>", Username),
        ("<input name=kod maxlength=6>", OneTimeCode),
        ("<input name=TokenValue maxlength=8>", OneTimeCode),
        ("<input name=totp>", OneTimeCode),
        ("<input name=kod>", Keep),
        ("<input name=token maxlength=40>", Keep),
        ("<input name=kod_pocztowy maxlength=6>", Keep),
        ("<input name=email type=email>", Keep),
        (
            "<input name=email type=email></form><form><input name=p type=password>",
            Keep,
        ),
        (
            "<input name=email type=email><input type=checkbox name=c><input name=p type=password>",
            Username,
        ),
        (
            "<input name=x type=password autocomplete='one-time-code'>",
            OneTimeCode,
        ),
    ] {
        let html = format!("<form>{html}</form>");
        let first = inspect(&html).inputs.remove(0);
        assert_eq!(first.handling, handling, "{html}");
    }
}

/// The problems of a page as `line: text`.
fn problems(found: &[pages::Problem]) -> Vec<String> {
    let found = found.iter();
    found.map(|p| format!("{}: {}", p.line, p.text)).collect()
}

#[test]
fn problems_name_their_line() {
    for (html, line, part) in [
        ("<p>\n{{ firstname }}", 2, "“firstname” is not known"),
        ("ż\n\n<script>\nx = '{{ email }}'</script>", 4, "script"),
        (
            "<style>\na { content: '{{first_name}}' }</style>",
            2,
            "style",
        ),
        ("<a\n href='/x?{{ email }}'>x</a>", 2, "“href”"),
        ("<img src='{{ full_name }}.png'>", 1, "“src”"),
        ("<p\n\nonclick='a({{ message }})'>", 3, "“onclick”"),
        ("<p style='color:{{ position }}'>", 1, "“style”"),
        (
            "\n<form action='https://login.example.com/x'></form>",
            2,
            "login.example.com",
        ),
        (
            "<form><button formaction='//evil.example.com'>x</button></form>",
            1,
            "evil.example.com",
        ),
        (
            "\n\n<script src='//cdn.example.com/a.js'></script>",
            3,
            "cdn.example.com",
        ),
        ("<form>\n<input>\n</form>", 2, "no name"),
        ("<form></form>\n<input name=a>", 2, "form"),
        // Without them a name with a space would be more than a value.
        (
            "<form>\n<input name=a value={{ first_name }}></form>",
            2,
            "quotation marks",
        ),
        (
            "<form>\n<input name=a value={{first_name}}></form>",
            2,
            "quotation marks",
        ),
        ("\n<p {{ first_name }}>x</p>", 2, "quotation marks"),
        ("\n<img src={{company.logo}}>", 2, "quotation marks"),
        (
            "\n<iframe srcdoc=\"{{ first_name }}\"></iframe>",
            2,
            "srcdoc",
        ),
    ] {
        let found = problems(&inspect(html).problems);
        assert_eq!(found.len(), 1, "{html}: {found:?}");
        assert!(
            found[0].starts_with(&format!("{line}: ")),
            "{html}: {found:?}"
        );
        assert!(found[0].contains(part), "{html}: {found:?}");
    }
    for fine in [
        "<a href='mailto:{{ company.support_address }}'>{{ first_name }}</a>",
        "<img src='{{ company.logo }}'><style>a { color: {{ company.colour }} }</style>",
        "<form id=f></form><input name=a form=f><input type=hidden>",
        "<form action='/login.php'></form>",
        "<!-- {{ old }} --><script>row('{{ title }}')</script>",
        "<p title='{{ last_name }}'>",
    ] {
        assert_eq!(problems(&inspect(fine).problems), [""; 0], "{fine}");
    }
}

#[test]
fn more_than_anybody_needs_is_refused() {
    let attributes = |n: usize| -> String { (0..n).map(|n| format!(" a{n}")).collect() };
    let page = |n: usize| format!("<p>x</p>\n<p{}>y</p>", attributes(n));
    assert_eq!(problems(&inspect(&page(200)).problems), [""; 0]);
    let found = problems(&inspect(&page(201)).problems);
    assert!(
        found.len() == 1 && found[0].starts_with("2: ") && found[0].contains("201 attributes"),
        "{found:?}"
    );
    let refused = render(&page(201), &Files::new(), &brand(), View::Page).unwrap_err();
    assert!(refused.message().contains("201 attributes"), "{refused}");
    assert_eq!(inspect(&"{{ x }}".repeat(1000)).problems.len(), 100);
}

#[test]
fn fields_and_inputs_belong_together() {
    let field = |name: &str| StageField {
        name: name.into(),
        label: name.into(),
        handling: Handling::Keep,
    };
    let html = "<form>\n<input name=a><input name=b></form>";
    assert_eq!(check(html, &[field("b"), field("a")]), []);
    let found = problems(&check(html, &[field("a"), field("gone")]));
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found[0].starts_with("2: ") && found[0].contains("“b”"));
    assert!(found[1].starts_with("0: ") && found[1].contains("“gone”"));
    let twice = problems(&check(html, &[field("a"), field("b"), field("a")]));
    assert!(twice.len() == 1 && twice[0].contains("“a”"), "{twice:?}");
    let many: Vec<_> = (0..101).map(|i| field(&format!("f{i}"))).collect();
    let inputs: String = many
        .iter()
        .map(|f| format!("<input name={}>", f.name))
        .collect();
    let found = problems(&check(&format!("<form>{inputs}</form>"), &many));
    assert!(found.len() == 1 && found[0].contains("100"), "{found:?}");
    // Problems of the page itself are there, too.
    assert_eq!(check("<form><input></form>", &[]).len(), 1);
}

#[test]
fn an_unchanged_page_stays_the_same() {
    for html in ALL {
        let mut quiet = html.replace("data-message", "data-note");
        for (from, to) in [
            ("<form", "<div"),
            ("</form", "</div"),
            ("<FORM", "<DIV"),
            ("</FORM", "</DIV"),
            ("FORMACTION", "DATA-X"),
        ] {
            quiet = quiet.replace(from, to);
        }
        assert_eq!(page(&quiet), quiet);
        assert_eq!(
            render(&quiet, &Files::new(), &brand(), View::Again).unwrap(),
            quiet
        );
    }
    // A form that is right already is not touched either.
    let html = "<FORM  method='post'\n class=x ><INPUT name=a></FORM>\r\n";
    assert_eq!(page(html), html);
}

#[test]
fn a_finished_page_is_one_piece() {
    let png = |text: &str| file("image/png", text.as_bytes());
    let style = "@import url(more/deep.css) screen;\n@font-face{src:url('../f/a.woff2?x#iefix')}";
    let deep =
        "a{background:URL(\"../../img/go.png\")} b{background:url(https://example.com/x.png)}";
    let files: Files = [
        ("css/survey.css", file("text/css", style.as_bytes())),
        ("css/more/deep.css", file("text/css", deep.as_bytes())),
        ("f/a.woff2", file("font/woff2", b"font")),
        ("img/top bar.png", png("top")),
        ("img/logo.png", png("logo 1")),
        ("img/logo@2x.png", png("logo 2")),
        ("img/go.png", png("go")),
    ]
    .map(|(path, file)| (path.to_string(), file))
    .into();
    let done = render(QUESTIONNAIRE, &files, &brand(), View::Page).unwrap();
    let go = data("image/png", b"go");
    let deep =
        format!("a{{background:url(\"{go}\")}} b{{background:url(https://example.com/x.png)}}");
    let css = "text/css;charset=utf-8";
    let font = data("font/woff2", b"font");
    let style = format!(
        "@import url(\"{}\") screen;\n@font-face{{src:url(\"{font}\")}}",
        data(css, deep.as_bytes())
    );
    for part in [
        format!(
            "<link rel=\"stylesheet\" href=\"{}\">",
            data(css, style.as_bytes())
        ),
        format!("#fff url(\"{}\") no-repeat; }}", data("image/png", b"top")),
        "/* url(not-this.png) */".to_string(),
        format!(
            "<img src=\"{0}\" srcset=\"{0} 1x, {1} 2x\" alt=\"Example Works\">",
            data("image/png", b"logo 1"),
            data("image/png", b"logo 2")
        ),
        format!("src=\"{go}\" alt=\"Dalej\""),
    ] {
        assert!(done.contains(&part), "{part}\n\n{done}");
    }
    assert!(!done.contains("img/"), "{done}");

    // Some files are missing: their addresses stay, and are listed.
    let done = page(SIGN_IN);
    for part in [
        "href=\"favicon.ico\"",
        "@import \"css/base.css\"",
        "url(&quot;img/back.jpg&quot;)",
    ] {
        assert!(done.contains(part), "{part}\n\n{done}");
    }
    let found = inspect(SIGN_IN);
    assert_eq!(found.files, ["favicon.ico", "css/base.css", "img/back.jpg"]);
    let one: Files = [("img/back.jpg".to_string(), file("image/jpeg", b"back"))].into();
    let done = render(SIGN_IN, &one, &brand(), View::Page).unwrap();
    let back = data("image/jpeg", b"back");
    assert!(
        done.contains(&format!("style=\"background: url(&quot;{back}&quot;)\"")),
        "{done}"
    );
    assert_eq!(
        pages::needs(SIGN_IN, &one).missing,
        ["favicon.ico", "css/base.css"]
    );
    // Those that a style needs are missing, too.
    let base: Files = [(
        "css/base.css".to_string(),
        file("text/css", b"@import 'base.css'; a{b:url(a.png)}"),
    )]
    .into();
    assert_eq!(
        pages::needs(SIGN_IN, &base).missing,
        ["favicon.ico", "css/a.png", "img/back.jpg"]
    );
    // A style that imports itself ends.
    assert!(render(SIGN_IN, &base, &brand(), View::Page).is_ok());
}

#[test]
fn addresses_are_understood_like_in_a_browser() {
    let Inspection {
        files, elsewhere, ..
    } = inspect(
        "<img src='./a/../b.png#x'><img src='/root.png'><img src='..\\c.png'><img src=\" d.png\n\">\
         <img src='data:image/gif;base64,AA=='><img src='{{ company.logo }}'><img src=''>\
         <img src='https://a.example.com/x.png?a=1&amp;b=2'><img src='//b.example.com/y.png'>\
         <link rel=preconnect href='https://c.example.com'><link rel=canonical href='https://d.example.com'>\
         <a href='https://e.example.com'>x</a><img src='https://a.example.com/x.png?a=1&amp;b=2'>\
         <svg><image xlink:href='g.png'/><style>a{b:url(h.png)}</style></svg><video poster=i.png></video>",
    );
    assert_eq!(
        files,
        [
            "b.png", "root.png", "c.png", "d.png", "g.png", "h.png", "i.png"
        ]
    );
    assert_eq!(
        elsewhere,
        [
            "https://a.example.com/x.png?a=1&b=2",
            "//b.example.com/y.png",
            "https://c.example.com"
        ]
    );
}

#[test]
fn forms_send_to_their_own_page() {
    let done = page(OLD);
    assert!(!done.to_lowercase().contains("action"), "{done}");
    assert!(!done.contains("TARGET") && !done.contains("GET"), "{done}");
    assert!(done.contains("<FORM METHOD=\"post\" NAME=f1>"), "{done}");
    let html = "<form enctype='text/plain'><button formmethod=get formtarget=_top formenctype='text/plain' name=x>";
    assert_eq!(page(html), "<form method=\"post\"><button name=x>");
    // The agent reads UTF-8.
    let old = "<form method=post accept-charset='ISO-8859-2'>";
    assert_eq!(page(old), "<form method=post>");
    let files = "<form method=POST enctype='multipart/form-data'>";
    assert_eq!(page(files), files);
}

#[test]
fn a_message_has_its_place() {
    let again = |html: &str| render(html, &Files::new(), &brand(), View::Again).unwrap();
    let place = "<p data-message>{{ message }}</p>";
    assert!(again(QUESTIONNAIRE).contains(place));
    let shown = page(QUESTIONNAIRE);
    let hidden = "<p data-message style=\"display:none!important\">Uzupełnij ankietę.</p>";
    assert!(shown.contains(hidden), "{shown}");
    let added =
        "<form method=\"post\"><p role=\"alert\">{{ message }}</p>\n<label for=\"company\">";
    assert!(again(SIGN_IN).contains(added));
    assert!(!page(SIGN_IN).contains("message"));
    // Only once, in the first form.
    let two = "<form method=\"post\"></form><form method=\"post\"></form>";
    assert_eq!(again(two).matches("{{ message }}").count(), 1);

    // An element that nobody closed does not swallow the form behind it.
    let open =
        "<p data-message style='color: red' hidden>Old<form method=\"post\"><input name=a></form>";
    let shown = again(open);
    assert!(
        shown.contains("{{ message }}") && shown.contains("<input name=a>"),
        "{shown}"
    );
    assert!(!shown.contains("hidden"), "{shown}");
    let style = "style=\"color: red;display:none!important\"";
    let shown = page(open);
    assert!(
        shown.contains(style) && shown.contains("<input name=a>"),
        "{shown}"
    );
    let late = "<p data-message>Old<form method=\"post\"><input name=a></form></p>";
    assert!(again(late).contains("<input name=a>") && page(late).contains("<input name=a>"));
    // One around the form does not hide it.
    let around = "<div data-message><form method=\"post\"><input name=a></form></div>";
    assert_eq!(page(around), around);
    assert!(again(around).contains("{{ message }}") && again(around).contains("<input name=a>"));
    // A place that somebody wrote as a placeholder is enough, and empty without a message.
    let own = "<form method=\"post\"><b>{{message}}</b></form>";
    assert_eq!(page(own), "<form method=\"post\"><b></b></form>");
    assert_eq!(again(own), own);
}

#[test]
fn the_company_is_filled_in() {
    let html = "<img src=\"{{ company.logo }}\" alt=\"{{company.name}}\"><a href=\"mailto:{{ company.support_address }}\">\
        {{ first_name }}</a><style>a { color: {{ company.colour }} }</style>";
    let logo = data("image/png", b"logo");
    let expected = format!(
        "<img src=\"{logo}\" alt=\"Example &amp; Works\"><a href=\"mailto:help@example.com\">\
        {{{{ first_name }}}}</a><style>a {{ color: #6a3fc4 }}</style>"
    );
    assert_eq!(page(html), expected);
    let without = Brand {
        logo: None,
        ..brand()
    };
    let done = render(html, &Files::new(), &without, View::Page).unwrap();
    assert!(
        done.starts_with("<img src=\"data:image/gif;base64,"),
        "{done}"
    );
}

#[test]
fn design_marks_every_element() {
    for html in ALL {
        let done = render(html, &Files::new(), &brand(), View::Design).unwrap();
        let text: Vec<u16> = html.encode_utf16().collect();
        let marks: Vec<usize> = done
            .split("data-at=\"")
            .skip(1)
            .map(|rest| rest.split('"').next().unwrap().parse().unwrap())
            .collect();
        let tags = html.matches('<').count()
            - html.matches("</").count()
            - html.matches("<!").count()
            - html.matches("<script").count()
            - ["a<b", "1 < 2", "<b>nic"]
                .map(|part| html.matches(part).count())
                .iter()
                .sum::<usize>();
        assert_eq!(marks.len(), tags, "{done}");
        for at in &marks {
            assert_eq!(text[*at], u16::from(b'<'), "{at} in {html}");
        }
        assert!(marks.is_sorted());
        let small = done.to_lowercase();
        for gone in ["<script", "onload", "onkeyup", "javascript:"] {
            assert!(!small.contains(gone), "{gone} in {done}");
        }
    }
    let done = render("ż😀<b>x</b>", &Files::new(), &brand(), View::Design).unwrap();
    assert_eq!(done, "ż😀<b data-at=\"3\">x</b>");
    // Nothing leads the frame away.
    let away = "<base href='https://example.com/'><meta http-equiv=Refresh content='0;url=x'><p>";
    let done = render(away, &Files::new(), &brand(), View::Design).unwrap();
    assert!(done.starts_with("<p data-at="), "{done}");
}

#[test]
fn too_large_is_said_with_the_size() {
    const MB: usize = 1024 * 1024;
    let said = |html: &str, files: &Files| {
        let error = render(html, files, &brand(), View::Page).unwrap_err();
        assert_eq!(error.status, 400);
        error.body["detail"].as_str().unwrap().to_string()
    };
    let long = said(&"x".repeat(MB + MB / 2), &Files::new());
    assert!(long.contains("1.5 MB") && long.contains("1 MB"), "{long}");
    let files: Files = [
        ("a.png".to_string(), file("image/png", &vec![0; MB * 3 / 2])),
        ("b.png".to_string(), file("image/png", &vec![0; MB])),
        (
            "a.css".to_string(),
            file("text/css", &b"@import 'b.css';".repeat(1000)),
        ),
        (
            "b.css".to_string(),
            file("text/css", &b"@import 'c.css';".repeat(1000)),
        ),
        (
            "c.css".to_string(),
            file("text/css", &b"a{b:url(a.png)}".repeat(1000)),
        ),
    ]
    .into();
    let images = "<img src=a.png><img src=b.png>";
    assert!(render(images, &files, &brand(), View::Page).is_ok());
    // Also when it would be far more than the memory holds.
    for html in [
        images.repeat(3),
        images.repeat(30_000),
        "<style>@import 'a.css'</style>".into(),
    ] {
        let large = said(&html, &files);
        assert!(
            large.contains("10 MB") && large.contains("a.png (1.5 MB)"),
            "{large}"
        );
    }
    let brand_only = "{{ company.logo }}".repeat(50_000);
    let large = Brand {
        logo: Some(file("image/png", &vec![0; MB])),
        ..brand()
    };
    let error = render(&brand_only, &Files::new(), &large, View::Page).unwrap_err();
    assert!(error.body["detail"].as_str().unwrap().contains("10 MB"));
}
