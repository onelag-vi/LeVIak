//! Sockets on Windows: Winsock's own, kept on this machine. A user's process has no network
//! namespace to be cut off in, so each address is looked at instead: a socket binds to loopback
//! only, before anything could bind it to every interface, and reaches loopback only.

use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::LazyLock;

use leviak_probe::Mutex;

use super::*;

const SOCK_STREAM: c_int = 1;
const SOCK_DGRAM: c_int = 2;

const WSAESOCKTNOSUPPORT: u32 = 10044;
const WSAENETUNREACH: u32 = 10051;

const WSA_FLAG_OVERLAPPED: u32 = 0x01;
const WSA_FLAG_NO_HANDLE_INHERIT: u32 = 0x80;
const HANDLE_FLAG_INHERIT: u32 = 1;

mod sys {
    use super::{FdSet, Timeval, c_char, c_int, c_void};

    #[link(name = "ws2_32", kind = "raw-dylib")]
    unsafe extern "system" {
        pub fn WSAStartup(version: u16, data: *mut u8) -> c_int;
        pub fn WSAGetLastError() -> c_int;
        pub fn WSASocketW(af: c_int, kind: c_int, protocol: c_int, info: *const c_void, group: u32, flags: u32) -> usize;
        pub fn accept(s: usize, addr: *mut u8, len: *mut c_int) -> usize;
        pub fn bind(s: usize, addr: *const u8, len: c_int) -> c_int;
        pub fn closesocket(s: usize) -> c_int;
        pub fn connect(s: usize, addr: *const u8, len: c_int) -> c_int;
        pub fn getpeername(s: usize, addr: *mut u8, len: *mut c_int) -> c_int;
        pub fn getsockname(s: usize, addr: *mut u8, len: *mut c_int) -> c_int;
        pub fn getsockopt(s: usize, level: c_int, name: c_int, value: *mut c_char, len: *mut c_int) -> c_int;
        pub fn setsockopt(s: usize, level: c_int, name: c_int, value: *const c_char, len: c_int) -> c_int;
        pub fn ioctlsocket(s: usize, cmd: c_int, arg: *mut u32) -> c_int;
        pub fn listen(s: usize, backlog: c_int) -> c_int;
        pub fn recv(s: usize, buf: *mut c_char, len: c_int, flags: c_int) -> c_int;
        pub fn recvfrom(s: usize, buf: *mut c_char, len: c_int, flags: c_int, from: *mut u8, from_len: *mut c_int) -> c_int;
        pub fn send(s: usize, buf: *const c_char, len: c_int, flags: c_int) -> c_int;
        pub fn sendto(s: usize, buf: *const c_char, len: c_int, flags: c_int, to: *const u8, to_len: c_int) -> c_int;
        pub fn select(n: c_int, read: *mut FdSet, write: *mut FdSet, except: *mut FdSet, timeout: *const Timeval) -> c_int;
        pub fn shutdown(s: usize, how: c_int) -> c_int;
    }

    #[link(name = "kernel32", kind = "raw-dylib")]
    unsafe extern "system" {
        pub fn SetHandleInformation(handle: usize, mask: u32, flags: u32) -> c_int;
    }
}

#[derive(Clone, Copy)]
struct Socket {
    stream: bool,
    /// Has a loopback address of its own already.
    bound: bool,
}

static SOCKETS: LazyLock<Mutex<HashMap<usize, Socket>>> = LazyLock::new(Mutex::default);

fn sockets() -> leviak_probe::MutexGuard<'static, HashMap<usize, Socket>> {
    SOCKETS.lock().unwrap_or_else(|e| e.into_inner())
}

/// A socket we made, so never another handle of this process.
fn ours(s: usize) -> Option<Socket> {
    let socket = sockets().get(&s).copied();
    if socket.is_none() {
        set_last_error(WSAENOTSOCK);
    }
    socket
}

fn failed(code: u32) -> c_int {
    set_last_error(code);
    SOCKET_ERROR
}

/// Hands Winsock's error on to the title, whose last error is not the host's.
fn done(result: c_int) -> c_int {
    if result == SOCKET_ERROR {
        // SAFETY: no pointers.
        set_last_error(unsafe { sys::WSAGetLastError() } as u32);
    }
    result
}

fn started() -> bool {
    static STARTED: LazyLock<c_int> = LazyLock::new(|| {
        let mut data = [0u64; 51];
        // SAFETY: room for a `WSADATA`, 408 bytes.
        unsafe { sys::WSAStartup(0x0202, data.as_mut_ptr().cast()) }
    });
    if *STARTED != 0 {
        set_last_error(*STARTED as u32);
    }
    *STARTED == 0
}

fn is_loopback(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback(),
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(v6.is_loopback(), |v4| v4.is_loopback()),
    }
}

/// The loopback address a socket that talks to, or listens on, `ip` has.
fn loopback_for(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V4(_) => Ipv4Addr::LOCALHOST.into(),
        IpAddr::V6(v6) if v6.to_ipv4_mapped().is_some() => Ipv4Addr::LOCALHOST.to_ipv6_mapped().into(),
        IpAddr::V6(_) => Ipv6Addr::LOCALHOST.into(),
    }
}

/// Where a bind to `ip` goes: every interface becomes loopback, another one is no address here.
fn bindable(ip: IpAddr) -> Option<IpAddr> {
    let every = match ip {
        IpAddr::V4(v4) => v4.is_unspecified(),
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(v6.is_unspecified(), |v4| v4.is_unspecified()),
    };
    if every { Some(loopback_for(ip)) } else { is_loopback(ip).then_some(ip) }
}

/// The caller's address to send to, if it is on this machine.
unsafe fn reachable(addr: *const u8, len: c_int) -> Result<SocketAddr, u32> {
    // SAFETY: the caller's address.
    let Some(to) = (unsafe { read_addr(addr, len) }) else {
        return Err(if addr.is_null() || len < 2 { WSAEFAULT } else { WSAEAFNOSUPPORT });
    };
    if is_loopback(to.ip()) {
        return Ok(to);
    }
    once("network address outside this machine refused", to.to_string());
    Err(if to.ip().is_unspecified() { WSAEADDRNOTAVAIL } else { WSAENETUNREACH })
}

/// Binds a datagram socket that has no address yet to loopback, as the first send would bind it
/// to every interface and let the network's datagrams in.
fn keep_local(s: usize, socket: Socket, to: IpAddr) -> Result<(), u32> {
    if socket.bound || socket.stream {
        return Ok(());
    }
    let here = win_addr(SocketAddr::new(loopback_for(to), 0));
    // SAFETY: a whole address.
    if unsafe { sys::bind(s, here.as_ptr(), here.len() as c_int) } == SOCKET_ERROR {
        // SAFETY: no pointers.
        let why = unsafe { sys::WSAGetLastError() } as u32;
        // Another thread bound it meanwhile, and only to loopback.
        if why != WSAEINVAL {
            return Err(why);
        }
    }
    mark_bound(s);
    Ok(())
}

fn mark_bound(s: usize) {
    if let Some(socket) = sockets().get_mut(&s) {
        socket.bound = true;
    }
}

pub(crate) unsafe extern "win64" fn socket(af: c_int, kind: c_int, protocol: c_int) -> usize {
    if !matches!(u16::try_from(af), Ok(WIN_AF_INET | WIN_AF_INET6)) {
        set_last_error(WSAEAFNOSUPPORT);
        return INVALID_SOCKET;
    }
    // A raw socket sends to addresses no call of ours sees.
    if !matches!(kind, SOCK_STREAM | SOCK_DGRAM) {
        set_last_error(WSAESOCKTNOSUPPORT);
        return INVALID_SOCKET;
    }
    if !started() {
        return INVALID_SOCKET;
    }
    let flags = WSA_FLAG_OVERLAPPED | WSA_FLAG_NO_HANDLE_INHERIT;
    // SAFETY: no protocol info.
    let s = unsafe { sys::WSASocketW(af, kind, protocol, std::ptr::null(), 0, flags) };
    if s == INVALID_SOCKET {
        done(SOCKET_ERROR);
        return INVALID_SOCKET;
    }
    sockets().insert(s, Socket { stream: kind == SOCK_STREAM, bound: false });
    s
}

pub(crate) unsafe extern "win64" fn closesocket(s: usize) -> c_int {
    if sockets().remove(&s).is_none() {
        return failed(WSAENOTSOCK);
    }
    // SAFETY: our socket, no longer handed out.
    done(unsafe { sys::closesocket(s) })
}

pub(crate) unsafe extern "win64" fn bind(s: usize, addr: *const u8, len: c_int) -> c_int {
    if ours(s).is_none() {
        return SOCKET_ERROR;
    }
    // SAFETY: the caller's address.
    let Some(mut at) = (unsafe { read_addr(addr, len) }) else {
        return failed(if addr.is_null() || len < 2 { WSAEFAULT } else { WSAEADDRNOTAVAIL });
    };
    let Some(ip) = bindable(at.ip()) else {
        once("network bind outside this machine refused", at.to_string());
        return failed(WSAEADDRNOTAVAIL);
    };
    at.set_ip(ip);
    let at = win_addr(at);
    // SAFETY: a whole address.
    let result = done(unsafe { sys::bind(s, at.as_ptr(), at.len() as c_int) });
    if result == 0 {
        mark_bound(s);
    }
    result
}

pub(crate) unsafe extern "win64" fn listen(s: usize, backlog: c_int) -> c_int {
    if ours(s).is_none() {
        return SOCKET_ERROR;
    }
    // SAFETY: no pointers. Winsock refuses a socket `bind` has not given an address.
    done(unsafe { sys::listen(s, backlog) })
}

pub(crate) unsafe extern "win64" fn accept(s: usize, addr: *mut u8, len: *mut c_int) -> usize {
    if ours(s).is_none() {
        return INVALID_SOCKET;
    }
    // SAFETY: the caller's address buffer, or null.
    let new = unsafe { sys::accept(s, addr, len) };
    if new == INVALID_SOCKET {
        done(SOCKET_ERROR);
        return INVALID_SOCKET;
    }
    // SAFETY: the socket just made.
    unsafe { sys::SetHandleInformation(new, HANDLE_FLAG_INHERIT, 0) };
    sockets().insert(new, Socket { stream: true, bound: true });
    new
}

pub(crate) unsafe extern "win64" fn connect(s: usize, addr: *const u8, len: c_int) -> c_int {
    let Some(socket) = ours(s) else {
        return SOCKET_ERROR;
    };
    // SAFETY: the caller's address.
    let to = match unsafe { reachable(addr, len) } {
        Ok(to) => to,
        Err(why) => return failed(why),
    };
    if let Err(why) = keep_local(s, socket, to.ip()) {
        return failed(why);
    }
    let to = win_addr(to);
    // SAFETY: a whole address.
    done(unsafe { sys::connect(s, to.as_ptr(), to.len() as c_int) })
}

pub(crate) unsafe extern "win64" fn getsockname(s: usize, addr: *mut u8, len: *mut c_int) -> c_int {
    if ours(s).is_none() {
        return SOCKET_ERROR;
    }
    // SAFETY: the caller's buffer.
    done(unsafe { sys::getsockname(s, addr, len) })
}

pub(crate) unsafe extern "win64" fn getpeername(s: usize, addr: *mut u8, len: *mut c_int) -> c_int {
    if ours(s).is_none() {
        return SOCKET_ERROR;
    }
    // SAFETY: the caller's buffer.
    done(unsafe { sys::getpeername(s, addr, len) })
}

pub(crate) unsafe extern "win64" fn send(s: usize, buf: *const c_char, len: c_int, flags: c_int) -> c_int {
    if ours(s).is_none() {
        return SOCKET_ERROR;
    }
    // SAFETY: the caller's `len` bytes.
    done(unsafe { sys::send(s, buf, len, flags) })
}

pub(crate) unsafe extern "win64" fn recv(s: usize, buf: *mut c_char, len: c_int, flags: c_int) -> c_int {
    if ours(s).is_none() {
        return SOCKET_ERROR;
    }
    // The kernel writes into the caller's buffer: write-watched pages are opened for it.
    let _opened = leviak_linux::mem::dirty::open(buf as usize, len.max(0) as usize);
    // SAFETY: the caller's `len` bytes.
    done(unsafe { sys::recv(s, buf, len, flags) })
}

pub(crate) unsafe extern "win64" fn sendto(
    s: usize,
    buf: *const c_char,
    len: c_int,
    flags: c_int,
    to: *const u8,
    to_len: c_int,
) -> c_int {
    let Some(socket) = ours(s) else {
        return SOCKET_ERROR;
    };
    if to.is_null() || socket.stream {
        // SAFETY: the caller's `len` bytes.
        return done(unsafe { sys::send(s, buf, len, flags) });
    }
    // SAFETY: the caller's address.
    let to = match unsafe { reachable(to, to_len) } {
        Ok(to) => to,
        Err(why) => return failed(why),
    };
    if let Err(why) = keep_local(s, socket, to.ip()) {
        return failed(why);
    }
    let to = win_addr(to);
    // SAFETY: the caller's `len` bytes, a whole address.
    done(unsafe { sys::sendto(s, buf, len, flags, to.as_ptr(), to.len() as c_int) })
}

pub(crate) unsafe extern "win64" fn recvfrom(
    s: usize,
    buf: *mut c_char,
    len: c_int,
    flags: c_int,
    from: *mut u8,
    from_len: *mut c_int,
) -> c_int {
    if ours(s).is_none() {
        return SOCKET_ERROR;
    }
    // The kernel writes into the caller's buffer: write-watched pages are opened for it.
    let _opened = leviak_linux::mem::dirty::open(buf as usize, len.max(0) as usize);
    // SAFETY: the caller's `len` bytes, and its address buffer, or null.
    done(unsafe { sys::recvfrom(s, buf, len, flags, from, from_len) })
}

pub(crate) unsafe extern "win64" fn shutdown(s: usize, how: c_int) -> c_int {
    if ours(s).is_none() {
        return SOCKET_ERROR;
    }
    // SAFETY: no pointers.
    done(unsafe { sys::shutdown(s, how) })
}

/// The options the Linux side has: none of them joins a group or picks an interface.
fn known(level: c_int, name: c_int) -> bool {
    let known = match level {
        SOL_SOCKET => matches!(
            name,
            0x0002 | 0x0004 | 0x0008 | 0x0020 | 0x0100 | 0x1001 | 0x1002 | 0x1008
                | SO_SNDTIMEO | SO_RCVTIMEO | SO_LINGER | SO_DONTLINGER | SO_ERROR | SO_EXCLUSIVEADDRUSE
        ),
        IPPROTO_TCP => name == 1,
        IPPROTO_IP => name == 4,
        IPPROTO_IPV6 => name == 27,
        _ => false,
    };
    if !known {
        once("socket option not supported", format!("level {level:#x} option {name:#x}"));
        set_last_error(WSAENOPROTOOPT);
    }
    known
}

pub(crate) unsafe extern "win64" fn setsockopt(
    s: usize,
    level: c_int,
    name: c_int,
    value: *const c_char,
    len: c_int,
) -> c_int {
    if ours(s).is_none() || !known(level, name) {
        return SOCKET_ERROR;
    }
    // SAFETY: the caller's `len` bytes.
    done(unsafe { sys::setsockopt(s, level, name, value, len) })
}

pub(crate) unsafe extern "win64" fn getsockopt(
    s: usize,
    level: c_int,
    name: c_int,
    value: *mut c_char,
    len: *mut c_int,
) -> c_int {
    if ours(s).is_none() || !known(level, name) {
        return SOCKET_ERROR;
    }
    // SAFETY: the caller's buffer.
    done(unsafe { sys::getsockopt(s, level, name, value, len) })
}

pub(crate) unsafe extern "win64" fn ioctlsocket(s: usize, cmd: c_int, arg: *mut u32) -> c_int {
    const FIONBIO: c_int = 0x8004_667E_u32 as c_int;
    const FIONREAD: c_int = 0x4004_667F;
    if ours(s).is_none() {
        return SOCKET_ERROR;
    }
    if arg.is_null() {
        return fault();
    }
    if !matches!(cmd, FIONBIO | FIONREAD) {
        once("socket ioctl not supported", format!("{cmd:#x}"));
        return failed(WSAEINVAL);
    }
    // SAFETY: the caller's `u_long`.
    done(unsafe { sys::ioctlsocket(s, cmd, arg) })
}

pub(crate) unsafe extern "win64" fn select(
    nfds: c_int,
    read: *mut FdSet,
    write: *mut FdSet,
    except: *mut FdSet,
    timeout: *const Timeval,
) -> c_int {
    let mut asked = [read, write, except].into_iter().flat_map(|set| set_sockets(set).iter()).peekable();
    if asked.peek().is_none() {
        return failed(WSAEINVAL);
    }
    if !asked.all(|&s| ours(s).is_some()) {
        return SOCKET_ERROR;
    }
    // SAFETY: the caller's sets and timeout, or null.
    done(unsafe { sys::select(nfds, read, write, except, timeout) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ptr::{null, null_mut};

    fn serial() -> leviak_probe::MutexGuard<'static, ()> {
        TEST_SOCKETS.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn addr(text: &str) -> Vec<u8> {
        win_addr(text.parse().unwrap())
    }

    fn name(s: usize) -> SocketAddr {
        let (mut out, mut len) = ([0u8; 28], 28);
        assert_eq!(unsafe { getsockname(s, out.as_mut_ptr(), &mut len) }, 0, "error {}", last_error());
        unsafe { read_addr(out.as_ptr(), len) }.unwrap()
    }

    #[test]
    fn nothing_leaves_the_machine() {
        let _serial = serial();
        for (af, away) in [(2, "93.184.216.34:80"), (2, "192.168.0.1:80"), (2, "255.255.255.255:9"), (23, "[2001:4860:4860::8888]:53"), (23, "[::ffff:8.8.8.8]:53")] {
            let to = addr(away);
            let size = to.len() as c_int;
            unsafe {
                let tcp = socket(af, 1, 6);
                assert_eq!(connect(tcp, to.as_ptr(), size), -1, "{away}");
                assert_eq!(last_error(), WSAENETUNREACH, "{away}");
                assert_eq!(bind(tcp, to.as_ptr(), size), -1, "{away}");
                assert_eq!(last_error(), WSAEADDRNOTAVAIL, "{away}");
                let udp = socket(af, 2, 17);
                assert_eq!(sendto(udp, c"x".as_ptr(), 1, 0, to.as_ptr(), size), -1, "{away}");
                assert_eq!(last_error(), WSAENETUNREACH, "{away}");
                assert_eq!(connect(udp, to.as_ptr(), size), -1, "{away}");
                assert_eq!((closesocket(tcp), closesocket(udp)), (0, 0));
            }
        }
        unsafe {
            assert_eq!(socket(2, 3, 1), INVALID_SOCKET, "a raw socket");
            let udp = socket(2, 2, 17);
            let group = [224u8, 0, 0, 251, 0, 0, 0, 0];
            assert_eq!(setsockopt(udp, 0, 12, group.as_ptr().cast(), 8), -1, "a multicast group");
            assert_eq!(last_error(), WSAENOPROTOOPT);
            closesocket(udp);
        }
    }

    #[test]
    fn a_socket_of_every_interface_is_one_of_loopback() {
        let _serial = serial();
        for (af, every, to) in [(2, "0.0.0.0:0", "127.0.0.1:9"), (23, "[::]:0", "[::1]:9")] {
            for kind in [1, 2] {
                let s = unsafe { socket(af, kind, 0) };
                let at = addr(every);
                assert_eq!(unsafe { bind(s, at.as_ptr(), at.len() as c_int) }, 0);
                assert!(name(s).ip().is_loopback() && name(s).port() != 0, "{every}");
                unsafe { closesocket(s) };
            }
            // And one the first send binds.
            let s = unsafe { socket(af, 2, 17) };
            let to = addr(to);
            assert_eq!(unsafe { sendto(s, c"x".as_ptr(), 1, 0, to.as_ptr(), to.len() as c_int) }, 1);
            assert!(name(s).ip().is_loopback());
            unsafe { closesocket(s) };
        }
    }

    #[test]
    fn a_client_and_a_server_talk_over_loopback() {
        let _serial = serial();
        unsafe {
            let server = socket(2, 1, 6);
            assert_eq!(listen(server, 1), -1);
            assert_eq!(last_error(), WSAEINVAL, "not bound yet");
            let every = addr("0.0.0.0:0");
            assert_eq!(bind(server, every.as_ptr(), 16), 0);
            assert_eq!(listen(server, 1), 0);
            let at = win_addr(name(server));
            let client = socket(2, 1, 6);
            assert_eq!(connect(client, at.as_ptr(), 16), 0, "error {}", last_error());
            let (mut peer, mut len) = ([0u8; 16], 16);
            let served = accept(server, peer.as_mut_ptr(), &mut len);
            assert_ne!(served, INVALID_SOCKET);
            assert_eq!(read_addr(peer.as_ptr(), len), Some(name(client)));

            let mut on = 1u32;
            assert_eq!(ioctlsocket(served, 0x8004_667E_u32 as c_int, &mut on), 0);
            let mut buf = [0u8; 8];
            assert_eq!(recv(served, buf.as_mut_ptr().cast(), 8, 0), -1);
            assert_eq!(last_error(), 10035, "WSAEWOULDBLOCK");
            assert_eq!(send(client, c"hello".as_ptr(), 5, 0), 5);
            let mut read = FdSet { count: 1, sockets: [0; 64] };
            read.sockets[0] = served;
            let wait = Timeval { sec: 5, usec: 0 };
            assert_eq!(select(0, &mut read, null_mut(), null_mut(), &wait), 1);
            assert_eq!(__WSAFDIsSet(served, &read), 1);
            assert_eq!(recv(served, buf.as_mut_ptr().cast(), 8, 0), 5);
            assert_eq!(&buf[..5], b"hello");
            for s in [server, client, served] {
                assert_eq!(closesocket(s), 0);
            }
        }
    }

    #[test]
    fn a_handle_that_is_not_the_titles_socket_is_refused() {
        let _serial = serial();
        let other = std::net::UdpSocket::bind("127.0.0.1:0").unwrap();
        let s = std::os::windows::io::AsRawSocket::as_raw_socket(&other) as usize;
        unsafe {
            assert_eq!(closesocket(s), -1);
            assert_eq!(last_error(), WSAENOTSOCK);
            let mut read = FdSet { count: 1, sockets: [s; 64] };
            assert_eq!(select(0, &mut read, null_mut(), null_mut(), null()), -1);
            assert_eq!(last_error(), WSAENOTSOCK);
        }
        assert!(other.local_addr().is_ok(), "still open");
    }

    #[test]
    fn received_bytes_go_into_write_watched_pages() {
        use crate::winmem::tests::{DriverPages, serial as watch_serial};
        const PAGE: usize = leviak_linux::mem::PAGE;
        let _serial = serial();
        let _watch = watch_serial();
        let pages = DriverPages::new();
        unsafe {
            let rx = socket(2, 2, 17);
            assert_eq!(bind(rx, addr("127.0.0.1:0").as_ptr(), 16), 0);
            let at = win_addr(name(rx));
            let tx = socket(2, 2, 17);
            assert_eq!(sendto(tx, c"hello".as_ptr(), 5, 0, at.as_ptr(), 16), 5);
            assert_eq!(recv(rx, (pages.at + PAGE + 8) as *mut c_char, 64, 0), 5, "error {}", last_error());
            assert_eq!(std::slice::from_raw_parts((pages.at + PAGE + 8) as *const u8, 5), b"hello");
            assert_eq!(pages.listed(), [PAGE]);
            assert_eq!((closesocket(tx), closesocket(rx)), (0, 0));
        }
    }
}
