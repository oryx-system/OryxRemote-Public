//! Oryx: 현장 망이 서버 UDP 포트(21116)를 막으면 다른 UDP 포트로 서버에 등록한다.
//! 오픈소스 hbbs(1.1.16)는 TCP 등록을 받지 않고(RegisterPk → NOT_SUPPORT) 온라인 판정도 UDP 등록 시각으로만
//! 하므로, TCP로 바꾸는 대신 UDP 포트를 바꾼다. 공유기에 UDP ALT_PORT → NAS 21116 포워딩이 있어야 한다.

use hbb_common::{log, socket_client};
use std::sync::atomic::{AtomicBool, Ordering};

pub const ALT_PORT: u16 = 443;
/// 등록 응답이 이만큼 연달아 없을 때마다(약 18초) 바꿀지 본다.
const SWITCH_FAILS: i64 = 6;
static ALT: AtomicBool = AtomicBool::new(false);

pub fn using_alt() -> bool {
    ALT.load(Ordering::Relaxed)
}

/// 등록을 보낼 UDP 주소. `host`는 "서버:21116" 꼴.
pub fn udp_host(host: &str) -> String {
    if !using_alt() {
        return host.to_owned();
    }
    let name = host.rsplit_once(':').map_or(host, |(h, _)| h);
    format!("{name}:{ALT_PORT}")
}

/// UDP 등록 응답이 없을 때 부른다. 서버에 TCP는 닿으면(망은 살아 있고 UDP만 막힘) 등록 UDP 포트를 바꾸고 true.
pub async fn should_switch(host: &str, fails: i64) -> bool {
    if fails % SWITCH_FAILS != 0 || socket_client::connect_tcp(host, 3_000).await.is_err() {
        return false;
    }
    let alt = !using_alt();
    ALT.store(alt, Ordering::Relaxed);
    let port = if alt {
        ALT_PORT
    } else {
        hbb_common::config::RENDEZVOUS_PORT as u16
    };
    log::warn!("Oryx UDP 등록 응답 없음(TCP는 닿음): 등록 UDP 포트를 {port}로 바꿉니다");
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alt_port_replaces_only_the_udp_port() {
        ALT.store(true, Ordering::Relaxed);
        assert_eq!(udp_host("oryx.example.com:21116"), "oryx.example.com:443");
        assert_eq!(udp_host("1.2.3.4:21116"), "1.2.3.4:443");
        ALT.store(false, Ordering::Relaxed);
        assert_eq!(udp_host("oryx.example.com:21116"), "oryx.example.com:21116");
    }
}
