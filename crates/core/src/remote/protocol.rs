//! What the two ends say to each other: one JSON object a line.

use serde::{Deserialize, Serialize};

use crate::collect::Snapshot;
use crate::signal::{Refusal, Signal, Target};

/// Raised by any change that makes an older helper unreadable, so the app
/// replaces it instead of misreading it.
pub const PROTOCOL: u32 = 2;

/// Asked of a helper.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Request {
    Pause(bool),
    Signal {
        signal: Signal,
        targets: Vec<Target>,
    },
}

/// Said by a helper.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reply {
    /// Always first.
    Hello {
        version: String,
    },
    Sample(Box<Snapshot>),
    /// The answer to a [`Request::Signal`].
    Signalled {
        signal: Signal,
        asked: usize,
        refusals: Vec<Refusal>,
    },
}

/// One line for `message`.
pub(super) fn line(message: &impl Serialize) -> serde_json::Result<Vec<u8>> {
    let mut line = serde_json::to_vec(message)?;
    line.push(b'\n');
    Ok(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A helper already installed elsewhere speaks these bytes. When one of
    /// them has to change, raise [`PROTOCOL`].
    #[test]
    fn the_wire_format_is_stable() {
        let target = Target {
            pid: 7,
            start: Some(std::time::UNIX_EPOCH + std::time::Duration::from_secs(5)),
            name: "zed".into(),
        };
        let written = |message: &dyn Fn() -> Vec<u8>| String::from_utf8(message()).unwrap();
        assert_eq!(
            written(&|| line(&Request::Pause(true)).unwrap()),
            "{\"pause\":true}\n"
        );
        assert_eq!(
            written(&|| line(&Request::Signal {
                signal: Signal::Kill,
                targets: vec![target.clone()]
            })
            .unwrap()),
            "{\"signal\":{\"signal\":\"kill\",\"targets\":[{\"pid\":7,\"start\":\
             {\"secs_since_epoch\":5,\"nanos_since_epoch\":0},\"name\":\"zed\"}]}}\n"
        );
        for (signal, written) in [
            (Signal::Terminate, "terminate"),
            (Signal::Interrupt, "interrupt"),
            (Signal::HangUp, "hang_up"),
            (Signal::Quit, "quit"),
            (Signal::Abort, "abort"),
            (Signal::Pause, "pause"),
            (Signal::Resume, "resume"),
            (Signal::User1, "user1"),
            (Signal::User2, "user2"),
        ] {
            assert_eq!(serde_json::to_value(signal).unwrap(), written);
        }
        assert_eq!(
            written(&|| line(&Reply::Hello {
                version: "1".into()
            })
            .unwrap()),
            "{\"hello\":{\"version\":\"1\"}}\n"
        );
        assert_eq!(
            written(&|| line(&Reply::Signalled {
                signal: Signal::Terminate,
                asked: 1,
                refusals: Vec::new()
            })
            .unwrap()),
            "{\"signalled\":{\"signal\":\"terminate\",\"asked\":1,\"refusals\":[]}}\n"
        );
    }

    /// The helper may be older or newer than the app within one protocol.
    #[test]
    fn a_snapshot_survives_the_trip() {
        let mut snap = Snapshot::default();
        snap.host.hostname = "box".into();
        snap.cpu.per_core = vec![1.5, 2.5];
        let sent = line(&Reply::Sample(Box::new(snap.clone()))).unwrap();
        let Reply::Sample(read) = serde_json::from_slice(&sent).unwrap() else {
            panic!("another message");
        };
        assert_eq!(format!("{read:?}"), format!("{snap:?}"));
    }
}
