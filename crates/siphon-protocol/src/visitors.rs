//! From where people may open the pages: networks as people write them, and the list of address
//! ranges that an agent gets.

use std::fmt;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::str::FromStr;

/// One address or all that begin with the same bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Network {
    /// The first one.
    address: IpAddr,
    /// How many bits are the same.
    prefix: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum NetworkError {
    #[error("This is not a network. Enter one such as 192.0.2.0/24, or one address")]
    Unreadable,
    #[error("This means everybody. Leave the list empty instead")]
    Everybody,
}

/// How many bits an address has.
fn bits(address: IpAddr) -> u8 {
    if address.is_ipv4() { 32 } else { 128 }
}

impl Network {
    /// `None` when an address has not that many bits. The other bits do not matter.
    pub fn new(address: IpAddr, prefix: u8) -> Option<Self> {
        let left = u32::from(bits(address).checked_sub(prefix)?);
        let address = match address {
            IpAddr::V4(a) => {
                let mask = u32::MAX.checked_shl(left).unwrap_or(0);
                Ipv4Addr::from_bits(a.to_bits() & mask).into()
            }
            IpAddr::V6(a) => {
                let mask = u128::MAX.checked_shl(left).unwrap_or(0);
                Ipv6Addr::from_bits(a.to_bits() & mask).into()
            }
        };
        Some(Self { address, prefix })
    }
}

impl FromStr for Network {
    type Err = NetworkError;

    fn from_str(typed: &str) -> Result<Self, NetworkError> {
        let unreadable = NetworkError::Unreadable;
        let (address, prefix) = match typed.trim().split_once('/') {
            Some((address, prefix)) => (address, Some(prefix)),
            None => (typed.trim(), None),
        };
        let address: IpAddr = address.parse().map_err(|_| unreadable)?;
        let prefix = match prefix {
            Some(p) if p.bytes().all(|b| b.is_ascii_digit()) => {
                p.parse().map_err(|_| unreadable)?
            }
            Some(_) => return Err(unreadable),
            None => bits(address),
        };
        // An IPv4 address can be written as an IPv6 address, with 96 bits before it.
        let short = address.to_canonical();
        let prefix = match bits(address) - bits(short) {
            0 => prefix,
            before => prefix.checked_sub(before).ok_or(unreadable)?,
        };
        let network = Self::new(short, prefix).ok_or(unreadable)?;
        if prefix == 0 {
            return Err(NetworkError::Everybody);
        }
        Ok(network)
    }
}

impl fmt::Display for Network {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.address)?;
        if self.prefix < bits(self.address) {
            write!(f, "/{}", self.prefix)?;
        }
        Ok(())
    }
}

/// Addresses as numbers, the first and the last one of each range. Sorted, with gaps between
/// them, so equal rules are equal lists.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ranges {
    v4: Vec<(u32, u32)>,
    v6: Vec<(u128, u128)>,
}

/// What a file of ranges begins with; the last byte is the version of the form.
const MARK: [u8; 4] = *b"VIS\x01";

/// Puts ranges in order and joins those that touch each other; `next` is the number after one.
fn joined<N: Copy + Ord>(mut ranges: Vec<(N, N)>, next: impl Fn(N) -> Option<N>) -> Vec<(N, N)> {
    ranges.sort_unstable();
    let mut out: Vec<(N, N)> = Vec::new();
    for (first, last) in ranges {
        match out.last_mut() {
            Some(before) if next(before.1).is_none_or(|n| first <= n) => {
                before.1 = before.1.max(last);
            }
            _ => out.push((first, last)),
        }
    }
    out.shrink_to_fit();
    out
}

fn is_in<N: Copy + Ord>(ranges: &[(N, N)], number: N) -> bool {
    let after = ranges.partition_point(|(first, _)| *first <= number);
    after > 0 && number <= ranges[after - 1].1
}

/// Whether the ranges are as [`joined`] leaves them.
fn in_order<N: Copy + Ord>(ranges: &[(N, N)], next: impl Fn(N) -> Option<N>) -> bool {
    let gap = |w: &[(N, N)]| next(w[0].1).is_some_and(|n| n < w[1].0);
    ranges.iter().all(|(first, last)| first <= last) && ranges.windows(2).all(gap)
}

/// Takes the next bytes of a file.
fn take<const N: usize>(rest: &mut &[u8]) -> Option<[u8; N]> {
    let (taken, left) = rest.split_first_chunk::<N>()?;
    *rest = left;
    Some(*taken)
}

impl Ranges {
    pub fn new(networks: impl IntoIterator<Item = Network>) -> Self {
        let (mut v4, mut v6) = (Vec::new(), Vec::new());
        for Network { address, prefix } in networks {
            match address {
                IpAddr::V4(a) => {
                    let rest = u32::MAX.checked_shr(prefix.into()).unwrap_or(0);
                    v4.push((a.to_bits(), a.to_bits() | rest));
                }
                IpAddr::V6(a) => {
                    let rest = u128::MAX.checked_shr(prefix.into()).unwrap_or(0);
                    v6.push((a.to_bits(), a.to_bits() | rest));
                }
            }
        }
        Self {
            v4: joined(v4, |n| n.checked_add(1)),
            v6: joined(v6, |n| n.checked_add(1)),
        }
    }

    /// Everybody who is in one of them.
    pub fn join<'a>(all: impl IntoIterator<Item = &'a Ranges>) -> Self {
        let (mut v4, mut v6) = (Vec::new(), Vec::new());
        for ranges in all {
            v4.extend_from_slice(&ranges.v4);
            v6.extend_from_slice(&ranges.v6);
        }
        Self {
            v4: joined(v4, |n| n.checked_add(1)),
            v6: joined(v6, |n| n.checked_add(1)),
        }
    }

    pub fn contains(&self, address: IpAddr) -> bool {
        match address.to_canonical() {
            IpAddr::V4(a) => is_in(&self.v4, a.to_bits()),
            IpAddr::V6(a) => is_in(&self.v6, a.to_bits()),
        }
    }

    /// The mark, how many ranges there are of each kind, and the ranges.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(20 + self.v4.len() * 8 + self.v6.len() * 32);
        out.extend(MARK);
        out.extend((self.v4.len() as u64).to_be_bytes());
        out.extend((self.v6.len() as u64).to_be_bytes());
        for (first, last) in &self.v4 {
            out.extend(first.to_be_bytes());
            out.extend(last.to_be_bytes());
        }
        for (first, last) in &self.v6 {
            out.extend(first.to_be_bytes());
            out.extend(last.to_be_bytes());
        }
        out
    }

    /// `None` when the file is damaged or of another version.
    pub fn from_bytes(mut file: &[u8]) -> Option<Self> {
        let rest = &mut file;
        if take(rest)? != MARK {
            return None;
        }
        let v4 = usize::try_from(u64::from_be_bytes(take(rest)?)).ok()?;
        let v6 = usize::try_from(u64::from_be_bytes(take(rest)?)).ok()?;
        if v4.checked_mul(8)?.checked_add(v6.checked_mul(32)?)? != rest.len() {
            return None;
        }
        let v4: Option<Vec<_>> = (0..v4)
            .map(|_| {
                let first = u32::from_be_bytes(take(rest)?);
                Some((first, u32::from_be_bytes(take(rest)?)))
            })
            .collect();
        let v6: Option<Vec<_>> = (0..v6)
            .map(|_| {
                let first = u128::from_be_bytes(take(rest)?);
                Some((first, u128::from_be_bytes(take(rest)?)))
            })
            .collect();
        let read = Self { v4: v4?, v6: v6? };
        let sound =
            in_order(&read.v4, |n| n.checked_add(1)) && in_order(&read.v6, |n| n.checked_add(1));
        sound.then_some(read)
    }
}
