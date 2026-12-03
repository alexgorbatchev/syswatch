//! Render the app's states to PNG files without a display.
//!
//! `cargo run -p syswatch-gui --example screenshots -- <directory> [state ...]`
//!
//! Every state unless some are named, of a made-up computer that is the same each
//! time. With `SNAPS_LIVE` set to a number, so many samples of this computer are
//! shown instead: keep those pictures to yourself.

mod demo;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use anyhow::Context as _;
use gpui::{
    px, size, AnyWindowHandle, App, AppContext as _, Entity, HeadlessAppContext, KeyDownEvent,
    KeyUpEvent, Keystroke, PlatformInput, WindowAppearance,
};
use syswatch_core::collect::{Collector, Probes, Snapshot};
use syswatch_core::config::{ChartStyle, SettingsFile};
use syswatch_core::process_tree::Step;
use syswatch_core::remote::askpass::{self, Listener};
use syswatch_core::remote::{Event, Helpers, Host, HostFile, Measure, Ssh, Status};
use syswatch_gui::command::{Command, View};
use syswatch_gui::hosts::Hosts;
use syswatch_gui::monitor::Monitor;
use syswatch_gui::preferences::Preferences;
use syswatch_gui::theme;
use syswatch_gui::window::MainWindow;

/// Something done before a picture is taken.
enum Do {
    Run(Command),
    Press(&'static str),
    /// Type into what has the keys.
    Type(&'static str),
    ScanDemo,
    DrillDisk,
    /// Show a host whose connection stands so, measured before or not.
    Host(&'static str, Status, bool),
    /// Have `ssh` ask something about the host shown.
    Ask(&'static str),
    /// Show a host measured for a minute, as the one with this number.
    Measured(&'static str, usize),
    /// Offer to install on the host shown.
    Offer,
    /// Hand the hosts to a phone, and have one take them or not yet.
    Phone(bool),
    /// Have the hosts let it in.
    LetIn,
    /// Show a past of three quarters of an hour.
    Past,
    /// Have the details this wide.
    Width(f32),
    /// Draw the large charts like this.
    Charts(ChartStyle),
    /// Point at a place of the window.
    Point(f32, f32),
    /// Press it there.
    Pick(f32, f32),
    /// Press it with the platform's command modifier.
    CommandClick(f32, f32),
    /// Press it there twice.
    Twice(f32, f32),
    /// Rest until tooltips show.
    Rest,
    /// A process membership change on the example machine.
    Churn(u32, u32),
    Wait(Duration),
}

/// A name, an appearance, a window size and what to do first.
type State = (&'static str, WindowAppearance, (f32, f32), Vec<Do>);

const LARGE: (f32, f32) = (1400., 940.);

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args_os().skip(1);
    let directory = PathBuf::from(args.next().context("pass an output directory")?);
    let wanted: Vec<String> = args.filter_map(|name| name.into_string().ok()).collect();
    let live: Option<usize> = match std::env::var("SNAPS_LIVE") {
        Ok(samples) => Some(samples.parse().context("SNAPS_LIVE is a number")?),
        Err(_) => None,
    };
    std::fs::create_dir_all(&directory)?;

    let platform = gpui_platform::current_platform(true);
    let mut cx = HeadlessAppContext::with_platform(
        platform.text_system(),
        Arc::new(ely_core::Assets),
        gpui_platform::current_headless_renderer,
    );
    cx.update(syswatch_gui::init)?;
    // Its agents have sessions of their own.
    cx.update(|cx| cx.set_global(syswatch_gui::window::Answer(demo::sessions)));
    let monitor = cx.update(|cx| cx.new(|_| Monitor::default()));
    let taken = match live {
        Some(samples) => sampled(samples),
        None => (0..DEMO_SECONDS).map(demo::at).collect(),
    };
    let own_pid = match live {
        Some(_) => Some(std::process::id()),
        None => taken.first().and_then(demo::self_pid),
    };
    let mut far = taken.last().cloned().context("a sample")?;
    let full = &taken;
    cx.update(|cx| {
        monitor.update(cx, |monitor, cx| {
            if let Some(pid) = own_pid {
                monitor.track_self(pid);
            }
            for snapshot in taken.clone() {
                monitor.push(snapshot, cx);
            }
        });
    });
    // The last of them is enough for what is made of them.
    let taken = &taken[taken.len().saturating_sub(120)..];
    let past = cx.update(|cx| cx.new(|_| Monitor::default()));
    cx.update(|cx| {
        past.update(cx, |past, cx| {
            if let Some(pid) = own_pid {
                past.track_self(pid);
            }
            example_past(taken, past, cx);
        })
    });
    far.host.hostname = "web".into();

    let home = std::env::temp_dir().join(format!("syswatch-screenshots-{}", std::process::id()));
    let settings = SettingsFile::new(home.join(".config/syswatch/settings.json"));
    let saved = example_hosts(&home)?;
    let empty = example_hosts(&home.join("empty"))?;
    let disk_host = example_hosts(&home.join("disk-scan"))?;
    let disk_host = cx.update(|cx| cx.new(|_| disk_host));
    cx.update(|cx| disk_host.update(cx, |hosts, cx| hosts.add(vec![Host::alias("web")], cx)))
        .map_err(anyhow::Error::msg)?;
    let hosts = cx.update(|cx| cx.new(|_| saved));
    let no_hosts = cx.update(|cx| cx.new(|_| empty));
    let fleet = example_hosts(&home.join("fleet"))?;
    let fleet = cx.update(|cx| cx.new(|_| fleet));
    cx.update(|cx| {
        let names = [
            "web",
            "db",
            "build-mac",
            "ci-runner-long-name",
            "gpu",
            "a-longer-host-name",
        ];
        let saved = names.map(Host::alias).to_vec();
        fleet.update(cx, |fleet, cx| fleet.add(saved, cx))
    })
    .map_err(anyhow::Error::msg)?;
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

    let phones = home.join("phones");
    let reached = example_hosts(&phones)?;
    let reached = Hosts::new(
        Some(HostFile::new(phones.join("hosts.json"))),
        Ssh {
            program: example_ssh(&phones)?,
            ..reached.ssh().clone()
        },
        Some(phones),
    );
    let phones = cx.update(|cx| cx.new(|_| reached));
    cx.update(|cx| {
        let saved = ["web", "db-primary", "build-mac", "pi"].map(Host::alias);
        phones.update(cx, |phones, cx| phones.add(saved.to_vec(), cx))
    })
    .map_err(anyhow::Error::msg)?;

    let names: Vec<_> = states().into_iter().map(|state| state.0).collect();
    if let Some(unknown) = wanted.iter().find(|name| !names.contains(&name.as_str())) {
        anyhow::bail!("no state {unknown}; there are {}", names.join(", "));
    }
    let states = states().into_iter();
    let states =
        states.filter(|state| wanted.is_empty() || wanted.iter().any(|name| name == state.0));
    for (name, appearance, (width, height), steps) in states {
        let root = monitor.clone();
        let hosts = match name {
            "hosts-none" | "add-host-none" => no_hosts.clone(),
            "disk-analysis-streaming" => disk_host.clone(),
            name if name.starts_with("phone") => phones.clone(),
            name if name.starts_with("all-hosts") => fleet.clone(),
            _ => hosts.clone(),
        };
        let file = if steps
            .iter()
            .any(|step| matches!(step, Do::Width(_) | Do::Charts(_)))
        {
            None
        } else if name.starts_with("settings-picked-") {
            Some(SettingsFile::new(home.join(name).join("settings.json")))
        } else {
            Some(settings.clone())
        };
        let preferences = cx.update(|cx| cx.new(|_| Preferences::new(file)));
        let set = preferences.clone();
        let root = if steps.iter().any(|step| matches!(step, Do::Past)) {
            past.clone()
        } else if steps.iter().any(|step| matches!(step, Do::Churn(..))) {
            cx.update(|cx| {
                cx.new(|cx| {
                    let mut monitor = Monitor::default();
                    if let Some(pid) = own_pid {
                        monitor.track_self(pid);
                    }
                    for snapshot in full.iter().cloned() {
                        monitor.push(snapshot, cx);
                    }
                    monitor
                })
            })
        } else {
            root
        };
        let window = cx.open_window(size(px(width), px(height)), |window, cx| {
            cx.new(|cx| MainWindow::new(root.clone(), hosts, preferences, window, cx))
        })?;
        // The made-up computer has the helper installed in one picture alone.
        let look: fn(u32) -> syswatch_reader::Status = if name == "settings-helper" {
            |_| syswatch_reader::Status {
                installed: true,
                current: true,
                session: false,
            }
        } else {
            |_| syswatch_reader::Status {
                installed: false,
                current: false,
                session: false,
            }
        };
        cx.update(|cx| {
            window.update(cx, |view, _, cx| {
                view.elevation()
                    .update(cx, |elevation, _| elevation.look_with(look));
            })
        })?;
        cx.update(|cx| past.update(cx, |past, cx| past.look_at_now(cx)));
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
                Do::Type(text) => {
                    cx.update(|cx| handle.update(cx, |_, window, cx| type_into(text, window, cx)))?
                }
                Do::ScanDemo => {
                    let fixture = home.join("disk-fixture");
                    demo::disk_usage(&fixture)?;
                    point_at((250., 113.), 1, false, handle, &mut cx)?;
                    press("end", handle, &mut cx)?;
                    press("backspace", handle, &mut cx)?;
                    cx.update(|cx| {
                        handle.update(cx, |_, window, cx| {
                            type_into(&fixture.to_string_lossy(), window, cx)
                        })
                    })?;
                    press("enter", handle, &mut cx)?;
                }
                Do::DrillDisk => {
                    std::thread::sleep(Duration::from_millis(300));
                    cx.run_until_parked();
                    point_at((400., 270.), 1, false, handle, &mut cx)?;
                }
                Do::Past => {}
                Do::Width(width) => cx.update(|cx| {
                    set.update(cx, |set, cx| set.set_details_width(px(width), cx));
                }),
                Do::Charts(style) => cx.update(|cx| {
                    set.update(cx, |set, cx| set.set_charts(style, cx));
                }),
                Do::Point(x, y) => point_at((x, y), 0, false, handle, &mut cx)?,
                Do::Pick(x, y) => point_at((x, y), 1, false, handle, &mut cx)?,
                Do::CommandClick(x, y) => point_at((x, y), 1, true, handle, &mut cx)?,
                Do::Twice(x, y) => point_at((x, y), 2, false, handle, &mut cx)?,
                Do::Rest => cx.advance_clock(Duration::from_secs(1)),
                Do::Wait(duration) => cx.advance_clock(duration),
                Do::Churn(started, exited) => {
                    cx.update(|cx| {
                        root.update(cx, |monitor, cx| {
                            if let Some(snap) = monitor.latest() {
                                let next = demo::churn((**snap).clone(), started, exited);
                                monitor.push(next, cx);
                            }
                        })
                    });
                }
                Do::Measured(name, number) => {
                    let monitor: Entity<Monitor> = cx.update(|cx| {
                        window.update(cx, |view, _, cx| {
                            view.show_host(name, cx);
                            view.monitor().clone()
                        })
                    })?;
                    cx.run_until_parked();
                    cx.update(|cx| {
                        monitor.update(cx, |monitor, cx| {
                            example_minute(taken, name, number, monitor, cx);
                        })
                    });
                }
                Do::Phone(takes) => {
                    cx.update(|cx| window.update(cx, |view, _, cx| view.connect_phone(cx)))?;
                    let (port, code) = until(&mut cx, |cx| {
                        let dialog = window.read(cx).ok()?.phone()?;
                        dialog.read(cx).waiting()
                    })?;
                    if takes {
                        let phone = syswatch_pairing::Phone {
                            name: "Pixel 7".into(),
                            key: "ssh-ed25519 AAAA".into(),
                        };
                        let taken = std::thread::spawn(move || {
                            syswatch_pairing::take("127.0.0.1", port, &code, &phone)
                        });
                        let _ = taken.join();
                        until(&mut cx, |cx| {
                            let dialog = window.read(cx).ok()?.phone()?;
                            dialog.read(cx).let_in_so_far().map(|_| ())
                        })?;
                    }
                }
                Do::LetIn => {
                    cx.update(|cx| {
                        window.update(cx, |view, _, cx| {
                            if let Some(dialog) = view.phone().cloned() {
                                dialog.update(cx, |dialog, cx| dialog.let_in(cx));
                            }
                        })
                    })?;
                    until(&mut cx, |cx| {
                        let dialog = window.read(cx).ok()?.phone()?;
                        let (_, all) = dialog.read(cx).let_in_so_far()?;
                        all.then_some(())
                    })?;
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
        // Sections light up by the app's clock.
        cx.advance_clock(Duration::from_millis(300));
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
    use Do::{
        Ask, Charts, Host, LetIn, Measured, Offer, Past, Phone, Pick, Point, Press, Rest, Run,
        Twice, Type, Width,
    };
    let (dark, light) = (WindowAppearance::Dark, WindowAppearance::Light);
    let toggle = || Run(Command::Move(Step::Toggle));
    let next = || Run(Command::Move(Step::Next(1)));
    let first = || Run(Command::Move(Step::First));
    let extend = || Run(Command::Extend(Step::Next(1)));
    let show = |view| vec![Run(Command::Show(view))];
    let expand = || vec![first(), toggle(), next(), toggle(), next(), toggle()];
    let process_layout = |more: Vec<Do>| {
        let mut steps = vec![
            Run(Command::Show(View::Processes)),
            first(),
            toggle(),
            next(),
            toggle(),
        ];
        steps.extend(more);
        steps
    };
    let activity = |burst, wait: Duration| {
        let mut steps = vec![
            Run(Command::Show(View::Processes)),
            first(),
            toggle(),
            next(),
            toggle(),
            Do::Churn(1, 0),
        ];
        if burst {
            steps.extend([Rest, Do::Churn(3, 5)]);
        }
        steps.push(Do::Wait(wait));
        steps
    };
    let custom = || vec![Run(Command::AddHost), Press("shift-tab enter")];
    let live = |installable| Status::Live(Measure::Shell { installable });
    let refused = || Status::Ended("deploy@10.0.0.1: Permission denied (publickey).".into());
    let all_hosts = |more: Vec<Do>| {
        let refused = "deploy@10.0.0.4: Permission denied (publickey,password).";
        let mut steps = vec![
            Measured("web", 1),
            Measured("db", 2),
            Measured("build-mac", 3),
            Host("ci-runner-long-name", Status::Ended(refused.into()), false),
            Host("gpu", Status::Connecting, false),
            Measured("a-longer-host-name", 5),
            Run(Command::Show(View::AllHosts)),
            Run(Command::Move(Step::First)),
        ];
        steps.extend(more);
        steps
    };
    vec![
        ("overview", dark, LARGE, vec![]),
        (
            "overview-bars",
            dark,
            LARGE,
            vec![Charts(ChartStyle::Bars3)],
        ),
        (
            "overview-bars-light",
            light,
            LARGE,
            vec![Charts(ChartStyle::Bars5)],
        ),
        (
            "cpu-bars",
            dark,
            LARGE,
            vec![Charts(ChartStyle::Bars3), Run(Command::Show(View::Cpu))],
        ),
        (
            "network-bars",
            light,
            LARGE,
            vec![Charts(ChartStyle::Bars3), Run(Command::Show(View::Network))],
        ),
        (
            "disk-bars",
            dark,
            LARGE,
            vec![Charts(ChartStyle::Bars5), Run(Command::Show(View::Disk))],
        ),
        ("expanded", dark, LARGE, expand()),
        ("expanded-light", light, LARGE, expand()),
        ("cpu", dark, LARGE, show(View::Cpu)),
        ("memory", dark, LARGE, show(View::Memory)),
        ("network", light, LARGE, show(View::Network)),
        ("disk", dark, LARGE, show(View::Disk)),
        (
            "disk-analysis",
            dark,
            LARGE,
            vec![Run(Command::Show(View::Disk)), Pick(1320., 81.), Do::ScanDemo],
        ),
        (
            "disk-analysis-drill",
            dark,
            LARGE,
            vec![
                Run(Command::Show(View::Disk)),
                Pick(1320., 81.),
                Do::ScanDemo,
                Do::DrillDisk,
            ],
        ),
        (
            "disk-analysis-streaming",
            dark,
            LARGE,
            vec![
                Measured("web", 1),
                Run(Command::Show(View::Disk)),
                Pick(1320., 121.),
                Pick(1348., 159.),
            ],
        ),
        (
            "find",
            dark,
            LARGE,
            vec![Run(Command::Find), Type("sf ch"), Press("down")],
        ),
        (
            "find-light",
            light,
            LARGE,
            vec![Run(Command::Find), Type("node")],
        ),
        (
            "find-none",
            dark,
            LARGE,
            vec![Run(Command::Find), Type("qqq")],
        ),
        (
            "find-empty",
            light,
            (1120., 900.),
            vec![Run(Command::Find)],
        ),
        (
            "find-narrow",
            dark,
            (640., 900.),
            vec![Run(Command::Show(View::Processes)), Run(Command::Find), Type("store")],
        ),
        (
            "find-hosts",
            dark,
            LARGE,
            all_hosts(vec![Run(Command::Find), Type("api rustc")]),
        ),
        (
            "details-tooltip",
            dark,
            LARGE,
            vec![Point(1190., 558.), Rest],
        ),
        (
            "details-command",
            dark,
            LARGE,
            vec![Run(Command::Find), Type("python3"), Press("enter")],
        ),
        (
            "sessions-guessed",
            dark,
            LARGE,
            vec![Run(Command::Find), Type("claude"), Press("enter")],
        ),
        (
            "sessions-guessed-why",
            dark,
            LARGE,
            vec![
                Run(Command::Find),
                Type("claude"),
                Press("enter"),
                // The sessions are looked up a moment after.
                Rest,
                Point(1232., 668.),
                Rest,
            ],
        ),
        (
            "sessions-logged",
            light,
            LARGE,
            vec![Run(Command::Find), Type("codex"), Press("enter")],
        ),
        (
            "details-command-below",
            light,
            (820., 1100.),
            vec![Run(Command::Find), Type("python3"), Press("enter")],
        ),
        (
            "details-program",
            dark,
            LARGE,
            vec![Twice(1150., 532.), Twice(1150., 506.)],
        ),
        (
            "details-unfolded",
            light,
            LARGE,
            vec![Pick(1138., 558.)],
        ),
        (
            "sort-cpu",
            dark,
            LARGE,
            vec![Width(360.), Pick(638., 404.), Point(2., 2.)],
        ),
        (
            "sort-memory",
            light,
            LARGE,
            vec![
                Width(360.),
                Run(Command::Show(View::Processes)),
                Pick(845., 112.),
                first(),
                toggle(),
                Point(845., 112.),
                Rest,
            ],
        ),
        (
            "sort-age",
            dark,
            LARGE,
            vec![Width(360.), Pick(575., 404.), first(), toggle(), Point(2., 2.)],
        ),
        (
            "all-hosts-sort-age",
            light,
            LARGE,
            all_hosts(vec![Width(360.), Pick(866., 680.), Point(2., 2.)]),
        ),
        (
            "all-hosts-sort",
            dark,
            LARGE,
            all_hosts(vec![Width(360.), Pick(489., 680.), Point(2., 2.)]),
        ),
        (
            "details-wide",
            dark,
            LARGE,
            vec![Width(560.), Point(822., 700.)],
        ),
        ("details-slim", light, LARGE, vec![Width(0.)]),
        (
            "section",
            dark,
            LARGE,
            vec![Run(Command::Show(View::Processes)), first(), Point(300., 560.)],
        ),
        (
            "section-light",
            light,
            LARGE,
            vec![Run(Command::Show(View::Processes)), first(), Point(300., 560.)],
        ),
        ("processes-light", light, LARGE, process_layout(vec![])),
        (
            "processes-details-hidden",
            light,
            LARGE,
            process_layout(vec![Press("escape")]),
        ),
        (
            "processes-column-tooltip",
            light,
            LARGE,
            process_layout(vec![Point(460., 112.), Rest, Rest]),
        ),
        ("activity-one", light, LARGE, activity(false, Duration::ZERO)),
        ("activity-light", light, LARGE, activity(true, Duration::ZERO)),
        ("activity-dark", dark, LARGE, activity(true, Duration::ZERO)),
        ("activity-narrow", light, (760., 940.), activity(true, Duration::ZERO)),
        ("activity-fading", light, LARGE, activity(true, Duration::from_millis(3_600))),
        ("activity-settled", light, LARGE, activity(true, Duration::from_secs(5))),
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
        ("all-hosts", dark, LARGE, all_hosts(vec![toggle(), next(), toggle()])),
        ("all-hosts-light", light, LARGE, all_hosts(vec![])),
        (
            "all-hosts-bars",
            dark,
            LARGE,
            all_hosts(vec![Charts(ChartStyle::Bars3)]),
        ),
        (
            "all-hosts-menu",
            dark,
            LARGE,
            all_hosts(vec![toggle(), next(), Run(Command::Menu)]),
        ),
        ("all-hosts-wide", dark, (2400., 1400.), all_hosts(vec![])),
        ("all-hosts-narrow", light, (820., 820.), all_hosts(vec![])),
        ("all-hosts-smallest", dark, (640., 400.), all_hosts(vec![])),
        ("all-hosts-medium", dark, (1120., 900.), all_hosts(vec![])),
        (
            "all-hosts-machines",
            dark,
            LARGE,
            all_hosts(vec![Pick(770., 22.)]),
        ),
        (
            "self-usage-tooltip",
            dark,
            LARGE,
            vec![Point(1140., 22.), Rest],
        ),
        (
            "several",
            dark,
            LARGE,
            vec![first(), next(), extend(), extend(), Run(Command::Menu)],
        ),
        (
            "several-end",
            light,
            LARGE,
            vec![
                first(),
                next(),
                extend(),
                extend(),
                Run(Command::Menu),
                Press("down right down enter"),
            ],
        ),
        (
            "process-details",
            light,
            LARGE,
            vec![
                first(),
                toggle(),
                next(),
                toggle(),
                next(),
                toggle(),
                next(),
                toggle(),
                next(),
                next(),
            ],
        ),
        (
            "details-below",
            dark,
            (820., 1100.),
            vec![first(), toggle(), next()],
        ),
        (
            "host-past",
            dark,
            LARGE,
            vec![
                Measured("web", 2),
                Pick(220., 220.),
            ],
        ),
        (
            "all-hosts-end",
            dark,
            LARGE,
            all_hosts(vec![extend(), Run(Command::Menu), Press("down right down enter")]),
        ),
        ("shortcuts", dark, LARGE, vec![Run(Command::Shortcuts)]),
        ("settings", dark, LARGE, vec![Run(Command::Settings)]),
        ("settings-light", light, LARGE, vec![Run(Command::Settings)]),
        (
            "settings-charts",
            dark,
            LARGE,
            vec![Charts(ChartStyle::Bars5), Run(Command::Settings)],
        ),
        ("settings-helper", dark, LARGE, vec![Run(Command::Settings)]),
        (
            "settings-picked-light",
            dark,
            LARGE,
            vec![Run(Command::Settings), Pick(817., 388.)],
        ),
        (
            "settings-picked-dark",
            light,
            LARGE,
            vec![Run(Command::Settings), Pick(868., 388.)],
        ),
        (
            "settings-smallest",
            dark,
            (640., 400.),
            vec![Run(Command::Settings)],
        ),
        ("history-range", dark, LARGE, vec![Past]),
        (
            "history-point",
            dark,
            LARGE,
            vec![Past, Point(520., 170.)],
        ),
        (
            "history-look",
            dark,
            LARGE,
            vec![
                Past,
                Pick(220., 170.),
                first(),
                toggle(),
                next(),
                Run(Command::Menu),
            ],
        ),
        (
            "history-look-light",
            light,
            LARGE,
            vec![
                Past,
                Pick(220., 170.),
                Point(1150., 220.),
            ],
        ),
        (
            "history-page",
            dark,
            LARGE,
            vec![
                Past,
                Run(Command::Show(View::Network)),
                Pick(500., 350.),
                Point(900., 350.),
            ],
        ),
        (
            "history-medium",
            dark,
            (1120., 900.),
            vec![Past, Point(680., 170.)],
        ),
        (
            "history-narrow",
            light,
            (820., 820.),
            vec![Past, Pick(220., 170.)],
        ),
        (
            "history-smallest",
            dark,
            (640., 400.),
            vec![Past, Pick(220., 170.)],
        ),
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
            "row-recursive",
            dark,
            LARGE,
            vec![Do::CommandClick(43., 450.)],
        ),
        (
            "row-menu-process",
            light,
            LARGE,
            vec![
                first(),
                toggle(),
                next(),
                toggle(),
                next(),
                toggle(),
                next(),
                next(),
                Run(Command::Menu),
            ],
        ),
        (
            "row-menu-kill",
            dark,
            LARGE,
            vec![
                first(),
                toggle(),
                next(),
                Run(Command::Menu),
                Press("down right"),
            ],
        ),
        (
            "row-menu-kill-light",
            light,
            LARGE,
            vec![first(), toggle(), next(), Run(Command::Menu), Press("down right")],
        ),
        (
            "row-menu-light",
            light,
            LARGE,
            vec![first(), toggle(), next(), Run(Command::Menu)],
        ),
        (
            "kill-tooltip",
            dark,
            LARGE,
            vec![first(), toggle(), next(), Run(Command::Menu), Press("down right"), Rest],
        ),
        (
            "kill-tooltip-light",
            light,
            LARGE,
            vec![first(), toggle(), next(), Run(Command::Menu), Press("down right down down down"), Rest],
        ),
        (
            "kill-tooltip-smallest",
            dark,
            (640., 400.),
            vec![first(), Run(Command::Menu), Press("down right"), Rest],
        ),
        (
            "all-hosts-tooltip",
            light,
            LARGE,
            all_hosts(vec![extend(), Run(Command::Menu), Press("down right down"), Rest]),
        ),
        (
            "several-kill",
            light,
            LARGE,
            vec![
                first(),
                next(),
                extend(),
                extend(),
                Run(Command::Menu),
                Press("down right"),
            ],
        ),
        (
            "all-hosts-kill",
            dark,
            LARGE,
            all_hosts(vec![extend(), Run(Command::Menu), Press("down right")]),
        ),
        (
            "kill-hang-up",
            light,
            LARGE,
            vec![
                first(),
                Run(Command::Menu),
                Press("down right down down down enter"),
            ],
        ),
        (
            "row-menu-end",
            dark,
            LARGE,
            vec![first(), Run(Command::Menu), Press("down right down enter")],
        ),
        ("hosts", dark, LARGE, vec![Run(Command::ManageHosts)]),
        ("hosts-none", light, LARGE, vec![Run(Command::ManageHosts)]),
        ("phone", dark, LARGE, vec![Phone(false)]),
        ("phone-light", light, (640., 400.), vec![Phone(false)]),
        ("phone-taken", dark, LARGE, vec![Phone(true)]),
        ("phone-let-in", light, LARGE, vec![Phone(true), LetIn]),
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
            "toolbar-long-host",
            dark,
            LARGE,
            vec![Measured("ci-runner-long-name", 4)],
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

/// So long the made-up computer has been looked at: to the end of its second build.
const DEMO_SECONDS: u64 = 478;

/// Samples of this computer.
fn sampled(samples: usize) -> Vec<Snapshot> {
    let mut collector = Collector::new(500, Probes::APP);
    let sample = |_| {
        std::thread::sleep(Duration::from_millis(500));
        collector.sample()
    };
    (0..samples).map(sample).collect()
}

/// Has samples that began at one time begin at another, with all that runs in them.
fn move_to(sample: &mut Snapshot, from: SystemTime, to: SystemTime, second: u64) {
    sample.t = to + Duration::from_secs(second);
    let later = to.duration_since(from).unwrap_or_default();
    for process in &mut sample.procs {
        process.start_time = process.start_time.map(|at| at + later);
    }
}

/// Three quarters of an hour made of samples taken over a few seconds, with a burst
/// of work in it.
fn example_past(taken: &[Snapshot], past: &mut Monitor, cx: &mut gpui::Context<Monitor>) {
    const SECONDS: u64 = 45 * 60;
    let start = SystemTime::now() - Duration::from_secs(SECONDS);
    for second in 0..SECONDS {
        let Some(sample) = taken.get(second as usize / 7 % taken.len()) else {
            return;
        };
        let mut sample = sample.clone();
        let at = second as f32 / SECONDS as f32;
        let burst = (1. - ((at - 0.58) * 12.).powi(2)).max(0.);
        let wave = (at * 40.).sin() * 4. + (at * 173.).sin() * 2.;
        move_to(&mut sample, taken[0].t, start, second);
        sample.cpu.usage_pct = (12. + wave + burst * 70.).clamp(0., 100.);
        for core in &mut sample.cpu.per_core {
            *core = (*core * 0.3 + burst * 80.).clamp(0., 100.);
        }
        let grown = f64::from(burst + at * 0.5) * 0.15;
        sample.mem.used_bytes += (sample.mem.total_bytes as f64 * grown) as u64;
        sample.disk_io.write_rate = f64::from(burst * 180. + wave.abs()) * 1e6;
        for link in &mut sample.net {
            link.rx_rate = f64::from((at * 9.).sin().abs() * 12. + burst * 40.) * 1e6;
        }
        past.push(sample, cx);
    }
}

/// A minute of another machine, made of samples of this one.
fn example_minute(
    taken: &[Snapshot],
    name: &str,
    number: usize,
    monitor: &mut Monitor,
    cx: &mut gpui::Context<Monitor>,
) {
    let start = SystemTime::now() - Duration::from_secs(60);
    for second in 0..60 {
        let Some(sample) = taken.get(second % taken.len().max(1)) else {
            return;
        };
        let mut sample = sample.clone();
        let wave = (second as f32 / (3. + number as f32)).sin();
        move_to(&mut sample, taken[0].t, start, second as u64);
        sample.host.hostname = name.into();
        sample.cpu.usage_pct = (number as f32 * 17. + wave * 6.).clamp(1., 97.);
        sample.mem.total_bytes = [16, 32, 64, 128][number % 4] << 30;
        sample.mem.used_bytes = sample.mem.total_bytes / 8 * (number as u64 + 1);
        for link in &mut sample.net {
            link.rx_rate = f64::from(wave.abs() * 9e6) / number as f64;
        }
        for disk in &mut sample.disks {
            disk.usage_pct = (number as f32 * 17. + 8.).min(97.);
            disk.used_bytes = (disk.total_bytes as f64 * f64::from(disk.usage_pct) / 100.) as u64;
        }
        let mut at = 0;
        sample.procs.retain(|process| {
            at += 1;
            process.ppid <= 2 || at % (number + 1) == 0
        });
        for process in &mut sample.procs {
            process.cpu_pct *= 1. + number as f32;
        }
        monitor.push(sample, cx);
    }
    let live = Measure::Shell { installable: false };
    monitor.take(Event::Status(Status::Live(live)), cx);
}

fn type_into(text: &str, window: &mut gpui::Window, cx: &mut gpui::App) {
    for character in text.chars() {
        window.dispatch_keystroke(
            Keystroke {
                key: character.to_string(),
                key_char: Some(character.to_string()),
                ..Keystroke::default()
            },
            cx,
        );
    }
}

fn point_at(
    (x, y): (f32, f32),
    presses: usize,
    command: bool,
    window: AnyWindowHandle,
    cx: &mut HeadlessAppContext,
) -> anyhow::Result<()> {
    // What was opened is drawn by then.
    cx.update(|cx| window.update(cx, |_, window, _| window.refresh()))?;
    cx.run_until_parked();
    let position = gpui::point(px(x), px(y));
    let is_mac = cx.update(|cx| cx.platform_info().is_mac());
    let modifiers = gpui::Modifiers {
        platform: command && is_mac,
        control: command && !is_mac,
        ..Default::default()
    };
    let button = gpui::MouseButton::Left;
    let mut events = vec![PlatformInput::MouseMove(gpui::MouseMoveEvent {
        position,
        pressed_button: None,
        modifiers,
    })];
    for click_count in 1..=presses {
        events.push(PlatformInput::MouseDown(gpui::MouseDownEvent {
            button,
            position,
            modifiers,
            click_count,
            first_mouse: false,
        }));
        events.push(PlatformInput::MouseUp(gpui::MouseUpEvent {
            button,
            position,
            modifiers,
            click_count,
        }));
    }
    if presses > 0 {
        // Away again, so that only what was picked is marked.
        events.push(PlatformInput::MouseMove(gpui::MouseMoveEvent {
            position: gpui::point(px(1.), px(1.)),
            pressed_button: None,
            modifiers: gpui::Modifiers::default(),
        }));
    }
    for event in events {
        cx.update(|cx| window.update(cx, |_, window, cx| window.dispatch_event(event, cx)))?;
        cx.run_until_parked();
    }
    Ok(())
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
/// Something that becomes of itself on other threads.
fn until<T>(
    cx: &mut HeadlessAppContext,
    found: impl Fn(&mut App) -> Option<T>,
) -> anyhow::Result<T> {
    for _ in 0..1000 {
        cx.run_until_parked();
        if let Some(found) = cx.update(&found) {
            return Ok(found);
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    anyhow::bail!("nothing came of it")
}

/// A program in place of `ssh`, that reaches nothing.
fn example_ssh(home: &Path) -> anyhow::Result<PathBuf> {
    let path = home.join("ssh");
    std::fs::write(
        &path,
        "#!/bin/sh\nfor last; do :; done\nif [ \"$1\" = -G ]; then\n\
         [ \"$last\" = pi ] && proxy=\"proxycommand connect %%h\"\n\
         printf \"user me\\nhostname $last\\nport 22\\n$proxy\\n\"; exit; fi\n\
         case \"$*\" in *build*) echo \"Permission denied (publickey).\" >&2; exit 255 ;;\n\
         *web*) echo \"@@syswatch known\" ;; *) echo \"@@syswatch added\" ;; esac\n",
    )?;
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755))?;
    Ok(path)
}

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
    let program = if home.ends_with("disk-scan") {
        demo::disk_scan_ssh(home)?
    } else {
        "/nonexistent/ssh".into()
    };
    let ssh = Ssh {
        program,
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
