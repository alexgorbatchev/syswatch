//! What Linux writes in `/proc`, read as text wherever it came from: this
//! machine's files, or what a host printed.

/// An interface's name and the bytes it received and sent, from a line of
/// `/proc/net/dev`.
pub(crate) fn interface(line: &str) -> Option<(&str, (u64, u64))> {
    let (name, counters) = line.split_once(':')?;
    let mut counters = counters.split_whitespace();
    let received = counters.next()?.parse().ok()?;
    let sent = counters.nth(7)?.parse().ok()?;
    Some((name.trim(), (received, sent)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interfaces_tell_bytes_received_and_sent() {
        let text = "\
Inter-|   Receive                                                |  Transmit
 face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed
    lo: 1000 10 0 0 0 0 0 0 1000 10 0 0 0 0 0 0
  lan0:12345 67 0 0 0 0 0 8 54321 76 0 0 0 0 0 0
";
        let found: Vec<_> = text.lines().filter_map(interface).collect();
        assert_eq!(found, [("lo", (1000, 1000)), ("lan0", (12345, 54321))]);
    }
}
