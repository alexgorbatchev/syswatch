//! What the app does again and again.

use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Context as _;
use gpui::{
    px, size, AppContext as _, Entity, HeadlessAppContext, PlatformTextSystem, WindowHandle,
};
use syswatch_core::collect::{Collector, Probes};
use syswatch_core::config::ChartStyle;
use syswatch_core::remote::{Event, Host, Measure, Ssh, Status};
use syswatch_gui::command::{Command, View};
use syswatch_gui::hosts::Hosts;
use syswatch_gui::monitor::Monitor;
use syswatch_gui::preferences::Preferences;
use syswatch_gui::window::MainWindow;

use crate::machine;
use crate::meter::{children_cost, cost, Cost, Reference};
use crate::report::{Budget, Row};

/// How much of it there is.
#[derive(Debug, Clone, Copy)]
pub struct Size {
    /// On each machine shown.
    pub processes: u32,
    /// Seconds each machine was measured before.
    pub past: u64,
    /// Other machines.
    pub hosts: usize,
    /// Threads that only wait, as a machine has many of.
    pub threads: usize,
    /// How often it is done.
    pub runs: usize,
    /// Seconds the programs sampling starts are watched.
    pub children_seconds: u64,
}

impl Size {
    /// What budgets are for.
    pub const FULL: Self = Self {
        processes: 800,
        past: 900,
        hosts: 4,
        threads: 1000,
        runs: 12,
        children_seconds: 20,
    };
}

const SECOND: Duration = Duration::from_secs(1);
/// Seconds drawn in one run. What happens more rarely is among them.
const SECONDS: u64 = 5;

/// What lays text out. macOS gives its own to the main thread only.
pub type Text = Arc<dyn PlatformTextSystem>;

/// All of it.
pub fn all(size: Size, text: Text) -> anyhow::Result<Vec<Row>> {
    let mut rows = vec![sampling(size)?, children(size)];
    rows.extend(drawing(size, text)?);
    Ok(rows)
}

/// Looking at this computer, which the app does beside everything else.
fn sampling(size: Size) -> anyhow::Result<Row> {
    // They end when nobody is left to wait for.
    let waited_for = Arc::new(std::sync::Barrier::new(size.threads + 1));
    let waiting: Vec<_> = (0..size.threads)
        .map(|_| {
            let waited_for = waited_for.clone();
            std::thread::Builder::new()
                .stack_size(64 << 10)
                .spawn(move || {
                    waited_for.wait();
                })
        })
        .collect::<Result<_, _>>()
        .context("start waiting threads")?;
    let mut collector = Collector::new(1000, Probes::APP);
    let mut now = Instant::now();
    let processes = processes();
    let (cost, slowness) = Reference::System.compare(size.runs, || {
        cost(|| {
            for _ in 0..machine::SCAN {
                now += SECOND;
                collector.sample_at(now);
            }
        })
    });
    waited_for.wait();
    for thread in waiting {
        let _ = thread.join();
    }
    Ok(Row {
        name: format!("Sampling this computer ({processes} processes)"),
        every: SECOND * machine::SCAN as u32,
        cost,
        slowness,
        budget: Budget {
            time: SAMPLING + SAMPLING_PROCESS * processes,
            allocations: None,
        },
    })
}

/// What the programs sampling starts take while the app samples once a second, as it
/// does: `nettop` on macOS, which streams what each process sends and receives, and
/// any command a reading needs. They run on their own clock, so the seconds are real.
fn children(size: Size) -> Row {
    let mut collector = Collector::new(1000, Probes::APP);
    let mut sample_for = |seconds: u64| {
        let start = Instant::now();
        for second in 1..=seconds {
            collector.sample();
            let next = start + SECOND * second as u32;
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
        }
    };
    // Long-running ones start after a few samples, and once started run on.
    sample_for(CHILDREN_START);
    let (cost, slowness) =
        Reference::System.compare(1, || children_cost(|| sample_for(size.children_seconds)));
    Row {
        name: "Programs sampling starts".into(),
        every: SECOND * size.children_seconds as u32,
        cost,
        slowness,
        budget: Budget {
            time: CHILDREN * size.children_seconds as u32,
            allocations: None,
        },
    }
}

/// Seconds the programs sampling starts are given to start.
const CHILDREN_START: u64 = 4;
/// What they may take a second. A `nettop` that works takes under 2% of one core.
const CHILDREN: Duration = Duration::from_millis(30);

/// What sampling may take, and for each process. macOS asks the kernel for each
/// rather than reading files, which compares differently.
const SAMPLING: Duration = Duration::from_millis(if cfg!(target_os = "macos") { 10 } else { 6 });
const SAMPLING_PROCESS: Duration = Duration::from_micros(if cfg!(target_os = "macos") {
    120
} else {
    // One read for a thread of the kernel, six for a program.
    36
});

/// Processes there are to look at, the kernel's own among them.
fn processes() -> u32 {
    let listed = std::fs::read_dir("/proc").into_iter().flatten().flatten();
    let listed = listed.filter(|entry| {
        let name = entry.file_name();
        name.to_string_lossy()
            .bytes()
            .all(|byte| byte.is_ascii_digit())
    });
    match listed.count() {
        0 => Collector::new(1000, Probes::PROCESSES).sample().procs.len() as u32,
        listed => listed as u32,
    }
}

/// Taking samples in and drawing them.
fn drawing(size: Size, text: Text) -> anyhow::Result<Vec<Row>> {
    let mut app = App::open(size, text)?;
    let mut rows = Vec::new();
    for (name, view, style, budget) in [
        (
            "Overview",
            View::Overview,
            ChartStyle::Lines,
            Budget {
                time: Duration::from_millis(25),
                // Includes Network and Disk readouts and mirrored lines beside CPU and Memory.
                allocations: Some(51_600),
            },
        ),
        (
            "All Hosts",
            View::AllHosts,
            ChartStyle::Lines,
            Budget {
                time: Duration::from_millis(44),
                allocations: Some(104_000),
            },
        ),
        (
            "Overview, bars",
            View::Overview,
            ChartStyle::Bars3,
            Budget {
                time: Duration::from_millis(25),
                allocations: Some(48_000),
            },
        ),
        (
            "All Hosts, bars",
            View::AllHosts,
            ChartStyle::Bars3,
            Budget {
                time: Duration::from_millis(60),
                allocations: Some(98_000),
            },
        ),
    ] {
        app.charts(style);
        app.show(view)?;
        // What is drawn for the first time is not drawn again.
        app.seconds(SECONDS);
        let (cost, slowness) = Reference::Memory.compare(size.runs, || app.seconds(SECONDS));
        rows.push(Row {
            name: format!("{name} ({} processes a machine)", size.processes),
            every: SECOND,
            slowness,
            cost: Cost {
                time: cost.time / SECONDS as u32,
                allocations: cost.allocations / SECONDS,
            },
            budget,
        });
    }
    Ok(rows)
}

/// The app with its window, drawn to nowhere but with real text.
struct App {
    /// Every machine, by name. They go before the app they are of.
    machines: Vec<(String, Entity<Monitor>)>,
    preferences: Entity<Preferences>,
    cx: HeadlessAppContext,
    window: WindowHandle<MainWindow>,
    processes: u32,
    second: u64,
}

impl App {
    fn open(size_: Size, text: Text) -> anyhow::Result<Self> {
        let mut cx = HeadlessAppContext::with_asset_source(text, Arc::new(ely_core::Assets));
        cx.update(syswatch_gui::init)?;
        let own = cx.update(|cx| {
            cx.new(|_| {
                let mut monitor = Monitor::default();
                // Measure the title-bar readout using the first synthetic tool and its helpers.
                monitor.track_self(100);
                monitor
            })
        });
        // Reaches nothing and saves nowhere.
        let ssh = Ssh {
            program: "/nonexistent/ssh".into(),
            askpass: None,
            helpers: Default::default(),
            tick_ms: 1000,
        };
        let hosts = cx.update(|cx| cx.new(|_| Hosts::new(None, ssh, None)));
        let names: Vec<_> = (0..size_.hosts).map(|at| format!("host{at}")).collect();
        let saved = names.iter().map(Host::alias).collect();
        cx.update(|cx| hosts.update(cx, |hosts, cx| hosts.add(saved, cx)))
            .map_err(anyhow::Error::msg)?;
        let preferences = cx.update(|cx| cx.new(|_| Preferences::new(None)));
        let (monitor, saved, kept) = (own.clone(), hosts, preferences.clone());
        // Wide enough for the lines of every row on every machine.
        let window = cx.open_window(size(px(2400.), px(940.)), |window, cx| {
            cx.new(|cx| MainWindow::new(monitor, saved, kept, window, cx))
        })?;
        cx.run_until_parked();
        let mut machines = vec![("box".to_owned(), own)];
        for name in names {
            let monitor = cx.update(|cx| {
                window.update(cx, |view, _, cx| {
                    view.show_host(&name, cx);
                    view.monitor().clone()
                })
            })?;
            // Its own connection has failed by then.
            cx.run_until_parked();
            let live = Status::Live(Measure::Shell { installable: false });
            cx.update(|cx| {
                monitor.update(cx, |monitor, cx| monitor.take(Event::Status(live), cx));
            });
            machines.push((name, monitor));
        }
        cx.update(|cx| window.update(cx, |view, _, cx| view.show_this_computer(cx)))?;
        let mut app = Self {
            cx,
            window,
            preferences,
            machines,
            processes: size_.processes,
            second: 0,
        };
        app.past(size_.past);
        Ok(app)
    }

    /// Draw the large charts like this.
    fn charts(&mut self, style: ChartStyle) {
        self.cx.update(|cx| {
            self.preferences
                .update(cx, |preferences, cx| preferences.set_charts(style, cx));
        });
        self.cx.run_until_parked();
    }

    fn show(&mut self, view: View) -> anyhow::Result<()> {
        let window = self.window;
        self.cx.update(|cx| {
            window.update(cx, |main, window, cx| {
                main.run(Command::Show(view), window, cx);
            })
        })?;
        self.cx.run_until_parked();
        Ok(())
    }

    /// Let this many seconds have passed before anything was drawn.
    fn past(&mut self, seconds: u64) {
        for (name, monitor) in &self.machines {
            self.cx.update(|cx| {
                monitor.update(cx, |monitor, cx| {
                    for second in 1..=seconds {
                        monitor.push(machine::at(second, self.processes, name), cx);
                    }
                })
            });
        }
        self.second = seconds;
    }

    /// Let this many seconds pass, each with a sample of every machine, and tell
    /// what taking them in and drawing them took.
    fn seconds(&mut self, seconds: u64) -> Cost {
        let mut samples = Vec::new();
        for _ in 0..seconds {
            self.second += 1;
            for (name, monitor) in &self.machines {
                let sample = machine::at(self.second, self.processes, name);
                samples.push((monitor.clone(), sample));
            }
        }
        // They measure themselves one after the other.
        let apart = SECOND / self.machines.len() as u32;
        cost(|| {
            for (monitor, sample) in samples {
                self.cx.update(|cx| {
                    monitor.update(cx, |monitor, cx| monitor.push(sample, cx));
                });
                self.cx.run_until_parked();
                self.cx.advance_clock(apart);
                self.cx.run_until_parked();
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::PoisonError;

    use super::*;
    use crate::meter::STARTING;

    fn text() -> Text {
        gpui_platform::current_platform(true).text_system()
    }

    const SMALL: Size = Size {
        processes: 60,
        past: 3,
        hosts: 2,
        threads: 4,
        runs: 2,
        children_seconds: 2,
    };

    #[test]
    fn programs_sampling_starts_are_measured() {
        let _alone = STARTING.lock().unwrap_or_else(PoisonError::into_inner);
        let row = children(SMALL);
        assert_eq!(row.name, "Programs sampling starts");
        assert_eq!(row.every, SECOND * 2);
        assert_eq!(row.budget.time, CHILDREN * 2);
        // Only macOS starts one that runs on: nettop.
        if cfg!(target_os = "macos") {
            assert!(row.cost.time > Duration::ZERO, "{row:?}");
        }
        assert!(row.cost.time < row.budget.time, "{row:?}");
    }

    #[test]
    #[cfg_attr(target_os = "macos", ignore = "tests run off the main thread")]
    fn all_of_it_is_measured() {
        let _alone = STARTING.lock().unwrap_or_else(PoisonError::into_inner);
        let rows = all(SMALL, text()).unwrap();
        let names: Vec<_> = rows.iter().map(|row| row.name.as_str()).collect();
        assert!(
            names[0].starts_with("Sampling this computer ("),
            "{names:?}"
        );
        assert_eq!(
            names[1..],
            [
                "Programs sampling starts",
                "Overview (60 processes a machine)",
                "All Hosts (60 processes a machine)",
                "Overview, bars (60 processes a machine)",
                "All Hosts, bars (60 processes a machine)"
            ]
        );
        // Linux samples without starting programs.
        for row in rows.iter().filter(|row| row.name != names[1]) {
            assert!(row.cost.time > Duration::ZERO && row.cost.allocations > 0);
        }
    }

    #[test]
    #[cfg_attr(target_os = "macos", ignore = "tests run off the main thread")]
    fn each_second_is_drawn() {
        let mut app = App::open(SMALL, text()).unwrap();
        for view in [View::Overview, View::AllHosts] {
            app.show(view).unwrap();
            app.seconds(2);
            let drawn = app.seconds(1).allocations;
            let hidden = app.cx.update(|cx| cx.new(|_| Monitor::default()));
            let shown = std::mem::replace(&mut app.machines, vec![("box".into(), hidden)]);
            // What was told before, including 5s activity pulses, may still wait to be drawn.
            app.seconds(5);
            let taken = app.seconds(1).allocations;
            app.machines = shown;
            assert!(drawn > taken * 4, "{view:?}: {drawn} and {taken}");
        }
    }
}
