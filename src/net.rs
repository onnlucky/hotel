// Cross-platform socket helpers for the native host (POSIX and Windows), built on mio::net.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6, ToSocketAddrs};
use std::sync::{Arc, Mutex};

use mio::net::{TcpListener, TcpStream, UdpSocket};

use crate::host::Reply;
use crate::native_host::reason;

/// looks up host names in threads of its own, so many at a time: getaddrinfo blocks
#[derive(Clone)]
pub struct Resolver {
    state: Arc<Mutex<Lookups>>,
    reply: Arc<dyn Fn(u64, Reply) + Send + Sync>,
}
struct Lookups {
    /// by the id of the command, so in the order they were asked
    queue: BTreeMap<u64, String>,
    threads: usize,
}

impl Resolver {
    const MOST_THREADS: usize = 128;

    /// reply is called in a thread, with the id of the command
    pub fn new(reply: impl Fn(u64, Reply) + Send + Sync + 'static) -> Resolver {
        Resolver { state: Arc::new(Mutex::new(Lookups { queue: BTreeMap::new(), threads: 0 })), reply: Arc::new(reply) }
    }

    /// look up host for command id: a reply when that is known at once
    pub fn resolve(&self, id: u64, host: String) -> Option<Reply> {
        if host.parse::<IpAddr>().is_ok() {
            return Some(Reply::Link(Some(host)));
        }
        let mut state = self.state.lock().unwrap();
        state.queue.insert(id, host);
        if state.threads < Resolver::MOST_THREADS {
            let this = self.clone();
            match std::thread::Builder::new().spawn(move || this.work()) {
                Ok(_) => state.threads += 1,
                Err(e) if state.threads == 0 => {
                    state.queue.remove(&id);
                    return Some(Reply::Error(reason(&e)));
                }
                // one that runs gets to it
                Err(_) => {}
            }
        }
        None
    }

    /// nobody needs what command id looks up: whether it was still in the queue, and gets no reply
    pub fn cancel(&self, id: u64) -> bool {
        self.state.lock().unwrap().queue.remove(&id).is_some()
    }

    /// a thread: goes on until there is nothing left to look up
    fn work(&self) {
        loop {
            let (id, host) = {
                let mut state = self.state.lock().unwrap();
                let Some(next) = state.queue.pop_first() else {
                    state.threads -= 1;
                    return;
                };
                next
            };
            (self.reply)(id, resolve_sync(&host));
        }
    }
}

/// resolve a host name to its first IP address string
pub fn resolve_sync(host: &str) -> Reply {
    if host.parse::<IpAddr>().is_ok() {
        return Reply::Link(Some(host.to_string()));
    }
    match (host, 0u16).to_socket_addrs() {
        Ok(mut addrs) => Reply::Link(addrs.next().map(|a| a.ip().to_string())),
        Err(e) => Reply::Error(reason(&e)),
    }
}

/// start a non-blocking TCP connection
pub fn connect_tcp(address: &str, port: u16) -> Result<TcpStream, String> {
    let addrs: Vec<SocketAddr> = if let Ok(ip) = address.parse::<IpAddr>() {
        vec![SocketAddr::new(ip, port)]
    } else {
        (address, port)
            .to_socket_addrs()
            .map_err(|e| format!("getaddrinfo failed: {}", reason(&e)))?
            .collect()
    };
    if addrs.is_empty() {
        return Err("no addresses found".into());
    }
    let mut last_err = String::from("connect failed");
    for addr in addrs {
        match TcpStream::connect(addr) {
            Ok(s) => {
                let _ = s.set_nodelay(true);
                return Ok(s);
            }
            Err(e) => last_err = reason(&e),
        }
    }
    Err(last_err)
}

/// listen for TCP connections; host None or "::" binds dual-stack IPv6 (falling back to 0.0.0.0)
pub fn listen_tcp(host: Option<&str>, port: u16, backlog: i32) -> Result<TcpListener, String> {
    let host = host.filter(|h| !h.is_empty()).unwrap_or("::");
    if host == "::" {
        let v6 = SocketAddr::V6(SocketAddrV6::new(Ipv6Addr::UNSPECIFIED, port, 0, 0));
        match bind_tcp_socket(v6, backlog, true) {
            Ok(l) => return Ok(l),
            Err(e) => {
                let v4 = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port));
                return bind_tcp_socket(v4, backlog, false).map_err(|_| e);
            }
        }
    }
    let addr = resolve_bind_addr(host, port)?;
    let dual = matches!(addr, SocketAddr::V6(v6) if v6.ip().is_unspecified());
    bind_tcp_socket(addr, backlog, dual)
}

/// open a non-blocking UDP socket; host None or "::" binds dual-stack IPv6 (falling back to 0.0.0.0)
pub fn bind_udp(host: Option<&str>, port: Option<u16>, broadcast: bool) -> Result<UdpSocket, String> {
    let host = host.filter(|h| !h.is_empty()).unwrap_or("::");
    let port = port.unwrap_or(0);
    let sock = if host == "::" {
        let v6 = SocketAddr::V6(SocketAddrV6::new(Ipv6Addr::UNSPECIFIED, port, 0, 0));
        match bind_udp_socket(v6, true) {
            Ok(s) => s,
            Err(e) => {
                let v4 = SocketAddr::V4(SocketAddrV4::new(Ipv4Addr::UNSPECIFIED, port));
                bind_udp_socket(v4, false).map_err(|_| e)?
            }
        }
    } else {
        let addr = resolve_bind_addr(host, port)?;
        let dual = matches!(addr, SocketAddr::V6(v6) if v6.ip().is_unspecified());
        bind_udp_socket(addr, dual)?
    };
    if broadcast {
        sock.set_broadcast(true).map_err(|e| format!("set broadcast failed: {}", reason(&e)))?;
    }
    Ok(sock)
}

/// resolve (host, port) to match a UDP socket's local address family (mapping IPv4 onto dual-stack IPv6)
pub fn resolve_udp_target(local: SocketAddr, host: &str, port: u16) -> Result<SocketAddr, String> {
    let addrs: Vec<SocketAddr> = if let Ok(ip) = host.parse::<IpAddr>() {
        vec![SocketAddr::new(ip, port)]
    } else {
        (host, port)
            .to_socket_addrs()
            .map_err(|e| format!("getaddrinfo failed: {}", reason(&e)))?
            .collect()
    };
    if local.is_ipv6() {
        if let Some(a) = addrs.iter().find(|a| a.is_ipv6()) {
            return Ok(*a);
        }
        if let Some(SocketAddr::V4(v4)) = addrs.first() {
            return Ok(SocketAddr::V6(SocketAddrV6::new(v4.ip().to_ipv6_mapped(), v4.port(), 0, 0)));
        }
    } else if let Some(a) = addrs.iter().find(|a| a.is_ipv4()) {
        return Ok(*a);
    }
    Err("no matching address found".into())
}

pub fn addr_reply(r: std::io::Result<SocketAddr>) -> Reply {
    match r {
        Ok(a) => Reply::Addr { ip: a.ip().to_string(), port: a.port() },
        Err(e) => Reply::Error(reason(&e)),
    }
}

/// true when a read/write on a freshly connected non-blocking TCP socket should wait for readiness
pub fn is_pending_connect(e: &std::io::Error) -> bool {
    matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::NotConnected)
}

fn resolve_bind_addr(host: &str, port: u16) -> Result<SocketAddr, String> {
    if let Ok(ip) = host.parse::<IpAddr>() {
        return Ok(SocketAddr::new(ip, port));
    }
    (host, port)
        .to_socket_addrs()
        .map_err(|e| format!("getaddrinfo failed: {}", reason(&e)))?
        .next()
        .ok_or_else(|| "no addresses found".into())
}

// ---- platform socket creation (SO_REUSEADDR + dual-stack IPV6_V6ONLY=0) ----

/// a new socket (or -1), closed in the programs that are started: they would keep its port taken, also
/// the tl that replaces this one (_io_exec)
#[cfg(unix)]
pub fn socket(domain: i32, kind: i32, protocol: i32) -> i32 {
    unsafe {
        let fd = libc::socket(domain, kind, protocol);
        if fd >= 0 {
            libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC);
        }
        fd
    }
}

#[cfg(unix)]
fn bind_tcp_socket(addr: SocketAddr, backlog: i32, dual_stack: bool) -> Result<TcpListener, String> {
    use std::os::fd::FromRawFd;
    let domain = if addr.is_ipv6() { libc::AF_INET6 } else { libc::AF_INET };
    let fd = socket(domain, libc::SOCK_STREAM, 0);
    if fd < 0 {
        return Err(format!("failed: {}", reason(&std::io::Error::last_os_error())));
    }
    let res = (|| -> std::io::Result<()> {
        let one: libc::c_int = 1;
        if unsafe { libc::setsockopt(fd, libc::SOL_SOCKET, libc::SO_REUSEADDR, &one as *const _ as *const _, std::mem::size_of::<libc::c_int>() as libc::socklen_t) } < 0 {
            return Err(std::io::Error::last_os_error());
        }
        if dual_stack && addr.is_ipv6() {
            let zero: libc::c_int = 0;
            let _ = unsafe { libc::setsockopt(fd, libc::IPPROTO_IPV6, libc::IPV6_V6ONLY, &zero as *const _ as *const _, std::mem::size_of::<libc::c_int>() as libc::socklen_t) };
        }
        unix_bind(fd, addr)?;
        if unsafe { libc::listen(fd, backlog.max(1)) } < 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    })();
    if let Err(e) = res {
        unsafe { libc::close(fd) };
        return Err(format!("bind failed: {}", reason(&e)));
    }
    let std_listener = unsafe { std::net::TcpListener::from_raw_fd(fd) };
    std_listener.set_nonblocking(true).map_err(|e| reason(&e))?;
    Ok(TcpListener::from_std(std_listener))
}

#[cfg(unix)]
fn bind_udp_socket(addr: SocketAddr, dual_stack: bool) -> Result<UdpSocket, String> {
    use std::os::fd::FromRawFd;
    let domain = if addr.is_ipv6() { libc::AF_INET6 } else { libc::AF_INET };
    let fd = socket(domain, libc::SOCK_DGRAM, 0);
    if fd < 0 {
        return Err(format!("failed: {}", reason(&std::io::Error::last_os_error())));
    }
    let res = (|| -> std::io::Result<()> {
        if dual_stack && addr.is_ipv6() {
            let zero: libc::c_int = 0;
            let _ = unsafe { libc::setsockopt(fd, libc::IPPROTO_IPV6, libc::IPV6_V6ONLY, &zero as *const _ as *const _, std::mem::size_of::<libc::c_int>() as libc::socklen_t) };
        }
        unix_bind(fd, addr)?;
        Ok(())
    })();
    if let Err(e) = res {
        unsafe { libc::close(fd) };
        return Err(format!("bind failed: {}", reason(&e)));
    }
    let std_sock = unsafe { std::net::UdpSocket::from_raw_fd(fd) };
    std_sock.set_nonblocking(true).map_err(|e| reason(&e))?;
    Ok(UdpSocket::from_std(std_sock))
}

#[cfg(unix)]
fn unix_bind(fd: libc::c_int, addr: SocketAddr) -> std::io::Result<()> {
    match addr {
        SocketAddr::V4(v4) => {
            let mut sa: libc::sockaddr_in = unsafe { std::mem::zeroed() };
            sa.sin_family = libc::AF_INET as libc::sa_family_t;
            sa.sin_port = v4.port().to_be();
            sa.sin_addr = libc::in_addr { s_addr: u32::from_ne_bytes(v4.ip().octets()) };
            if unsafe { libc::bind(fd, &sa as *const _ as *const libc::sockaddr, std::mem::size_of::<libc::sockaddr_in>() as libc::socklen_t) } < 0 {
                return Err(std::io::Error::last_os_error());
            }
        }
        SocketAddr::V6(v6) => {
            let mut sa: libc::sockaddr_in6 = unsafe { std::mem::zeroed() };
            sa.sin6_family = libc::AF_INET6 as libc::sa_family_t;
            sa.sin6_port = v6.port().to_be();
            sa.sin6_flowinfo = v6.flowinfo();
            sa.sin6_scope_id = v6.scope_id();
            sa.sin6_addr = libc::in6_addr { s6_addr: v6.ip().octets() };
            if unsafe { libc::bind(fd, &sa as *const _ as *const libc::sockaddr, std::mem::size_of::<libc::sockaddr_in6>() as libc::socklen_t) } < 0 {
                return Err(std::io::Error::last_os_error());
            }
        }
    }
    Ok(())
}

#[cfg(windows)]
fn bind_tcp_socket(addr: SocketAddr, _backlog: i32, dual_stack: bool) -> Result<TcpListener, String> {
    if dual_stack && addr.is_ipv6() {
        // create dual-stack socket via WinSock so "::" accepts IPv4 and IPv6
        use std::os::windows::io::FromRawSocket;
        use windows_sys::Win32::Networking::WinSock::*;
        let _ = std::net::TcpListener::bind("127.0.0.1:0"); // ensure WSAStartup ran
        let sock = unsafe { socket(AF_INET6 as i32, SOCK_STREAM, IPPROTO_TCP) };
        if sock != INVALID_SOCKET {
            let zero: i32 = 0;
            let one: i32 = 1;
            unsafe {
                setsockopt(sock, SOL_SOCKET, SO_REUSEADDR, &one as *const _ as *const u8, 4);
                setsockopt(sock, IPPROTO_IPV6, IPV6_V6ONLY, &zero as *const _ as *const u8, 4);
            }
            if let SocketAddr::V6(v6) = addr {
                let mut sa: SOCKADDR_IN6 = unsafe { std::mem::zeroed() };
                sa.sin6_family = AF_INET6;
                sa.sin6_port = v6.port().to_be();
                sa.sin6_addr.u.Byte = v6.ip().octets();
                if unsafe { bind(sock, &sa as *const _ as *const SOCKADDR, std::mem::size_of::<SOCKADDR_IN6>() as i32) } == 0
                    && unsafe { listen(sock, SOMAXCONN) } == 0
                {
                    let std_l = unsafe { std::net::TcpListener::from_raw_socket(sock as _) };
                    std_l.set_nonblocking(true).map_err(|e| reason(&e))?;
                    return Ok(TcpListener::from_std(std_l));
                }
            }
            unsafe { closesocket(sock) };
        }
    }
    let std_l = std::net::TcpListener::bind(addr).map_err(|e| format!("bind failed: {}", reason(&e)))?;
    std_l.set_nonblocking(true).map_err(|e| reason(&e))?;
    Ok(TcpListener::from_std(std_l))
}

#[cfg(windows)]
fn bind_udp_socket(addr: SocketAddr, dual_stack: bool) -> Result<UdpSocket, String> {
    if dual_stack && addr.is_ipv6() {
        use std::os::windows::io::FromRawSocket;
        use windows_sys::Win32::Networking::WinSock::*;
        let _ = std::net::UdpSocket::bind("127.0.0.1:0"); // ensure WSAStartup ran
        let sock = unsafe { socket(AF_INET6 as i32, SOCK_DGRAM, IPPROTO_UDP) };
        if sock != INVALID_SOCKET {
            let zero: i32 = 0;
            unsafe {
                setsockopt(sock, IPPROTO_IPV6, IPV6_V6ONLY, &zero as *const _ as *const u8, 4);
            }
            if let SocketAddr::V6(v6) = addr {
                let mut sa: SOCKADDR_IN6 = unsafe { std::mem::zeroed() };
                sa.sin6_family = AF_INET6;
                sa.sin6_port = v6.port().to_be();
                sa.sin6_addr.u.Byte = v6.ip().octets();
                if unsafe { bind(sock, &sa as *const _ as *const SOCKADDR, std::mem::size_of::<SOCKADDR_IN6>() as i32) } == 0 {
                    let std_u = unsafe { std::net::UdpSocket::from_raw_socket(sock as _) };
                    std_u.set_nonblocking(true).map_err(|e| reason(&e))?;
                    return Ok(UdpSocket::from_std(std_u));
                }
            }
            unsafe { closesocket(sock) };
        }
    }
    let std_u = std::net::UdpSocket::bind(addr).map_err(|e| format!("bind failed: {}", reason(&e)))?;
    std_u.set_nonblocking(true).map_err(|e| reason(&e))?;
    Ok(UdpSocket::from_std(std_u))
}

#[cfg(not(any(unix, windows)))]
fn bind_tcp_socket(addr: SocketAddr, _backlog: i32, _dual_stack: bool) -> Result<TcpListener, String> {
    let std_l = std::net::TcpListener::bind(addr).map_err(|e| format!("bind failed: {}", reason(&e)))?;
    std_l.set_nonblocking(true).map_err(|e| reason(&e))?;
    Ok(TcpListener::from_std(std_l))
}

#[cfg(not(any(unix, windows)))]
fn bind_udp_socket(addr: SocketAddr, _dual_stack: bool) -> Result<UdpSocket, String> {
    let std_u = std::net::UdpSocket::bind(addr).map_err(|e| format!("bind failed: {}", reason(&e)))?;
    std_u.set_nonblocking(true).map_err(|e| reason(&e))?;
    Ok(UdpSocket::from_std(std_u))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_lookup_in_the_queue_can_be_cancelled() {
        let r = Resolver::new(|_, _| {});
        // as if all threads are busy
        r.state.lock().unwrap().threads = Resolver::MOST_THREADS;
        assert!(r.resolve(1, "a.invalid".into()).is_none());
        assert!(r.resolve(2, "b.invalid".into()).is_none());
        assert!(r.cancel(1) && !r.cancel(1));
        assert_eq!(r.state.lock().unwrap().queue.pop_first(), Some((2, "b.invalid".into())));
    }
}
