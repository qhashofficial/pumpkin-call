//! Where requests come from.

use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};

/// How long a client may take to send its request.
const PATIENCE: Duration = Duration::from_secs(5);

pub enum Listener {
    Tcp(TcpListener),
}

pub struct Connection {
    socket: TcpStream,
    deadline: Instant,
}

impl Listener {
    /// Listens on an address like `127.0.0.1:8787`.
    pub fn open(address: &str) -> Result<Self> {
        let listener = TcpListener::bind(address);
        let listener = listener.with_context(|| format!("listening on {address}"))?;
        Ok(Self::Tcp(listener))
    }

    pub fn accept(&self) -> io::Result<Connection> {
        let Self::Tcp(listener) = self;
        let (socket, _) = listener.accept()?;
        socket.set_read_timeout(Some(PATIENCE))?;
        socket.set_write_timeout(Some(PATIENCE))?;
        let deadline = Instant::now() + PATIENCE;
        Ok(Connection { socket, deadline })
    }
}

impl Read for Connection {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        // The timeout of the socket starts again with every byte.
        if Instant::now() > self.deadline {
            return Err(io::ErrorKind::TimedOut.into());
        }
        self.socket.read(buffer)
    }
}

impl Write for Connection {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        self.socket.write(buffer)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.socket.flush()
    }
}
