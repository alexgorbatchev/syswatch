//! Render the app's states to PNG files without a display.
//!
//! `cargo run -p syswatch-gui --example screenshots -- <directory> [samples]`

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context as _;
use gpui::{
    px, size, AnyWindowHandle, AppContext as _, Entity, HeadlessAppContext, KeyDownEvent,
    KeyUpEvent, Keystroke, PlatformInput, WindowAppearance,
};
use syswatch_core::collect::{Collector, Probes, Snapshot};
use syswatch_core::process_tree::Step;
use syswatch_core::remote::askpass::{self, Listener};
use syswatch_core::remote::{Event, Helpers, Host, HostFile, Measure, Ssh, Status};
use syswatch_gui::command::{Command, View};
use syswatch_gui::hosts::Hosts;
use syswatch_gui::monitor::Monitor;
use syswatch_gui::theme;
use syswatch_gui::window::MainWindow;

/// Something done before a picture is taken.
enum Do {
    Run(Command),
    Press(&'static str),
    /// Show a host whose connection stands so, measured before or not.
    Host(&'static str, Status, bool),
    /// Have `ssh` ask something about the host shown.
    Ask(&'static str),
    /// Offer to install on the host shown.
    Offer,
}

/// A name, an appearance, a window size and what to do first.
type State = (&'static str, WindowAppearance, (f32, f32), Vec<Do>);

const LARGE: (f32, f32) = (1400., 940.);

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args_os().skip(1);
    let directory = PathBuf::from(args.next().context("pass an output directory")?);
    let samples = args
        .next()
        .and_then(|samples| samples.to_str()?.parse().ok())
        .unwrap_or(20);
    std::fs::create_dir_all(&directory)?;

    let platform = gpui_platform::current_platform(true);
    let mut cx = HeadlessAppContext::with_platform(
        platform.text_system(),
        Arc::new(ely_core::Assets),
        gpui_platform::current_headless_renderer,
    );
    cx.update(syswatch_gui::init)?;
    let monitor = cx.update(|cx| cx.new(|_| Monitor::default()));
    let mut collector = Collector::new(500, Probes::APP);
    let mut far = Snapshot::default();
    for _ in 0..samples {
        std::thread::sleep(Duration::from_millis(500));
        let snapshot = collector.sample();
        far = snapshot.clone();
        cx.update(|cx| monitor.update(cx, |monitor, cx| monitor.push(snapshot, cx)));
    }
    far.host.hostname = "web".into();

    let home = std::env::temp_dir().join(format!("syswatch-screenshots-{}", std::process::id()));
    let saved = example_hosts(&home)?;
    let empty = example_hosts(&home.join("empty"))?;
    let hosts = cx.update(|cx| cx.new(|_| saved));
    let no_hosts = cx.update(|cx| cx.new(|_| empty));
    cx.update(|cx| {
        hosts.update(cx, |hosts, cx| {
            let custom = Host::typed(|field| match field {
                syswatch_core::remote::Field::Host => "build.example.com".into(),
                syswatch_core::remote::Field::User => "deploy".into(),
                syswatch_core::remote::Field::Port => "2222".into(),
                _ => String::new(),
            });
            let custom = custom.expect("a valid host");
            hosts.add(vec![Host::alias("web"), custom], cx)
        })
    })
    .map_err(anyhow::Error::msg)?;

    for (name, appearance, (width, height), steps) in states() {
        let root = monitor.clone();
        let hosts = match name {
            "hosts-none" | "add-host-none" => no_hosts.clone(),
            _ => hosts.clone(),
        };
        let window = cx.open_window(size(px(width), px(height)), |window, cx| {
            cx.new(|cx| MainWindow::new(root, hosts, window, cx))
        })?;
        // States share this machine.
        cx.update(|cx| {
            monitor.update(cx, |monitor, cx| {
                if monitor.paused() {
                    monitor.toggle_pause(cx);
                }
            })
        });
        cx.run_until_parked();
        // Opening a window takes the test platform's appearance.
        cx.update(|cx| theme::follow(appearance, cx));
        let handle = AnyWindowHandle::from(window);
        for step in steps {
            match step {
                Do::Run(command) => cx.update(|cx| {
                    window.update(cx, |view, window, cx| view.run(command, window, cx))
                })?,
                Do::Press(keys) => {
                    for key in keys.split(' ') {
                        press(key, handle, &mut cx)?;
                    }
                }
                Do::Offer => {
                    cx.update(|cx| window.update(cx, |view, _, cx| view.offer_install(cx)))?
                }
                Do::Ask(text) => {
                    let (tx, rx) = std::sync::mpsc::channel();
                    let listener = Listener::new(move |prompt| {
                        let _ = tx.send(prompt);
                    })?;
                    std::thread::spawn(move || {
                        let _ = askpass::ask(&listener.socket(), text, None);
                    });
                    let prompt = rx.recv().context("ask")?;
                    cx.update(|cx| {
                        window.update(cx, |view, _, cx| {
                            view.monitor().clone().update(cx, |monitor, cx| {
                                monitor.take(Event::Prompt(prompt), cx);
                            });
                        })
                    })?;
                }
                Do::Host(name, status, measured) => {
                    let monitor: Entity<Monitor> = cx.update(|cx| {
                        window.update(cx, |view, _, cx| {
                            view.show_host(name, cx);
                            view.monitor().clone()
                        })
                    })?;
                    // Its own connection has failed by then.
                    cx.run_until_parked();
                    cx.update(|cx| {
                        monitor.update(cx, |monitor, cx| {
                            if measured {
                                monitor.push(far.clone(), cx);
                            }
                            monitor.take(Event::Status(status), cx);
                        })
                    });
                }
            }
            cx.run_until_parked();
            // What opens is laid out on the frame after.
            cx.update(|cx| handle.update(cx, |_, window, _| window.refresh()))?;
            cx.run_until_parked();
        }
        // Chevrons turn in real time, and end on the frame after.
        std::thread::sleep(Duration::from_millis(300));
        cx.update(|cx| handle.update(cx, |_, window, _| window.refresh()))?;
        cx.update(|cx| {
            window.update(cx, |view, _, cx| {
                view.processes().update(cx, |_, cx| cx.notify());
            })
        })?;
        cx.run_until_parked();
        let path = directory.join(format!("{name}.png"));
        cx.capture_screenshot(handle)?
            .save(&path)
            .with_context(|| format!("write {}", path.display()))?;
        println!("{}", path.display());
    }
    std::fs::remove_dir_all(&home).context("remove the example hosts")
}

fn states() -> Vec<State> {
    use Do::{Ask, Host, Offer, Press, Run};
    let (dark, light) = (WindowAppearance::Dark, WindowAppearance::Light);
    let toggle = || Run(Command::Move(Step::Toggle));
    let next = || Run(Command::Move(Step::Next(1)));
    let first = || Run(Command::Move(Step::First));
    let show = |view| vec![Run(Command::Show(view))];
    let expand = || vec![first(), toggle(), next(), toggle(), next(), toggle()];
    let custom = || vec![Run(Command::AddHost), Press("shift-tab enter")];
    let live = |installable| Status::Live(Measure::Shell { installable });
    let refused = || Status::Ended("deploy@10.0.0.1: Permission denied (publickey).".into());
    vec![
        ("overview", dark, LARGE, vec![]),
        ("expanded", dark, LARGE, expand()),
        ("expanded-light", light, LARGE, expand()),
        ("cpu", dark, LARGE, show(View::Cpu)),
        ("memory", dark, LARGE, show(View::Memory)),
        ("network", light, LARGE, show(View::Network)),
        ("disk", dark, LARGE, show(View::Disk)),
        (
            "processes",
            dark,
            LARGE,
            vec![
                Run(Command::Show(View::Processes)),
                first(),
                next(),
                toggle(),
                next(),
                toggle(),
                next(),
                toggle(),
            ],
        ),
        ("shortcuts", dark, LARGE, vec![Run(Command::Shortcuts)]),
        ("wide", dark, (2400., 1400.), vec![]),
        ("narrow", light, (820., 820.), vec![]),
        ("smallest", dark, (640., 400.), vec![Run(Command::Pause)]),
        (
            "row-menu",
            dark,
            LARGE,
            vec![first(), toggle(), next(), Run(Command::Menu)],
        ),
        (
            "row-menu-copy",
            light,
            LARGE,
            vec![
                first(),
                toggle(),
                next(),
                Run(Command::Menu),
                Press("down down down down right"),
            ],
        ),
        (
            "row-menu-end",
            dark,
            LARGE,
            vec![first(), Run(Command::Menu), Press("up enter")],
        ),
        ("hosts", dark, LARGE, vec![Run(Command::ManageHosts)]),
        ("hosts-none", light, LARGE, vec![Run(Command::ManageHosts)]),
        ("add-host", dark, LARGE, vec![Run(Command::AddHost)]),
        ("add-host-none", dark, LARGE, vec![Run(Command::AddHost)]),
        ("add-host-custom", light, LARGE, custom()),
        (
            "add-host-smallest",
            dark,
            (640., 400.),
            vec![Run(Command::AddHost)],
        ),
        (
            "host-connecting",
            dark,
            LARGE,
            vec![Host("web", Status::Connecting, false)],
        ),
        (
            "host-password",
            dark,
            LARGE,
            vec![
                Host("web", Status::Connecting, false),
                Ask("deploy@10.0.0.1's password:"),
            ],
        ),
        (
            "host-key",
            light,
            LARGE,
            vec![
                Host("web", Status::Connecting, false),
                Ask(
                    "The authenticity of host '10.0.0.1 (10.0.0.1)' can't be established.\n\
                     ED25519 key fingerprint is SHA256:jGJ0y1XrovtAjvwk3HCY2bQ4u6penftNZP6LB9jflcA.\n\
                     This key is not known by any other names.\n\
                     Are you sure you want to continue connecting (yes/no/[fingerprint])?",
                ),
            ],
        ),
        (
            "host-install",
            dark,
            LARGE,
            vec![Host("web", live(true), true), Offer],
        ),
        (
            "host-installing",
            light,
            LARGE,
            vec![Host("web", live(true), true), Host("web", Status::Installing, false)],
        ),
        (
            "host-failed",
            dark,
            LARGE,
            vec![Host("web", refused(), false)],
        ),
        (
            "host-live",
            dark,
            LARGE,
            vec![Host("web", live(true), true)],
        ),
        (
            "host-lost",
            light,
            LARGE,
            vec![Host(
                "web",
                Status::Ended("The connection was lost".into()),
                true,
            )],
        ),
        (
            "host-narrow",
            dark,
            (640., 400.),
            vec![Host("web", live(true), true)],
        ),
    ]
}

fn press(
    key: &'static str,
    window: AnyWindowHandle,
    cx: &mut HeadlessAppContext,
) -> anyhow::Result<()> {
    let keystroke = Keystroke::parse(key)?;
    let down = KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    };
    cx.update(|cx| {
        window.update(cx, |_, window, cx| {
            window.dispatch_event(PlatformInput::KeyDown(down), cx);
            window.dispatch_event(PlatformInput::KeyUp(KeyUpEvent { keystroke }), cx);
        })
    })?;
    cx.run_until_parked();
    Ok(())
}

/// Hosts to show, which reach nothing.
fn example_hosts(home: &Path) -> anyhow::Result<Hosts> {
    std::fs::create_dir_all(home.join(".ssh"))?;
    if !home.ends_with("empty") {
        std::fs::write(
            home.join(".ssh/config"),
            "Host web\n HostName 10.0.0.1\n User deploy\n\
             Host db-primary db-replica\n HostName 10.0.1.4\n Port 2200\n\
             Host bastion\n HostName bastion.example.com\n\
             Host build-linux build-mac\n User ci\n\
             Host pi\n HostName 192.168.1.20\n User pi\n\
             Host gpu-01 gpu-02 gpu-03\n HostName gpu.example.com\n",
        )?;
    }
    let ssh = Ssh {
        program: "/nonexistent/ssh".into(),
        askpass: None,
        helpers: Helpers::default(),
        tick_ms: 1000,
    };
    Ok(Hosts::new(
        Some(HostFile::new(home.join("hosts.json"))),
        ssh,
        Some(home.to_path_buf()),
    ))
}
