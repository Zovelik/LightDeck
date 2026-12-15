//! One LightDeck at a time: the first one listens on a local port; a second launch
//! tells it to show its window, then ends.

use std::io::{BufRead, BufReader, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::time::Duration;

/// The local port LightDeck listens on (loopback only).
pub const PORT: u16 = 47811;

/// What a second launch says.
const SHOW: &str = "LightDeck show";

/// Who runs.
pub enum Claim {
    /// This is the only LightDeck: it keeps the port.
    First(TcpListener),
    /// Another LightDeck runs and was asked to show its window.
    Other,
}

/// Takes the port, or asks the LightDeck that has it to show itself. When the port is
/// held by something else than LightDeck, this one runs anyway (without the port).
pub fn claim(port: u16) -> Option<Claim> {
    let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    match TcpListener::bind(addr) {
        Ok(listener) => Some(Claim::First(listener)),
        Err(_) => {
            let sent =
                TcpStream::connect_timeout(&addr, Duration::from_secs(1)).and_then(|mut s| {
                    s.set_write_timeout(Some(Duration::from_secs(1)))?;
                    s.write_all(format!("{SHOW}\n").as_bytes())
                });
            sent.ok().map(|_| Claim::Other)
        }
    }
}

/// Answers the later launches, on a thread of its own: `show` for each.
pub fn serve(listener: TcpListener, show: impl Fn() + Send + 'static) {
    std::thread::Builder::new()
        .name("lightdeck-instance".into())
        .spawn(move || {
            for stream in listener.incoming().flatten() {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(1)));
                let mut line = String::new();
                if BufReader::new(stream).read_line(&mut line).is_ok() && line.trim() == SHOW {
                    show();
                }
            }
        })
        .expect("a thread");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn a_second_launch_shows_the_first() {
        // A free port, then let go, for the two launches.
        let port = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let Some(Claim::First(listener)) = claim(port) else {
            panic!("the first launch keeps the port");
        };
        let (tx, rx) = mpsc::channel();
        serve(listener, move || tx.send(()).unwrap());
        assert!(matches!(claim(port), Some(Claim::Other)));
        rx.recv_timeout(Duration::from_secs(5)).expect("shown");

        // Something else on the port gets no message to show anything.
        let mut other = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
        other.write_all(b"hello\n").unwrap();
        drop(other);
        assert!(rx.recv_timeout(Duration::from_millis(300)).is_err());
    }
}
