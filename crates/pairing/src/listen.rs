//! The computer's end.

use std::io;
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use async_channel::{Receiver, Sender};

use crate::seal::{End, Sealed};
use crate::{code, Offer, Phone, PORT};

/// How long a phone may take for each of its messages.
const PATIENCE: Duration = Duration::from_secs(10);
/// Wrong tries a code survives.
const TRIES: u32 = 3;
/// A public key and a name are far shorter.
const LONGEST: usize = 4096;

/// What becomes of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// What to type from now on.
    Code(String),
    /// A phone was told another code.
    WrongCode,
    /// A phone took what is offered.
    Taken(Phone),
}

/// Offers something to phones that are told the code, until dropped.
pub struct Listener {
    address: SocketAddr,
    events: Receiver<Event>,
    stopped: Arc<AtomicBool>,
}

impl Listener {
    /// Listen where phones expect it, or elsewhere if that is taken.
    pub fn open(offer: Offer) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::UNSPECIFIED, PORT))
            .or_else(|_| TcpListener::bind((Ipv4Addr::UNSPECIFIED, 0)))?;
        Self::on(listener, offer)
    }

    fn on(listener: TcpListener, offer: Offer) -> io::Result<Self> {
        let address = listener.local_addr()?;
        let (events_tx, events) = async_channel::unbounded();
        let stopped = Arc::new(AtomicBool::new(false));
        let stop = Arc::clone(&stopped);
        let mut door = Door::new(offer, events_tx);
        std::thread::spawn(move || {
            // One at a time: each has one try.
            for stream in listener.incoming() {
                if stop.load(Ordering::Relaxed) {
                    return;
                }
                if let Ok(stream) = stream {
                    door.open_to(stream);
                }
            }
        });
        Ok(Self {
            address,
            events,
            stopped,
        })
    }

    /// Its port, on every address of this computer.
    pub fn port(&self) -> u16 {
        self.address.port()
    }

    /// The first is the code.
    pub fn events(&self) -> Receiver<Event> {
        self.events.clone()
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stopped.store(true, Ordering::Relaxed);
        // Wake the thread so it sees that.
        let _ = TcpStream::connect((Ipv4Addr::LOCALHOST, self.port()));
    }
}

struct Door {
    offer: Offer,
    events: Sender<Event>,
    code: String,
    wrong: u32,
}

impl Door {
    fn new(offer: Offer, events: Sender<Event>) -> Self {
        let mut this = Self {
            offer,
            events,
            code: String::new(),
            wrong: 0,
        };
        this.change_code();
        this
    }

    fn change_code(&mut self) {
        (self.code, self.wrong) = (code(), 0);
        self.tell(Event::Code(self.code.clone()));
    }

    fn tell(&self, event: Event) {
        // Nobody may be left to hear it.
        let _ = self.events.try_send(event);
    }

    fn open_to(&mut self, stream: TcpStream) {
        // What someone else sends is not worth a word.
        let Ok(heard) = self.hear(&stream) else {
            return;
        };
        let Some((phone, mut sealed)) = heard else {
            self.wrong += 1;
            self.tell(Event::WrongCode);
            if self.wrong >= TRIES {
                self.change_code();
            }
            return;
        };
        if sealed.say(&self.offer).is_ok() {
            self.tell(Event::Taken(phone));
            // It was for that phone.
            self.change_code();
        }
    }

    fn hear<'a>(
        &self,
        stream: &'a TcpStream,
    ) -> io::Result<Option<(Phone, Sealed<&'a TcpStream>)>> {
        stream.set_read_timeout(Some(PATIENCE))?;
        stream.set_write_timeout(Some(PATIENCE))?;
        let mut sealed = Sealed::agree(stream, End::Computer, &self.code)?;
        let Some(phone) = sealed.hear::<Phone>()? else {
            return Ok(None);
        };
        if phone.name.len() + phone.key.len() > LONGEST {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(Some((phone, sealed)))
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use super::*;
    use crate::{take, Problem};

    fn listener() -> Listener {
        let own = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let offer = Offer {
            computer: "desk".into(),
            ..Offer::default()
        };
        Listener::on(own, offer).unwrap()
    }

    fn phone() -> Phone {
        Phone {
            name: "Pixel".into(),
            key: "ssh-ed25519 AAAA".into(),
        }
    }

    fn code_of(listener: &Listener) -> String {
        match listener.events.recv_blocking().unwrap() {
            Event::Code(code) => code,
            other => panic!("{other:?}"),
        }
    }

    fn other_than(code: &str) -> String {
        let other = if code == "000000" { "000001" } else { "000000" };
        other.into()
    }

    #[test]
    fn a_phone_that_knows_the_code_takes_the_offer() {
        let listener = listener();
        let code = code_of(&listener);
        let offer = take("127.0.0.1", listener.port(), &code, &phone()).unwrap();
        assert_eq!(offer.computer, "desk");
        let taken = listener.events().recv_blocking().unwrap();
        assert_eq!(taken, Event::Taken(phone()));
        // The code is spent.
        let next = code_of(&listener);
        if next != code {
            let again = take("127.0.0.1", listener.port(), &code, &phone());
            assert_eq!(again.unwrap_err(), Problem::WrongCode);
        }
    }

    #[test]
    fn wrong_codes_run_out() {
        let listener = listener();
        let code = code_of(&listener);
        let wrong = other_than(&code);
        for _ in 0..TRIES {
            let outcome = take("127.0.0.1", listener.port(), &wrong, &phone());
            assert_eq!(outcome.unwrap_err(), Problem::WrongCode);
            assert_eq!(listener.events.recv_blocking().unwrap(), Event::WrongCode);
        }
        code_of(&listener);
        assert!(listener.events.is_empty());
    }

    #[test]
    fn what_is_no_phone_uses_up_no_try() {
        let listener = listener();
        let code = code_of(&listener);
        for _ in 0..TRIES {
            let mut stream = TcpStream::connect(("127.0.0.1", listener.port())).unwrap();
            stream.write_all(b"GET / HTTP/1.1\r\n\r\n").unwrap();
        }
        let long = Phone {
            name: "x".repeat(LONGEST),
            ..phone()
        };
        assert!(take("127.0.0.1", listener.port(), &code, &long).is_err());
        assert!(take("127.0.0.1", listener.port(), &code, &phone()).is_ok());
    }

    #[test]
    fn it_stops_with_its_handle() {
        let listener = listener();
        let port = listener.port();
        drop(listener);
        let started = std::time::Instant::now();
        while TcpStream::connect(("127.0.0.1", port)).is_ok() {
            assert!(started.elapsed() < Duration::from_secs(10), "still listens");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_taken_port_is_not_waited_for() {
        let first = Listener::open(Offer::default()).unwrap();
        let second = Listener::open(Offer::default()).unwrap();
        assert_ne!(first.port(), second.port());
    }
}
