//! The hosts, and the connections to them.

use std::time::Duration;

use gpui::{App, AppContext as _, Context, Entity, EventEmitter, Task};
use syswatch_core::config::HistorySettings;
use syswatch_core::remote::{Route, Status};
use syswatch_gui::monitor::Monitor;
use syswatch_gui::window::ending;
use syswatch_pairing::Offer;

use crate::ssh::Ssh;
use crate::store::{Saved, Store};

/// How long after each failure a host is tried again, by itself. Its key may be added
/// meanwhile, or the network come back.
const AGAIN: [u64; 6] = [3, 5, 10, 20, 30, 60];

/// A host and what it measures.
pub struct Machine {
    pub saved: Saved,
    pub monitor: Entity<Monitor>,
    /// How often it failed since it was live.
    failed: usize,
    /// People left it.
    left: bool,
    again: Option<Task<()>>,
}

impl Machine {
    pub fn name(&self) -> &str {
        self.saved.name()
    }
}

/// What people are told once.
pub struct Notice(pub String);

pub struct Hosts {
    store: Store,
    ssh: Ssh,
    machines: Vec<Machine>,
    /// The app is on screen.
    awake: bool,
}

impl EventEmitter<Notice> for Hosts {}

impl Hosts {
    pub fn new(store: Store, ssh: Ssh, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            store,
            ssh,
            machines: Vec::new(),
            awake: true,
        };
        this.follow(cx);
        this
    }

    pub fn store(&self) -> &Store {
        &self.store
    }

    pub fn machines(&self) -> &[Machine] {
        &self.machines
    }

    pub fn get(&self, name: &str) -> Option<&Machine> {
        self.machines.iter().find(|machine| machine.name() == name)
    }

    /// Have a machine for each host that is kept, as it was where it was there.
    fn follow(&mut self, cx: &mut Context<Self>) {
        let mut before = std::mem::take(&mut self.machines);
        for saved in self.store.hosts() {
            let same = |machine: &Machine| machine.saved.route == saved.route;
            match before.iter().position(same) {
                Some(at) => {
                    let machine = before.swap_remove(at);
                    self.machines.push(Machine { saved, ..machine });
                }
                None => {
                    let machine = Self::machine(saved, cx);
                    self.machines.push(machine);
                }
            }
        }
        if self.awake {
            self.connect_all(cx);
        }
        cx.notify();
    }

    fn machine(saved: Saved, cx: &mut Context<Self>) -> Machine {
        let monitor = cx.new(|cx| {
            let mut monitor = Monitor::default();
            // Nothing here looks back further than its charts.
            let little = HistorySettings {
                every_secs: 30,
                keep_secs: 15 * 60,
            };
            monitor.keep(little, cx);
            monitor
        });
        cx.subscribe(
            &monitor,
            |_, _, event: &syswatch_gui::monitor::Signalled, cx| {
                let text = match event.refusals.as_slice() {
                    [] => ending::sent(event.signal, event.asked),
                    refusals => {
                        let first = &refusals[0];
                        format!(
                            "{}: {} ({}): {}",
                            ending::not_sent(refusals.len(), event.asked),
                            first.target.name,
                            first.target.pid,
                            first.reason
                        )
                    }
                };
                cx.emit(Notice(text));
            },
        )
        .detach();
        cx.observe(&monitor, |this, monitor, cx| this.changed(&monitor, cx))
            .detach();
        Machine {
            saved,
            monitor,
            failed: 0,
            left: false,
            again: None,
        }
    }

    /// Try a host again that failed, for a while.
    fn changed(&mut self, monitor: &Entity<Monitor>, cx: &mut Context<Self>) {
        let awake = self.awake;
        let mut machines = self.machines.iter_mut();
        let Some(machine) = machines.find(|machine| machine.monitor == *monitor) else {
            return;
        };
        match monitor.read(cx).status() {
            Some(Status::Live(_)) => {
                machine.failed = 0;
                machine.again = None;
            }
            Some(Status::Ended(_)) if awake && !machine.left && machine.again.is_none() => {
                let Some(after) = AGAIN.get(machine.failed) else {
                    return;
                };
                machine.failed += 1;
                let name = machine.name().to_owned();
                let timer = cx.background_executor().timer(Duration::from_secs(*after));
                machine.again = Some(cx.spawn(async move |this, cx| {
                    timer.await;
                    // It is gone with the app.
                    let _ = this.update(cx, |this, cx| this.try_again(&name, cx));
                }));
            }
            _ => {}
        }
    }

    fn try_again(&mut self, name: &str, cx: &mut Context<Self>) {
        let ended = self.get(name).is_some_and(|machine| {
            matches!(machine.monitor.read(cx).status(), Some(Status::Ended(_)))
        });
        if self.awake && ended {
            self.open(name, false, cx);
        }
    }

    /// Connect to what is not connected, where nothing has to be asked.
    fn connect_all(&mut self, cx: &mut Context<Self>) {
        let names: Vec<_> = self
            .machines
            .iter()
            .filter(|machine| {
                let status = machine.monitor.read(cx).status();
                !machine.left && matches!(status, None | Some(Status::Ended(_)))
            })
            .map(|machine| machine.name().to_owned())
            .collect();
        for name in names {
            self.open(&name, false, cx);
        }
    }

    /// Connect to a host, asking what there is to ask.
    pub fn connect(&mut self, name: &str, cx: &mut Context<Self>) {
        self.open(name, true, cx);
    }

    /// Leave a host until people want it again.
    pub fn leave(&mut self, name: &str, cx: &mut Context<Self>) {
        let mut machines = self.machines.iter_mut();
        if let Some(machine) = machines.find(|machine| machine.name() == name) {
            (machine.left, machine.again) = (true, None);
            let monitor = machine.monitor.clone();
            monitor.update(cx, |monitor, cx| monitor.disconnect(cx));
        }
    }

    /// Connect to a host, asking what there is to ask or not at all.
    fn open(&mut self, name: &str, ask: bool, cx: &mut Context<Self>) {
        let mut machines = self.machines.iter_mut();
        let Some(machine) = machines.find(|machine| machine.name() == name) else {
            return;
        };
        (machine.left, machine.again) = (false, None);
        if ask {
            // From the beginning.
            machine.failed = 0;
        }
        let connection = self.ssh.connect(&machine.saved.route, ask);
        let monitor = machine.monitor.clone();
        monitor.update(cx, |monitor, cx| monitor.connect(connection, cx));
    }

    /// The app is on screen again.
    pub fn wake(&mut self, cx: &mut Context<Self>) {
        if !std::mem::replace(&mut self.awake, true) {
            for machine in &mut self.machines {
                machine.failed = 0;
            }
            self.connect_all(cx);
        }
    }

    /// The app is not on screen. The system cuts its connections off sooner or later.
    pub fn rest(&mut self, cx: &mut Context<Self>) {
        self.awake = false;
        for machine in &mut self.machines {
            machine.again = None;
            let connected = !matches!(
                machine.monitor.read(cx).status(),
                None | Some(Status::Ended(_))
            );
            // What a host asks takes people elsewhere, such as to their passwords.
            if connected && machine.monitor.read(cx).question().is_none() {
                machine
                    .monitor
                    .update(cx, |monitor, cx| monitor.disconnect(cx));
            }
        }
    }

    pub fn add(&mut self, route: Route, cx: &mut Context<Self>) -> Result<(), String> {
        self.store.add(route)?;
        self.follow(cx);
        Ok(())
    }

    pub fn remove(&mut self, name: &str, cx: &mut Context<Self>) -> Result<(), String> {
        self.store.remove(name)?;
        self.follow(cx);
        Ok(())
    }

    pub fn take(&mut self, offer: Offer, cx: &mut Context<Self>) -> Result<(), String> {
        self.store.take(offer)?;
        self.follow(cx);
        Ok(())
    }

    /// The machine that asks something first.
    pub fn asking<'a>(&'a self, cx: &App) -> Option<&'a Machine> {
        self.machines
            .iter()
            .find(|machine| machine.monitor.read(cx).question().is_some())
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;
    use crate::tests::{route, unreachable_hosts};

    fn names(hosts: &Entity<Hosts>, cx: &mut TestAppContext) -> Vec<String> {
        hosts.read_with(cx, |hosts, _| {
            let machines = hosts.machines().iter();
            machines.map(|machine| machine.name().to_owned()).collect()
        })
    }

    fn status(hosts: &Entity<Hosts>, name: &str, cx: &mut TestAppContext) -> Option<Status> {
        hosts.read_with(cx, |hosts, cx| {
            let machine = hosts.get(name).unwrap();
            machine.monitor.read(cx).status().cloned()
        })
    }

    #[gpui::test]
    fn machines_follow_what_is_kept(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let hosts = unreachable_hosts(&["box", "web"], cx);
        assert_eq!(names(&hosts, cx), ["box", "web"]);
        let box_before = hosts.read_with(cx, |hosts, _| hosts.machines()[0].monitor.entity_id());
        hosts.update(cx, |hosts, cx| {
            hosts.add(route("new"), cx).unwrap();
            assert!(hosts.add(route("new"), cx).is_err());
            hosts.remove("web", cx).unwrap();
            let offer = Offer {
                computer: "desk".into(),
                routes: vec![route("from desk")],
                left_out: Vec::new(),
            };
            hosts.take(offer, cx).unwrap();
        });
        assert_eq!(names(&hosts, cx), ["box", "new", "from desk"]);
        let box_after = hosts.read_with(cx, |hosts, _| hosts.machines()[0].monitor.entity_id());
        assert_eq!(box_before, box_after, "it kept what it measured");
        hosts.update(cx, |hosts, cx| hosts.connect("nobody", cx));
    }

    #[gpui::test]
    fn connections_rest_with_the_app(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        let hosts = unreachable_hosts(&["box"], cx);
        assert_eq!(status(&hosts, "box", cx), Some(Status::Connecting));
        hosts.update(cx, |hosts, cx| hosts.rest(cx));
        let left = Status::Ended("Disconnected".into());
        assert_eq!(status(&hosts, "box", cx), Some(left.clone()));
        hosts.update(cx, |hosts, cx| {
            hosts.add(route("later"), cx).unwrap();
        });
        assert_eq!(status(&hosts, "later", cx), None, "not while it rests");
        hosts.update(cx, |hosts, cx| hosts.wake(cx));
        assert_eq!(status(&hosts, "box", cx), Some(Status::Connecting));
        assert_eq!(status(&hosts, "later", cx), Some(Status::Connecting));
        // Awake, it has nothing to do again.
        hosts.update(cx, |hosts, cx| {
            let monitor = hosts.machines()[0].monitor.clone();
            monitor.update(cx, |monitor, cx| monitor.disconnect(cx));
            hosts.wake(cx);
        });
        assert_eq!(status(&hosts, "box", cx), Some(left));
    }
}
