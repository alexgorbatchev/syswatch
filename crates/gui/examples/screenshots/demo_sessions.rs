use std::time::{Duration, SystemTime};

/// The sessions of the made-up agents: a Claude Code session with subagents that may
/// still run, and a Codex process that only logged its threads.
pub fn sessions(harness: &str, _pid: u32) -> Vec<syswatch_core::sessions::Session> {
    use syswatch_core::sessions::{Guess, Session};
    let session = |id: &str, name: &str, state: &str, guess, minutes: Option<u64>| Session {
        id: id.into(),
        name: name.into(),
        state: state.into(),
        guess,
        last_activity: minutes.map(|minutes| {
            let at = SystemTime::now() - Duration::from_secs(60 * minutes);
            at.duration_since(SystemTime::UNIX_EPOCH)
                .map_or(0, |since| since.as_millis() as u64)
        }),
    };
    match harness {
        "claude-code" => vec![
            session(
                "5f0c9a2e-checkout-flow",
                "Speed up the checkout tests",
                "working",
                None,
                None,
            ),
            session(
                "agent-a41c7e",
                "Find the slow e2e fixtures",
                "",
                Some(Guess::Unfinished),
                Some(1),
            ),
            session(
                "agent-b93d02",
                "Review the payment form",
                "",
                Some(Guess::Unfinished),
                Some(14),
            ),
        ],
        "codex" => vec![
            session(
                "019a3c1e-dark-mode",
                "Dark mode for the cart",
                "",
                Some(Guess::Logged),
                Some(3),
            ),
            session("019a2f7b-icons", "", "", Some(Guess::Logged), Some(95)),
        ],
        _ => Vec::new(),
    }
}
