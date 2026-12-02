//! The far end of a connection.

use std::io::{self, BufRead, Write};
use std::sync::mpsc::{self, SyncSender};

use super::protocol::{line, Reply, Request};
use crate::collect::{CollectorHandle, Probes, Snapshot};
use crate::signal;

enum Incoming {
    Request(Request),
    Sample(Box<Snapshot>),
    /// The other end is gone.
    Closed,
}

/// Sample this machine every `tick_ms` into `out` and carry out the requests in
/// `input`, until it ends.
pub fn serve(
    input: impl BufRead + Send + 'static,
    mut out: impl Write,
    tick_ms: u64,
) -> io::Result<()> {
    let collector = CollectorHandle::spawn(tick_ms, Probes::APP);
    // One message of either kind waits; a slow reader slows the sampling down.
    let (tx, rx) = mpsc::sync_channel(1);
    let (requests, samples) = (tx.clone(), tx);
    // Both threads end with the channel: one when it next reads a line, which
    // the end of the input guarantees, and one with the collector.
    std::thread::spawn(move || read(input, &requests));
    let snapshots = collector.snapshots();
    std::thread::spawn(move || {
        while let Ok(snapshot) = snapshots.recv_blocking() {
            if samples.send(Incoming::Sample(Box::new(snapshot))).is_err() {
                return;
            }
        }
    });
    let mut say = |reply: &Reply| {
        out.write_all(&line(reply)?)?;
        out.flush()
    };
    say(&Reply::Hello {
        version: env!("CARGO_PKG_VERSION").into(),
    })?;
    let mut paused = false;
    while let Ok(incoming) = rx.recv() {
        match incoming {
            Incoming::Sample(snapshot) => {
                if !paused {
                    say(&Reply::Sample(snapshot))?;
                }
            }
            Incoming::Request(Request::Pause(value)) => {
                paused = value;
                collector.set_paused(value);
            }
            Incoming::Request(Request::Signal { signal, targets }) => say(&Reply::Signalled {
                signal,
                asked: targets.len(),
                refusals: signal::send(signal, &targets),
            })?,
            Incoming::Closed => break,
        }
    }
    Ok(())
}

/// Pass requests on. A line that is not one is from a newer app; skipping it
/// keeps the samples coming.
fn read(input: impl BufRead, requests: &SyncSender<Incoming>) {
    for line in input.lines().map_while(Result::ok) {
        if let Ok(request) = serde_json::from_str(&line) {
            if requests.send(Incoming::Request(request)).is_err() {
                return;
            }
        }
    }
    let _ = requests.send(Incoming::Closed);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::signal::{Signal, Target};
    use std::io::{BufReader, PipeReader, PipeWriter};
    use std::time::{Duration, Instant};

    struct Served {
        input: Option<PipeWriter>,
        output: BufReader<PipeReader>,
        thread: Option<std::thread::JoinHandle<io::Result<()>>>,
    }

    impl Served {
        fn start() -> Self {
            let (from_app, input) = io::pipe().unwrap();
            let (output, to_app) = io::pipe().unwrap();
            let thread = std::thread::spawn(move || serve(BufReader::new(from_app), to_app, 100));
            Self {
                input: Some(input),
                output: BufReader::new(output),
                thread: Some(thread),
            }
        }

        fn ask(&mut self, text: &str) {
            let input = self.input.as_mut().unwrap();
            input.write_all(text.as_bytes()).unwrap();
        }

        fn reply(&mut self) -> Reply {
            let mut line = String::new();
            self.output.read_line(&mut line).unwrap();
            serde_json::from_str(&line).unwrap()
        }

        fn reply_where<T>(&mut self, want: impl Fn(Reply) -> Option<T>) -> T {
            let started = Instant::now();
            loop {
                if let Some(found) = want(self.reply()) {
                    return found;
                }
                assert!(started.elapsed() < Duration::from_secs(10), "no reply");
            }
        }
    }

    #[test]
    fn it_greets_samples_and_ends_with_its_input() {
        let mut served = Served::start();
        assert!(matches!(served.reply(), Reply::Hello { .. }));
        let sample = served.reply_where(|reply| match reply {
            Reply::Sample(sample) => Some(sample),
            _ => None,
        });
        assert!(!sample.procs.is_empty());
        assert!(!sample.host.hostname.is_empty());
        served.input.take();
        let ended = served.thread.take().unwrap();
        // It may be writing a sample until then.
        let drain = std::thread::spawn(move || served.output.lines().count());
        ended.join().unwrap().unwrap();
        drain.join().unwrap();
    }

    #[test]
    fn it_signals_and_reports_refusals() {
        let mut served = Served::start();
        let request = Request::Signal {
            signal: Signal::Terminate,
            targets: vec![Target {
                pid: 1,
                start: None,
                name: "init".into(),
            }],
        };
        // Something it does not understand comes first.
        served.ask("{\"dance\":true}\n");
        served.ask(&String::from_utf8(line(&request).unwrap()).unwrap());
        let (asked, refusals) = served.reply_where(|reply| match reply {
            Reply::Signalled {
                asked, refusals, ..
            } => Some((asked, refusals)),
            _ => None,
        });
        assert_eq!(asked, 1);
        assert_eq!(refusals[0].target.pid, 1);
    }

    #[test]
    fn a_pause_stops_the_samples() {
        let mut served = Served::start();
        served.reply_where(|reply| matches!(reply, Reply::Sample(_)).then_some(()));
        served.ask("{\"pause\":true}\n");
        std::thread::sleep(Duration::from_millis(500));
        // Whatever was under way is followed by the answer, not more samples.
        served.ask("{\"signal\":{\"signal\":\"kill\",\"targets\":[]}}\n");
        served.reply_where(|reply| matches!(reply, Reply::Signalled { .. }).then_some(()));
        std::thread::sleep(Duration::from_millis(500));
        served.ask("{\"signal\":{\"signal\":\"kill\",\"targets\":[]}}\n");
        assert!(
            matches!(served.reply(), Reply::Signalled { .. }),
            "a paused helper kept sampling"
        );
    }

    #[test]
    fn a_reader_that_left_ends_it() {
        let mut served = Served::start();
        served.reply();
        let thread = served.thread.take().unwrap();
        let input = served.input.take();
        drop(served);
        assert!(thread.join().unwrap().is_err());
        drop(input);
    }
}
