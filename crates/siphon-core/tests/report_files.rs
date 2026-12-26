//! Files that somebody made to do harm, or that are just damaged: they are refused with a reason,
//! quickly and with little memory. This stays the only test in this file: it watches the memory of
//! the whole process, and tests run at the same time.

use std::io::{Cursor, Write};
use std::time::{Duration, Instant};

use base64::Engine;
use siphon_core::reports::files::{self, Contents, File};
use siphon_core::reports::recognise::Known;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

const MEGABYTE: usize = 1024 * 1024;

fn file(name: &str, data: Vec<u8>) -> File {
    File {
        name: name.into(),
        data,
    }
}

fn zipped(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in files {
        zip.start_file(*name, SimpleFileOptions::default()).unwrap();
        zip.write_all(data).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// The same file so many times, without packing it each time.
fn many(count: usize, name: &str, data: &[u8]) -> Vec<u8> {
    let one = zipped(&[("one", data)]);
    let mut one = zip::ZipArchive::new(Cursor::new(one)).unwrap();
    let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
    for n in 0..count {
        let file = one.by_index_raw(0).unwrap();
        zip.raw_copy_file_rename(file, format!("{n} {name}"))
            .unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn number(name: &str) -> usize {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let line = status.lines().find(|l| l.starts_with(name)).unwrap();
    line.split_whitespace()
        .nth(1)
        .unwrap()
        .parse::<usize>()
        .unwrap()
        * 1024
}

/// Reads them within the limits of time and memory, the files themselves included.
fn read(what: &str, files: Vec<File>) -> Contents {
    let given: usize = files.iter().map(|f| f.data.len()).sum();
    // From here on the most that was used at once is counted anew.
    std::fs::write("/proc/self/clear_refs", "5").unwrap();
    let (before, begun) = (number("VmRSS"), Instant::now());
    let contents = files::read(&Known::default(), chrono_tz::Europe::Warsaw, files);
    let used = (number("VmHWM") + given).saturating_sub(before);
    let took = begun.elapsed();
    println!("{what}: {} MB, {took:?}", used / MEGABYTE);
    assert!(used < 200 * MEGABYTE, "{what}: {} MB", used / MEGABYTE);
    assert!(took < Duration::from_secs(20), "{what}: {took:?}");
    assert!(contents.emails.iter().all(|e| e.found.people.is_empty()));
    contents
}

fn why(contents: &Contents) -> &str {
    &contents.refused.first().expect("nothing was refused").why
}

const EMAIL: &str = "From: Jan <jan@acme.com>\r\nTo: it@acme.com\r\nSubject: Lunch\r\n\
     Date: Tue, 3 Nov 2026 09:14:00 +0100\r\nMIME-Version: 1.0\r\n";

/// An email in an email in an email.
fn nested(deep: usize, encoded: bool) -> Vec<u8> {
    let mut inner = format!("{EMAIL}Content-Type: text/plain\r\n\r\nAt twelve?\r\n");
    for _ in 0..deep {
        let (encoding, content) = match encoded {
            true => {
                let text = base64::engine::general_purpose::STANDARD.encode(&inner);
                let lines = text.as_bytes().chunks(76);
                let lines = lines.map(|l| std::str::from_utf8(l).unwrap());
                ("base64", lines.collect::<Vec<_>>().join("\r\n"))
            }
            false => ("8bit", inner),
        };
        inner = format!(
            "{EMAIL}Content-Type: message/rfc822\r\nContent-Transfer-Encoding: {encoding}\r\n\
             \r\n{content}\r\n"
        );
    }
    inner.into_bytes()
}

#[test]
fn files_that_do_harm_are_refused() {
    let inner = zipped(&[("a.eml", EMAIL.as_bytes())]);
    let c = read(
        "a ZIP in a ZIP",
        vec![file("all.zip", zipped(&[("inner.zip", &inner)]))],
    );
    assert_eq!(c.refused[0].file, "all.zip: inner.zip");
    assert!(why(&c).contains("ZIP"), "{}", why(&c));

    let c = read(
        "10,000 files",
        vec![file("all.zip", many(10_000, "a.eml", EMAIL.as_bytes()))],
    );
    assert!(why(&c).contains("10000 files"), "{}", why(&c));
    assert!(c.emails.is_empty());

    // Six gigabytes of nothing.
    let c = read(
        "gigabytes",
        vec![file("all.zip", many(20, "a.eml", &vec![0; 300 * MEGABYTE]))],
    );
    assert!(why(&c).contains("25 MB"), "{}", why(&c));
    assert!(c.emails.is_empty());
    let c = read(
        "many large ones",
        vec![file("all.zip", many(30, "a.eml", &vec![0; 26 * MEGABYTE]))],
    );
    let last = c.refused.last().unwrap();
    assert!(last.why.contains("500 MB"), "{}", last.why);

    for (what, encoded) in [("50 deep", false), ("50 deep, encoded", true)] {
        // Encoding makes it a third larger each time.
        let deep = if encoded { 32 } else { 50 };
        let c = read(what, vec![file("a.eml", nested(deep, encoded))]);
        assert_eq!(c.emails.len(), 1, "{what}");
    }
    let deep = nested(50_000, false);
    read("50,000 deep", vec![file("a.eml", deep)]);

    // Millions of tiny parts.
    let mut parts = format!("{EMAIL}Content-Type: multipart/mixed; boundary=b\r\n\r\n");
    while parts.len() < 24 * MEGABYTE {
        parts.push_str("--b\n\n");
    }
    let c = read("tiny parts", vec![file("a.eml", parts.into_bytes())]);
    assert_eq!(c.emails.len(), 1);

    // All of it could be a part of a link.
    let mut long = format!("{EMAIL}\r\n").into_bytes();
    long.resize(24 * MEGABYTE, b'a');
    read("only letters", vec![file("a.eml", long)]);

    // Emails of Outlook, damaged in all places one after the other.
    let mut outlook = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
    for n in 0..40 {
        let name = format!("/__substg1.0_{n:04X}001F");
        let mut stream = outlook.create_stream(name).unwrap();
        stream.write_all(&vec![b'a'; 100 * n]).unwrap();
    }
    outlook.flush().unwrap();
    let good = outlook.into_inner().into_inner();
    let damaged = (0..400).map(|n| {
        let mut data = good.clone();
        let place = n * data.len() / 400;
        data[place] ^= 0xff;
        data[(place * 7 + 48) % 512] = n.to_le_bytes()[0];
        data.truncate(good.len() - (n % 5) * 300);
        file(&format!("{n}.msg"), data)
    });
    read("damaged", damaged.collect());

    let c = read(
        "others",
        vec![
            file("empty.eml", Vec::new()),
            file("empty.zip", zipped(&[])),
            file("half.zip", inner[..inner.len() / 2].to_vec()),
            file("photo.jpg", vec![0xff, 0xd8, 0xff, 0xe0, 1, 2, 3]),
            file("list.xlsx", zipped(&[("[Content_Types].xml", b"<Types/>")])),
        ],
    );
    let whys: Vec<&str> = c.refused.iter().map(|r| r.why.as_str()).collect();
    assert_eq!(whys.len(), 5, "{whys:?}");
    assert!(whys[4].contains("CSV"), "{whys:?}");
}
