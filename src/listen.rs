//! Where requests come from: a TCP address, a Unix socket, or a socket systemd has opened.

use std::io::{self, Read, Write};
use std::net::TcpListener;
#[cfg(unix)]
use std::os::unix::net::{UnixListener, UnixStream};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};

/// How long a client may take to send its request.
const PATIENCE: Duration = Duration::from_secs(5);

pub enum Listener {
    Tcp(TcpListener),
    #[cfg(unix)]
    Unix(UnixListener),
}

trait Socket: Read + Write {}
impl<T: Read + Write> Socket for T {}

pub struct Connection {
    socket: Box<dyn Socket>,
    deadline: Instant,
}

impl Listener {
    /// `127.0.0.1:8787`, `unix:/path`, or `stdin` for a Unix socket passed as standard input.
    pub fn open(address: &str) -> Result<Self> {
        if address == "stdin" || address.starts_with("unix:") {
            return Self::unix(address);
        }
        let listener = TcpListener::bind(address);
        let listener = listener.with_context(|| format!("listening on {address}"))?;
        Ok(Self::Tcp(listener))
    }

    #[cfg(unix)]
    fn unix(address: &str) -> Result<Self> {
        use std::os::fd::AsFd;
        use std::os::unix::fs::FileTypeExt;

        let listener = if let Some(path) = address.strip_prefix("unix:") {
            // A server that was killed leaves its socket behind.
            if std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_socket())
                && UnixStream::connect(path).is_err()
            {
                std::fs::remove_file(path)?;
            }
            UnixListener::bind(path).with_context(|| format!("listening on {address}"))?
        } else {
            let listener = UnixListener::from(io::stdin().as_fd().try_clone_to_owned()?);
            let known = listener.local_addr();
            known.context("standard input is not a listening Unix socket")?;
            listener.set_nonblocking(false)?;
            listener
        };
        Ok(Self::Unix(listener))
    }

    #[cfg(not(unix))]
    fn unix(address: &str) -> Result<Self> {
        anyhow::bail!("{address} needs a system with Unix sockets");
    }

    pub fn accept(&self) -> io::Result<Connection> {
        let socket: Box<dyn Socket> = match self {
            Self::Tcp(listener) => {
                let (socket, _) = listener.accept()?;
                socket.set_read_timeout(Some(PATIENCE))?;
                socket.set_write_timeout(Some(PATIENCE))?;
                Box::new(socket)
            }
            #[cfg(unix)]
            Self::Unix(listener) => {
                let (socket, _) = listener.accept()?;
                socket.set_read_timeout(Some(PATIENCE))?;
                socket.set_write_timeout(Some(PATIENCE))?;
                Box::new(socket)
            }
        };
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
