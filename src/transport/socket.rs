use crate::transport::{CONNECT_TIMEOUT, REQUEST_TIMEOUT};
use socket2::{Domain, Protocol, Socket, Type};
use std::{
    io::{self, Read, Write},
    net::{SocketAddr, TcpStream, ToSocketAddrs},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};
use ureq::{
    config::Config,
    http::Uri,
    unversioned::{
        resolver::{ArrayVec, ResolvedSocketAddrs, Resolver},
        transport::{
            Buffers, ConnectionDetails, Connector, LazyBuffers, NativeTlsConnector, NextTimeout,
            Transport,
        },
    },
    Error,
};

const CANCEL_POLL: Duration = Duration::from_millis(50);

#[cfg(test)]
mod tests;

#[derive(Clone)]
pub(crate) struct SocksProxy {
    pub address: SocketAddr,
    pub username: String,
    pub password: String,
}

impl std::fmt::Debug for SocksProxy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("SocksProxy")
    }
}

#[derive(Debug)]
pub(crate) struct FeeResolver {
    pub proxy: Option<SocketAddr>,
    pub cancel: Arc<AtomicBool>,
}

impl Resolver for FeeResolver {
    fn resolve(&self, uri: &Uri, _: &Config, _: NextTimeout) -> Result<ResolvedSocketAddrs, Error> {
        check_cancel(&self.cancel)?;
        let mut result = ArrayVec::from_fn(|_| SocketAddr::from(([0, 0, 0, 0], 0)));
        if let Some(proxy) = self.proxy {
            result.push(proxy);
        } else {
            let host = uri
                .host()
                .ok_or(Error::HostNotFound)?
                .trim_matches(['[', ']']);
            let port = uri
                .port_u16()
                .unwrap_or(if uri.scheme_str() == Some("https") {
                    443
                } else {
                    80
                });
            // Inline system DNS cannot be interrupted, but no resolver thread survives unload.
            for address in (host, port).to_socket_addrs()?.take(16) {
                result.push(address);
            }
        }
        check_cancel(&self.cancel)?;
        if result.is_empty() {
            return Err(Error::HostNotFound);
        }
        Ok(result)
    }
}

fn check_cancel(cancel: &AtomicBool) -> io::Result<()> {
    if cancel.load(Ordering::Relaxed) {
        return Err(io::Error::other("fee request cancelled"));
    }
    Ok(())
}

#[derive(Debug)]
pub(crate) struct FeeConnector {
    pub proxy: Option<SocksProxy>,
    pub cancel: Arc<AtomicBool>,
    pub tls: NativeTlsConnector,
}

impl Connector for FeeConnector {
    type Out = Box<dyn Transport>;

    fn connect(
        &self,
        details: &ConnectionDetails,
        _: Option<()>,
    ) -> Result<Option<Self::Out>, Error> {
        let started = Instant::now();
        let deadline = started + CONNECT_TIMEOUT.min(*details.timeout.after);
        let stream = self.connect_tcp(&details.addrs, deadline)?;
        let deadline = Arc::new(Mutex::new(deadline));
        let mut socket = FeeSocket {
            stream,
            cancel: self.cancel.clone(),
            deadline: deadline.clone(),
            buffers: LazyBuffers::new(
                details.config.input_buffer_size(),
                details.config.output_buffer_size(),
            ),
        };
        if let Some(proxy) = &self.proxy {
            socket.negotiate(proxy, details.uri)?;
        }
        let mut transport = self
            .tls
            .connect(details, Some(socket))?
            .ok_or(Error::ConnectionFailed)?;
        // Native TLS is lazy; complete its handshake inside the connect deadline.
        transport.transmit_output(0, details.timeout)?;
        *deadline
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = started + REQUEST_TIMEOUT;
        Ok(Some(Box::new(transport)))
    }
}

impl FeeConnector {
    fn connect_tcp(&self, addresses: &[SocketAddr], deadline: Instant) -> io::Result<TcpStream> {
        self.connect_tcp_with(addresses, deadline, Instant::now, |address, deadline| {
            self.connect_address(address, deadline)
        })
    }

    fn connect_tcp_with(
        &self,
        addresses: &[SocketAddr],
        deadline: Instant,
        now: impl Fn() -> Instant,
        mut connect: impl FnMut(SocketAddr, Instant) -> io::Result<TcpStream>,
    ) -> io::Result<TcpStream> {
        let mut last = io::Error::new(io::ErrorKind::NotFound, "no fee server address");
        for (index, address) in addresses.iter().enumerate() {
            check_cancel(&self.cancel)?;
            let now = now();
            if now >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "fee connection timed out",
                ));
            }
            // Reserve a share for every remaining address instead of spending it all on the first.
            let remaining_addresses = (addresses.len() - index) as u32;
            let attempt_deadline = now + deadline.duration_since(now) / remaining_addresses;
            match connect(*address, attempt_deadline) {
                Ok(stream) => return Ok(stream),
                Err(error) => last = error,
            }
        }
        Err(last)
    }

    fn connect_address(&self, address: SocketAddr, deadline: Instant) -> io::Result<TcpStream> {
        let socket = Socket::new(
            Domain::for_address(address),
            Type::STREAM,
            Some(Protocol::TCP),
        )?;
        socket.set_nonblocking(true)?;
        if let Err(error) = socket.connect(&address.into()) {
            if !connect_pending(&error) {
                return Err(error);
            }
            loop {
                check_cancel(&self.cancel)?;
                if let Some(error) = socket.take_error()? {
                    return Err(error);
                }
                if socket.peer_addr().is_ok() {
                    break;
                }
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "fee connection timed out",
                    ));
                }
                thread::sleep(CANCEL_POLL.min(remaining));
            }
        }
        check_cancel(&self.cancel)?;
        socket.set_nonblocking(false)?;
        socket.set_tcp_nodelay(true)?;
        Ok(socket.into())
    }
}

fn connect_pending(error: &io::Error) -> bool {
    #[cfg(unix)]
    let in_progress = error.raw_os_error() == Some(libc::EINPROGRESS);
    #[cfg(windows)]
    let in_progress = matches!(error.raw_os_error(), Some(10035 | 10036));
    error.kind() == io::ErrorKind::WouldBlock || in_progress
}

#[derive(Debug)]
pub(crate) struct FeeSocket {
    stream: TcpStream,
    cancel: Arc<AtomicBool>,
    deadline: Arc<Mutex<Instant>>,
    buffers: LazyBuffers,
}

impl FeeSocket {
    fn negotiate(&mut self, proxy: &SocksProxy, uri: &Uri) -> io::Result<()> {
        self.authenticate(proxy)?;
        self.request_tunnel(uri)?;
        self.read_tunnel_reply()
    }

    fn authenticate(&mut self, proxy: &SocksProxy) -> io::Result<()> {
        let method = if proxy.username.is_empty() { 0 } else { 2 };
        self.write_all(&[5, 1, method])?;
        let mut answer = [0; 2];
        self.read_exact(&mut answer)?;
        if answer != [5, method] {
            return Err(io::Error::other("SOCKS authentication refused"));
        }
        if method == 2 {
            let mut auth = vec![1, proxy.username.len() as u8];
            auth.extend_from_slice(proxy.username.as_bytes());
            auth.push(proxy.password.len() as u8);
            auth.extend_from_slice(proxy.password.as_bytes());
            self.write_all(&auth)?;
            self.read_exact(&mut answer)?;
            if answer != [1, 0] {
                return Err(io::Error::other("SOCKS authentication failed"));
            }
        }
        Ok(())
    }

    fn request_tunnel(&mut self, uri: &Uri) -> io::Result<()> {
        let host = uri
            .host()
            .ok_or_else(|| io::Error::other("missing destination"))?
            .trim_matches(['[', ']']);
        let mut request = vec![5, 1, 0];
        match host.parse::<std::net::IpAddr>() {
            Ok(std::net::IpAddr::V4(ip)) => {
                request.push(1);
                request.extend_from_slice(&ip.octets());
            }
            Ok(std::net::IpAddr::V6(ip)) => {
                request.push(4);
                request.extend_from_slice(&ip.octets());
            }
            Err(_) => {
                let length = u8::try_from(host.len())
                    .map_err(|_| io::Error::other("destination too long"))?;
                request.extend_from_slice(&[3, length]);
                request.extend_from_slice(host.as_bytes());
            }
        }
        let port = uri
            .port_u16()
            .unwrap_or(if uri.scheme_str() == Some("https") {
                443
            } else {
                80
            });
        request.extend_from_slice(&port.to_be_bytes());
        self.write_all(&request)
    }

    fn read_tunnel_reply(&mut self) -> io::Result<()> {
        let mut header = [0; 4];
        self.read_exact(&mut header)?;
        if header[..3] != [5, 0, 0] {
            return Err(io::Error::other("SOCKS connection refused"));
        }
        let length = match header[3] {
            1 => 4,
            4 => 16,
            3 => {
                let mut length = [0];
                self.read_exact(&mut length)?;
                usize::from(length[0])
            }
            _ => return Err(io::Error::other("invalid SOCKS address")),
        };
        let mut bound = [0; 257];
        self.read_exact(&mut bound[..length + 2])
    }

    fn remaining(&self) -> io::Result<Duration> {
        check_cancel(&self.cancel)?;
        let remaining = self
            .deadline
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "fee request timed out",
            ));
        }
        Ok(CANCEL_POLL.min(remaining))
    }

    fn set_timeout(&self, timeout: NextTimeout) {
        let mut deadline = self
            .deadline
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *deadline = (*deadline).min(Instant::now() + REQUEST_TIMEOUT.min(*timeout.after));
    }
}

impl Read for FeeSocket {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        loop {
            self.stream.set_read_timeout(Some(self.remaining()?))?;
            match self.stream.read(buffer) {
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::TimedOut
                            | io::ErrorKind::WouldBlock
                            | io::ErrorKind::Interrupted
                    ) =>
                {
                    continue
                }
                result => return result,
            }
        }
    }
}

impl Write for FeeSocket {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        loop {
            self.stream.set_write_timeout(Some(self.remaining()?))?;
            match self.stream.write(buffer) {
                Err(error)
                    if matches!(
                        error.kind(),
                        io::ErrorKind::TimedOut
                            | io::ErrorKind::WouldBlock
                            | io::ErrorKind::Interrupted
                    ) =>
                {
                    continue
                }
                result => return result,
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Transport for FeeSocket {
    fn buffers(&mut self) -> &mut dyn Buffers {
        &mut self.buffers
    }

    fn transmit_output(&mut self, amount: usize, timeout: NextTimeout) -> Result<(), Error> {
        self.set_timeout(timeout);
        let output = self.buffers.output()[..amount].to_vec();
        self.write_all(&output)?;
        Ok(())
    }

    fn await_input(&mut self, timeout: NextTimeout) -> Result<bool, Error> {
        self.set_timeout(timeout);
        let mut input = [0; 4096];
        let capacity = self.buffers.input_append_buf().len().min(input.len());
        let amount = self.read(&mut input[..capacity])?;
        self.buffers.input_append_buf()[..amount].copy_from_slice(&input[..amount]);
        self.buffers.input_appended(amount);
        Ok(amount > 0)
    }

    fn is_open(&mut self) -> bool {
        false
    }
}
