//! Writes small files with country data, in the format of MaxMind.
#![allow(dead_code)]

use std::net::{IpAddr, Ipv6Addr};

/// Where a branch of the tree ends.
#[derive(Clone, Copy)]
enum Branch {
    Nothing,
    Node(usize),
    Data(usize),
}

fn text(out: &mut Vec<u8>, s: &str) {
    assert!(s.len() < 29);
    out.push(0x40 | s.len() as u8);
    out.extend(s.as_bytes());
}

fn number(out: &mut Vec<u8>, name: &str, control: &[u8], bytes: &[u8]) {
    text(out, name);
    out.extend(control);
    out.extend(bytes);
}

/// Both branches of each node lead to the next one, so each level doubles the number of networks.
/// All of them belong to this country. Nodes that nothing uses make the file look as
/// if that many networks were usual for its size.
pub fn doubling(levels: usize, code: &str) -> Vec<u8> {
    let mut nodes: Vec<_> = (1..levels).map(|n| [Branch::Node(n); 2]).collect();
    let mut data = Vec::new();
    nodes.push([Branch::Data(record(&mut data, Some(code))); 2]);
    nodes.resize(levels + 100_000, [Branch::Nothing; 2]);
    file("Test", &nodes, &data)
}

/// Adds what is known about a network, and returns its place.
fn record(data: &mut Vec<u8>, code: Option<&str>) -> usize {
    let place = data.len();
    match code {
        Some(code) => {
            data.push(0xe1);
            text(data, "country");
            data.push(0xe1);
            text(data, "iso_code");
            text(data, code);
        }
        None => data.push(0xe0),
    }
    place
}

/// Each network belongs to a country; `None` for a record without one.
pub fn countries(kind: &str, networks: &[(&str, Option<&str>)]) -> Vec<u8> {
    let mut nodes = vec![[Branch::Nothing; 2]];
    let mut data = Vec::new();
    for (network, code) in networks {
        let (address, prefix) = network.split_once('/').unwrap();
        let prefix: usize = prefix.parse().unwrap();
        // IPv4 is the part of the tree behind 96 zeros.
        let (bits, prefix) = match address.parse().unwrap() {
            IpAddr::V4(a) => (u128::from(a.to_bits()), prefix + 96),
            IpAddr::V6(a) => (Ipv6Addr::to_bits(a), prefix),
        };
        let place = record(&mut data, *code);
        let mut node = 0;
        for depth in 0..prefix {
            let bit = (bits >> (127 - depth) & 1) as usize;
            if depth + 1 == prefix {
                nodes[node][bit] = Branch::Data(place);
            } else if let Branch::Node(next) = nodes[node][bit] {
                node = next;
            } else {
                nodes.push([Branch::Nothing; 2]);
                let next = nodes.len() - 1;
                nodes[node][bit] = Branch::Node(next);
                node = next;
            }
        }
    }
    file(kind, &nodes, &data)
}

fn file(kind: &str, nodes: &[[Branch; 2]], data: &[u8]) -> Vec<u8> {
    let count = nodes.len();
    let mut out = Vec::new();
    for branch in nodes.iter().flatten() {
        let value = match branch {
            Branch::Nothing => count,
            Branch::Node(n) => *n,
            Branch::Data(place) => count + 16 + place,
        };
        out.extend(&(value as u32).to_be_bytes()[1..]);
    }
    out.extend([0; 16]);
    out.extend(data);
    out.extend(b"\xab\xcd\xefMaxMind.com");
    out.push(0xe9);
    number(&mut out, "binary_format_major_version", &[0xa1], &[2]);
    number(&mut out, "binary_format_minor_version", &[0xa0], &[]);
    // 2026-12-01.
    let built = 1_796_083_200_u32.to_be_bytes();
    number(&mut out, "build_epoch", &[0x04, 0x02], &built);
    text(&mut out, "database_type");
    text(&mut out, kind);
    text(&mut out, "description");
    out.push(0xe0);
    number(&mut out, "ip_version", &[0xa1], &[6]);
    number(&mut out, "languages", &[0x00, 0x04], &[]);
    let count = (count as u32).to_be_bytes();
    number(&mut out, "node_count", &[0xc4], &count);
    number(&mut out, "record_size", &[0xa1], &[24]);
    out
}
