//! Lists of people as Excel and others write them.

use siphon_core::people::table::{self, Part, Read, Table};

const POLISH: &str = "E-mail;Imię;Nazwisko;Dział;Stanowisko;Biuro Główne\r\n \
    Jan.Nowak@Acme.PL ;Jan;Nowak;Księgowość;Główny księgowy;Łódź\r\n";

fn read(data: &[u8]) -> Table {
    table::read_csv(data).unwrap()
}

fn people(data: &[u8]) -> Read {
    let table = read(data);
    table.people(&table.guess()).unwrap()
}

fn refused(data: &[u8]) -> Vec<(u64, String)> {
    let read = people(data);
    read.refused
        .into_iter()
        .map(|r| (r.line, r.reason))
        .collect()
}

fn problem(data: &[u8]) -> String {
    table::read_csv(data).unwrap_err()
}

fn assert_is_jan(data: &[u8]) {
    let read = people(data);
    assert!(read.refused.is_empty());
    let [jan] = &read.people[..] else {
        panic!("{} people", read.people.len());
    };
    assert_eq!(jan.email, "Jan.Nowak@acme.pl");
    let names = [
        &jan.first_name,
        &jan.last_name,
        &jan.department,
        &jan.position,
    ];
    assert_eq!(names, ["Jan", "Nowak", "Księgowość", "Główny księgowy"]);
    let extra: Vec<_> = jan.extra.iter().collect();
    assert_eq!(extra, [(&"biuro_główne".to_string(), &"Łódź".to_string())]);
}

#[test]
fn files_from_excel_are_read_in_every_encoding() {
    let (windows, _, lost) = encoding_rs::WINDOWS_1250.encode(POLISH);
    assert!(!lost);
    assert_is_jan(&windows);
    assert_is_jan(POLISH.as_bytes());
    assert_is_jan(format!("\u{feff}{POLISH}").as_bytes());
    let tabs = POLISH.replace(';', "\t");
    let mut utf16 = vec![0xff, 0xfe];
    utf16.extend(tabs.encode_utf16().flat_map(u16::to_le_bytes));
    assert_is_jan(&utf16);
    let mut utf16 = vec![0xfe, 0xff];
    utf16.extend(tabs.encode_utf16().flat_map(u16::to_be_bytes));
    assert_is_jan(&utf16);
    assert_is_jan(POLISH.replace(';', ",").as_bytes());
    assert_is_jan(format!("sep=;\r\n{POLISH}").as_bytes());
    assert_is_jan(POLISH.replace("\r\n", "\n").as_bytes());
}

#[test]
fn columns_are_recognised_in_english_and_polish() {
    use Part::*;
    for (headers, expected) in [
        (
            "email,first name,last name,department,position",
            vec![Email, FirstName, LastName, Department, Position],
        ),
        (
            "Nazwisko;Imię;Adres e-mail;Dział;Stanowisko",
            vec![LastName, FirstName, Email, Department, Position],
        ),
        (
            // Of the user export of Microsoft 365.
            "User principal name,Mail,givenName,Surname,Job title,Office,",
            vec![Extra, Email, FirstName, LastName, Position, Extra, Ignore],
        ),
        (
            "E-MAIL,Given_Name,Lastname,Email",
            vec![Email, FirstName, LastName, Extra],
        ),
    ] {
        let table = read(format!("{headers}\n").as_bytes());
        assert_eq!(table.guess(), expected, "{headers}");
    }
}

#[test]
fn a_file_without_headers_is_read_too() {
    let table = read(b"anna@acme.com,Anna\njan@acme.com,Jan\n");
    assert_eq!(table.headers, ["Column 1", "Column 2"]);
    assert_eq!(table.guess(), [Part::Email, Part::Extra]);
    assert_eq!(table.rows.len(), 2);
    let only = people(b"anna@acme.com\n\njan@acme.com");
    let all: Vec<_> = only.people.iter().map(|p| p.email.as_str()).collect();
    assert_eq!(all, ["anna@acme.com", "jan@acme.com"]);
}

#[test]
fn quotes_hold_separators_and_line_breaks_together() {
    let file = "email,position\n\"a@acme.com\",\"Head,\nIT \"\"East\"\"\"\nwrong,x\n";
    let read = people(file.as_bytes());
    assert_eq!(read.people[0].position, "Head, IT \"East\"");
    // The line where it is in the file, not its number among the people.
    assert_eq!(read.refused[0].line, 4);
}

#[test]
fn every_refused_row_says_where_and_why() {
    let long = "x".repeat(201);
    let file = format!(
        "email,first name\n,Anna\nno-address,Anna\nanna@acme,Anna\n\nanna@acme.com,Anna\n\
         ANNA@ACME.COM ,Anna\nb@acme.com,{long}\nc@acme.com,C,more\n\"a b@acme.com\",A\n,\n\
         d@acme.com,D\u{1}\ne@acme.com\n"
    );
    let found = refused(file.as_bytes());
    let expected = [
        (2, "There is no address."),
        (3, "“no-address” is not an email address."),
        (4, "“anna@acme” is not an email address."),
        (7, "This address is already in line 6."),
        (8, "“first name” has more than 200 characters."),
        (9, "This line has more columns than the first one."),
        (10, "“a b@acme.com” is not an email address."),
        (12, "“first name” has a character that cannot be shown."),
    ];
    let expected: Vec<_> = expected.iter().map(|(n, r)| (*n, r.to_string())).collect();
    assert_eq!(found, expected);
    let good: Vec<_> = people(file.as_bytes()).people;
    let good: Vec<_> = good.iter().map(|p| p.email.as_str()).collect();
    assert_eq!(good, ["anna@acme.com", "e@acme.com"]);
}

#[test]
fn what_is_no_list_is_refused_with_a_way_out() {
    assert_eq!(problem(b""), "This file is empty.");
    assert_eq!(problem(b"\xef\xbb\xbf\r\n"), "This file is empty.");
    let excel = problem(b"PK\x03\x04 and so on");
    assert!(excel.contains("Save it as CSV"), "{excel}");
    let old_excel = problem(b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1");
    assert!(old_excel.contains("Save it as CSV"), "{old_excel}");
    let binary = problem(b"a\0b\0c");
    assert!(binary.contains("not a text file"), "{binary}");
    let many = "a@acme.com\n".repeat(table::ROWS_MAX + 1);
    assert!(problem(many.as_bytes()).contains("50,000"));
    let wide = vec!["x"; table::COLUMNS_MAX + 1].join(",");
    assert!(problem(wide.as_bytes()).contains("50 columns"));
}

#[test]
fn the_choice_of_columns_must_make_sense() {
    let table = read(b"a,b,B!,\nx@acme.com,1,2,3\n");
    let wrong = |columns: &[Part]| table.people(columns).unwrap_err();
    use Part::*;
    assert!(wrong(&[Email]).contains("4 columns"));
    assert!(wrong(&[Extra, Extra, Extra, Ignore]).contains("email address"));
    assert!(wrong(&[Email, Department, Department, Ignore]).contains("only one column"));
    // Names of columns are names of placeholders, so no two are the same.
    let read = table.people(&[Email, Extra, Extra, Extra]).unwrap();
    let extra = &read.people[0].extra;
    let extra: Vec<_> = extra
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    assert_eq!(extra, [("b", "1"), ("b_2", "2"), ("column_4", "3")]);
}

#[test]
fn a_quotation_mark_does_not_swallow_the_people_after_it() {
    let after = "c@x.pl;C;IT\nd@x.pl;D;HR\n";
    for (file, line) in [
        (
            format!("email;first name;department\na@x.pl;A;IT\nb@x.pl;B;\"new\n{after}"),
            3,
        ),
        (
            format!(
                "email;first name;department\r\nb@x.pl;B;\"\r\n{}",
                after.replace('\n', "\r\n")
            ),
            2,
        ),
        // The next one far below closes it again.
        (
            format!("email;first name;department\nb@x.pl;B;\"new\n{after}e@x.pl;E;\"IT\"\n"),
            2,
        ),
        ("email\na@x.pl\n\"b@x.pl\nc@x.pl\n".into(), 3),
    ] {
        let text = problem(file.as_bytes());
        assert!(
            text.starts_with(&format!("Line {line} has a quotation mark")),
            "{file}: {text}"
        );
    }
    // Properly closed ones are fine, at the end of a file, too.
    for file in [
        "email;notes\na@x.pl;\"One\ntwo; three\"",
        "email;notes\na@x.pl;\"One \"\"two\"\"\"",
        "email;notes\na@x.pl;5\" screen\nb@x.pl;\"\"\n",
        "email;notes\na@x.pl;\"Ask\nboss@x.pl\"\n",
    ] {
        assert!(table::read_csv(file.as_bytes()).is_ok(), "{file}");
    }
}
