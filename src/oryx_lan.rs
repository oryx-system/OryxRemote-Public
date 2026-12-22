//! Oryx: 인터넷이 없는 현장 PC에 같은 네트워크로 바로 붙는다.
//! ID 접속은 서버(NAS)를 거치므로 서버에 등록하지 못한 현장 PC는 '오프라인'이 된다.
//! 서버 경로가 실패하면 LAN 검색(UDP 21119)으로 찾은 그 ID의 주소로 직접(TCP 21118) 접속한다.
//! 노트북이 와이파이(인터넷)와 랜선(현장)에 같은 대역으로 붙어 있으면 Windows는 와이파이로 보낸다.
//! 그래서 대상과 같은 대역인 랜카드가 둘 이상이면 게이트웨이 없는 카드(현장 랜선)부터 묶어서 붙는다.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use hbb_common::{
    config::{self, RENDEZVOUS_PORT},
    log,
    socket_client::connect_tcp_local,
    tokio::sync::oneshot,
    Stream,
};

const CONNECT_MS: u64 = 3_000;

fn addresses(id: &str) -> Vec<String> {
    let port = RENDEZVOUS_PORT + 2;
    config::LanPeers::load()
        .peers
        .into_iter()
        .filter(|p| p.id == id)
        .flat_map(|p| p.ip_mac.into_keys())
        .map(|ip| format!("{ip}:{port}"))
        .collect()
}

fn same_subnet(a: Ipv4Addr, b: Ipv4Addr, mask: Ipv4Addr) -> bool {
    u32::from(a) & u32::from(mask) == u32::from(b) & u32::from(mask)
}

/// (주소, 게이트웨이 있음) 목록에서 대상과 같은 대역인 것을 고른다. 하나뿐이면 Windows가 알아서 맞게 보내므로 고르지 않는다.
fn pick_sources(target: Ipv4Addr, locals: &[(Ipv4Addr, Ipv4Addr, bool)]) -> Vec<Ipv4Addr> {
    let mut found: Vec<&(Ipv4Addr, Ipv4Addr, bool)> = locals
        .iter()
        .filter(|(ip, mask, _)| *ip != target && same_subnet(*ip, target, *mask))
        .collect();
    if found.len() < 2 {
        return vec![];
    }
    found.sort_by_key(|(_, _, gateway)| *gateway);
    found.into_iter().map(|(ip, _, _)| *ip).collect()
}

fn local_addresses() -> Vec<(Ipv4Addr, Ipv4Addr, bool)> {
    default_net::get_interfaces()
        .into_iter()
        .flat_map(|i| {
            let gateway = i.gateway.is_some();
            i.ipv4
                .into_iter()
                .map(move |n| (n.addr, n.netmask, gateway))
        })
        .collect()
}

/// 대상과 같은 대역의 랜카드가 여럿일 때만 카드를 하나씩 정해서 붙어 본다. 아니면 None(원래 방식).
pub async fn connect_addr(addr: &str) -> Option<Stream> {
    let target: SocketAddr = addr.parse().ok()?;
    let IpAddr::V4(ip) = target.ip() else {
        return None;
    };
    for source in pick_sources(ip, &local_addresses()) {
        let local = SocketAddr::new(IpAddr::V4(source), 0);
        match connect_tcp_local(target, Some(local), CONNECT_MS).await {
            Ok(stream) => {
                log::info!("Oryx: {source} 랜카드로 {addr} 접속");
                return Some(stream);
            }
            Err(e) => log::info!("Oryx: {source} 랜카드로 {addr} 접속 실패 ({e})"),
        }
    }
    None
}

async fn try_addresses(addrs: &[String]) -> Option<Stream> {
    for addr in addrs {
        if let Some(stream) = connect_addr(addr).await {
            return Some(stream);
        }
        match connect_tcp_local(addr.as_str(), None, CONNECT_MS).await {
            Ok(stream) => {
                log::info!("Oryx: 같은 네트워크로 직접 접속 {addr}");
                return Some(stream);
            }
            Err(e) => log::info!("Oryx: 직접 접속 실패 {addr} ({e})"),
        }
    }
    None
}

/// 알던 주소로 먼저 붙어 보고, 안 되면 LAN을 다시 검색해서(약 3초) 붙는다.
pub async fn connect(id: &str) -> Option<Stream> {
    if hbb_common::is_ip_str(id) || hbb_common::is_domain_port_str(id) {
        return None;
    }
    let known = addresses(id);
    if let Some(stream) = try_addresses(&known).await {
        return Some(stream);
    }
    let (tx, rx) = oneshot::channel();
    // discover()는 자기 런타임을 만들므로 Tokio 밖의 스레드에서 돌린다.
    std::thread::spawn(move || {
        if let Err(e) = crate::lan::discover() {
            log::warn!("Oryx: LAN 검색 실패 ({e})");
        }
        let _ = tx.send(());
    });
    rx.await.ok()?;
    let found: Vec<String> = addresses(id)
        .into_iter()
        .filter(|a| !known.contains(a))
        .collect();
    if found.is_empty() {
        log::info!("Oryx: 같은 네트워크에서 {id}를 찾지 못함");
    }
    try_addresses(&found).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn site_lan_card_is_tried_before_the_internet_one() {
        let mask = Ipv4Addr::new(255, 255, 255, 0);
        let wifi = (Ipv4Addr::new(192, 168, 0, 2), mask, true);
        let cable = (Ipv4Addr::new(192, 168, 0, 52), mask, false);
        let vm = (Ipv4Addr::new(192, 168, 28, 1), mask, false);
        let site = Ipv4Addr::new(192, 168, 0, 211);
        assert_eq!(pick_sources(site, &[wifi, vm, cable]), vec![cable.0, wifi.0]);
        assert!(pick_sources(site, &[wifi, vm]).is_empty());
    }
}
