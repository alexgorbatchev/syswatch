//! How the phone app takes its hosts from the desktop app.
//!
//! - The desktop app has a [`Listener`] while people ask for one. It shows a code and
//!   announces itself on the local network,
//! - the phone finds it with a [`Finder`], or is told its address, and [`take`]s what is
//!   offered once it is told the code.
//!
//! The code makes a key both ends have and nobody between them: whoever listens learns
//! nothing, and whoever pretends to be either end has one guess for each try. After a few
//! wrong ones there is another code. The phone proves that it knows the code before it is
//! told anything. It offers the public half of the key it signs in to hosts with; no key
//! or password of the computer's ever leaves it.

mod find;
mod listen;
mod seal;
mod take;

use std::net::{IpAddr, SocketAddr, UdpSocket};

use serde::{Deserialize, Serialize};
use syswatch_core::remote::Route;

pub use find::{Announcement, Finder, Found};
pub use listen::{Event, Listener};
pub use take::{take, Problem};

/// Where a computer listens, unless something else does.
pub const PORT: u16 = 7227;
/// Digits of a code.
pub const DIGITS: usize = 6;

/// What a phone is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Phone {
    pub name: String,
    /// The public key it signs in with.
    pub key: String,
}

/// What a computer offers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Offer {
    /// What the computer is called.
    pub computer: String,
    pub routes: Vec<Route>,
    /// Hosts a phone cannot reach, and why.
    #[serde(default)]
    pub left_out: Vec<(String, String)>,
}

/// The address other devices on the network reach this one at. Nothing is sent.
pub fn own_address() -> Option<IpAddr> {
    let socket = UdpSocket::bind(("0.0.0.0", 0)).ok()?;
    // An address for documentation: only the way there is looked up.
    socket.connect(("192.0.2.1", 9)).ok()?;
    let address = socket.local_addr().ok()?.ip();
    Some(address).filter(|address| !address.is_unspecified())
}

/// An address as it is told to people, without the usual port.
pub fn told(address: SocketAddr) -> String {
    match (address.port(), address.ip()) {
        (PORT, ip) => ip.to_string(),
        _ => address.to_string(),
    }
}

/// Where what people typed leads: a name or an address, with a port or the usual one.
pub fn typed(text: &str) -> Option<(String, u16)> {
    let text = text.trim();
    let (host, port) = match text.strip_prefix('[') {
        Some(rest) => {
            let (host, rest) = rest.split_once(']')?;
            match rest {
                "" => (host, None),
                rest => (host, Some(rest.strip_prefix(':')?)),
            }
        }
        None => match text.split_once(':') {
            Some((host, port)) if !port.contains(':') => (host, Some(port)),
            // An address of many colons.
            _ => (text, None),
        },
    };
    let port = match port {
        Some(port) => port.parse().ok().filter(|port| *port > 0)?,
        None => PORT,
    };
    let plain = |c: char| c.is_alphanumeric() || ".-_:%".contains(c);
    (!host.is_empty() && host.chars().all(plain)).then(|| (host.to_owned(), port))
}

/// A new code.
fn code() -> String {
    let mut bytes = [0; 8];
    getrandom::fill(&mut bytes).expect("the system has random numbers");
    let most = 10u64.pow(DIGITS as u32);
    format!(
        "{:0width$}",
        u64::from_le_bytes(bytes) % most,
        width = DIGITS
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_are_told_and_typed_alike() {
        let usual: SocketAddr = "10.0.0.2:7227".parse().unwrap();
        assert_eq!(told(usual), "10.0.0.2");
        let other: SocketAddr = "10.0.0.2:9".parse().unwrap();
        assert_eq!(told(other), "10.0.0.2:9");
        for (text, host, port) in [
            (" 10.0.0.2 ", "10.0.0.2", PORT),
            ("10.0.0.2:9", "10.0.0.2", 9),
            ("laptop.local", "laptop.local", PORT),
            ("fe80::1", "fe80::1", PORT),
            ("[fe80::1]:9", "fe80::1", 9),
            ("[fe80::1]", "fe80::1", PORT),
        ] {
            assert_eq!(typed(text), Some((host.into(), port)), "{text}");
        }
        for wrong in ["", "a b", "a:b", "a:0", "[::1", "[::1]9", "a/b", ":9"] {
            assert_eq!(typed(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn codes_are_digits() {
        for _ in 0..100 {
            let code = code();
            assert!(code.len() == DIGITS && code.chars().all(|c| c.is_ascii_digit()));
        }
        assert_ne!((code(), code()), (code(), code()));
    }
}
