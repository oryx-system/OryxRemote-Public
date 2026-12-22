//! Oryx: 서버 이름(DDNS) 조회가 실패해도, 마지막으로 알던 IP가 응답하면 그 IP로 서버에 붙는다.
//! 현장 PC 로그(2026-11-26~27)에 이름 조회 실패(os error 11001)가 몇 분~40분씩 이어진 구간이 있었다.

use hbb_common::{
    config::{self, LocalConfig},
    log,
};
use std::{net::ToSocketAddrs, time::Duration};

/// 마지막으로 조회된 서버 IP. 앱·서비스가 다시 시작돼도 쓰도록 저장한다.
const OPTION_LAST_IP: &str = "oryx-server-ip";
const SERVER_KEY: &str = "custom-rendezvous-server";
const RELAY_KEY: &str = "relay-server";
const STEP: Duration = Duration::from_secs(15);

fn resolve(host: &str) -> Option<String> {
    (host, 0u16)
        .to_socket_addrs()
        .ok()?
        .find(|a| a.is_ipv4())
        .map(|a| a.ip().to_string())
}

/// 지금 덮어쓰기 설정에 들어간 서버 값(이름 또는 대신 쓰는 IP).
fn current() -> String {
    config::OVERWRITE_SETTINGS
        .read()
        .unwrap()
        .get(SERVER_KEY)
        .cloned()
        .unwrap_or_default()
}

fn set_server(value: &str) {
    config::OVERWRITE_SETTINGS
        .write()
        .unwrap()
        .insert(SERVER_KEY.to_owned(), value.to_owned());
    crate::rendezvous_mediator::RendezvousMediator::restart();
}

pub fn start() {
    let host = crate::oryx::rendezvous_server();
    if host.is_empty() || hbb_common::is_ip_str(host) || host.contains(':') {
        return;
    }
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        // 서버 값을 IP로 바꿔 써도 상대에게 알리는 중계 주소는 이름으로 둔다. 내부 주소를 알리면 사무실 밖에서는 못 붙는다.
        // 내 쪽 중계 접속은 `fix`가 IP로 바꾼다.
        config::OVERWRITE_SETTINGS
            .write()
            .unwrap()
            .entry(RELAY_KEY.to_owned())
            .or_insert_with(|| host.to_owned());
        std::thread::spawn(move || watch(host));
    });
}

/// 사무실 NAS의 내부 주소. 사무실 안에서는 공인 주소로 공유기를 돌아 나가지(헤어핀) 않고 여기로 바로 붙는다.
const LAN_SERVER: &str = "192.168.0.55";
/// 내부 주소 응답이 이만큼 연달아 없을 때만 공인 주소로 돌아간다(UDP 한 번 유실로 왔다 갔다 하지 않게).
const LAN_MISSES: u32 = 3;

/// 그 주소의 21116 UDP에 등록 신호를 보내 서버 응답(RegisterPeerResponse)이 오는지 본다.
/// 없는 ID로 보내므로 서버에 기록은 남지 않는다.
fn is_rendezvous_server(ip: &str) -> bool {
    use hbb_common::{
        protobuf::Message,
        rendezvous_proto::{rendezvous_message, RegisterPeer, RendezvousMessage},
    };
    let Ok(socket) = std::net::UdpSocket::bind("0.0.0.0:0") else {
        return false;
    };
    let _ = socket.set_read_timeout(Some(Duration::from_secs(1)));
    let mut msg = RendezvousMessage::new();
    msg.set_register_peer(RegisterPeer {
        id: "oryx-lan-check".to_owned(),
        ..Default::default()
    });
    let Ok(bytes) = msg.write_to_bytes() else {
        return false;
    };
    let target = format!("{ip}:{}", config::RENDEZVOUS_PORT);
    if socket.send_to(&bytes, &target).is_err() {
        return false;
    }
    let mut buf = [0u8; 512];
    let Ok((n, _)) = socket.recv_from(&mut buf) else {
        return false;
    };
    matches!(
        RendezvousMessage::parse_from_bytes(&buf[..n]).map(|m| m.union),
        Ok(Some(rendezvous_message::Union::RegisterPeerResponse(_)))
    )
}

fn watch(host: &'static str) {
    let mut lan_misses = LAN_MISSES;
    loop {
        let using = current();
        if is_rendezvous_server(LAN_SERVER) {
            lan_misses = 0;
            if using != LAN_SERVER {
                log::info!("Oryx 사무실 안: 서버 내부 주소 {LAN_SERVER}로 바로 접속합니다");
                set_server(LAN_SERVER);
            }
            std::thread::sleep(STEP);
            continue;
        }
        lan_misses = lan_misses.saturating_add(1);
        if using == LAN_SERVER {
            if lan_misses < LAN_MISSES {
                std::thread::sleep(STEP);
                continue;
            }
            log::info!("Oryx 사무실 밖: 서버 이름 {host}로 접속합니다");
            set_server(host);
            std::thread::sleep(STEP);
            continue;
        }
        match resolve(host) {
            Some(ip) => {
                if LocalConfig::get_option(OPTION_LAST_IP) != ip {
                    LocalConfig::set_option(OPTION_LAST_IP.to_owned(), ip.clone());
                }
                // IP를 대신 쓰는 중인데 서버 IP가 바뀌었으면 이름으로 돌아간다. 같으면 그대로 둔다.
                if using != host && using != ip {
                    log::info!("Oryx 서버 이름 조회 복구: {host} -> {ip}");
                    set_server(host);
                }
            }
            None => {
                let ip = LocalConfig::get_option(OPTION_LAST_IP);
                if !ip.is_empty()
                    && using == host
                    && crate::oryx::tcp_probe(&format!("{ip}:{}", config::RENDEZVOUS_PORT)).0
                {
                    log::info!("Oryx 서버 이름 조회 실패: 마지막 IP {ip}로 접속합니다");
                    set_server(&ip);
                }
            }
        }
        std::thread::sleep(STEP);
    }
}

/// 상대가 알려 준 서버 주소(중계 서버 등)가 Oryx 서버 이름이고, 지금 IP를 대신 쓰는 중이면 IP로 바꾼다.
pub fn fix(addr: String) -> String {
    let host = crate::oryx::rendezvous_server();
    let using = current();
    if host.is_empty() || using == host || !hbb_common::is_ip_str(&using) {
        return addr;
    }
    match addr.strip_prefix(host) {
        Some(rest) if rest.is_empty() || rest.starts_with(':') => format!("{using}{rest}"),
        _ => addr,
    }
}
