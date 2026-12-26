//! From where people may open the pages.

use std::net::IpAddr;

use siphon_protocol::visitors::{Network, NetworkError, Ranges};

fn ip(text: &str) -> IpAddr {
    text.parse().unwrap()
}

fn ranges(networks: &[&str]) -> Ranges {
    Ranges::new(networks.iter().map(|n| n.parse().unwrap()))
}

#[test]
fn networks_are_read_as_people_type_them() {
    for (typed, stored) in [
        ("192.0.2.0/24", "192.0.2.0/24"),
        ("10.1.2.3/8", "10.0.0.0/8"),
        (" 192.0.2.7 ", "192.0.2.7"),
        ("192.0.2.7/32", "192.0.2.7"),
        ("2001:DB8::1/32", "2001:db8::/32"),
        ("2001:db8::1", "2001:db8::1"),
        ("2001:db8::1/128", "2001:db8::1"),
        ("::ffff:192.0.2.1", "192.0.2.1"),
        ("::ffff:192.0.2.1/120", "192.0.2.0/24"),
        ("128.0.0.0/1", "128.0.0.0/1"),
    ] {
        let network: Network = typed.parse().unwrap();
        assert_eq!(network.to_string(), stored, "{typed}");
        assert_eq!(stored.parse(), Ok(network));
    }
}

#[test]
fn what_is_no_network_is_refused() {
    for (typed, error) in [
        ("", NetworkError::Unreadable),
        ("acme.com", NetworkError::Unreadable),
        ("192.0.2", NetworkError::Unreadable),
        ("192.0.2.0/", NetworkError::Unreadable),
        ("192.0.2.0/+8", NetworkError::Unreadable),
        ("192.0.2.0/33", NetworkError::Unreadable),
        ("192.0.2.0/255.255.255.0", NetworkError::Unreadable),
        ("192.0.2.0-192.0.2.9", NetworkError::Unreadable),
        ("2001:db8::/129", NetworkError::Unreadable),
        ("fe80::1%eth0", NetworkError::Unreadable),
        ("::ffff:192.0.2.1/64", NetworkError::Unreadable),
        ("0.0.0.0/0", NetworkError::Everybody),
        ("192.0.2.1/0", NetworkError::Everybody),
        ("::/0", NetworkError::Everybody),
        ("::ffff:0.0.0.0/96", NetworkError::Everybody),
    ] {
        assert_eq!(typed.parse::<Network>(), Err(error), "{typed}");
    }
}

#[test]
fn addresses_are_found_up_to_the_borders() {
    let r = ranges(&["192.0.2.0/24", "10.0.0.0/8", "2001:db8::/32", "203.0.113.9"]);
    for inside in [
        "192.0.2.0",
        "192.0.2.255",
        "10.0.0.0",
        "10.255.255.255",
        "203.0.113.9",
        "::ffff:192.0.2.1",
        "2001:db8::",
        "2001:db8:ffff:ffff:ffff:ffff:ffff:ffff",
    ] {
        assert!(r.contains(ip(inside)), "{inside}");
    }
    for outside in [
        "192.0.1.255",
        "192.0.3.0",
        "9.255.255.255",
        "11.0.0.0",
        "203.0.113.8",
        "203.0.113.10",
        "0.0.0.0",
        "255.255.255.255",
        "2001:db7:ffff:ffff:ffff:ffff:ffff:ffff",
        "2001:db9::",
        // The same number as 10.0.0.1, but of the other kind.
        "::10.0.0.1",
    ] {
        assert!(!r.contains(ip(outside)), "{outside}");
    }
    assert!(!ranges(&[]).contains(ip("192.0.2.1")));
    let ends = ranges(&["255.255.255.255", "ffff::/16"]);
    assert!(ends.contains(ip("255.255.255.255")));
    assert!(ends.contains(ip("ffff:ffff:ffff:ffff:ffff:ffff:ffff:ffff")));
}

#[test]
fn equal_rules_are_equal_files() {
    let one = ranges(&["10.0.0.0/9", "192.0.2.0/24", "10.128.0.0/9", "10.1.0.0/16"]);
    let two = ranges(&["192.0.2.0/24", "192.0.2.77", "10.0.0.0/8"]);
    assert_eq!(one, two);
    assert_eq!(one.to_bytes(), two.to_bytes());
    let all = ranges(&["0.0.0.0/1", "128.0.0.0/1", "::/1", "8000::/1"]);
    for file in [one, all, ranges(&[]), ranges(&["2001:db8::1", "192.0.2.1"])] {
        assert_eq!(Ranges::from_bytes(&file.to_bytes()), Some(file));
    }
}

#[test]
fn lists_are_joined() {
    let one = ranges(&["10.0.0.0/9", "2001:db8::/32"]);
    let two = ranges(&["10.128.0.0/9", "192.0.2.0/24"]);
    let both = ranges(&["10.0.0.0/8", "192.0.2.0/24", "2001:db8::/32"]);
    assert_eq!(Ranges::join([&one, &two]), both);
    assert_eq!(Ranges::join([]), Ranges::default());
}

#[test]
fn damaged_files_are_refused() {
    let good = ranges(&["192.0.2.0/24", "10.0.0.0/8", "2001:db8::/32"]).to_bytes();
    for length in 0..good.len() {
        assert_eq!(Ranges::from_bytes(&good[..length]), None, "{length}");
    }
    let mut longer = good.clone();
    longer.push(0);
    assert_eq!(Ranges::from_bytes(&longer), None);
    let mut other_version = good.clone();
    other_version[0] ^= 1;
    assert_eq!(Ranges::from_bytes(&other_version), None);
    // Out of order: somebody would not be found.
    let mut swapped = good.clone();
    let from = good.windows(4).position(|w| w == [10, 0, 0, 0]).unwrap();
    swapped[from..from + 8].copy_from_slice(&good[from + 8..from + 16]);
    swapped[from + 8..from + 16].copy_from_slice(&good[from..from + 8]);
    assert_eq!(Ranges::from_bytes(&swapped), None);
    assert_eq!(Ranges::from_bytes(b"<h1>Hello</h1>"), None);
}
