//! Oryx: 휴대폰에 꽂은 USB 랜으로 나가는 자체 통신(안드로이드 터널 전용 앱).
//!
//! 안드로이드는 DHCP가 없는 장비망(PLC에 바로 꽂은 랜선)을 통신망으로 쳐 주지 않고, 쓰려면 사람이
//! 휴대폰 설정에 고정 IP를 넣어야 한다. 그래서 어댑터는 앱이 직접 다루고(OryxUsbLan.kt) 여기서
//! 이더넷 프레임으로 TCP를 한다. 휴대폰 쪽 주소는 장비와 같은 대역에서 비어 있는 것을 스스로 고른다.

use hbb_common::log;
use smoltcp::{
    iface::{Config, Interface, SocketHandle, SocketSet},
    phy::{Checksum, Device, DeviceCapabilities, Medium, RxToken, TxToken},
    socket::tcp,
    time::{Duration as LanDuration, Instant as LanInstant},
    wire::{EthernetAddress, HardwareAddress, IpAddress, IpCidr, IpEndpoint, Ipv4Address},
};
use std::{
    collections::{HashMap, VecDeque},
    io::{self, Read, Write},
    net::{Ipv4Addr, Shutdown, SocketAddrV4, TcpListener, TcpStream},
    sync::{Arc, Condvar, Mutex, MutexGuard},
    time::{Duration, Instant},
};

const QUEUE: usize = 512;
const BUFFER: usize = 128 * 1024;
/// 이 번호부터 아래로 빈 주소를 찾는다. 장비·공유기가 잘 쓰지 않는 뒤쪽이다.
const CANDIDATES: std::ops::RangeInclusive<u8> = 235..=250;
const PROBES: u32 = 3;
const PROBE_WAIT: Duration = Duration::from_millis(250);
/// 연결이 하나도 없는 채 이만큼 지난 주소는 그사이 다른 장비가 쓸 수 있으므로 다시 고른다.
const ADDRESS_TRUST: Duration = Duration::from_secs(60);

static CURRENT: Mutex<Option<Arc<Lan>>> = Mutex::new(None);

pub fn start(mac: [u8; 6]) {
    stop();
    let lan = Lan::new(mac);
    let worker = lan.clone();
    std::thread::spawn(move || worker.run());
    *CURRENT.lock().unwrap() = Some(lan);
}

pub fn stop() {
    if let Some(lan) = CURRENT.lock().unwrap().take() {
        lan.lock().running = false;
        lan.changed.notify_all();
    }
}

pub fn current() -> Option<Arc<Lan>> {
    CURRENT.lock().unwrap().clone()
}

/// USB 랜에서 [target]을 찾아 붙는다. USB 랜이 없거나 그 장비가 거기 없으면 `None`.
pub fn connect(target: SocketAddrV4, timeout: Duration) -> io::Result<Option<TcpStream>> {
    let lan = match current() {
        Some(lan) => lan,
        None => return Ok(None),
    };
    let deadline = Instant::now() + timeout;
    let ip = *target.ip();
    if !(ip.is_private() || ip.is_link_local()) {
        return Ok(None);
    }
    let me = match lan.reach(ip) {
        Some(me) => me,
        None => return Ok(None),
    };
    log::info!("Oryx: tunnel to {target} uses the USB LAN adapter as {me}");
    let link = Arc::new(Link {
        handle: lan.open(me, target)?,
        lan,
    });
    link.wait_connected(deadline)?;
    link.into_stream().map(Some)
}

#[derive(Default)]
struct Wire {
    rx: VecDeque<Vec<u8>>,
    tx: VecDeque<Vec<u8>>,
}

struct Received(Vec<u8>);
struct Outgoing<'a>(&'a mut VecDeque<Vec<u8>>);

impl RxToken for Received {
    fn consume<R, F: FnOnce(&mut [u8]) -> R>(mut self, f: F) -> R {
        f(&mut self.0)
    }
}

impl TxToken for Outgoing<'_> {
    fn consume<R, F: FnOnce(&mut [u8]) -> R>(self, len: usize, f: F) -> R {
        let mut frame = vec![0; len];
        let result = f(&mut frame);
        self.0.push_back(frame);
        result
    }
}

impl Device for Wire {
    type RxToken<'a> = Received;
    type TxToken<'a> = Outgoing<'a>;

    fn receive(&mut self, _: LanInstant) -> Option<(Received, Outgoing<'_>)> {
        if self.tx.len() >= QUEUE {
            return None;
        }
        Some((Received(self.rx.pop_front()?), Outgoing(&mut self.tx)))
    }

    fn transmit(&mut self, _: LanInstant) -> Option<Outgoing<'_>> {
        (self.tx.len() < QUEUE).then(|| Outgoing(&mut self.tx))
    }

    fn capabilities(&self) -> DeviceCapabilities {
        let mut caps = DeviceCapabilities::default();
        caps.medium = Medium::Ethernet;
        caps.max_transmission_unit = 1514;
        caps.checksum.tcp = Checksum::Both;
        caps
    }
}

struct State {
    running: bool,
    mac: [u8; 6],
    wire: Wire,
    iface: Interface,
    sockets: SocketSet<'static>,
    /// ARP에 답한 주소.
    seen: HashMap<Ipv4Addr, Instant>,
    /// 대역(앞 세 자리)마다 고른 내 주소와 마지막으로 쓴 때.
    addresses: HashMap<[u8; 3], (Ipv4Addr, Instant)>,
    next_port: u16,
}

impl State {
    fn poll(&mut self) {
        self.iface
            .poll(LanInstant::now(), &mut self.wire, &mut self.sockets);
    }

    /// `from`이 0.0.0.0이면 주소를 갖지 않고 묻는다(RFC 5227). 상대의 ARP 표를 건드리지 않는다.
    fn ask(&mut self, from: Ipv4Addr, ip: Ipv4Addr) {
        let mut frame = Vec::with_capacity(42);
        frame.extend([0xff; 6]);
        frame.extend(self.mac);
        frame.extend([8, 6, 0, 1, 8, 0, 6, 4, 0, 1]);
        frame.extend(self.mac);
        frame.extend(from.octets());
        frame.extend([0; 6]);
        frame.extend(ip.octets());
        self.wire.tx.push_back(frame);
    }

    fn in_use(&self, net: [u8; 3]) -> bool {
        self.sockets.iter().any(|(_, socket)| match socket {
            smoltcp::socket::Socket::Tcp(s) => match s.local_endpoint() {
                Some(IpEndpoint {
                    addr: IpAddress::Ipv4(a),
                    ..
                }) => network(a.into()) == net,
                _ => false,
            },
        })
    }

    fn use_address(&mut self, net: [u8; 3], ip: Ipv4Addr) {
        self.iface.update_ip_addrs(|list| {
            list.retain(|c| match c.address() {
                IpAddress::Ipv4(a) => network(a.into()) != net,
            });
            if list.is_full() {
                list.remove(0);
            }
            list.push(IpCidr::new(IpAddress::Ipv4(Ipv4Address::from(ip)), 24))
                .ok();
        });
        self.addresses.insert(net, (ip, Instant::now()));
    }
}

pub struct Lan {
    state: Mutex<State>,
    changed: Condvar,
    /// 주소는 한 번에 한 연결만 고른다.
    choosing: Mutex<()>,
}

impl Lan {
    fn new(mac: [u8; 6]) -> Arc<Self> {
        let mut wire = Wire::default();
        let mut config = Config::new(HardwareAddress::Ethernet(EthernetAddress(mac)));
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or_default();
        config.random_seed = seed;
        let iface = Interface::new(config, &mut wire, LanInstant::now());
        Arc::new(Self {
            state: Mutex::new(State {
                running: true,
                mac,
                wire,
                iface,
                sockets: SocketSet::new(vec![]),
                seen: HashMap::new(),
                addresses: HashMap::new(),
                next_port: 49152 + (seed / 1000 % 16000) as u16,
            }),
            changed: Condvar::new(),
            choosing: Mutex::new(()),
        })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    fn run(&self) {
        let mut state = self.lock();
        while state.running {
            state.poll();
            self.changed.notify_all();
            let State { iface, sockets, .. } = &mut *state;
            let wait = iface
                .poll_delay(LanInstant::now(), sockets)
                .map_or(1000, |d| d.total_millis().clamp(1, 1000));
            state = self.wait(state, Duration::from_millis(wait));
        }
        for (_, socket) in state.sockets.iter_mut() {
            let smoltcp::socket::Socket::Tcp(s) = socket;
            s.abort();
        }
        self.changed.notify_all();
    }

    fn wait<'a>(&self, state: MutexGuard<'a, State>, time: Duration) -> MutexGuard<'a, State> {
        self.changed.wait_timeout(state, time).unwrap().0
    }

    /// 어댑터에서 받은 프레임.
    pub fn input(&self, frame: Vec<u8>) {
        let mut state = self.lock();
        if frame.len() >= 42 && frame[12..14] == [8, 6] {
            if state.seen.len() >= 1024 {
                state.seen.clear();
            }
            let sender = Ipv4Addr::new(frame[28], frame[29], frame[30], frame[31]);
            state.seen.insert(sender, Instant::now());
        }
        if state.wire.rx.len() < QUEUE {
            state.wire.rx.push_back(frame);
        }
        state.poll();
        self.changed.notify_all();
    }

    /// 어댑터로 내보낼 프레임. 없으면 [timeout]까지 기다린다.
    pub fn output(&self, timeout: Duration) -> Option<Vec<u8>> {
        let deadline = Instant::now() + timeout;
        let mut state = self.lock();
        loop {
            if let Some(frame) = state.wire.tx.pop_front() {
                return Some(frame);
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() || !state.running {
                return None;
            }
            state = self.wait(state, left);
        }
    }

    /// [target]이 USB 랜에 있으면, 그 장비와 이야기할 내 주소를 준다.
    fn reach(&self, target: Ipv4Addr) -> Option<Ipv4Addr> {
        let _choosing = self.choosing.lock().unwrap();
        let net = network(target);
        let known = {
            let state = self.lock();
            let known = state.addresses.get(&net).copied();
            known.filter(|(me, used)| {
                *me != target && (state.in_use(net) || used.elapsed() < ADDRESS_TRUST)
            })
        };
        let me = match known {
            Some((me, _)) => me,
            None => self.choose_address(target)?,
        };
        let mut found = false;
        for _ in 0..PROBES {
            found = self.ask_all(me, &[target], PROBE_WAIT).contains(&target);
            if found {
                break;
            }
        }
        if !found {
            return None;
        }
        self.lock().addresses.insert(net, (me, Instant::now()));
        Some(me)
    }

    fn choose_address(&self, target: Ipv4Addr) -> Option<Ipv4Addr> {
        let net = network(target);
        let mut free: Vec<Ipv4Addr> = CANDIDATES
            .map(|last| Ipv4Addr::new(net[0], net[1], net[2], last))
            .filter(|ip| *ip != target)
            .collect();
        for _ in 0..PROBES {
            let used = self.ask_all(Ipv4Addr::UNSPECIFIED, &free, PROBE_WAIT);
            free.retain(|ip| !used.contains(ip));
        }
        let me = free.pop();
        match me {
            Some(me) => self.lock().use_address(net, me),
            None => log::error!("Oryx: no free address next to {target} on the USB LAN"),
        }
        me
    }

    /// 물어본 주소가 모두 답하거나 [time]이 지나면, 답한 주소를 돌려준다.
    fn ask_all(&self, from: Ipv4Addr, ips: &[Ipv4Addr], time: Duration) -> Vec<Ipv4Addr> {
        let started = Instant::now();
        let mut state = self.lock();
        for ip in ips {
            state.seen.remove(ip);
            state.ask(from, *ip);
        }
        self.changed.notify_all();
        loop {
            let answered: Vec<_> = ips
                .iter()
                .filter(|ip| state.seen.contains_key(ip))
                .copied()
                .collect();
            let left = time.saturating_sub(started.elapsed());
            if answered.len() == ips.len() || left.is_zero() || !state.running {
                return answered;
            }
            state = self.wait(state, left);
        }
    }

    fn open(&self, me: Ipv4Addr, target: SocketAddrV4) -> io::Result<SocketHandle> {
        let mut socket = tcp::Socket::new(
            tcp::SocketBuffer::new(vec![0; BUFFER]),
            tcp::SocketBuffer::new(vec![0; BUFFER]),
        );
        socket.set_nagle_enabled(false);
        socket.set_ack_delay(None);
        socket.set_keep_alive(Some(LanDuration::from_secs(10)));
        socket.set_timeout(Some(LanDuration::from_secs(30)));
        let mut state = self.lock();
        let port = state.next_port;
        state.next_port = if port == u16::MAX { 49152 } else { port + 1 };
        socket
            .connect(
                state.iface.context(),
                (IpAddress::Ipv4(Ipv4Address::from(*target.ip())), target.port()),
                (IpAddress::Ipv4(Ipv4Address::from(me)), port),
            )
            .map_err(|e| io::Error::new(io::ErrorKind::Other, e.to_string()))?;
        let handle = state.sockets.add(socket);
        state.poll();
        self.changed.notify_all();
        Ok(handle)
    }
}

/// USB 랜의 TCP 연결 하나. 앱의 나머지는 보통 소켓만 다루므로 앱 안의 소켓 한 쌍으로 이어 준다.
struct Link {
    lan: Arc<Lan>,
    handle: SocketHandle,
}

impl Link {
    fn wait_connected(&self, deadline: Instant) -> io::Result<()> {
        let mut state = self.lan.lock();
        loop {
            match state.sockets.get::<tcp::Socket>(self.handle).state() {
                tcp::State::SynSent | tcp::State::SynReceived => {}
                tcp::State::Closed => return Err(io::ErrorKind::ConnectionRefused.into()),
                _ => return Ok(()),
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() || !state.running {
                return Err(io::ErrorKind::TimedOut.into());
            }
            state = self.lan.wait(state, left);
        }
    }

    fn into_stream(self: Arc<Self>) -> io::Result<TcpStream> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let outer = TcpStream::connect(listener.local_addr()?)?;
        // 다른 앱이 먼저 붙었으면 그 소켓은 버린다.
        let inner = loop {
            let (inner, peer) = listener.accept()?;
            if peer == outer.local_addr()? {
                break inner;
            }
        };
        inner.set_nodelay(true)?;
        outer.set_nodelay(true)?;
        let reader = inner.try_clone()?;
        let link = self.clone();
        std::thread::spawn(move || link.send_all(reader));
        std::thread::spawn(move || self.receive_all(inner));
        Ok(outer)
    }

    fn send_all(&self, mut from: TcpStream) {
        let mut buf = vec![0; 16 * 1024];
        loop {
            let n = from.read(&mut buf).unwrap_or(0);
            if n == 0 {
                self.lan.lock().sockets.get_mut::<tcp::Socket>(self.handle).close();
                self.lan.changed.notify_all();
                return;
            }
            let mut sent = 0;
            let mut state = self.lan.lock();
            while sent < n {
                let socket = state.sockets.get_mut::<tcp::Socket>(self.handle);
                match socket.send_slice(&buf[sent..n]) {
                    Ok(0) => state = self.lan.wait(state, Duration::from_secs(1)),
                    Ok(k) => {
                        sent += k;
                        state.poll();
                        self.lan.changed.notify_all();
                    }
                    Err(_) => {
                        from.shutdown(Shutdown::Both).ok();
                        return;
                    }
                }
            }
        }
    }

    fn receive_all(&self, mut to: TcpStream) {
        let mut buf = vec![0; 16 * 1024];
        loop {
            let n = {
                let mut state = self.lan.lock();
                loop {
                    let socket = state.sockets.get_mut::<tcp::Socket>(self.handle);
                    if socket.can_recv() {
                        let n = socket.recv_slice(&mut buf).unwrap_or(0);
                        state.poll();
                        self.lan.changed.notify_all();
                        break n;
                    }
                    if !socket.may_recv() {
                        break 0;
                    }
                    state = self.lan.wait(state, Duration::from_secs(1));
                }
            };
            if n == 0 || to.write_all(&buf[..n]).is_err() {
                break;
            }
        }
        let open = {
            let state = self.lan.lock();
            let socket = state.sockets.get::<tcp::Socket>(self.handle);
            socket.state() == tcp::State::CloseWait
        };
        // 장비가 보내기만 끝냈으면 받는 쪽은 열어 둔다.
        let how = if open { Shutdown::Write } else { Shutdown::Both };
        to.shutdown(how).ok();
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        let mut state = self.lan.lock();
        // 마지막 데이터와 FIN이 나갈 때까지 잠깐 기다리고, 그래도 남으면 끊는다.
        let deadline = Instant::now() + Duration::from_secs(2);
        while state.running && Instant::now() < deadline {
            match state.sockets.get::<tcp::Socket>(self.handle).state() {
                tcp::State::FinWait1 | tcp::State::Closing | tcp::State::LastAck => {
                    state = self.lan.wait(state, Duration::from_millis(100));
                }
                _ => break,
            }
        }
        let socket = state.sockets.get_mut::<tcp::Socket>(self.handle);
        if !matches!(socket.state(), tcp::State::Closed | tcp::State::TimeWait) {
            socket.abort();
            state.poll();
        }
        state.sockets.remove(self.handle);
        self.lan.changed.notify_all();
    }
}

fn network(ip: Ipv4Addr) -> [u8; 3] {
    let [a, b, c, _] = ip.octets();
    [a, b, c]
}

#[cfg(target_os = "android")]
mod jni_api {
    use super::*;
    use hbb_common::libc;
    use jni::{
        objects::{JByteArray, JClass, JString},
        sys::{jbyteArray, jint},
        JNIEnv,
    };

    #[no_mangle]
    pub extern "system" fn Java_ffi_FFI_oryxLanStart(env: JNIEnv, _: JClass, mac: JByteArray) {
        match env.convert_byte_array(&mac).map(<[u8; 6]>::try_from) {
            Ok(Ok(mac)) => start(mac),
            _ => log::error!("Oryx: invalid USB LAN MAC address"),
        }
    }

    #[no_mangle]
    pub extern "system" fn Java_ffi_FFI_oryxLanStop(_: JNIEnv, _: JClass) {
        stop();
    }

    #[no_mangle]
    pub extern "system" fn Java_ffi_FFI_oryxLanInput(env: JNIEnv, _: JClass, frame: JByteArray) {
        if let (Some(lan), Ok(frame)) = (current(), env.convert_byte_array(&frame)) {
            lan.input(frame);
        }
    }

    #[no_mangle]
    pub extern "system" fn Java_ffi_FFI_oryxLanOutput(
        env: JNIEnv,
        _: JClass,
        timeout_ms: jint,
    ) -> jbyteArray {
        current()
            .and_then(|lan| lan.output(Duration::from_millis(timeout_ms.max(0) as _)))
            .and_then(|frame| env.byte_array_from_slice(&frame).ok())
            .map_or(std::ptr::null_mut(), |array| array.into_raw())
    }

    /// 결과: `ok`, `refused`, `timeout`, USB 랜에 없으면 빈 문자열.
    #[no_mangle]
    pub extern "system" fn Java_ffi_FFI_oryxLanTest<'a>(
        mut env: JNIEnv<'a>,
        _: JClass<'a>,
        address: JString<'a>,
    ) -> JString<'a> {
        let address: String = match env.get_string(&address) {
            Ok(s) => s.into(),
            Err(_) => String::new(),
        };
        let answer = match address.parse() {
            Ok(target) => match connect(target, Duration::from_secs(5)) {
                Ok(Some(_)) => "ok",
                Ok(None) => "",
                Err(e) if e.kind() == io::ErrorKind::ConnectionRefused => "refused",
                Err(_) => "timeout",
            },
            Err(_) => "",
        };
        env.new_string(answer).unwrap_or_default()
    }

    /// 어댑터를 표준 방식(CDC)으로 바꾼다. 안드로이드 API로는 커널 드라이버가 붙은 채라 바꿀 수 없다.
    #[no_mangle]
    pub extern "system" fn Java_ffi_FFI_oryxUsbConfigure(
        _: JNIEnv,
        _: JClass,
        fd: jint,
        interfaces: jint,
        configuration: jint,
    ) -> jint {
        #[repr(C)]
        struct Command {
            interface: libc::c_int,
            code: libc::c_int,
            data: *mut libc::c_void,
        }
        const DISCONNECT: libc::c_int = 0x5516; // _IO('U', 22)
        const SET_CONFIGURATION: libc::c_int = 0x8004_5505_u32 as _; // _IOR('U', 5, unsigned int)
        let on_interface = 0xC000_5512_u32 | ((std::mem::size_of::<Command>() as u32) << 16); // _IOWR('U', 18, ..)
        for interface in 0..interfaces {
            let mut command = Command {
                interface,
                code: DISCONNECT,
                data: std::ptr::null_mut(),
            };
            // 드라이버가 없던 인터페이스는 실패하지만 상관없다.
            unsafe { libc::ioctl(fd, on_interface as libc::c_int, &mut command) };
        }
        let mut configuration = configuration as libc::c_uint;
        if unsafe { libc::ioctl(fd, SET_CONFIGURATION, &mut configuration) } < 0 {
            let e = io::Error::last_os_error();
            log::error!("Oryx: failed to change the USB LAN mode: {e}");
            return e.raw_os_error().unwrap_or(-1);
        }
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLC: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 210);
    const PLC_MAC: [u8; 6] = [0, 0x0b, 0x29, 1, 2, 3];

    /// 랜선 끝의 PLC. 2002 포트로 온 것을 되돌려 보내고, 250번 주소도 다른 장비가 쓰고 있다.
    fn plug_in_plc() -> Arc<Lan> {
        let phone = Lan::new([2, 0, 0, 0, 0, 1]);
        let lan = phone.clone();
        std::thread::spawn(move || lan.run());
        let plc = Lan::new(PLC_MAC);
        {
            let mut state = plc.lock();
            state.use_address(network(PLC), PLC);
            for _ in 0..3 {
                let mut socket = tcp::Socket::new(
                    tcp::SocketBuffer::new(vec![0; BUFFER]),
                    tcp::SocketBuffer::new(vec![0; BUFFER]),
                );
                socket.listen(2002).unwrap();
                state.sockets.add(socket);
            }
        }
        let (from, to) = (phone.clone(), plc.clone());
        std::thread::spawn(move || loop {
            if let Some(frame) = from.output(Duration::from_millis(100)) {
                if frame[12..14] == [8, 6] && frame[38..42] == [192, 168, 1, 250] {
                    let mut answer = frame.clone();
                    answer[21] = 2;
                    answer[28..32].copy_from_slice(&[192, 168, 1, 250]);
                    from.input(answer);
                }
                to.input(frame);
            }
        });
        let to = phone.clone();
        std::thread::spawn(move || loop {
            {
                let mut state = plc.lock();
                for (_, socket) in state.sockets.iter_mut() {
                    let smoltcp::socket::Socket::Tcp(s) = socket;
                    if s.can_recv() && s.can_send() {
                        let mut buf = vec![0; s.send_capacity() - s.send_queue()];
                        let n = s.recv_slice(&mut buf).unwrap();
                        s.send_slice(&buf[..n]).unwrap();
                    } else if s.state() == tcp::State::CloseWait && !s.can_recv() {
                        s.close();
                    }
                }
                state.poll();
            }
            if let Some(frame) = plc.output(Duration::from_millis(1)) {
                to.input(frame);
            }
        });
        phone
    }

    #[test]
    fn usb_lan_reaches_equipment_without_any_address_setting() {
        let phone = plug_in_plc();
        *CURRENT.lock().unwrap() = Some(phone.clone());
        let limit = Duration::from_secs(5);

        let mut stream = connect(SocketAddrV4::new(PLC, 2002), limit).unwrap().unwrap();
        let me = phone.lock().addresses[&network(PLC)].0;
        assert_eq!(me, Ipv4Addr::new(192, 168, 1, 249));

        let data: Vec<u8> = (0..1_000_000u32).map(|i| (i * 7 / 3) as u8).collect();
        let (mut writer, sent) = (stream.try_clone().unwrap(), data.clone());
        std::thread::spawn(move || {
            writer.write_all(&sent).unwrap();
            writer.shutdown(Shutdown::Write).unwrap();
        });
        let mut received = Vec::new();
        stream.read_to_end(&mut received).unwrap();
        assert_eq!(received.len(), data.len());
        assert!(received == data);

        let closed = connect(SocketAddrV4::new(PLC, 2005), limit).unwrap_err();
        assert_eq!(closed.kind(), io::ErrorKind::ConnectionRefused);
        let absent = SocketAddrV4::new(Ipv4Addr::new(192, 168, 1, 99), 2002);
        assert!(connect(absent, limit).unwrap().is_none());

        // 끝난 연결은 남지 않고, 어댑터를 뽑으면 쓰던 연결이 끊긴다.
        let mut open = connect(SocketAddrV4::new(PLC, 2002), limit).unwrap().unwrap();
        let end = Instant::now() + limit;
        while phone.lock().sockets.iter().count() > 1 && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(phone.lock().sockets.iter().count(), 1);
        stop();
        assert_eq!(open.read(&mut [0; 8]).unwrap_or(0), 0);
    }
}
