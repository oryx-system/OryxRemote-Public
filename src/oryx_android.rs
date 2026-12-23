//! Oryx: 휴대폰을 거치는 장비 터널(안드로이드).
//!
//! 현장 와이파이·USB 랜에 인터넷이 없으면 안드로이드는 LTE를 기본 통신망으로 쓰고,
//! 앱의 통신은 PLC 주소까지 LTE로 나간다. 그래서 장비로 붙는 소켓만 현장망에 묶는다.
//! 어느 망에 묶을지는 안드로이드 API가 필요해 Kotlin(OryxTunnel.kt)이 정한다.

use hbb_common::{
    log,
    tokio::{
        self,
        net::{TcpSocket, TcpStream},
    },
};
use scrap::android::call_main_service_get_by_name;
use std::{
    io,
    net::SocketAddr,
    os::fd::AsRawFd,
    sync::OnceLock,
    time::Duration,
};

/// 터널 전용 앱(Oryx Tunnel)인가. 이 앱은 장비 터널 말고는 어떤 접속도 받지 않는다.
pub fn is_tunnel_app() -> bool {
    static TUNNEL_APP: OnceLock<bool> = OnceLock::new();
    if let Some(v) = TUNNEL_APP.get() {
        return *v;
    }
    match call_main_service_get_by_name("oryx_is_tunnel_app") {
        Ok(v) => *TUNNEL_APP.get_or_init(|| v == "Y"),
        Err(e) => {
            log::error!("Oryx: failed to ask which app this is: {e}");
            false
        }
    }
}

/// 장비 주소로 붙는다. 주소가 현장망에 있으면 그 망으로 나가고, 아니면 기본 통신망을 쓴다.
pub async fn connect(addr: &str) -> io::Result<TcpStream> {
    let target = match addr.parse::<SocketAddr>() {
        Ok(t) if t.is_ipv4() && !t.ip().is_loopback() => t,
        _ => return TcpStream::connect(addr).await,
    };
    if let SocketAddr::V4(v4) = target {
        // USB 랜 어댑터는 앱이 직접 다룬다(oryx_usb_lan.rs). 장비가 거기 없으면 아래에서 다른 망으로 간다.
        let connect = move || crate::oryx_usb_lan::connect(v4, Duration::from_millis(2500));
        let stream = tokio::task::spawn_blocking(connect)
            .await
            .map_err(|e| io::Error::new(io::ErrorKind::Other, e))??;
        if let Some(stream) = stream {
            stream.set_nonblocking(true)?;
            return TcpStream::from_std(stream);
        }
    }
    let socket = TcpSocket::new_v4()?;
    // 소켓을 넘겨 두어야, 기다리는 쪽이 시간 초과로 끝나도 묶는 동안 fd가 닫히지 않는다.
    let socket = tokio::task::spawn_blocking(move || {
        let request = format!("oryx_bind_socket:{}:{}", socket.as_raw_fd(), target.ip());
        match call_main_service_get_by_name(&request) {
            Ok(net) => log::info!("Oryx: tunnel to {target} uses network '{net}'"),
            Err(e) => log::error!("Oryx: failed to choose a network for {target}: {e}"),
        }
        socket
    })
    .await
    .map_err(|e| io::Error::new(io::ErrorKind::Other, e))?;
    socket.connect(target).await
}
