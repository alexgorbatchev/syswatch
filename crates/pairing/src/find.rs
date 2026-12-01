//! Computers on the local network.

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::time::Duration;

use async_channel::Receiver;
use mdns_sd::{ResolvedService, ServiceDaemon, ServiceEvent, ServiceInfo};

const SERVICE: &str = "_syswatch._tcp.local.";
/// What a computer is called, as it is told to people.
const NAME: &str = "name";
/// How long a finder that nobody has any more looks on.
const REST: Duration = Duration::from_millis(500);

/// A computer that can be paired with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub name: String,
    pub host: String,
    pub port: u16,
}

/// Tells devices on the network of a computer, until dropped.
pub struct Announcement {
    daemon: ServiceDaemon,
}

impl Announcement {
    /// `None` where the network does not allow it.
    pub fn new(computer: &str, port: u16) -> Option<Self> {
        let daemon = ServiceDaemon::new().ok()?;
        let label = label(computer);
        // Told with the name, so that it need not be one the network allows.
        let info = ServiceInfo::new(
            SERVICE,
            &format!("{label}-{port}"),
            &format!("{label}-syswatch.local."),
            (),
            port,
            &[(NAME, computer)][..],
        );
        daemon.register(info.ok()?.enable_addr_auto()).ok()?;
        Some(Self { daemon })
    }
}

impl Drop for Announcement {
    fn drop(&mut self) {
        // Those who were told are told that it is gone.
        let _ = self.daemon.shutdown();
    }
}

/// `computer` as a network name.
fn label(computer: &str) -> String {
    let plain = |c: char| match c.is_ascii_alphanumeric() {
        true => c,
        false => '-',
    };
    let label: String = computer.chars().map(plain).take(40).collect();
    match label.trim_matches('-') {
        "" => "computer".into(),
        label => label.into(),
    }
}

/// Finds computers until dropped.
pub struct Finder {
    found: Receiver<Vec<Found>>,
    daemon: ServiceDaemon,
}

impl Finder {
    /// `None` where the network does not allow it.
    pub fn new() -> Option<Self> {
        let daemon = ServiceDaemon::new().ok()?;
        let events = daemon.browse(SERVICE).ok()?;
        // The newest list replaces one nobody has read yet.
        let (tx, found) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let mut known = BTreeMap::new();
            while !tx.is_closed() {
                match events.recv_timeout(REST) {
                    Ok(event) if take(&event, &mut known) => {
                        let all = known.values().cloned().collect();
                        if tx.force_send(all).is_err() {
                            return;
                        }
                    }
                    Ok(_) => {}
                    Err(_) if events.is_disconnected() => return,
                    Err(_) => {}
                }
            }
        });
        Some(Self { found, daemon })
    }

    /// All there are, whenever that changes.
    pub fn found(&self) -> Receiver<Vec<Found>> {
        self.found.clone()
    }
}

impl Drop for Finder {
    fn drop(&mut self) {
        let _ = self.daemon.shutdown();
    }
}

/// Returns whether there are others now.
fn take(event: &ServiceEvent, known: &mut BTreeMap<String, Found>) -> bool {
    match event {
        ServiceEvent::ServiceResolved(service) => {
            let Some(found) = resolved(service) else {
                return false;
            };
            let name = service.get_fullname().to_owned();
            known.insert(name, found.clone()) != Some(found)
        }
        ServiceEvent::ServiceRemoved(_, name) => known.remove(name).is_some(),
        _ => false,
    }
}

fn resolved(service: &ResolvedService) -> Option<Found> {
    let name = service.get_property_val_str(NAME)?;
    // The order is the same whenever it is told.
    let mut addresses: Vec<_> = service.get_addresses_v4().into_iter().collect();
    addresses.sort_by_key(|address| (!address.is_private(), *address));
    let host = IpAddr::from(*addresses.first()?).to_string();
    Some(Found {
        // It is another device's.
        name: name.chars().filter(|c| !c.is_control()).take(60).collect(),
        host,
        port: service.get_port(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn service(name: &str, addresses: &str) -> ServiceEvent {
        let properties = [(NAME, name)];
        let info = ServiceInfo::new(
            SERVICE,
            "desk",
            "desk.local.",
            addresses,
            9,
            &properties[..],
        );
        ServiceEvent::ServiceResolved(Box::new(info.unwrap().as_resolved_service()))
    }

    #[test]
    fn computers_come_and_go() {
        let mut known = BTreeMap::new();
        assert!(take(
            &service("Al's\u{1b} desk", "203.0.113.5,10.0.0.2"),
            &mut known
        ));
        let found: Vec<_> = known.values().cloned().collect();
        let expected = Found {
            name: "Al's desk".into(),
            host: "10.0.0.2".into(),
            port: 9,
        };
        assert_eq!(found, [expected]);
        assert!(!take(
            &service("Al's\u{1b} desk", "203.0.113.5,10.0.0.2"),
            &mut known
        ));
        assert!(
            take(&service("Al's desk", "10.0.0.3"), &mut known),
            "it moved"
        );
        assert!(!take(&service("no address", ""), &mut known));
        let fullname = known.keys().next().unwrap().clone();
        let gone = |name: &str| ServiceEvent::ServiceRemoved(SERVICE.into(), name.into());
        assert!(!take(&gone("other"), &mut known));
        assert!(take(&gone(&fullname), &mut known));
        assert!(known.is_empty());
        assert!(!take(
            &ServiceEvent::SearchStarted(SERVICE.into()),
            &mut known
        ));
    }

    #[test]
    fn names_are_made_fit_for_a_network() {
        assert_eq!(label("Al's MacBook"), "Al-s-MacBook");
        assert_eq!(label("日本"), "computer");
        assert_eq!(label(&"x".repeat(99)).len(), 40);
    }

    #[test]
    fn what_is_announced_here_is_found_here() {
        // Where there is no network, there is nothing to find.
        let Some(finder) = Finder::new() else { return };
        let name = format!("Test {}", std::process::id());
        let Some(announcement) = Announcement::new(&name, 4321) else {
            return;
        };
        let found = finder.found();
        let until = std::time::Instant::now() + Duration::from_secs(5);
        while std::time::Instant::now() < until {
            match found.try_recv() {
                Ok(all) => {
                    if let Some(own) = all.iter().find(|one| one.name == name) {
                        assert_eq!(own.port, 4321);
                        break;
                    }
                }
                Err(_) => std::thread::sleep(Duration::from_millis(20)),
            }
        }
        drop(announcement);
    }
}
