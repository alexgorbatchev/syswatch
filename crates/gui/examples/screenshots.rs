//! Render the app's states to PNG files without a display.
//!
//! `cargo run -p syswatch-gui --example screenshots -- <directory> [samples]`

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Context as _;
use gpui::{px, size, AppContext as _, HeadlessAppContext, WindowAppearance};
use syswatch_core::collect::{Collector, Probes};
use syswatch_core::process_tree::Step;
use syswatch_gui::command::{Command, View};
use syswatch_gui::monitor::Monitor;
use syswatch_gui::theme;
use syswatch_gui::window::MainWindow;

/// A name, an appearance, a window size and what to do first.
type State<'a> = (&'static str, WindowAppearance, (f32, f32), &'a [Command]);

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
    for _ in 0..samples {
        std::thread::sleep(Duration::from_millis(500));
        let snapshot = collector.sample();
        cx.update(|cx| monitor.update(cx, |monitor, cx| monitor.push(snapshot, cx)));
    }

    let toggle = Command::Move(Step::Toggle);
    let next = Command::Move(Step::Next(1));
    let (dark, light) = (WindowAppearance::Dark, WindowAppearance::Light);
    let expand: &[Command] = &[
        Command::Move(Step::First),
        toggle,
        next,
        toggle,
        next,
        toggle,
    ];
    let states: [State; 12] = [
        ("overview", dark, (1400., 940.), &[]),
        ("expanded", dark, (1400., 940.), expand),
        ("expanded-light", light, (1400., 940.), expand),
        ("cpu", dark, (1400., 940.), &[Command::Show(View::Cpu)]),
        (
            "memory",
            dark,
            (1400., 940.),
            &[Command::Show(View::Memory)],
        ),
        (
            "network",
            light,
            (1400., 940.),
            &[Command::Show(View::Network)],
        ),
        ("disk", dark, (1400., 940.), &[Command::Show(View::Disk)]),
        (
            "processes",
            dark,
            (1400., 940.),
            &[
                Command::Show(View::Processes),
                Command::Move(Step::First),
                next,
                toggle,
                next,
                toggle,
                next,
                toggle,
            ],
        ),
        ("shortcuts", dark, (1400., 940.), &[Command::Shortcuts]),
        ("wide", dark, (2400., 1400.), &[]),
        ("narrow", light, (820., 820.), &[]),
        ("smallest", dark, (640., 400.), &[Command::Pause]),
    ];
    for (name, appearance, (width, height), commands) in states {
        let root = monitor.clone();
        let window = cx.open_window(size(px(width), px(height)), |window, cx| {
            cx.new(|cx| MainWindow::new(root, window, cx))
        })?;
        cx.run_until_parked();
        // Opening a window takes the test platform's appearance.
        cx.update(|cx| theme::follow(appearance, cx));
        for &command in commands {
            cx.update(|cx| window.update(cx, |view, _, cx| view.run(command, cx)))?;
            cx.run_until_parked();
        }
        // Chevrons turn in real time, and end on the frame after.
        std::thread::sleep(Duration::from_millis(300));
        cx.update(|cx| {
            window.update(cx, |view, _, cx| {
                cx.notify();
                view.processes().update(cx, |_, cx| cx.notify());
            })
        })?;
        cx.run_until_parked();
        let path = directory.join(format!("{name}.png"));
        cx.capture_screenshot(window.into())?
            .save(&path)
            .with_context(|| format!("write {}", path.display()))?;
        println!("{}", path.display());
    }
    Ok(())
}
