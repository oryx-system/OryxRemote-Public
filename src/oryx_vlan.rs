//! Oryx: 가상 랜카드. 사무실 PC의 프로그램이 현장 장비의 진짜 IP로, 포트에 상관없이 붙는다.
//! M2I 화면 전송처럼 UDP 검색과 FTP를 함께 쓰는 프로그램은 포트 하나짜리 터널로는 되지 않는다.
//!
//! 장비 터널 규칙의 호스트가 "LAN:<장비 IP>"이면 그 터널의 채널은 이렇게 시작한다.
//!   [종류][포트 2바이트] 뒤에 현장이 [0 = 됨 / 1 = 안 됨] 한 바이트로 답한다.
//!   TCP: 그 뒤로는 그대로 이어진다.  PING: 답이 결과다.
//!   UDP: [길이 2][사무실 포트 2][장비 IP 4][장비 포트 2][내용]이 양쪽으로 반복된다.
//! 승인·암호화·재접속은 장비 터널의 것을 그대로 쓴다. 승인받은 장비 하나와만 통한다.

use hbb_common::{
    log,
    tokio::{
        self,
        io::{AsyncReadExt, AsyncWriteExt},
        net::{TcpListener, TcpStream, UdpSocket},
        sync::mpsc,
        time::timeout,
    },
};
use std::{
    collections::HashMap,
    io,
    net::{Ipv4Addr, SocketAddr, SocketAddrV4},
    sync::Arc,
    time::Duration,
};

const HOST: &str = "LAN:";
const TCP: u8 = 1;
const UDP: u8 = 2;
const PING: u8 = 3;
const OK: u8 = 0;
const FAILED: u8 = 1;
const CONNECT: Duration = Duration::from_secs(3);
/// 사무실이 끊은 뒤 장비가 마저 닫기를 기다리는 시간.
const LINGER: Duration = Duration::from_secs(30);
const MAX_UDP_PORTS: usize = 64;

// ---- 현장 ----

/// 장비 터널이 대상에 붙는 자리. "LAN:"이 아니면 원래대로 붙는다.
pub async fn connect(addr: &str) -> io::Result<TcpStream> {
    let Some(target) = addr.strip_prefix(HOST) else {
        return TcpStream::connect(addr).await;
    };
    let ip = target
        .rsplit_once(':')
        .and_then(|(ip, _)| ip.parse::<Ipv4Addr>().ok())
        .filter(|ip| ip.is_private() || ip.is_link_local())
        .ok_or(io::ErrorKind::InvalidInput)?;
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let outer = TcpStream::connect(listener.local_addr()?).await?;
    // 다른 프로그램이 먼저 붙었으면 그 소켓은 버린다.
    let inner = loop {
        let (inner, peer) = listener.accept().await?;
        if peer == outer.local_addr()? {
            break inner;
        }
    };
    outer.set_nodelay(true)?;
    tokio::spawn(async move {
        if let Err(e) = serve(inner, ip).await {
            log::trace!("virtual LAN channel to {ip}: {e}");
        }
    });
    Ok(outer)
}

async fn serve(mut office: TcpStream, ip: Ipv4Addr) -> io::Result<()> {
    office.set_nodelay(true)?;
    let mut head = [0; 3];
    office.read_exact(&mut head).await?;
    let port = u16::from_be_bytes([head[1], head[2]]);
    match head[0] {
        TCP => match timeout(CONNECT, TcpStream::connect((ip, port))).await {
            Ok(Ok(device)) => {
                office.write_all(&[OK]).await?;
                relay(office, device).await
            }
            _ => office.write_all(&[FAILED]).await,
        },
        UDP => {
            office.write_all(&[OK]).await?;
            serve_udp(office, ip).await
        }
        PING => {
            let answer = if ping(ip).await { OK } else { FAILED };
            office.write_all(&[answer]).await
        }
        _ => Err(io::ErrorKind::InvalidData.into()),
    }
}

async fn relay(office: TcpStream, device: TcpStream) -> io::Result<()> {
    device.set_nodelay(true)?;
    let (mut from_office, mut to_office) = office.into_split();
    let (mut from_device, mut to_device) = device.into_split();
    let mut down = tokio::spawn(async move {
        tokio::io::copy(&mut from_device, &mut to_office).await.ok();
        to_office.shutdown().await.ok();
    });
    let up = tokio::io::copy(&mut from_office, &mut to_device).await;
    to_device.shutdown().await.ok();
    if timeout(LINGER, &mut down).await.is_err() {
        down.abort();
    }
    up.map(|_| ())
}

struct Datagram {
    office_port: u16,
    device: SocketAddrV4,
    data: Vec<u8>,
}

impl Datagram {
    fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(10 + self.data.len());
        out.extend(((8 + self.data.len()) as u16).to_be_bytes());
        out.extend(self.office_port.to_be_bytes());
        out.extend(self.device.ip().octets());
        out.extend(self.device.port().to_be_bytes());
        out.extend(&self.data);
        out
    }

    async fn read<R: AsyncReadExt + Unpin>(from: &mut R) -> io::Result<Self> {
        let mut body = vec![0; from.read_u16().await? as usize];
        from.read_exact(&mut body).await?;
        if body.len() < 8 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(Self {
            office_port: u16::from_be_bytes([body[0], body[1]]),
            device: SocketAddrV4::new(
                Ipv4Addr::new(body[2], body[3], body[4], body[5]),
                u16::from_be_bytes([body[6], body[7]]),
            ),
            data: body.split_off(8),
        })
    }
}

/// 255.255.255.255이거나 [ip]가 속한 대역(앞 세 자리)의 방송 주소.
fn is_broadcast(to: Ipv4Addr, ip: Ipv4Addr) -> bool {
    to.is_broadcast() || (to.octets()[..3] == ip.octets()[..3] && to.octets()[3] == 255)
}

async fn serve_udp(office: TcpStream, ip: Ipv4Addr) -> io::Result<()> {
    // 랜카드가 여럿이면 장비 쪽 랜카드로 방송한다.
    let route = std::net::UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    route.connect((ip, 9))?;
    let me = route.local_addr()?.ip();
    drop(route);

    let (mut from_office, mut to_office) = office.into_split();
    let (tx, mut rx) = mpsc::channel::<Datagram>(256);
    tokio::spawn(async move {
        while let Some(d) = rx.recv().await {
            if to_office.write_all(&d.encode()).await.is_err() {
                return;
            }
        }
    });
    let mut sockets: HashMap<u16, (Arc<UdpSocket>, AbortOnDrop)> = HashMap::new();
    loop {
        let d = Datagram::read(&mut from_office).await?;
        if *d.device.ip() != ip && !is_broadcast(*d.device.ip(), ip) {
            continue;
        }
        if !sockets.contains_key(&d.office_port) {
            if sockets.len() >= MAX_UDP_PORTS {
                sockets.clear();
            }
            // 정해진 포트로 답하는 장비가 있어 되도록 같은 포트를 쓴다.
            let socket = match UdpSocket::bind((me, d.office_port)).await {
                Ok(s) => s,
                Err(_) => UdpSocket::bind((me, 0)).await?,
            };
            socket.set_broadcast(true)?;
            let socket = Arc::new(socket);
            let reader = tokio::spawn(answers(socket.clone(), d.office_port, ip, tx.clone()));
            sockets.insert(d.office_port, (socket, AbortOnDrop(reader)));
        }
        if let Some((socket, _)) = sockets.get(&d.office_port) {
            if let Err(e) = socket.send_to(&d.data, d.device).await {
                log::trace!("virtual LAN datagram to {}: {e}", d.device);
            }
        }
    }
}

struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

async fn answers(
    socket: Arc<UdpSocket>,
    office_port: u16,
    ip: Ipv4Addr,
    tx: mpsc::Sender<Datagram>,
) {
    let mut buf = vec![0; 65507];
    loop {
        match socket.recv_from(&mut buf).await {
            // 승인받은 장비의 답만 넘긴다.
            Ok((n, SocketAddr::V4(device))) if *device.ip() == ip => {
                tx.try_send(Datagram {
                    office_port,
                    device,
                    data: buf[..n].to_vec(),
                })
                .ok();
            }
            Ok(_) => {}
            // Windows는 앞서 보낸 것이 거절되면 여기서 오류를 준다. 소켓은 계속 쓸 수 있다.
            Err(_) => tokio::time::sleep(Duration::from_millis(20)).await,
        }
    }
}

/// 관리자 권한 없이 되도록 시스템의 ping을 쓴다.
async fn ping(ip: Ipv4Addr) -> bool {
    let mut command = tokio::process::Command::new("ping");
    #[cfg(windows)]
    command
        .args(["-n", "1", "-w", "2000"])
        .creation_flags(winapi::um::winbase::CREATE_NO_WINDOW);
    #[cfg(not(windows))]
    command.args(["-c", "1", "-W", "2"]);
    command.arg(ip.to_string()).kill_on_drop(true);
    match timeout(Duration::from_secs(5), command.output()).await {
        // Windows는 다른 기기가 '도달할 수 없음'이라고 답해도 성공으로 끝난다.
        Ok(Ok(out)) => out.status.success() && String::from_utf8_lossy(&out.stdout).to_uppercase().contains("TTL="),
        _ => false,
    }
}

// ---- 사무실 ----

#[cfg(any(windows, test))]
pub use office::run;

/// 가상 랜카드에서 나온 패킷을 장비 터널 채널로 바꾼다. TCP는 여기서 끝맺어 스트림만 보낸다.
#[cfg(any(windows, test))]
mod office {
    use super::*;
    use hbb_common::{bytes::Bytes, tokio::sync::Notify};
    use smoltcp::{
        iface::{Config, Interface, SocketHandle, SocketSet},
        phy::{Device, DeviceCapabilities, Medium, RxToken, TxToken},
        socket::tcp,
        time::Instant as LanInstant,
        wire::{
            HardwareAddress, Icmpv4Packet, Icmpv4Repr, IpAddress, IpCidr, IpProtocol, Ipv4Address,
            Ipv4Packet, Ipv4Repr, TcpPacket, UdpPacket, UdpRepr,
        },
    };
    use std::collections::VecDeque;

    const BUFFER: usize = 256 * 1024;
    const MTU: usize = 1500;
    /// smoltcp가 '이 주소로 온 것은 모두 받는다'를 켜는 데 쓰는 자리 주소. 밖으로 나가지 않는다.
    const INSIDE: Ipv4Address = Ipv4Address::new(198, 18, 0, 1);
    /// UDP 통로가 끊겼을 때 다시 여는 간격. 거절된 현장에 로그인을 되풀이하지 않는다.
    const REOPEN: Duration = Duration::from_secs(3);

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
            let mut packet = vec![0; len];
            let result = f(&mut packet);
            self.0.push_back(packet);
            result
        }
    }
    impl Device for Wire {
        type RxToken<'a> = Received;
        type TxToken<'a> = Outgoing<'a>;
        fn receive(&mut self, _: LanInstant) -> Option<(Received, Outgoing<'_>)> {
            Some((Received(self.rx.pop_front()?), Outgoing(&mut self.tx)))
        }
        fn transmit(&mut self, _: LanInstant) -> Option<Outgoing<'_>> {
            (self.tx.len() < 512).then(|| Outgoing(&mut self.tx))
        }
        fn capabilities(&self) -> DeviceCapabilities {
            let mut caps = DeviceCapabilities::default();
            caps.medium = Medium::Ip;
            caps.max_transmission_unit = MTU;
            caps
        }
    }

    type Ends = (SocketAddrV4, SocketAddrV4);
    type Pipe = (mpsc::Sender<Bytes>, mpsc::Receiver<Bytes>);

    enum Flow {
        /// 현장이 장비에 붙는 동안 첫 패킷(SYN)을 들고 있는다.
        Dialing(Vec<u8>),
        Open {
            handle: SocketHandle,
            to: Option<mpsc::Sender<Bytes>>,
            from: mpsc::Receiver<Bytes>,
            left: Bytes,
        },
    }

    enum Event {
        Dialed(Ends, Option<Pipe>),
        Packet(Vec<u8>),
        Datagram(Datagram),
    }

    /// [entries]: 장비 IP마다 그 장비 터널의 입구. [from_pc]가 닫히면 끝난다.
    pub async fn run(
        entries: HashMap<Ipv4Addr, SocketAddr>,
        mut from_pc: mpsc::Receiver<Vec<u8>>,
        to_pc: std::sync::mpsc::SyncSender<Vec<u8>>,
    ) {
        let mut wire = Wire::default();
        let mut config = Config::new(HardwareAddress::Ip);
        config.random_seed = hbb_common::rand::random();
        let mut iface = Interface::new(config, &mut wire, LanInstant::now());
        iface.update_ip_addrs(|a| {
            a.push(IpCidr::new(IpAddress::Ipv4(INSIDE), 32)).ok();
        });
        iface.routes_mut().add_default_ipv4_route(INSIDE).ok();
        iface.set_any_ip(true);
        let mut sockets = SocketSet::new(vec![]);
        let mut flows: HashMap<Ends, Flow> = HashMap::new();
        // UDP 답을 돌려줄 이 PC의 주소. 보낼 때의 주소를 기억한다.
        let mut pc = Ipv4Addr::UNSPECIFIED;
        let wake = Arc::new(Notify::new());
        let (events, mut event) = mpsc::unbounded_channel::<Event>();
        let udp: HashMap<Ipv4Addr, mpsc::Sender<Datagram>> = entries
            .iter()
            .map(|(ip, entry)| {
                let (tx, rx) = mpsc::channel(256);
                tokio::spawn(udp_link(*entry, rx, events.clone()));
                (*ip, tx)
            })
            .collect();

        loop {
            let delay = iface
                .poll_delay(LanInstant::now(), &sockets)
                .map_or(1000, |d| d.total_millis().min(1000));
            tokio::select! {
                packet = from_pc.recv() => {
                    let Some(packet) = packet else { return };
                    let mut next = Some(packet);
                    let mut taken = 0;
                    while let Some(packet) = next.take() {
                        if packet.len() >= 16 {
                            pc = Ipv4Addr::new(packet[12], packet[13], packet[14], packet[15]);
                        }
                        from_pc_packet(packet, &entries, &udp, &mut flows, &mut wire, &wake, &events);
                        taken += 1;
                        if taken < 64 {
                            next = from_pc.try_recv().ok();
                        }
                    }
                }
                Some(e) = event.recv() => match e {
                    Event::Packet(p) => wire.tx.push_back(p),
                    Event::Datagram(d) => wire.tx.push_back(udp_packet(&d, pc)),
                    Event::Dialed(ends, pipe) => {
                        let Some(Flow::Dialing(syn)) = flows.remove(&ends) else { continue };
                        if let Some((to, from)) = pipe {
                            let mut socket = tcp::Socket::new(
                                tcp::SocketBuffer::new(vec![0; BUFFER]),
                                tcp::SocketBuffer::new(vec![0; BUFFER]),
                            );
                            socket.set_nagle_enabled(false);
                            let at = (IpAddress::Ipv4((*ends.1.ip()).into()), ends.1.port());
                            if socket.listen(at).is_ok() {
                                let handle = sockets.add(socket);
                                flows.insert(ends, Flow::Open { handle, to: Some(to), from, left: Bytes::new() });
                            }
                        }
                        // 붙지 못했으면 받을 소켓이 없어 '거절'로 답하게 된다.
                        wire.rx.push_back(syn);
                    }
                },
                _ = wake.notified() => {}
                _ = tokio::time::sleep(Duration::from_millis(delay)) => {}
            }
            loop {
                let mut moved = iface.poll(LanInstant::now(), &mut wire, &mut sockets);
                flows.retain(|_, flow| match flow {
                    Flow::Dialing(_) => true,
                    Flow::Open { handle, to, from, left } => {
                        let socket = sockets.get_mut::<tcp::Socket>(*handle);
                        moved |= pump(socket, to, from, left);
                        if socket.state() == tcp::State::Closed {
                            sockets.remove(*handle);
                            return false;
                        }
                        true
                    }
                });
                for packet in wire.tx.drain(..) {
                    // 랜카드가 밀리면 버린다. TCP가 다시 보낸다.
                    to_pc.try_send(packet).ok();
                }
                if !moved {
                    break;
                }
            }
        }
    }

    /// 소켓과 채널 사이로 옮긴다. 옮긴 것이 있으면 true.
    fn pump(
        socket: &mut tcp::Socket,
        to: &mut Option<mpsc::Sender<Bytes>>,
        from: &mut mpsc::Receiver<Bytes>,
        left: &mut Bytes,
    ) -> bool {
        let mut moved = false;
        while socket.can_recv() {
            let Some(sender) = to.as_ref() else { break };
            match sender.try_reserve() {
                Ok(slot) => {
                    if let Ok(data) = socket.recv(|b| (b.len(), Bytes::copy_from_slice(b))) {
                        slot.send(data);
                        moved = true;
                    }
                }
                Err(mpsc::error::TrySendError::Full(_)) => break,
                Err(mpsc::error::TrySendError::Closed(_)) => {
                    socket.abort();
                    return true;
                }
            }
        }
        if to.is_some() && !socket.may_recv() && !socket.can_recv() && socket.state() != tcp::State::Listen
            && socket.state() != tcp::State::SynReceived
        {
            *to = None;
        }
        while socket.can_send() {
            if left.is_empty() {
                match from.try_recv() {
                    Ok(data) => *left = data,
                    Err(mpsc::error::TryRecvError::Empty) => break,
                    Err(mpsc::error::TryRecvError::Disconnected) => {
                        socket.close();
                        moved = true;
                        break;
                    }
                }
            }
            match socket.send_slice(left) {
                Ok(n) if n > 0 => {
                    let _ = left.split_to(n);
                    moved = true;
                }
                _ => break,
            }
        }
        moved
    }

    fn from_pc_packet(
        packet: Vec<u8>,
        entries: &HashMap<Ipv4Addr, SocketAddr>,
        udp: &HashMap<Ipv4Addr, mpsc::Sender<Datagram>>,
        flows: &mut HashMap<Ends, Flow>,
        wire: &mut Wire,
        wake: &Arc<Notify>,
        events: &mpsc::UnboundedSender<Event>,
    ) {
        let Ok(ip) = Ipv4Packet::new_checked(&packet[..]) else { return };
        let (from, to) = (Ipv4Addr::from(ip.src_addr()), Ipv4Addr::from(ip.dst_addr()));
        match ip.next_header() {
            IpProtocol::Tcp => {
                let Some(entry) = entries.get(&to) else { return };
                let Ok(tcp) = TcpPacket::new_checked(ip.payload()) else { return };
                let ends = (
                    SocketAddrV4::new(from, tcp.src_port()),
                    SocketAddrV4::new(to, tcp.dst_port()),
                );
                match flows.get(&ends) {
                    Some(Flow::Dialing(_)) => return,
                    None if tcp.syn() && !tcp.ack() => {
                        tokio::spawn(dial(*entry, ends, wake.clone(), events.clone()));
                        flows.insert(ends, Flow::Dialing(packet));
                        return;
                    }
                    _ => {}
                }
                wire.rx.push_back(packet);
            }
            IpProtocol::Udp if !ip.more_frags() && ip.frag_offset() == 0 => {
                let Ok(packet) = UdpPacket::new_checked(ip.payload()) else { return };
                for (device, link) in udp {
                    if *device == to || is_broadcast(to, *device) {
                        link.try_send(Datagram {
                            office_port: packet.src_port(),
                            device: SocketAddrV4::new(to, packet.dst_port()),
                            data: packet.payload().to_vec(),
                        })
                        .ok();
                    }
                }
            }
            IpProtocol::Icmp => {
                let Some(entry) = entries.get(&to).copied() else { return };
                let Ok(icmp) = Icmpv4Packet::new_checked(ip.payload()) else { return };
                let Ok(Icmpv4Repr::EchoRequest { ident, seq_no, data }) =
                    Icmpv4Repr::parse(&icmp, &Default::default())
                else {
                    return;
                };
                let (data, events) = (data.to_vec(), events.clone());
                tokio::spawn(async move {
                    if open(entry, PING, 0).await.is_ok() {
                        let echo = Icmpv4Repr::EchoReply { ident, seq_no, data: &data };
                        let reply = ipv4(to, from, IpProtocol::Icmp, echo.buffer_len(), |b| {
                            echo.emit(&mut Icmpv4Packet::new_unchecked(b), &Default::default())
                        });
                        events.send(Event::Packet(reply)).ok();
                    }
                });
            }
            _ => {}
        }
    }

    pub(super) fn udp_packet(d: &Datagram, to: Ipv4Addr) -> Vec<u8> {
        let udp = UdpRepr {
            src_port: d.device.port(),
            dst_port: d.office_port,
        };
        let from = *d.device.ip();
        ipv4(from, to, IpProtocol::Udp, udp.header_len() + d.data.len(), |b| {
            udp.emit(
                &mut UdpPacket::new_unchecked(b),
                &IpAddress::Ipv4(from.into()),
                &IpAddress::Ipv4(to.into()),
                d.data.len(),
                |p| p.copy_from_slice(&d.data),
                &Default::default(),
            )
        })
    }

    fn ipv4(
        from: Ipv4Addr,
        to: Ipv4Addr,
        next_header: IpProtocol,
        payload_len: usize,
        emit: impl FnOnce(&mut [u8]),
    ) -> Vec<u8> {
        let repr = Ipv4Repr {
            src_addr: from.into(),
            dst_addr: to.into(),
            next_header,
            payload_len,
            hop_limit: 64,
        };
        let mut out = vec![0; repr.buffer_len() + payload_len];
        let mut packet = Ipv4Packet::new_unchecked(&mut out[..]);
        repr.emit(&mut packet, &Default::default());
        emit(packet.payload_mut());
        out
    }

    /// 장비 터널 입구에 붙어 현장이 '됨'이라고 답하면 돌아온다.
    async fn open(entry: SocketAddr, kind: u8, port: u16) -> io::Result<TcpStream> {
        let mut site = TcpStream::connect(entry).await?;
        site.set_nodelay(true)?;
        let port = port.to_be_bytes();
        site.write_all(&[kind, port[0], port[1]]).await?;
        match site.read_u8().await? {
            OK => Ok(site),
            _ => Err(io::ErrorKind::ConnectionRefused.into()),
        }
    }

    async fn dial(
        entry: SocketAddr,
        ends: Ends,
        wake: Arc<Notify>,
        events: mpsc::UnboundedSender<Event>,
    ) {
        let Ok(site) = open(entry, TCP, ends.1.port()).await else {
            events.send(Event::Dialed(ends, None)).ok();
            return;
        };
        let (mut reader, mut writer) = site.into_split();
        let (to, mut to_site) = mpsc::channel::<Bytes>(16);
        let (from_site, from) = mpsc::channel::<Bytes>(16);
        events.send(Event::Dialed(ends, Some((to, from)))).ok();
        let woken = wake.clone();
        tokio::spawn(async move {
            while let Some(data) = to_site.recv().await {
                woken.notify_one();
                if writer.write_all(&data).await.is_err() {
                    return;
                }
            }
            writer.shutdown().await.ok();
        });
        let mut buf = vec![0; 32 * 1024];
        while let Ok(n) = reader.read(&mut buf).await {
            if n == 0 || from_site.send(Bytes::copy_from_slice(&buf[..n])).await.is_err() {
                break;
            }
            wake.notify_one();
        }
        drop(from_site);
        wake.notify_one();
    }

    async fn udp_link(
        entry: SocketAddr,
        mut outgoing: mpsc::Receiver<Datagram>,
        events: mpsc::UnboundedSender<Event>,
    ) {
        let mut first = None;
        loop {
            match open(entry, UDP, 0).await {
                Ok(site) => {
                    let (mut reader, mut writer) = site.into_split();
                    let events = events.clone();
                    let mut incoming = tokio::spawn(async move {
                        while let Ok(d) = Datagram::read(&mut reader).await {
                            events.send(Event::Datagram(d)).ok();
                        }
                    });
                    loop {
                        let next: Option<Datagram> = match first.take() {
                            Some(d) => Some(d),
                            None => tokio::select! {
                                d = outgoing.recv() => d,
                                _ = &mut incoming => break,
                            },
                        };
                        let Some(d) = next else {
                            incoming.abort();
                            return;
                        };
                        if writer.write_all(&d.encode()).await.is_err() {
                            break;
                        }
                    }
                    incoming.abort();
                }
                Err(e) => log::warn!("Oryx: virtual LAN has no UDP path: {e}"),
            }
            tokio::time::sleep(REOPEN).await;
            // 보낼 것이 생겼을 때만 다시 연다.
            first = outgoing.recv().await;
            if first.is_none() {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use smoltcp::{
        iface::{Config, Interface, SocketSet},
        phy::Medium,
        socket::tcp,
        time::Instant,
        wire::{HardwareAddress, IpAddress, IpCidr, Ipv4Address},
    };

    /// 장비 역할: TCP와 UDP로 받은 것을 그대로 돌려준다.
    async fn echo_device() -> (u16, u16) {
        let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let ports = (tcp.local_addr().unwrap().port(), udp.local_addr().unwrap().port());
        tokio::spawn(async move {
            while let Ok((mut s, _)) = tcp.accept().await {
                tokio::spawn(async move {
                    let (mut r, mut w) = s.split();
                    tokio::io::copy(&mut r, &mut w).await.ok();
                });
            }
        });
        tokio::spawn(async move {
            let mut buf = [0; 2048];
            while let Ok((n, from)) = udp.recv_from(&mut buf).await {
                udp.send_to(&buf[..n], from).await.ok();
            }
        });
        ports
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_program_reaches_any_port_of_the_device_by_its_own_address() {
        let device = Ipv4Addr::LOCALHOST;
        let (tcp_port, udp_port) = echo_device().await;
        let closed = {
            let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
            l.local_addr().unwrap().port()
        };
        let entry = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let entries = HashMap::from([(device, entry.local_addr().unwrap())]);
        tokio::spawn(async move {
            while let Ok((s, _)) = entry.accept().await {
                tokio::spawn(serve(s, device));
            }
        });
        let (from_pc, rx) = mpsc::channel(1024);
        let (tx, to_pc) = std::sync::mpsc::sync_channel(1024);
        tokio::spawn(run(entries, rx, tx));

        // 이 PC의 Windows 대신 붙는 통신 스택.
        let mut device_side = ToEngine { from_pc, to_pc, rx: Default::default(), udp: vec![] };
        let mut iface = Interface::new(Config::new(HardwareAddress::Ip), &mut device_side, Instant::now());
        iface.update_ip_addrs(|a| {
            a.push(IpCidr::new(IpAddress::v4(192, 168, 1, 249), 24)).unwrap();
        });
        iface.routes_mut().add_default_ipv4_route(Ipv4Address::new(192, 168, 1, 249)).unwrap();
        let buffer = || tcp::SocketBuffer::new(vec![0; 65535]);
        let mut sockets = SocketSet::new(vec![]);
        let (data, refused) = (
            sockets.add(tcp::Socket::new(buffer(), buffer())),
            sockets.add(tcp::Socket::new(buffer(), buffer())),
        );
        let search = Datagram {
            office_port: udp_port,
            device: SocketAddrV4::new(Ipv4Addr::new(192, 168, 1, 249), 50003),
            data: b"who is there".to_vec(),
        };
        device_side.from_pc.send(office::udp_packet(&search, device)).await.unwrap();
        let device = IpAddress::Ipv4(device.into());
        for (handle, port, local) in [(data, tcp_port, 50001), (refused, closed, 50002)] {
            let socket = sockets.get_mut::<tcp::Socket>(handle);
            socket.connect(iface.context(), (device, port), local).unwrap();
        }

        let sent: Vec<u8> = (0..1_000_000u32).map(|i| (i * 7 / 3) as u8).collect();
        let (mut at, mut back) = (0, Vec::new());
        let started = std::time::Instant::now();
        while back.len() < sent.len()
            || device_side.udp.is_empty()
            || sockets.get::<tcp::Socket>(refused).state() != tcp::State::Closed
        {
            assert!(started.elapsed() < Duration::from_secs(20), "{at} sent, {} back", back.len());
            iface.poll(Instant::now(), &mut device_side, &mut sockets);
            let socket = sockets.get_mut::<tcp::Socket>(data);
            if socket.can_send() {
                at += socket.send_slice(&sent[at..]).unwrap();
            }
            if socket.can_recv() {
                socket.recv(|b| { back.extend_from_slice(b); (b.len(), ()) }).unwrap();
            }
            tokio::time::sleep(Duration::from_micros(200)).await;
        }
        assert!(back == sent);
        // 답은 장비의 주소와 포트에서 온 것으로 보여야 한다.
        let answer = Datagram {
            office_port: 50003,
            device: SocketAddrV4::new(Ipv4Addr::LOCALHOST, udp_port),
            data: b"who is there".to_vec(),
        };
        let pc = Ipv4Addr::new(192, 168, 1, 249);
        assert_eq!(device_side.udp, office::udp_packet(&answer, pc));
    }

    struct ToEngine {
        from_pc: mpsc::Sender<Vec<u8>>,
        to_pc: std::sync::mpsc::Receiver<Vec<u8>>,
        rx: std::collections::VecDeque<Vec<u8>>,
        udp: Vec<u8>,
    }
    struct Rx(Vec<u8>);
    struct Tx(mpsc::Sender<Vec<u8>>);
    impl smoltcp::phy::RxToken for Rx {
        fn consume<R, F: FnOnce(&mut [u8]) -> R>(mut self, f: F) -> R {
            f(&mut self.0)
        }
    }
    impl smoltcp::phy::TxToken for Tx {
        fn consume<R, F: FnOnce(&mut [u8]) -> R>(self, len: usize, f: F) -> R {
            let mut b = vec![0; len];
            let r = f(&mut b);
            self.0.try_send(b).ok();
            r
        }
    }
    impl smoltcp::phy::Device for ToEngine {
        type RxToken<'a> = Rx;
        type TxToken<'a> = Tx;
        fn receive(&mut self, _: Instant) -> Option<(Rx, Tx)> {
            for packet in self.to_pc.try_iter() {
                if packet[9] == 17 {
                    self.udp = packet;
                } else {
                    self.rx.push_back(packet);
                }
            }
            Some((Rx(self.rx.pop_front()?), Tx(self.from_pc.clone())))
        }
        fn transmit(&mut self, _: Instant) -> Option<Tx> {
            Some(Tx(self.from_pc.clone()))
        }
        fn capabilities(&self) -> smoltcp::phy::DeviceCapabilities {
            let mut caps = smoltcp::phy::DeviceCapabilities::default();
            caps.medium = Medium::Ip;
            caps.max_transmission_unit = 1500;
            caps
        }
    }
}
