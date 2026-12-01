//! The phone's end.

use std::io;
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

use crate::seal::{End, Sealed};
use crate::{Offer, Phone};

/// How long a computer may take to be reached, and for each of its messages.
const PATIENCE: Duration = Duration::from_secs(10);

/// Why nothing was taken.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// The computer shows another code.
    WrongCode,
    Unreachable(String),
    /// Something else answers there.
    NotSyswatch,
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::WrongCode => f.write_str("That is not the code the computer shows"),
            Self::Unreachable(why) => write!(f, "The computer cannot be reached: {why}"),
            Self::NotSyswatch => f.write_str("No SysWatch that can be paired with answers there"),
        }
    }
}

/// Take what the computer at `host` offers to who knows its code.
pub fn take(host: &str, port: u16, code: &str, phone: &Phone) -> Result<Offer, Problem> {
    let unreachable = |error: io::Error| Problem::Unreachable(error.to_string());
    let stream = connect(host, port).map_err(unreachable)?;
    let patience = Some(PATIENCE);
    stream.set_read_timeout(patience).map_err(unreachable)?;
    stream.set_write_timeout(patience).map_err(unreachable)?;
    let mut sealed = Sealed::agree(&stream, End::Phone, code).map_err(|_| Problem::NotSyswatch)?;
    sealed.say(phone).map_err(unreachable)?;
    match sealed.hear() {
        Ok(Some(offer)) => Ok(offer),
        // It ends without a word where the code is another.
        Ok(None) => Err(Problem::WrongCode),
        Err(error) if ends(error.kind()) => Err(Problem::WrongCode),
        Err(error) if error.kind() == io::ErrorKind::InvalidData => Err(Problem::NotSyswatch),
        Err(error) => Err(unreachable(error)),
    }
}

fn ends(kind: io::ErrorKind) -> bool {
    use io::ErrorKind::{ConnectionAborted, ConnectionReset, UnexpectedEof};
    matches!(kind, ConnectionAborted | ConnectionReset | UnexpectedEof)
}

fn connect(host: &str, port: u16) -> io::Result<TcpStream> {
    let mut failed = io::Error::new(io::ErrorKind::NotFound, "it has no address");
    for address in (host, port).to_socket_addrs()? {
        match TcpStream::connect_timeout(&address, PATIENCE) {
            Ok(stream) => return Ok(stream),
            Err(error) => failed = error,
        }
    }
    Err(failed)
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;
    use std::net::TcpListener;

    use super::*;

    fn phone() -> Phone {
        Phone {
            name: "Pixel".into(),
            key: "key".into(),
        }
    }

    /// What is said of a computer that does `then` with the connection.
    fn with(then: fn(TcpStream)) -> Problem {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let computer = std::thread::spawn(move || then(listener.accept().unwrap().0));
        let problem = take("127.0.0.1", port, "123456", &phone()).unwrap_err();
        computer.join().unwrap();
        problem
    }

    #[test]
    fn problems_say_what_is_wrong() {
        assert_eq!(
            with(|mut stream| stream.write_all(&[b'x'; 64]).unwrap()),
            Problem::NotSyswatch
        );
        let pretends = with(|stream| {
            let mut sealed = Sealed::agree(&stream, End::Computer, "654321").unwrap();
            assert_eq!(sealed.hear::<Phone>().unwrap(), None);
            sealed.say(&Offer::default()).unwrap();
        });
        assert_eq!(
            pretends,
            Problem::WrongCode,
            "an offer of one who knows it not"
        );
        let odd = with(|stream| {
            let mut sealed = Sealed::agree(&stream, End::Computer, "123456").unwrap();
            sealed.hear::<Phone>().unwrap();
            sealed.say(&"what?").unwrap();
        });
        assert_eq!(odd, Problem::NotSyswatch);
        let gone = take("127.0.0.1", 1, "123456", &phone()).unwrap_err();
        assert!(matches!(gone, Problem::Unreachable(_)), "{gone:?}");
        for problem in [pretends, odd, gone] {
            assert!(!problem.to_string().is_empty());
        }
    }
}
