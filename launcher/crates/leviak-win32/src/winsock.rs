
#![allow(non_snake_case)]

use std::collections::HashSet;
use std::ffi::{CStr, c_char, c_int, c_void};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::ptr::null_mut;
use std::sync::LazyLock;
use leviak_probe::Mutex;

use crate::fail;
use crate::thread::{last_error, set_last_error};

#[cfg_attr(windows, path = "winsock/host_windows.rs")]
mod host;

use host::{
    accept, bind, closesocket, connect, getpeername, getsockname, getsockopt, ioctlsocket, listen, recv, recvfrom, select,
    send, sendto, setsockopt, shutdown, socket,
};

const SOCKET_ERROR: c_int = -1;
const INVALID_SOCKET: usize = usize::MAX;

const WIN_AF_INET: u16 = 2;
const WIN_AF_INET6: u16 = 23;

const WSAEFAULT: u32 = 10014;
const WSAEINVAL: u32 = 10022;
const WSAENOTSOCK: u32 = 10038;
const WSAENOPROTOOPT: u32 = 10042;
const WSAEAFNOSUPPORT: u32 = 10047;
const WSAEADDRNOTAVAIL: u32 = 10049;
const WSATYPE_NOT_FOUND: u32 = 10109;
const WSAHOST_NOT_FOUND: u32 = 11001;

fn once(what: &'static str, detail: String) {
    static SEEN: LazyLock<Mutex<HashSet<(&'static str, String)>>> = LazyLock::new(Mutex::default);
    if SEEN.lock().unwrap_or_else(|e| e.into_inner()).insert((what, detail.clone())) {
        tracing::info!(detail, "{what}");
    }
}

unsafe fn read_addr(addr: *const u8, len: c_int) -> Option<SocketAddr> {
    let len = usize::try_from(len).ok()?;
    if addr.is_null() || len < 4 {
        return None;
    }
    // SAFETY: the caller's `len` readable bytes.
    let b = unsafe { std::slice::from_raw_parts(addr, len) };
    let port = u16::from_be_bytes([b[2], b[3]]);
    match u16::from_le_bytes([b[0], b[1]]) {
        WIN_AF_INET if len >= 16 => Some((<[u8; 4]>::try_from(&b[4..8]).ok()?, port).into()),
        WIN_AF_INET6 if len >= 28 => {
            let ip = Ipv6Addr::from(<[u8; 16]>::try_from(&b[8..24]).ok()?);
            let flow = u32::from_be_bytes(b[4..8].try_into().ok()?);
            let scope = u32::from_le_bytes(b[24..28].try_into().ok()?);
            Some(SocketAddr::V6(std::net::SocketAddrV6::new(ip, port, flow, scope)))
        }
        _ => None,
    }
}

fn win_addr(a: SocketAddr) -> Vec<u8> {
    let mut b = Vec::new();
    match a {
        SocketAddr::V4(v4) => {
            b.extend_from_slice(&WIN_AF_INET.to_le_bytes());
            b.extend_from_slice(&v4.port().to_be_bytes());
            b.extend_from_slice(&v4.ip().octets());
            b.extend_from_slice(&[0; 8]);
        }
        SocketAddr::V6(v6) => {
            b.extend_from_slice(&WIN_AF_INET6.to_le_bytes());
            b.extend_from_slice(&v6.port().to_be_bytes());
            b.extend_from_slice(&v6.flowinfo().to_be_bytes());
            b.extend_from_slice(&v6.ip().octets());
            b.extend_from_slice(&v6.scope_id().to_le_bytes());
        }
    }
    b
}

pub(crate) unsafe extern "win64" fn WSAStartup(version: u16, data: *mut u8) -> c_int {
    if data.is_null() {
        return WSAEFAULT as c_int;
    }
    // SAFETY: the caller's `WSADATA` (408 bytes on x64): wVersion, wHighVersion, iMaxSockets,
    // iMaxUdpDg, lpVendorInfo at 8 (null), szDescription[257] at 16, szSystemStatus[129] at 273.
    unsafe {
        std::ptr::write_bytes(data, 0, 408);
        data.cast::<u16>().write_unaligned(version.min(0x0202));
        data.add(2).cast::<u16>().write_unaligned(0x0202);
        let description = b"WinSock 2.0";
        std::ptr::copy_nonoverlapping(description.as_ptr(), data.add(16), description.len());
        let status = b"Running";
        std::ptr::copy_nonoverlapping(status.as_ptr(), data.add(16 + 257), status.len());
    }
    0
}

stubs! {
    fn WSACleanup() -> c_int = 0;
    fn WSAGetLastError() -> c_int = last_error() as c_int;
    fn WSASetLastError(err: c_int) = set_last_error(err as u32);
}

const SOL_SOCKET: c_int = 0xFFFF;
const SO_LINGER: c_int = 0x0080;
const SO_DONTLINGER: c_int = !SO_LINGER;
const SO_EXCLUSIVEADDRUSE: c_int = !4;
const SO_SNDTIMEO: c_int = 0x1005;
const SO_RCVTIMEO: c_int = 0x1006;
const SO_ERROR: c_int = 0x1007;
const IPPROTO_IP: c_int = 0;
const IPPROTO_TCP: c_int = 6;
const IPPROTO_IPV6: c_int = 41;

fn fault() -> c_int {
    set_last_error(WSAEFAULT);
    SOCKET_ERROR
}

#[repr(C)]
pub struct FdSet {
    count: u32,
    sockets: [usize; 64],
}

#[repr(C)]
pub struct Timeval {
    sec: i32,
    usec: i32,
}

fn set_sockets<'a>(set: *const FdSet) -> &'a [usize] {
    // SAFETY: the caller's `fd_set`, or null.
    match unsafe { set.as_ref() } {
        Some(set) => {
            let n = (set.count as usize).min(set.sockets.len());
            // SAFETY: the caller's set, read within the call.
            unsafe { std::slice::from_raw_parts(set.sockets.as_ptr(), n) }
        }
        None => &[],
    }
}

pub(crate) unsafe extern "win64" fn __WSAFDIsSet(s: usize, set: *const FdSet) -> c_int {
    set_sockets(set).contains(&s).into()
}

pub(crate) unsafe extern "win64" fn htons(value: u16) -> u16 {
    value.to_be()
}

pub(crate) unsafe extern "win64" fn inet_addr(text: *const c_char) -> u32 {
    if text.is_null() {
        return u32::MAX;
    }
    // SAFETY: a NUL-terminated string from the caller.
    let text = unsafe { CStr::from_ptr(text) }.to_string_lossy();
    text.trim()
        .parse::<Ipv4Addr>()
        .map_or(u32::MAX, |a| u32::from_ne_bytes(a.octets()))
}

pub(crate) unsafe extern "win64" fn gethostname(name: *mut c_char, len: c_int) -> c_int {
    const NAME: &[u8] = b"localhost\0";
    if name.is_null() || (len as usize) < NAME.len() {
        return fault();
    }
    // SAFETY: `len` bytes of the caller's buffer, at least the name's.
    unsafe { std::ptr::copy_nonoverlapping(NAME.as_ptr().cast(), name, NAME.len()) };
    0
}

/// The addresses a name has without asking the network: `localhost` and the empty name (this
/// machine's addresses on Windows, its loopback ones here; IPv6 first, as Windows orders them),
/// an IP literal, or none (logged) for any other name.
fn addresses(name: &str) -> Option<Vec<IpAddr>> {
    let bare = name.trim_start_matches('[').trim_end_matches(']');
    if bare.is_empty() || bare.eq_ignore_ascii_case("localhost") {
        return Some(vec![Ipv6Addr::LOCALHOST.into(), Ipv4Addr::LOCALHOST.into()]);
    }
    match bare.parse::<IpAddr>() {
        Ok(ip) => Some(vec![ip]),
        Err(_) => {
            once("network name lookup blocked", name.to_owned());
            None
        }
    }
}

struct HostEnt {
    entry: [usize; 4],
    _name: std::ffi::CString,
    _aliases: Box<[usize; 1]>,
    _addresses: Vec<[u8; 4]>,
    _list: Vec<usize>,
}

thread_local! {
    static HOSTENT: std::cell::RefCell<Option<Box<HostEnt>>> = const { std::cell::RefCell::new(None) };
}

pub(crate) unsafe extern "win64" fn gethostbyname(name: *const c_char) -> *mut c_void {
    let name = if name.is_null() {
        "localhost".to_owned()
    } else {
        // SAFETY: a NUL-terminated string from the caller.
        unsafe { CStr::from_ptr(name) }.to_string_lossy().into_owned()
    };
    let v4: Vec<[u8; 4]> = addresses(&name)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|ip| match ip {
            IpAddr::V4(v4) => Some(v4.octets()),
            IpAddr::V6(_) => None,
        })
        .collect();
    if v4.is_empty() {
        return fail(WSAHOST_NOT_FOUND, null_mut());
    }
    let c_name = std::ffi::CString::new(name).unwrap_or_default();
    let aliases = Box::new([0usize; 1]);
    let mut list: Vec<usize> = v4.iter().map(|a| a.as_ptr() as usize).collect();
    list.push(0);
    // h_name, h_aliases, h_addrtype (2) and h_length (4) packed as two shorts, h_addr_list.
    let entry = [
        c_name.as_ptr() as usize,
        aliases.as_ptr() as usize,
        usize::from(WIN_AF_INET) | (4 << 16),
        list.as_ptr() as usize,
    ];
    let mut kept = Box::new(HostEnt { entry, _name: c_name, _aliases: aliases, _addresses: v4, _list: list });
    let at = kept.entry.as_mut_ptr().cast();
    HOSTENT.with(|h| *h.borrow_mut() = Some(kept));
    at
}

#[repr(C)]
pub struct AddrInfo {
    flags: c_int,
    family: c_int,
    socktype: c_int,
    protocol: c_int,
    addrlen: usize,
    canonname: *mut c_char,
    addr: *mut u8,
    next: *mut AddrInfo,
}

const AI_PASSIVE: c_int = 0x1;
const AI_CANONNAME: c_int = 0x2;
const AI_NUMERICHOST: c_int = 0x4;

fn port(service: &str) -> Option<u16> {
    service.parse().ok().or(match service.to_ascii_lowercase().as_str() {
        "http" => Some(80),
        "https" => Some(443),
        "ftp" => Some(21),
        _ => None,
    })
}

pub(crate) unsafe extern "win64" fn getaddrinfo(
    node: *const c_char,
    service: *const c_char,
    hints: *const AddrInfo,
    res: *mut *mut AddrInfo,
) -> c_int {
    let fail = |code: u32| {
        set_last_error(code);
        code as c_int
    };
    if res.is_null() || (node.is_null() && service.is_null()) {
        return fail(WSAHOST_NOT_FOUND);
    }
    // SAFETY: the caller's writable pointer.
    unsafe { *res = null_mut() };
    // SAFETY: the caller's hints, or null.
    let hints = unsafe { hints.as_ref() };
    let (flags, family, socktype, protocol) =
        hints.map_or((0, 0, 0, 0), |h| (h.flags, h.family, h.socktype, h.protocol));
    if family != 0 && family != c_int::from(WIN_AF_INET) && family != c_int::from(WIN_AF_INET6) {
        return fail(WSAEAFNOSUPPORT);
    }
    let port = if service.is_null() {
        0
    } else {
        // SAFETY: a NUL-terminated string from the caller.
        let text = unsafe { CStr::from_ptr(service) }.to_string_lossy();
        match port(&text) {
            Some(port) => port,
            None => return fail(WSATYPE_NOT_FOUND),
        }
    };
    let name = (!node.is_null())
        // SAFETY: a NUL-terminated string from the caller.
        .then(|| unsafe { CStr::from_ptr(node) }.to_string_lossy().into_owned());
    let ips = match &name {
        None if flags & AI_PASSIVE != 0 => vec![Ipv6Addr::UNSPECIFIED.into(), Ipv4Addr::UNSPECIFIED.into()],
        None => vec![Ipv6Addr::LOCALHOST.into(), Ipv4Addr::LOCALHOST.into()],
        Some(name) if flags & AI_NUMERICHOST != 0 && name.parse::<IpAddr>().is_err() => {
            return fail(WSAHOST_NOT_FOUND);
        }
        Some(name) => match addresses(name) {
            Some(ips) => ips,
            None => return fail(WSAHOST_NOT_FOUND),
        },
    };
    let ips: Vec<IpAddr> = ips
        .into_iter()
        .filter(|ip| match family {
            0 => true,
            f if f == c_int::from(WIN_AF_INET) => ip.is_ipv4(),
            _ => ip.is_ipv6(),
        })
        .collect();
    if ips.is_empty() {
        return fail(WSAHOST_NOT_FOUND);
    }
    let mut next: *mut AddrInfo = null_mut();
    for (i, ip) in ips.iter().enumerate().rev() {
        let addr = Box::leak(win_addr(SocketAddr::new(*ip, port)).into_boxed_slice());
        let canonname = match (&name, i, flags & AI_CANONNAME != 0) {
            (Some(name), 0, true) => std::ffi::CString::new(name.as_str()).unwrap_or_default().into_raw(),
            _ => null_mut(),
        };
        next = Box::into_raw(Box::new(AddrInfo {
            flags: 0,
            family: c_int::from(if ip.is_ipv4() { WIN_AF_INET } else { WIN_AF_INET6 }),
            socktype,
            protocol,
            addrlen: addr.len(),
            canonname,
            addr: addr.as_mut_ptr(),
            next,
        }));
    }
    // SAFETY: the caller's writable pointer.
    unsafe { *res = next };
    0
}

pub(crate) unsafe extern "win64" fn freeaddrinfo(mut info: *mut AddrInfo) {
    while !info.is_null() {
        // SAFETY: an entry `getaddrinfo` boxed, its address a boxed slice of `addrlen` bytes.
        let entry = unsafe { Box::from_raw(info) };
        unsafe {
            drop(Box::from_raw(std::ptr::slice_from_raw_parts_mut(entry.addr, entry.addrlen)));
            if !entry.canonname.is_null() {
                drop(std::ffi::CString::from_raw(entry.canonname));
            }
        }
        info = entry.next;
    }
}

fn ordinal_name(ordinal: &str) -> Option<&'static str> {
    Some(match ordinal.parse::<u16>().ok()? {
        1 => "accept",
        2 => "bind",
        3 => "closesocket",
        4 => "connect",
        5 => "getpeername",
        6 => "getsockname",
        7 => "getsockopt",
        9 => "htons",
        10 => "ioctlsocket",
        11 => "inet_addr",
        13 => "listen",
        16 => "recv",
        17 => "recvfrom",
        18 => "select",
        19 => "send",
        20 => "sendto",
        21 => "setsockopt",
        22 => "shutdown",
        23 => "socket",
        52 => "gethostbyname",
        57 => "gethostname",
        111 => "WSAGetLastError",
        112 => "WSASetLastError",
        115 => "WSAStartup",
        116 => "WSACleanup",
        151 => "__WSAFDIsSet",
        _ => return None,
    })
}

pub fn resolve(dll: &str, name: &str) -> Option<usize> {
    let name = match name.strip_prefix('#') {
        Some(ordinal) if dll.eq_ignore_ascii_case("ws2_32.dll") => ordinal_name(ordinal)?,
        _ => name,
    };
    resolve_exports! { name;
        WSAStartup, WSACleanup, WSAGetLastError, WSASetLastError,
        socket, accept, bind, closesocket, connect, getpeername, getsockname, getsockopt, setsockopt,
        ioctlsocket, listen, shutdown,
        recv, recvfrom, send, sendto,
        select, __WSAFDIsSet, htons, inet_addr,
        gethostbyname, gethostname, getaddrinfo, freeaddrinfo,
    }
}

const _: () = assert!(size_of::<AddrInfo>() == 48 && size_of::<FdSet>() == 520);

/// Held by every test that makes sockets: a descriptor one closes may be the next one another
/// test is given, and a close checked twice would close that one.
#[cfg(test)]
pub(crate) static TEST_SOCKETS: Mutex<()> = Mutex::new(());

#[cfg(all(test, not(windows)))]
const NAMESPACE_TESTS: &[&str] = &[
    "winsock::tests::nothing_leaves_the_machine",
    "winsock::tests::recv_and_recvfrom_read_into_the_card_driver_s_watched_pages",
];

// One `unshare -rn` child runs all of these, and each caller reads its own line of the result.
#[cfg(all(test, not(windows)))]
fn in_loopback_namespace(test_name: &str, body: impl FnOnce()) {
    if leviak_linux::net::is_loopback_only().unwrap_or(false) {
        body();
        return;
    }
    assert!(NAMESPACE_TESTS.contains(&test_name), "{test_name} is not in NAMESPACE_TESTS");
    static CHILD: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
        let exe = std::env::current_exe().expect("current_exe");
        let _forking = crate::forks::starting();
        let run = std::process::Command::new("unshare")
            .arg("-rn")
            .arg(exe)
            .args(["--exact", "--include-ignored", "--test-threads=1"])
            .args(NAMESPACE_TESTS)
            .output();
        match run {
            Ok(out) => format!(
                "{}\n{}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            ),
            Err(err) => format!("failed to run unshare -rn: {err}"),
        }
    });
    assert!(
        CHILD.contains(&format!("test {test_name} ... ok\n")),
        "{test_name} did not pass inside unshare -rn:\n{}",
        *CHILD
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(not(windows))]
    use std::ptr::null;

    #[cfg(not(windows))]
    fn serial() -> leviak_probe::MutexGuard<'static, ()> {
        TEST_SOCKETS.lock().unwrap_or_else(|e| e.into_inner())
    }

    #[cfg(not(windows))]
    fn v4(ip: [u8; 4], port: u16) -> [u8; 16] {
        let mut a = [0u8; 16];
        a[..2].copy_from_slice(&WIN_AF_INET.to_le_bytes());
        a[2..4].copy_from_slice(&port.to_be_bytes());
        a[4..8].copy_from_slice(&ip);
        a
    }

    #[test]
    fn startup_fills_wsadata_at_the_x64_offsets() {
        let mut data = [0xAAu8; 408];
        unsafe { assert_eq!(WSAStartup(0x0202, data.as_mut_ptr()), 0) };
        assert_eq!(&data[..4], &[2, 2, 2, 2]);
        assert_eq!(&data[8..16], &[0; 8], "lpVendorInfo is null");
        assert_eq!(&data[16..27], b"WinSock 2.0");
        assert_eq!(&data[273..280], b"Running");
    }

    #[cfg(not(windows))]
    #[test]
    fn socket_refuses_outside_loopback_namespace() {
        assert!(
            !leviak_linux::net::is_loopback_only().unwrap(),
            "this runner is already loopback-only, so the refusal cannot be seen"
        );
        let _serial = serial();
        unsafe {
            assert_eq!(socket(2, 1, 6), INVALID_SOCKET);
            assert_eq!(WSAGetLastError(), WSAENETDOWN as c_int);
        }
    }

    #[cfg(not(windows))]
    #[test]
    #[ignore = "kernel: needs unprivileged user namespaces (unshare -rn)"]
    fn nothing_leaves_the_machine() {
        in_loopback_namespace("winsock::tests::nothing_leaves_the_machine", || {
        let _serial = serial();
        unsafe {
            let tcp = socket(2, 1, 6);
            assert_ne!(tcp, INVALID_SOCKET);
            let away = v4([93, 184, 216, 34], 80);
            assert_eq!(connect(tcp, away.as_ptr(), 16), -1);
            assert_eq!(WSAGetLastError(), 10051, "kernel ENETUNREACH -> WSAENETUNREACH");
            let non_local = v4([192, 0, 2, 1], 0);
            assert_eq!(bind(tcp, non_local.as_ptr(), 16), -1);
            assert_eq!(WSAGetLastError(), 10049, "kernel EADDRNOTAVAIL -> WSAEADDRNOTAVAIL");
            let mut not_ip = [0u8; 16];
            not_ip[0] = 1;
            assert_eq!(bind(tcp, not_ip.as_ptr(), 16), -1);
            assert_eq!(WSAGetLastError(), 10049);
            assert_eq!(bind(tcp, null(), 16), -1);
            assert_eq!(WSAGetLastError(), 10014);
            assert_eq!(setsockopt(tcp, 0, 9, (&raw const away).cast(), 4), -1);
            assert_eq!(WSAGetLastError(), 10042);
            closesocket(tcp);

            let udp = socket(2, 2, 17);
            assert_eq!(sendto(udp, c"x".as_ptr(), 1, 0, v4([8, 8, 8, 8], 53).as_ptr(), 16), -1);
            assert_eq!(WSAGetLastError(), 10051, "kernel ENETUNREACH -> WSAENETUNREACH");
            assert_eq!(sendto(udp, c"x".as_ptr(), 1, 0, v4([127, 0, 0, 1], 9).as_ptr(), 16), 1);
            let (mut name, mut len) = ([0u8; 16], 16);
            assert_eq!(getsockname(udp, name.as_mut_ptr(), &mut len), 0);
            assert_ne!(u16::from_be_bytes([name[2], name[3]]), 0, "auto-bound inside loopback-only netns");
            closesocket(udp);

            let v6 = socket(23, 2, 17);
            assert_ne!(v6, INVALID_SOCKET, "this host has no IPv6: error {}", WSAGetLastError());
            let (mut only, mut only_len) = (0i32, 4);
            assert_eq!(getsockopt(v6, 41, 27, (&raw mut only).cast(), &mut only_len), 0);
            assert_eq!(only, 1, "IPv6 only, as on Windows");
            let mut ext6 = [0u8; 28];
            ext6[..2].copy_from_slice(&WIN_AF_INET6.to_le_bytes());
            ext6[2..4].copy_from_slice(&53u16.to_be_bytes());
            ext6[8..24].copy_from_slice(&[0x20, 0x01, 0x48, 0x60, 0x48, 0x60, 0, 0, 0, 0, 0, 0, 0, 0, 0x88, 0x88]);
            assert_eq!(sendto(v6, c"x".as_ptr(), 1, 0, ext6.as_ptr(), 28), -1);
            assert_eq!(WSAGetLastError(), 10051, "kernel IPv6 ENETUNREACH -> WSAENETUNREACH");
            let mut lo6 = [0u8; 28];
            lo6[..2].copy_from_slice(&WIN_AF_INET6.to_le_bytes());
            lo6[2..4].copy_from_slice(&9u16.to_be_bytes());
            lo6[23] = 1;
            assert_eq!(sendto(v6, c"x".as_ptr(), 1, 0, lo6.as_ptr(), 28), 1);
            let (mut name6, mut len6) = ([0u8; 28], 28);
            assert_eq!(getsockname(v6, name6.as_mut_ptr(), &mut len6), 0);
            assert_eq!(u16::from_le_bytes([name6[0], name6[1]]), 23);
            assert_ne!(u16::from_be_bytes([name6[2], name6[3]]), 0);
            let (mut small, mut small_len) = ([0u8; 16], 16);
            assert_eq!(getsockname(v6, small.as_mut_ptr(), &mut small_len), -1);
            assert_eq!(WSAGetLastError(), 10014);
            closesocket(v6);
        }
        });
    }

    #[cfg(not(windows))]
    #[test]
    #[ignore = "kernel: needs unprivileged user namespaces (unshare -rn)"]
    fn recv_and_recvfrom_read_into_the_card_driver_s_watched_pages() {
        in_loopback_namespace("winsock::tests::recv_and_recvfrom_read_into_the_card_driver_s_watched_pages", || {
        use crate::winmem::tests::{DriverPages, serial as watch_serial};
        const PAGE: usize = leviak_linux::mem::PAGE;
        let _serial = serial();
        let _watch = watch_serial();
        let pages = DriverPages::new();
        unsafe {
            let rx = socket(2, 2, 17);
            assert_eq!(bind(rx, v4([127, 0, 0, 1], 0).as_ptr(), 16), 0);
            let (mut name, mut len) = ([0u8; 16], 16);
            assert_eq!(getsockname(rx, name.as_mut_ptr(), &mut len), 0);
            let ms = 2000u32;
            assert_eq!(setsockopt(rx, 0xffff, 0x1006, (&raw const ms).cast(), 4), 0);
            let tx = socket(2, 2, 17);
            assert_eq!(sendto(tx, c"hello".as_ptr(), 5, 0, name.as_ptr(), 16), 5);
            let got = recv(rx, (pages.at + PAGE + 8) as *mut c_char, 64, 0);
            assert_eq!(got, 5, "recv: error {}", WSAGetLastError());
            assert_eq!(std::slice::from_raw_parts((pages.at + PAGE + 8) as *const u8, 5), b"hello");
            assert_eq!(pages.listed(), [PAGE], "recv");
            assert_eq!(sendto(tx, c"again".as_ptr(), 5, 0, name.as_ptr(), 16), 5);
            let (mut from, mut from_len) = ([0u8; 16], 16);
            let got = recvfrom(rx, (pages.at + 3 * PAGE) as *mut c_char, 64, 0, from.as_mut_ptr(), &mut from_len);
            assert_eq!(got, 5, "recvfrom: error {}", WSAGetLastError());
            assert_eq!(pages.listed(), [PAGE, 3 * PAGE], "recvfrom");
            assert_eq!(closesocket(tx), 0);
            assert_eq!(closesocket(rx), 0);
        }
        });
    }
}
