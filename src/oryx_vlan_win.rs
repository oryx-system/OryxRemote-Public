//! Oryx: 가상 랜카드(oryx_vlan.rs)의 Windows 쪽. 서명된 Wintun 드라이버(wintun.dll)로 랜카드를 만든다.
//! 랜카드는 관리자만 만들 수 있어서, 같은 exe를 관리자 권한으로 하나 더 띄워 맡긴다(`--oryx-vlan`).
//! 두 프로그램은 127.0.0.1 연결 하나로 이어져 있고, 끊기면 랜카드도 사라진다.

use hbb_common::{allow_err, bail, log, tokio, ResultType};
use std::{
    collections::HashMap,
    ffi::c_void,
    io::{BufRead, BufReader, Write},
    net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream, UdpSocket},
    os::windows::process::CommandExt,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};
use winapi::{
    shared::guiddef::GUID,
    um::{
        libloaderapi::{
            GetProcAddress, LoadLibraryExW, LOAD_LIBRARY_SEARCH_APPLICATION_DIR,
            LOAD_LIBRARY_SEARCH_SYSTEM32,
        },
        synchapi::WaitForSingleObject,
        sysinfoapi::GetSystemDirectoryW,
        winbase::CREATE_NO_WINDOW,
        winnt::HANDLE,
    },
};

const NAME: &str = "Oryx Virtual LAN";
const DLL: &str = "wintun.dll";
/// 관리자 허용 창에 답할 시간을 포함한다.
const START: Duration = Duration::from_secs(120);

// ---- 화면이 있는 쪽 ----

#[derive(Default)]
struct Status {
    /// 빈 문자열(꺼짐), starting, on, failed
    state: &'static str,
    detail: String,
    link: Option<TcpStream>,
    /// 켤 때마다 늘어난다. 끄고 다시 켠 뒤 늦게 끝난 앞의 것이 새 상태를 지우지 않게 한다.
    round: u64,
}

lazy_static::lazy_static! {
    static ref STATUS: Mutex<Status> = Default::default();
}

pub fn status() -> String {
    let s = STATUS.lock().unwrap();
    hbb_common::serde_json::json!({"state": s.state, "detail": s.detail}).to_string()
}

/// [json]: {"장비 IP": "그 장비 터널의 입구 IP:포트", ...}. 비어 있으면 끈다.
pub fn set(json: &str) {
    let entries: HashMap<Ipv4Addr, SocketAddr> =
        hbb_common::serde_json::from_str(json).unwrap_or_default();
    let round = {
        let mut s = STATUS.lock().unwrap();
        if let Some(link) = s.link.take() {
            link.shutdown(Shutdown::Both).ok();
        }
        s.round += 1;
        s.state = if entries.is_empty() { "" } else { "starting" };
        s.detail.clear();
        s.round
    };
    if entries.is_empty() {
        return;
    }
    std::thread::spawn(move || {
        let result = watch(entries, round);
        let mut s = STATUS.lock().unwrap();
        if s.round != round {
            return;
        }
        s.link = None;
        s.state = "failed";
        s.detail = match result {
            Ok(text) => text,
            Err(e) => e.to_string(),
        };
        log::error!("Oryx: virtual LAN stopped: {}", s.detail);
    });
}

/// 관리자 쪽 프로그램을 띄우고 끝날 때까지 지켜본다. 끝난 까닭을 돌려준다.
fn watch(entries: HashMap<Ipv4Addr, SocketAddr>, round: u64) -> ResultType<String> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
    listener.set_nonblocking(true)?;
    let token = uuid::Uuid::new_v4().simple().to_string();
    let entries: Vec<String> = entries.iter().map(|(ip, e)| format!("{ip}={e}")).collect();
    let args = format!("--oryx-vlan {} {token} {}", listener.local_addr()?, entries.join(","));
    if !crate::platform::elevate(&args)? {
        bail!("oryx-vlan-denied");
    }
    let started = Instant::now();
    let (link, reader) = loop {
        match listener.accept() {
            Ok((link, _)) => {
                link.set_nonblocking(false)?;
                link.set_read_timeout(Some(Duration::from_secs(5)))?;
                let mut reader = BufReader::new(link.try_clone()?);
                let mut first = String::new();
                if reader.read_line(&mut first).is_ok() && first.trim_end() == token {
                    // 제한 시간은 복제한 소켓마다 따로다. 읽는 쪽에서 푼다.
                    reader.get_ref().set_read_timeout(None)?;
                    break (link, reader);
                }
            }
            Err(_) if started.elapsed() > START => bail!("Timeout"),
            Err(_) => std::thread::sleep(Duration::from_millis(100)),
        }
        if STATUS.lock().unwrap().round != round {
            return Ok(String::new());
        }
    };
    {
        let mut s = STATUS.lock().unwrap();
        if s.round != round {
            return Ok(String::new());
        }
        s.link = Some(link);
    }
    let mut last = String::new();
    for line in reader.lines() {
        let Ok(line) = line else { break };
        if line == "on" {
            let mut s = STATUS.lock().unwrap();
            if s.round == round {
                s.state = "on";
            }
        } else {
            last = line;
        }
    }
    Ok(last)
}

// ---- 관리자 쪽 ----

/// args: <알릴 주소> <암호> <장비 IP=입구,...>
pub fn helper(args: &[String]) {
    let [report, token, entries] = args else { return };
    let Ok(mut link) = TcpStream::connect(report) else { return };
    let entries: HashMap<Ipv4Addr, SocketAddr> = entries
        .split(',')
        .filter_map(|e| {
            let (ip, entry) = e.split_once('=')?;
            Some((ip.parse().ok()?, entry.parse().ok()?))
        })
        // 이 PC의 다른 통신을 가로채는 데 쓰이지 않게, 현장 장비 주소와 이 PC의 입구만 받는다.
        .filter(|(ip, entry): &(Ipv4Addr, SocketAddr)| {
            (ip.is_private() || ip.is_link_local()) && entry.ip().is_loopback()
        })
        .collect();
    if writeln!(link, "{token}").is_err() || entries.is_empty() {
        return;
    }
    if let Err(e) = bridge(entries, &mut link) {
        log::error!("Oryx: virtual LAN: {e}");
        writeln!(link, "{}", e.to_string().replace(['\r', '\n'], " ")).ok();
    }
}

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn bridge(entries: HashMap<Ipv4Addr, SocketAddr>, link: &mut TcpStream) -> ResultType<()> {
    let devices: Vec<Ipv4Addr> = entries.keys().copied().collect();
    let session = Arc::new(Session::open()?);
    configure(&devices)?;
    writeln!(link, "on")?;
    let (from_pc, rx) = tokio::sync::mpsc::channel(1024);
    let (tx, to_pc) = std::sync::mpsc::sync_channel::<Vec<u8>>(1024);
    let reading = session.clone();
    let reader = std::thread::spawn(move || {
        while let Some(packet) = reading.receive() {
            // 밀리면 버린다. TCP가 다시 보낸다.
            from_pc.try_send(packet).ok();
        }
    });
    let writing = session.clone();
    let writer = std::thread::spawn(move || {
        for packet in to_pc {
            writing.send(&packet);
        }
    });
    let mut closed = link.try_clone()?;
    let gone = tokio::task::spawn_blocking(move || {
        std::io::copy(&mut closed, &mut std::io::sink()).ok();
    });
    tokio::select! {
        _ = crate::oryx_vlan::run(entries, rx, tx) => {}
        _ = gone => {}
    }
    session.stop.store(true, Ordering::Relaxed);
    allow_err!(reader.join().map_err(|_| "reader panicked"));
    allow_err!(writer.join().map_err(|_| "writer panicked"));
    Ok(())
}

/// 랜카드에 장비와 같은 대역의 주소를 주고, 그 장비로 가는 길만 이리로 돌린다.
fn configure(devices: &[Ipv4Addr]) -> ResultType<()> {
    let nics: Vec<Ipv4Addr> = default_net::get_interfaces()
        .iter()
        .flat_map(|i| i.ipv4.iter().map(|n| n.addr))
        .collect();
    netsh(&["set", "interface", NAME, "metric=1", "dadtransmits=0", "store=active"])?;
    let mut nets: Vec<[u8; 3]> = Vec::new();
    let mut mine = Vec::new();
    for device in devices {
        let [a, b, c, _] = device.octets();
        if !nets.contains(&[a, b, c]) {
            nets.push([a, b, c]);
            let Some(me) = (235..=249)
                .rev()
                .map(|d| Ipv4Addr::new(a, b, c, d))
                .find(|ip| !devices.contains(ip) && !nics.contains(ip))
            else {
                bail!("no free address");
            };
            mine.push(me);
            netsh(&["add", "address", NAME, &me.to_string(), "255.255.255.0", "store=active"])?;
            // 이 PC가 같은 대역의 랜에 이미 붙어 있으면 그쪽 통신은 그대로 둔다.
            if nics.iter().any(|ip| ip.octets()[..3] == [a, b, c]) {
                netsh(&["delete", "route", &format!("{a}.{b}.{c}.0/24"), NAME, "store=active"])?;
                // 위에서 장비 검색에 쓰는 방송 길도 함께 지워진다.
                netsh(&["add", "route", &format!("{a}.{b}.{c}.255/32"), NAME, "metric=0", "store=active"])?;
            }
        }
        netsh(&["add", "route", &format!("{device}/32"), NAME, "metric=0", "store=active"])?;
    }
    // Windows가 새 주소가 겹치는지 확인하는 몇 초 동안은 그 주소로 보낼 수 없다.
    let started = Instant::now();
    while !mine.iter().all(|me| UdpSocket::bind((*me, 0)).is_ok()) {
        if started.elapsed() > Duration::from_secs(15) {
            bail!("the address is not ready");
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    // Windows는 255.255.255.255로 가는 길을 기억해 두어서, 처음 얼마간은 원래 랜카드로 보낸다.
    // 프로그램의 첫 장비 검색이 사라지지 않게 빈 방송(9번은 버리는 포트)으로 길을 바꿔 놓는다.
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(5) {
        let probe = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
        probe.set_broadcast(true)?;
        probe.connect((Ipv4Addr::BROADCAST, 9))?;
        if mine.iter().any(|me| probe.local_addr().map_or(false, |a| a.ip() == *me)) {
            break;
        }
        allow_err!(probe.send(&[]));
        std::thread::sleep(Duration::from_millis(100));
    }
    Ok(())
}

fn netsh(args: &[&str]) -> ResultType<()> {
    let mut dir = [0u16; 260];
    let n = unsafe { GetSystemDirectoryW(dir.as_mut_ptr(), dir.len() as _) } as usize;
    let exe = format!("{}\\netsh.exe", String::from_utf16_lossy(&dir[..n.min(dir.len())]));
    let out = std::process::Command::new(exe)
        .args(["interface", "ipv4"])
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()?;
    if !out.status.success() {
        bail!("netsh {}: {}", args.join(" "), String::from_utf8_lossy(&out.stdout).trim());
    }
    Ok(())
}

/// wintun.h의 함수들.
struct Api {
    create: unsafe extern "system" fn(*const u16, *const u16, *const GUID) -> *mut c_void,
    close: unsafe extern "system" fn(*mut c_void),
    start: unsafe extern "system" fn(*mut c_void, u32) -> *mut c_void,
    end: unsafe extern "system" fn(*mut c_void),
    wait_event: unsafe extern "system" fn(*mut c_void) -> HANDLE,
    receive: unsafe extern "system" fn(*mut c_void, *mut u32) -> *mut u8,
    release: unsafe extern "system" fn(*mut c_void, *const u8),
    allocate: unsafe extern "system" fn(*mut c_void, u32) -> *mut u8,
    send: unsafe extern "system" fn(*mut c_void, *const u8),
}

impl Api {
    fn load() -> ResultType<Self> {
        let name = wide(DLL);
        // 관리자 권한으로 도는 프로그램이므로 설치 폴더와 시스템 폴더에서만 찾는다.
        let flags = LOAD_LIBRARY_SEARCH_APPLICATION_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32;
        let dll = unsafe { LoadLibraryExW(name.as_ptr(), std::ptr::null_mut(), flags) };
        if dll.is_null() {
            bail!("{DLL}: {}", std::io::Error::last_os_error());
        }
        macro_rules! function {
            ($name:literal) => {{
                let f = unsafe { GetProcAddress(dll, concat!($name, "\0").as_ptr() as _) };
                if f.is_null() {
                    bail!("{DLL}: no {}", $name);
                }
                // wintun.h에 적힌 모양 그대로 부른다.
                unsafe { std::mem::transmute(f) }
            }};
        }
        Ok(Self {
            create: function!("WintunCreateAdapter"),
            close: function!("WintunCloseAdapter"),
            start: function!("WintunStartSession"),
            end: function!("WintunEndSession"),
            wait_event: function!("WintunGetReadWaitEvent"),
            receive: function!("WintunReceivePacket"),
            release: function!("WintunReleaseReceivePacket"),
            allocate: function!("WintunAllocateSendPacket"),
            send: function!("WintunSendPacket"),
        })
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

struct Session {
    api: Api,
    adapter: *mut c_void,
    session: *mut c_void,
    stop: AtomicBool,
}

// Wintun의 보내기와 받기는 여러 스레드에서 불러도 된다(wintun.h).
unsafe impl Send for Session {}
unsafe impl Sync for Session {}

impl Session {
    fn open() -> ResultType<Self> {
        let api = Api::load()?;
        // 늘 같은 랜카드로 보이게 한다. 다르면 Windows가 켤 때마다 새 네트워크로 센다.
        let id = GUID {
            Data1: 0x6f727978,
            Data2: 0x766c,
            Data3: 0x4e61,
            Data4: [0x8d, 0x21, 0x5a, 0x0c, 0x3e, 0x77, 0x19, 0xb4],
        };
        let (name, kind) = (wide(NAME), wide("Oryx"));
        let adapter = unsafe { (api.create)(name.as_ptr(), kind.as_ptr(), &id) };
        if adapter.is_null() {
            bail!("WintunCreateAdapter: {}", std::io::Error::last_os_error());
        }
        let session = unsafe { (api.start)(adapter, 0x40_0000) };
        if session.is_null() {
            let error = std::io::Error::last_os_error();
            unsafe { (api.close)(adapter) };
            bail!("WintunStartSession: {error}");
        }
        Ok(Self {
            api,
            adapter,
            session,
            stop: AtomicBool::new(false),
        })
    }

    /// 다음 패킷. 끝나면 None.
    fn receive(&self) -> Option<Vec<u8>> {
        while !self.stop.load(Ordering::Relaxed) {
            let mut size = 0;
            unsafe {
                let packet = (self.api.receive)(self.session, &mut size);
                if !packet.is_null() {
                    let copy = std::slice::from_raw_parts(packet, size as usize).to_vec();
                    (self.api.release)(self.session, packet);
                    return Some(copy);
                }
                WaitForSingleObject((self.api.wait_event)(self.session), 250);
            }
        }
        None
    }

    fn send(&self, packet: &[u8]) {
        unsafe {
            let to = (self.api.allocate)(self.session, packet.len() as u32);
            // 받는 쪽이 밀려 자리가 없으면 버린다.
            if !to.is_null() {
                std::ptr::copy_nonoverlapping(packet.as_ptr(), to, packet.len());
                (self.api.send)(self.session, to);
            }
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        unsafe {
            (self.api.end)(self.session);
            (self.api.close)(self.adapter);
        }
    }
}
