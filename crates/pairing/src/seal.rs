//! Messages that only both ends of a pairing can read.

use std::io::{self, Read, Write};

use chacha20poly1305::aead::{Aead as _, KeyInit as _};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use hkdf::Hkdf;
use serde::de::DeserializeOwned;
use serde::Serialize;
use sha2::Sha256;
use spake2::{Ed25519Group, Identity, Password, Spake2};

/// Both ends say it first. Another version is another protocol.
const HELLO: &[u8] = b"syswatch pairing 1\n";
/// More than any message.
const LONGEST: usize = 1024 * 1024;
/// What a key of the exchange takes.
const LONGEST_KEY: usize = 64;

/// Which end this is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Phone,
    Computer,
}

/// What ends have in common after they were told the same code.
pub struct Sealed<S> {
    stream: S,
    own: ChaCha20Poly1305,
    other: ChaCha20Poly1305,
    said: u64,
    heard: u64,
}

impl<S: Read + Write> Sealed<S> {
    /// Agree on a key. Ends that were told different codes each get another, which
    /// shows in the first message.
    pub fn agree(mut stream: S, end: End, code: &str) -> io::Result<Self> {
        let password = Password::new(code);
        let names = (Identity::new(b"phone"), Identity::new(b"computer"));
        let (state, share) = match end {
            End::Phone => Spake2::<Ed25519Group>::start_a(&password, &names.0, &names.1),
            End::Computer => Spake2::<Ed25519Group>::start_b(&password, &names.0, &names.1),
        };
        // The phone speaks first, so nobody is answered who does not know how.
        let theirs = match end {
            End::Phone => {
                stream.write_all(HELLO)?;
                write(&mut stream, &share)?;
                greeting(&mut stream)?;
                read(&mut stream, LONGEST_KEY)?
            }
            End::Computer => {
                greeting(&mut stream)?;
                let theirs = read(&mut stream, LONGEST_KEY)?;
                stream.write_all(HELLO)?;
                write(&mut stream, &share)?;
                theirs
            }
        };
        let shared = state.finish(&theirs).map_err(|_| unexpected())?;
        let keys = Hkdf::<Sha256>::new(Some(HELLO), &shared);
        let cipher = |name: &[u8]| {
            let mut key = Key::default();
            keys.expand(name, &mut key).expect("a key is short");
            ChaCha20Poly1305::new(&key)
        };
        let (phone, computer) = (cipher(b"phone"), cipher(b"computer"));
        let (own, other) = match end {
            End::Phone => (phone, computer),
            End::Computer => (computer, phone),
        };
        Ok(Self {
            stream,
            own,
            other,
            said: 0,
            heard: 0,
        })
    }

    pub fn say(&mut self, message: &impl Serialize) -> io::Result<()> {
        let text = serde_json::to_vec(message)?;
        let sealed = self.own.encrypt(&nonce(&mut self.said), text.as_slice());
        write(&mut self.stream, &sealed.map_err(|_| unexpected())?)
    }

    /// What the other end says. `None` where it was told another code.
    pub fn hear<T: DeserializeOwned>(&mut self) -> io::Result<Option<T>> {
        let sealed = read(&mut self.stream, LONGEST)?;
        let nonce = nonce(&mut self.heard);
        match self.other.decrypt(&nonce, sealed.as_slice()) {
            Ok(text) => Ok(Some(serde_json::from_slice(&text)?)),
            Err(_) => Ok(None),
        }
    }
}

/// No message is sealed as another was.
fn nonce(count: &mut u64) -> Nonce {
    let mut nonce = Nonce::default();
    nonce[..8].copy_from_slice(&count.to_le_bytes());
    *count += 1;
    nonce
}

fn unexpected() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "not a SysWatch to pair with")
}

fn greeting(stream: &mut impl Read) -> io::Result<()> {
    let mut hello = [0; HELLO.len()];
    stream.read_exact(&mut hello)?;
    match hello == HELLO {
        true => Ok(()),
        false => Err(unexpected()),
    }
}

fn write(stream: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    let length = u32::try_from(bytes.len()).map_err(|_| unexpected())?;
    stream.write_all(&length.to_be_bytes())?;
    stream.write_all(bytes)?;
    stream.flush()
}

fn read(stream: &mut impl Read, longest: usize) -> io::Result<Vec<u8>> {
    let mut length = [0; 4];
    stream.read_exact(&mut length)?;
    let length = u32::from_be_bytes(length) as usize;
    if length > longest {
        return Err(unexpected());
    }
    let mut bytes = vec![0; length];
    stream.read_exact(&mut bytes)?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;

    use super::*;

    type Ends = (
        io::Result<Sealed<UnixStream>>,
        io::Result<Sealed<UnixStream>>,
    );

    fn ends(phone: &'static str, computer: &'static str) -> Ends {
        let (a, b) = UnixStream::pair().unwrap();
        let other = std::thread::spawn(move || Sealed::agree(b, End::Computer, computer));
        let this = Sealed::agree(a, End::Phone, phone);
        (this, other.join().unwrap())
    }

    #[test]
    fn the_same_code_opens_messages() {
        let (phone, computer) = ends("123456", "123456");
        let (mut phone, mut computer) = (phone.unwrap(), computer.unwrap());
        for word in ["one", "two"] {
            phone.say(&word).unwrap();
            assert_eq!(computer.hear::<String>().unwrap().unwrap(), word);
            computer.say(&word.len()).unwrap();
            assert_eq!(phone.hear::<usize>().unwrap(), Some(3));
        }
    }

    #[test]
    fn another_code_opens_none() {
        let (phone, computer) = ends("123456", "123457");
        let (mut phone, mut computer) = (phone.unwrap(), computer.unwrap());
        phone.say(&"hello").unwrap();
        assert_eq!(computer.hear::<String>().unwrap(), None);
    }

    #[test]
    fn a_message_is_neither_repeated_nor_turned_back() {
        let (phone, computer) = ends("1", "1");
        let (mut phone, mut computer) = (phone.unwrap(), computer.unwrap());
        // What the phone said, sent back to it.
        phone.say(&"hello").unwrap();
        let said = read(&mut computer.stream, LONGEST).unwrap();
        write(&mut computer.stream, &said).unwrap();
        assert_eq!(phone.hear::<String>().unwrap(), None);
        // The same again to the computer, which heard one more since.
        computer.heard += 1;
        write(&mut phone.stream, &said).unwrap();
        assert_eq!(computer.hear::<String>().unwrap(), None);
    }

    #[test]
    fn the_same_message_is_sealed_otherwise_each_time() {
        let (phone, computer) = ends("1", "1");
        let (mut phone, mut computer) = (phone.unwrap(), computer.unwrap());
        let mut sealed = || {
            phone.say(&"hello").unwrap();
            read(&mut computer.stream, LONGEST).unwrap()
        };
        assert_ne!(sealed(), sealed());
    }

    #[test]
    fn who_speaks_otherwise_is_not_answered() {
        let refused = |bytes: &[u8]| {
            let (mut a, b) = UnixStream::pair().unwrap();
            a.write_all(bytes).unwrap();
            a.shutdown(std::net::Shutdown::Write).unwrap();
            assert!(Sealed::agree(b, End::Computer, "1").is_err(), "{bytes:?}");
            let mut answer = Vec::new();
            a.read_to_end(&mut answer).unwrap();
            assert!(answer.is_empty());
        };
        refused(b"GET / HTTP/1.1\r\n\r\n");
        refused(b"");
        let long = [HELLO, &[0xff; 4]].concat();
        refused(&long);
        // A key that is none is noticed too late not to answer.
        let (mut a, b) = UnixStream::pair().unwrap();
        a.write_all(&[HELLO, &[0, 0, 0, 1, 7]].concat()).unwrap();
        assert!(Sealed::agree(b, End::Computer, "1").is_err());
    }
}
