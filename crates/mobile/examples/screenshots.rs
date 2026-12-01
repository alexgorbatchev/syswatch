//! Render the phone app's screens to PNG files without a phone, of made-up hosts.
//!
//! `cargo run -p syswatch-mobile --example screenshots -- <directory> [screen ...]`

#[allow(dead_code)]
#[path = "../../gui/examples/screenshots/demo.rs"]
mod demo;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context as _;
use gpui::{
    px, size, AnyWindowHandle, AppContext as _, Entity, HeadlessAppContext, WindowAppearance,
    WindowHandle,
};
use syswatch_core::remote::askpass::Question;
use syswatch_core::remote::{Connection, Event, Hop, Measure, Measuring, Route, Status};
use syswatch_core::signal::Signal;
use syswatch_gui::theme;
use syswatch_mobile::app::{Phones, Screen};
use syswatch_mobile::hosts::Hosts;
use syswatch_mobile::ssh::Ssh;
use syswatch_mobile::store::Store;
use syswatch_pairing::Found;

const DEMO_SECONDS: u64 = 420;

/// What is done before a picture is taken.
type Steps = fn(&WindowHandle<Phones>, &mut HeadlessAppContext) -> anyhow::Result<()>;

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args_os().skip(1);
    let directory = PathBuf::from(args.next().context("pass an output directory")?);
    let wanted: Vec<String> = args.filter_map(|name| name.into_string().ok()).collect();
    std::fs::create_dir_all(&directory)?;
    let platform = gpui_platform::current_platform(true);
    let mut cx = HeadlessAppContext::with_platform(
        platform.text_system(),
        Arc::new(ely_core::Assets),
        gpui_platform::current_headless_renderer,
    );
    cx.update(syswatch_mobile::init)?;
    let hosts = hosts(&mut cx)?;
    let none = cx.update(|cx| {
        let store = Store::in_memory();
        let ssh = Ssh::new(store.clone(), 1000)?;
        anyhow::Ok(cx.new(|cx| Hosts::new(store, ssh, cx)))
    })?;
    let (dark, light) = (WindowAppearance::Dark, WindowAppearance::Light);
    let screens: [(&str, WindowAppearance, bool, Steps); 19] = [
        ("hosts", dark, true, |_, _| Ok(())),
        ("hosts-light", light, true, |_, _| Ok(())),
        ("none", dark, false, |_, _| Ok(())),
        ("add", light, true, |window, cx| {
            step(window, cx, |view, _, cx| view.add(cx))
        }),
        ("pair", dark, false, |window, cx| {
            pair(window, cx)?;
            found(window, cx)
        }),
        ("pair-looking", light, false, pair),
        ("code", dark, false, |window, cx| {
            pair(window, cx)?;
            step(window, cx, |view, window, cx| {
                if let Screen::Pair(pair) = view.screen().clone() {
                    pair.update(cx, |pair, cx| pair.go_to(studio(), window, cx));
                }
            })
        }),
        ("form", light, false, |window, cx| {
            step(window, cx, |view, window, cx| view.fill_in(window, cx))
        }),
        ("host", dark, true, host),
        ("host-light", light, true, host),
        ("host-open", dark, true, |window, cx| {
            host(window, cx)?;
            open(window, cx)
        }),
        ("row", dark, true, row),
        ("row-light", light, true, row),
        ("kill", dark, true, |window, cx| {
            row(window, cx)?;
            step(window, cx, |view, _, cx| view.show_signals(cx))
        }),
        ("key", dark, false, |window, cx| {
            step(window, cx, |view, _, cx| view.show_key(cx))
        }),
        ("confirm", dark, true, |window, cx| {
            row(window, cx)?;
            step(window, cx, |view, _, cx| {
                view.ask_to_signal(Signal::Terminate, cx);
                cx.notify();
            })
        }),
        ("host-none", light, true, |window, cx| {
            step(window, cx, |view, window, cx| {
                view.show_host("nas", window, cx)
            })
        }),
        // These change what others show.
        ("gone", dark, true, gone),
        ("question", light, true, question),
    ];
    for (name, appearance, some, steps) in screens {
        if !wanted.is_empty() && !wanted.iter().any(|wanted| wanted == name) {
            continue;
        }
        let shown = if some { hosts.clone() } else { none.clone() };
        let window = cx.open_window(size(px(411.), px(840.)), |window, cx| {
            cx.new(|cx| Phones::new(shown, "Pixel 7".into(), || None, window, cx))
        })?;
        cx.run_until_parked();
        // Opening a window takes the test platform's appearance.
        cx.update(|cx| theme::follow(appearance, cx));
        steps(&window, &mut cx)?;
        let handle = AnyWindowHandle::from(window);
        for _ in 0..2 {
            cx.run_until_parked();
            cx.update(|cx| handle.update(cx, |_, window, _| window.refresh()))?;
        }
        cx.run_until_parked();
        let path = directory.join(format!("{name}.png"));
        cx.capture_screenshot(handle)?
            .save(&path)
            .with_context(|| format!("write {}", path.display()))?;
        println!("{}", path.display());
    }
    // Connections that lead nowhere are not waited for.
    std::process::exit(0);
}

fn step(
    window: &WindowHandle<Phones>,
    cx: &mut HeadlessAppContext,
    act: impl FnOnce(&mut Phones, &mut gpui::Window, &mut gpui::Context<Phones>),
) -> anyhow::Result<()> {
    cx.update(|cx| window.update(cx, act))?;
    cx.run_until_parked();
    Ok(())
}

fn pair(window: &WindowHandle<Phones>, cx: &mut HeadlessAppContext) -> anyhow::Result<()> {
    step(window, cx, |view, window, cx| view.pair(window, cx))
}

fn studio() -> Found {
    Found {
        name: "studio".into(),
        host: "192.168.1.20".into(),
        port: 7227,
    }
}

fn found(window: &WindowHandle<Phones>, cx: &mut HeadlessAppContext) -> anyhow::Result<()> {
    step(window, cx, |view, _, cx| {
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

fn host(window: &WindowHandle<Phones>, cx: &mut HeadlessAppContext) -> anyhow::Result<()> {
    step(window, cx, |view, window, cx| {
        view.show_host("studio", window, cx);
    })
}

fn open(window: &WindowHandle<Phones>, cx: &mut HeadlessAppContext) -> anyhow::Result<()> {
    for at in [0, 1, 2] {
        step(window, cx, |view, _, cx| {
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

fn row(window: &WindowHandle<Phones>, cx: &mut HeadlessAppContext) -> anyhow::Result<()> {
    host(window, cx)?;
    step(window, cx, |view, _, cx| {
        if let Screen::Host(_, list) = view.screen().clone() {
            list.update(cx, |list, cx| {
                if let Some(key) = list.table().rows.first().map(|row| row.key.clone()) {
                    list.press(key, cx);
                }
            });
        }
    })
}

/// A row whose processes ended while it was shown.
fn gone(window: &WindowHandle<Phones>, cx: &mut HeadlessAppContext) -> anyhow::Result<()> {
    row(window, cx)?;
    step(window, cx, |view, _, cx| {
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
fn question(window: &WindowHandle<Phones>, cx: &mut HeadlessAppContext) -> anyhow::Result<()> {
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
    step(window, cx, |view, _, cx| {
        let hosts = view.hosts().clone();
        let nas = hosts.read(cx).get("nas").map(|nas| nas.monitor.clone());
        if let Some(nas) = nas {
            nas.update(cx, |nas, cx| nas.take(Event::Prompt(prompt), cx));
        }
    })
}

/// A computer that is measured, one that is busier and one that is not reached.
fn hosts(cx: &mut HeadlessAppContext) -> anyhow::Result<Entity<Hosts>> {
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
    let hosts = cx.update(|cx| cx.new(|cx| Hosts::new(store, ssh, cx)));
    cx.run_until_parked();
    let samples: Vec<_> = (0..DEMO_SECONDS).map(demo::at).collect();
    cx.update(|cx| {
        hosts.update(cx, |hosts, cx| {
            for (at, machine) in hosts.machines().iter().enumerate() {
                let live = Status::Live(Measure::Shell { installable: false });
                let status = match at {
                    2 => Status::Ended("me@nas does not know this phone's key".into()),
                    _ => live,
                };
                machine.monitor.update(cx, |monitor, cx| {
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
    });
    std::thread::sleep(Duration::from_millis(10));
    Ok(hosts)
}
