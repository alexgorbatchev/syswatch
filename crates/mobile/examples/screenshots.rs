//! Render the phone app's screens to PNG files without a phone, list them, or
//! open one live, of made-up hosts.
//!
//! `cargo run -p syswatch-mobile --example screenshots -- capture <directory> [screen ...]`
//! `cargo run -p syswatch-mobile --example screenshots -- list`
//! `cargo run -p syswatch-mobile --example screenshots -- live <screen>`

#[allow(dead_code)]
#[path = "../../gui/examples/screenshots/demo.rs"]
mod demo;

use std::os::unix::net::UnixStream;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    point, px, App, AppContext as _, Entity, PlatformInput, ScrollDelta, ScrollEvent,
    WindowAppearance,
};
use gpui_mobile_updater::{Notes, Reason, State, Update};
use gpui_screenshots::{Driver, Runner, Scene};
use syswatch_core::remote::askpass::Question;
use syswatch_core::remote::{
    Carrier, Connection, Event, Hop, Measure, Measuring, Route, Status, Way,
};
use syswatch_core::signal::Signal;
use syswatch_gui::theme;
use syswatch_mobile::app::{Phones, Screen};
use syswatch_mobile::hosts::Hosts;
use syswatch_mobile::ssh::Ssh;
use syswatch_mobile::store::Store;
use syswatch_mobile::update::Updater;
use syswatch_pairing::Found;

const DEMO_SECONDS: u64 = 420;

/// What is done before a picture is taken.
type Steps = fn(&mut Driver<'_, Phones>) -> anyhow::Result<()>;

struct Env;

fn empty_hosts(cx: &mut App) -> anyhow::Result<Entity<Hosts>> {
    let store = Store::in_memory();
    let ssh = Ssh::new(store.clone(), 1000)?;
    Ok(cx.new(|cx| Hosts::new(store, ssh, cx)))
}

fn scene(
    (name, appearance, some, steps): (&'static str, WindowAppearance, bool, Steps),
) -> Scene<Env, Phones> {
    Scene::new(name)
        .size(411., 840.)
        .appearance(appearance)
        .view(move |_: &Env, window, cx| {
            // Each screen has hosts of its own, so that none shows what another did to them.
            let shown = if some { hosts(cx) } else { empty_hosts(cx) };
            let shown = shown.expect("made-up hosts need nothing");
            cx.new(|cx| {
                let mut phones = Phones::new(shown, "Pixel 7".into(), || None, window, cx);
                phones.update_with(updater(name), cx);
                phones
            })
        })
        .step(move |driver, _| steps(driver))
}

fn main() -> anyhow::Result<()> {
    let (dark, light) = (WindowAppearance::Dark, WindowAppearance::Light);
    let screens: [(&'static str, WindowAppearance, bool, Steps); 34] = [
        ("hosts", dark, true, |_| Ok(())),
        ("hosts-light", light, true, |_| Ok(())),
        ("none", dark, false, |_| Ok(())),
        ("add", light, true, |driver| {
            step(driver, |view, _, cx| view.add(cx))
        }),
        ("pair", dark, false, |driver| {
            pair(driver)?;
            found(driver)
        }),
        ("pair-looking", light, false, pair),
        ("code", dark, false, |driver| {
            pair(driver)?;
            step(driver, |view, window, cx| {
                if let Screen::Pair(pair) = view.screen().clone() {
                    pair.update(cx, |pair, cx| pair.go_to(studio(), window, cx));
                }
            })
        }),
        ("form", light, false, |driver| {
            step(driver, |view, window, cx| view.fill_in(window, cx))
        }),
        ("host", dark, true, host),
        ("host-light", light, true, host),
        ("workloads-before", dark, true, |driver| {
            workloads(driver, false)
        }),
        ("workloads-after", dark, true, |driver| {
            workloads(driver, true)
        }),
        ("host-open", dark, true, |driver| {
            host(driver)?;
            open(driver, [0, 1, 2])
        }),
        ("row", dark, true, row),
        ("row-light", light, true, row),
        ("kill", dark, true, |driver| {
            row(driver)?;
            step(driver, |view, _, cx| view.show_signals(cx))
        }),
        ("key", dark, false, |driver| {
            step(driver, |view, _, cx| view.show_key(cx))
        }),
        ("copied", dark, false, copy_key),
        ("copied-light", light, false, copy_key),
        ("confirm", dark, true, |driver| {
            row(driver)?;
            step(driver, |view, _, cx| {
                view.ask_to_signal(Signal::Terminate, cx);
                cx.notify();
            })
        }),
        ("host-none", light, true, |driver| {
            step(driver, |view, window, cx| view.show_host("nas", window, cx))
        }),
        ("hosts-end", dark, true, to_the_end),
        ("update-checking", dark, false, |_| Ok(())),
        ("update-current", light, false, |_| Ok(())),
        ("update-unreachable", dark, false, |_| Ok(())),
        ("update-available", dark, false, |_| Ok(())),
        ("update-available-light", light, false, |_| Ok(())),
        ("update-permission", dark, false, |_| Ok(())),
        ("update-downloading", light, false, |_| Ok(())),
        ("update-confirming", dark, false, |_| Ok(())),
        ("update-failed", light, false, |_| Ok(())),
        ("gone", dark, true, gone),
        ("question", light, true, question),
        ("charts-film", dark, true, film),
    ];

    Runner::with_setup("syswatch-mobile", |_| Ok(Env))
        .about("Render SysWatch phone screens to PNG files or open them live")
        .assets(ely_core::Assets)
        .init(syswatch_mobile::init)
        .live_setup(|_| Ok(Env))
        .on_appearance(theme::follow)
        .before_capture(|driver, _| driver.settle())
        // Connections that lead nowhere are not waited for.
        .exit_after_capture(true)
        .scenes(screens.into_iter().map(scene))
        .run()
}

/// What a made-up updater reports for the screen called `name`.
fn updater(name: &str) -> Updater {
    let update = Update {
        version: "0.19.0".into(),
        notes: Notes::parse(
            "• The phone app updates itself from its first screen\n• Charts keep their scale \
             when a host connects again",
        ),
        size: 15_204_352,
    };
    let state = match name.trim_end_matches("-light") {
        "update-checking" => State::Checking,
        "update-current" => State::Current,
        "update-unreachable" => State::Unreachable,
        "update-available" => State::Available(update),
        "update-permission" => State::Permission(update),
        "update-downloading" => State::Downloading {
            done: update.size / 5 * 2,
            update,
        },
        "update-confirming" => State::Confirming(update),
        "update-failed" => State::Failed(update, Reason::Network),
        _ => State::Idle,
    };
    let (reports, states) = async_channel::unbounded();
    let _ = reports.try_send(state);
    Updater {
        installed: "0.18.0".into(),
        states,
        ask: Rc::new(|_| {}),
    }
}

fn copy_key(driver: &mut Driver<'_, Phones>) -> anyhow::Result<()> {
    step(driver, |view, _, cx| view.show_key(cx))?;
    driver.click(205., 738.)
}

fn step(
    driver: &mut Driver<'_, Phones>,
    act: impl FnOnce(&mut Phones, &mut gpui::Window, &mut gpui::Context<Phones>),
) -> anyhow::Result<()> {
    driver.update_view(act)?;
    driver.cx().run_until_parked();
    Ok(())
}

fn to_the_end(driver: &mut Driver<'_, Phones>) -> anyhow::Result<()> {
    step(driver, |_, window, cx| {
        window.defer(cx, |window, cx| {
            let scrolled = ScrollEvent {
                position: point(px(205.), px(600.)),
                delta: ScrollDelta::Pixels(point(px(0.), px(-2000.))),
                ..Default::default()
            };
            window.dispatch_event(PlatformInput::Scroll(scrolled), cx);
        });
    })?;
    // A finger leaves no pointer on what it scrolled.
    driver.hover(1., 1.)
}

fn pair(driver: &mut Driver<'_, Phones>) -> anyhow::Result<()> {
    step(driver, |view, window, cx| view.pair(window, cx))
}

fn studio() -> Found {
    Found {
        name: "studio".into(),
        host: "192.168.1.20".into(),
        port: 7227,
    }
}

fn found(driver: &mut Driver<'_, Phones>) -> anyhow::Result<()> {
    step(driver, |view, _, cx| {
        if let Screen::Pair(pair) = view.screen().clone() {
            let laptop = Found {
                name: "laptop".into(),
                host: "192.168.1.31".into(),
                ..studio()
            };
            pair.update(cx, |pair, cx| pair.show(vec![studio(), laptop], cx));
        }
    })
}

fn host(driver: &mut Driver<'_, Phones>) -> anyhow::Result<()> {
    step(driver, |view, window, cx| {
        view.show_host("studio", window, cx);
    })
}

fn open(driver: &mut Driver<'_, Phones>, rows: [usize; 3]) -> anyhow::Result<()> {
    for at in rows {
        step(driver, |view, _, cx| {
            if let Screen::Host(_, list) = view.screen().clone() {
                list.update(cx, |list, cx| {
                    let key = list.table().rows.get(at).map(|row| row.key.clone());
                    if let Some(key) = key {
                        list.toggle(key, cx);
                    }
                });
            }
        })?;
    }
    Ok(())
}

fn workloads(driver: &mut Driver<'_, Phones>, annotated: bool) -> anyhow::Result<()> {
    step(driver, |view, _, cx| {
        let hosts = view.hosts().clone();
        let monitor = hosts.read(cx).get("studio").unwrap().monitor.clone();
        monitor.update(cx, |monitor, cx| {
            let sample = demo::workloads(demo::at(DEMO_SECONDS), annotated);
            monitor.push(sample, cx);
        });
    })?;
    host(driver)?;
    open(driver, [0, 1, 3])
}

fn row(driver: &mut Driver<'_, Phones>) -> anyhow::Result<()> {
    host(driver)?;
    step(driver, |view, _, cx| {
        if let Screen::Host(_, list) = view.screen().clone() {
            list.update(cx, |list, cx| {
                if let Some(key) = list.table().rows.first().map(|row| row.key.clone()) {
                    list.press(key, cx);
                }
            });
        }
    })
}

/// Saves what the glossary makes a clip of: four seconds of measurements in each second.
fn film(driver: &mut Driver<'_, Phones>) -> anyhow::Result<()> {
    host(driver)?;
    let Ok(directory) = std::env::var("GLOSSARY_FRAMES") else {
        return Ok(());
    };
    let directory = std::path::Path::new(&directory).join("charts-film");
    std::fs::create_dir_all(&directory)?;
    for frame in 0..60 {
        if frame % 5 == 0 {
            step(driver, |view, _, cx| {
                let studio = view.hosts().read(cx).get("studio");
                if let Some(monitor) = studio.map(|host| host.monitor.clone()) {
                    let sample = demo::at(DEMO_SECONDS + frame / 5);
                    monitor.update(cx, |monitor, cx| monitor.push(sample, cx));
                }
            })?;
        }
        driver.advance(Duration::from_millis(50));
        driver.settle()?;
        let handle = driver.handle();
        let picture = driver.cx().capture_screenshot(handle)?;
        picture.save(directory.join(format!("{frame:04}.png")))?;
    }
    Ok(())
}

/// A row whose processes ended while it was shown.
fn gone(driver: &mut Driver<'_, Phones>) -> anyhow::Result<()> {
    row(driver)?;
    step(driver, |view, _, cx| {
        let hosts = view.hosts().clone();
        let studio = hosts
            .read(cx)
            .get("studio")
            .map(|host| host.monitor.clone());
        if let Some(studio) = studio {
            studio.update(cx, |studio, cx| {
                let mut sample = demo::at(DEMO_SECONDS);
                let gone = |project: &str| project.ends_with("/api");
                sample.procs.retain(|process| {
                    let project = process.project.as_ref();
                    !project.is_some_and(|project| gone(&project.repo))
                });
                studio.push(sample, cx);
            });
        }
    })
}

/// What a host asks that is not known yet.
fn question(driver: &mut Driver<'_, Phones>) -> anyhow::Result<()> {
    let measuring = Measuring {
        helpers: Default::default(),
        tick_ms: 1000,
    };
    let connection = Connection::through(measuring, |questions| {
        let asked = questions.ask(Question::confirm(
            "me@nas is not known yet. This is its key:\nSHA256:uNiVztksCsDhcc0u9e8BrqK6gR8Bkqk0sQd2l1N3Xyw",
        ));
        std::mem::forget(asked);
        Err(std::io::Error::other("only asks"))
    });
    let events = connection.events();
    let prompt = loop {
        if let Event::Prompt(prompt) = events.recv_blocking()? {
            break prompt;
        }
    };
    step(driver, |view, _, cx| {
        let hosts = view.hosts().clone();
        let nas = hosts.read(cx).get("nas").map(|nas| nas.monitor.clone());
        if let Some(nas) = nas {
            nas.update(cx, |nas, cx| nas.take(Event::Prompt(prompt), cx));
        }
    })
}

fn build_store() -> anyhow::Result<(Store, Ssh)> {
    let store = Store::in_memory();
    for name in ["studio", "build", "nas"] {
        let hop = Hop {
            host: "192.0.2.1".into(),
            port: 22,
            user: "me".into(),
            keys: Vec::new(),
        };
        let route = Route {
            name: name.into(),
            hops: vec![hop],
        };
        store.add(route).map_err(anyhow::Error::msg)?;
    }
    let ssh = Ssh::new(store.clone(), 1000)?;
    Ok((store, ssh))
}

fn populate_hosts(hosts: &Entity<Hosts>, cx: &mut App) {
    let samples: Vec<_> = (0..DEMO_SECONDS).map(demo::at).collect();
    hosts.update(cx, |hosts, cx| {
        for (at, machine) in hosts.machines().iter().enumerate() {
            let live = Status::Live(Measure::Shell { installable: false });
            let status = match at {
                2 => Status::Ended("me@nas does not know this phone's key".into()),
                _ => live,
            };
            machine.monitor.update(cx, |monitor, cx| {
                monitor.connect(silent(), cx);
                monitor.take(Event::Status(status), cx);
                if at < 2 {
                    for mut sample in samples.iter().skip(at * 180).cloned() {
                        sample.mem.used_bytes += sample.mem.total_bytes / 4 * at as u64;
                        monitor.push(sample, cx);
                    }
                }
            });
        }
    });
}

/// A computer that is measured, one that is busier and one that is not reached.
fn hosts(cx: &mut App) -> anyhow::Result<Entity<Hosts>> {
    let (store, ssh) = build_store()?;
    let hosts = cx.new(|cx| Hosts::new(store, ssh, cx));
    populate_hosts(&hosts, cx);
    Ok(hosts)
}

/// A connection that never says anything. A real one gives up after a while, and a slow
/// computer then shows that instead.
fn silent() -> Connection {
    struct Nowhere;
    impl Way for Nowhere {
        fn end(&self) {}
        fn wait(&self) -> Option<i32> {
            None
        }
    }
    let measuring = Measuring {
        helpers: Default::default(),
        tick_ms: 1000,
    };
    let connection = Connection::through(measuring, |_| {
        let (near, far) = UnixStream::pair()?;
        std::mem::forget(far);
        Ok(Carrier {
            input: Box::new(near.try_clone()?),
            output: Box::new(near),
            problems: Box::new(std::io::empty()),
            way: Box::new(Nowhere),
        })
    });
    // Its first word, that it is connecting, would replace the status a screen is to show.
    let _ = connection.events().try_recv();
    connection
}
