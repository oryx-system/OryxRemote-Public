//! Oryx Remote 전용 설정.
//!
//! RustDesk의 `custom.txt` 방식은 RustDesk 회사 키로 서명해야 해서 쓸 수 없다. 그래서
//! 브랜드 이름과 서버 정보를 빌드 안에 직접 넣는다. [`apply`]는 `load_custom_client()`
//! 맨 앞에서 호출되며, 다른 코드가 설정을 읽기 전에 실행된다.

use base::config::keys;
use hbb_common::{config, log};

/// 내부 이름. Windows 서비스 이름, 설치 폴더, 설정 폴더, 설치된 exe 이름에 쓰인다.
/// 서비스 명령(`sc start {이름}`)이 이름을 따옴표로 감싸지 않으므로 띄어쓰기를 넣으면 안 된다.
pub const APP_NAME: &str = "OryxRemote";

/// 화면에 보이는 이름. 번역 문자열 안의 "RustDesk"를 이 이름으로 바꾼다.
pub const DISPLAY_NAME: &str = "Oryx Remote";

/// ID/랑데부 서버(hbbs) 주소. 사무실 NAS의 DDNS 주소를 넣는다. 예: `oryx.synology.me`
/// 빌드할 때 환경 변수 `ORYX_RENDEZVOUS_SERVER`가 있으면 그 값을 우선한다.
const RENDEZVOUS_SERVER: &str = "oryxdatasafe.synology.me";

/// hbbs의 공개키(`id_ed25519.pub` 내용). 공개키라서 소스에 넣어도 괜찮다.
/// 빌드할 때 환경 변수 `ORYX_RS_PUB_KEY`가 있으면 그 값을 우선한다.
const RS_PUB_KEY: &str = "QLdBzXGGP1LHuLt8axcy4WU9kMfcz9QKJITiZQ7LswU=";

/// 중계 서버(hbbr) 주소. 비워 두면 hbbs와 같은 호스트의 21117 포트를 쓴다.
/// 빌드할 때 환경 변수 `ORYX_RELAY_SERVER`가 있으면 그 값을 우선한다.
const RELAY_SERVER: &str = "";

fn pick(env: Option<&'static str>, fallback: &'static str) -> &'static str {
    env.map(str::trim).filter(|s| !s.is_empty()).unwrap_or(fallback)
}

pub fn rendezvous_server() -> &'static str {
    pick(option_env!("ORYX_RENDEZVOUS_SERVER"), RENDEZVOUS_SERVER)
}

pub fn rs_pub_key() -> &'static str {
    pick(option_env!("ORYX_RS_PUB_KEY"), RS_PUB_KEY)
}

pub fn relay_server() -> &'static str {
    pick(option_env!("ORYX_RELAY_SERVER"), RELAY_SERVER)
}

/// 현장 '자동 승인' 스위치 옵션 키. 켜 두면 접속 코드와 현장 허용 없이 바로 접속된다.
/// 2026-11-17 사용자 결정: 껐다 켜도 유지한다(지시서 4-8의 '종료하면 꺼짐'을 바꿈).
/// 앱을 완전 종료하면 서비스가 멈추므로 그동안은 아무도 접속할 수 없다.
pub const OPTION_AUTO_APPROVE: &str = "oryx-auto-approve";

/// 지시서 4-8: 접속 코드 입력과 현장 승인을 둘 다 요구한다.
#[inline]
pub fn require_code_and_approval() -> bool {
    true
}

#[inline]
pub fn auto_approve() -> bool {
    config::Config::get_option(OPTION_AUTO_APPROVE) == "Y"
}

/// Oryx Remote 버전(사용자에게 보이는 번호). 0.1.<빌드 번호>. 빌드 번호는 배포할 때마다 1씩 오른다.
pub fn version() -> String {
    format!("0.1.{}", crate::oryx_update::build_number())
}

/// 현장 PC 캡처·녹화 저장 폴더 옵션 키(현장 PC 설정). 비어 있으면 [`DEFAULT_CAPTURE_DIR`].
pub const OPTION_CAPTURE_DIR: &str = "oryx-capture-dir";
/// 현장 PC 기본 저장 폴더. 서비스(SYSTEM 계정)로 실행되므로 사용자 문서 폴더 대신 고정 경로를 쓴다.
pub const DEFAULT_CAPTURE_DIR: &str = r"C:\OryxRemote\Captures";

pub fn capture_dir() -> std::path::PathBuf {
    let v = config::Config::get_option(OPTION_CAPTURE_DIR);
    let v = v.trim();
    // 리눅스 패널에서는 화면 사용자의 홈 폴더에 둔다.
    #[cfg(not(windows))]
    if v.is_empty() {
        return config::Config::get_home().join("OryxRemote").join("Captures");
    }
    std::path::PathBuf::from(if v.is_empty() { DEFAULT_CAPTURE_DIR } else { v })
}

/// 오늘 날짜 폴더(`2026-12-31`). 캡처와 녹화를 날짜별로 나눈다.
pub fn capture_day_dir() -> std::path::PathBuf {
    capture_dir().join(hbb_common::chrono::Local::now().format("%Y-%m-%d").to_string())
}

/// 캡처·녹화 파일명(지시서 4-5): `20261117_093015_장비명_화면1.png`
pub fn capture_file_name(display_idx: usize, ext: &str) -> String {
    let ts = hbb_common::chrono::Local::now().format("%Y%m%d_%H%M%S");
    let device: String = crate::common::hostname()
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    format!("{ts}_{device}_화면{}.{ext}", display_idx + 1)
}

/// 스크린샷 파일 경로: `스크린샷_20261117_153012.png`. 두 번째 모니터는 `_화면2`를 붙이고,
/// 같은 초에 이미 있으면 `_2`, `_3` …을 붙인다.
fn screenshot_path(dir: &std::path::Path, display_idx: usize) -> std::path::PathBuf {
    let ts = hbb_common::chrono::Local::now().format("%Y%m%d_%H%M%S");
    let base = if display_idx == 0 {
        format!("스크린샷_{ts}")
    } else {
        format!("스크린샷_{ts}_화면{}", display_idx + 1)
    };
    let mut path = dir.join(format!("{base}.png"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{base}_{n}.png"));
        n += 1;
    }
    path
}

/// 원본 해상도 무손실 PNG를 현장 PC 캡처 폴더에 저장하고 전체 경로를 돌려준다.
pub fn save_capture_png(display_idx: usize, png: &[u8]) -> Result<String, String> {
    let dir = capture_day_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = screenshot_path(&dir, display_idx);
    std::fs::write(&path, png).map_err(|e| format!("{}: {e}", path.display()))?;
    let path = path.to_string_lossy().to_string();
    log::info!("Oryx: 화면 캡처 저장 {path} ({} bytes)", png.len());
    Ok(path)
}

/// 캡처에 날짜·시간을 넣을 위치(제어 PC 로컬 설정): "" 끔, "tl" "tr" "bl" "br".
pub const OPTION_CAPTURE_STAMP: &str = "oryx-capture-stamp";

lazy_static::lazy_static! {
    /// 캡처 요청(sid)별로 제어 쪽이 보낸 날짜·시간 위치.
    static ref CAPTURE_STAMPS: std::sync::Mutex<std::collections::HashMap<String, String>> =
        Default::default();
}

/// 원격 PC: 캡처 요청을 받을 때 제어 쪽이 원한 날짜·시간 위치를 기억한다.
pub fn set_capture_stamp(sid: &str, pos: &str) {
    let mut m = CAPTURE_STAMPS.lock().unwrap();
    if matches!(pos, "tl" | "tr" | "bl" | "br") {
        m.insert(sid.to_owned(), pos.to_owned());
    } else {
        m.remove(sid);
    }
}

// 5x7 숫자 글꼴(각 줄 5비트, 위에서 아래로). 날짜·시간에 필요한 글자만 있다.
fn glyph(c: char) -> [u8; 7] {
    match c {
        '0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        '2' => [0x0E, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1F],
        '3' => [0x1E, 0x01, 0x01, 0x0E, 0x01, 0x01, 0x1E],
        '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        '6' => [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        '7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        '9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        '-' => [0x00, 0x00, 0x00, 0x1F, 0x00, 0x00, 0x00],
        ':' => [0x00, 0x0C, 0x0C, 0x00, 0x0C, 0x0C, 0x00],
        _ => [0; 7],
    }
}

/// 원격 PC: 캡처(RGBA)에 지금 날짜·시간을 그린다. 요청에 위치가 없으면 그대로 둔다.
pub fn stamp_capture(sid: &str, w: usize, h: usize, rgba: &mut [u8]) {
    let Some(pos) = CAPTURE_STAMPS.lock().unwrap().remove(sid) else {
        return;
    };
    if w == 0 || h == 0 || rgba.len() < w * h * 4 {
        return;
    }
    let text = hbb_common::chrono::Local::now()
        .format("%Y-%m-%d %H:%M:%S")
        .to_string();
    let s = (h / 360).max(2); // 글자 한 칸 크기(1080p면 3픽셀)
    let pad = 4 * s;
    let tw = text.chars().count() * 6 * s - s;
    let th = 7 * s;
    let (bw, bh) = (tw + pad * 2, th + pad * 2);
    let margin = 10 * s;
    if bw + margin > w || bh + margin > h {
        return;
    }
    let x0 = if pos.ends_with('l') { margin } else { w - margin - bw };
    let y0 = if pos.starts_with('t') { margin } else { h - margin - bh };
    // 반투명 검은 상자
    for y in y0..y0 + bh {
        for x in x0..x0 + bw {
            let i = (y * w + x) * 4;
            for c in 0..3 {
                rgba[i + c] = (rgba[i + c] as u16 * 2 / 5) as u8;
            }
        }
    }
    // 흰 글씨
    for (n, ch) in text.chars().enumerate() {
        let g = glyph(ch);
        let cx = x0 + pad + n * 6 * s;
        for (row, bits) in g.iter().enumerate() {
            for col in 0..5 {
                if bits & (0x10 >> col) == 0 {
                    continue;
                }
                for dy in 0..s {
                    for dx in 0..s {
                        let x = cx + col * s + dx;
                        let y = y0 + pad + row * s + dy;
                        let i = (y * w + x) * 4;
                        rgba[i] = 255;
                        rgba[i + 1] = 255;
                        rgba[i + 2] = 255;
                    }
                }
            }
        }
    }
}

/// 캡처 응답 메시지 접두어. 제어 쪽은 이 접두어가 있으면 오류 대신 '현장 PC에 저장됨'으로 안내한다.
pub const CAPTURE_SAVED_PREFIX: &str = "oryx-saved:";

/// 장비 터널(지시서 4-2) 입구 코드 → 입구 주소.
/// 코드 = (입구 주소 마지막 자리 << 16) | 포트. 65535 이하면 기존처럼 127.0.0.1:포트다.
/// 기기마다 127.128.0.2, 127.128.0.3 …을 쓰면 XG5000 등에서 포트를 바꾸지 않고 IP만 넣으면 된다.
/// 127.0.0.2는 PLC 시뮬레이터가 쓰므로 피한다.
pub fn tunnel_bind_addr(code: i32) -> String {
    if code > 0xFFFF {
        let octet = (code >> 16) & 0xFF;
        let port = code & 0xFFFF;
        format!("127.128.0.{octet}:{port}")
    } else {
        format!("127.0.0.1:{code}")
    }
}

/// 현장 PC(peer)의 장비 터널 규칙을 바꾼다. json: [[입구코드, "원격 호스트", 원격포트], ...]
/// 'TCP 터널링' 창에서 손으로 만든 규칙(입구코드가 포트뿐인 것)은 남긴다.
pub fn set_peer_tunnels(peer_id: &str, json: &str) -> bool {
    let Ok(rules) = hbb_common::serde_json::from_str::<Vec<(i32, String, i32)>>(json) else {
        return false;
    };
    let mut cfg = config::PeerConfig::load(peer_id);
    cfg.port_forwards.retain(|(code, _, _)| *code <= 0xFFFF);
    cfg.port_forwards.extend(rules);
    cfg.store(peer_id);
    true
}

/// 연결 테스트(지시서 4-3): 서버의 ID 포트(hbbs, 21116)와 중계 포트(hbbr, 21117)에 TCP로 접속해 본다.
/// 결과는 JSON 문자열이다. 예: `{"server":"oryx.example.com:21116","id_ok":true,"relay_ok":false,"id_ms":35}`
pub fn test_connection() -> String {
    use hbb_common::socket_client::{check_port, increase_port};
    let id_server = config::Config::get_rendezvous_server();
    let relay_opt = config::Config::get_option(keys::OPTION_RELAY_SERVER);
    let relay_server = if relay_opt.trim().is_empty() {
        increase_port(&id_server, 1)
    } else {
        check_port(relay_opt.trim(), config::RELAY_PORT)
    };
    let (id_ok, id_ms) = tcp_probe(&id_server);
    let (relay_ok, _) = tcp_probe(&relay_server);
    log::info!(
        "Oryx: 연결 테스트 id={id_server} {id_ok} ({id_ms}ms), relay={relay_server} {relay_ok}"
    );
    hbb_common::serde_json::json!({
        "server": id_server,
        "relay": relay_server,
        "id_ok": id_ok,
        "relay_ok": relay_ok,
        "id_ms": id_ms,
    })
    .to_string()
}

pub(crate) fn tcp_probe(addr: &str) -> (bool, u64) {
    use std::net::{TcpStream, ToSocketAddrs};
    use std::time::{Duration, Instant};
    let Ok(addrs) = addr.to_socket_addrs() else {
        return (false, 0);
    };
    for a in addrs {
        let start = Instant::now();
        if TcpStream::connect_timeout(&a, Duration::from_secs(3)).is_ok() {
            return (true, start.elapsed().as_millis() as u64);
        }
    }
    (false, 0)
}

/// 잘 알려진 장비·서비스 포트 이름(결과에 함께 보여 준다).
fn port_name(port: u16) -> &'static str {
    match port {
        21 => "FTP",
        22 => "SSH",
        23 => "Telnet",
        80 => "웹(HTTP)",
        102 => "Siemens S7",
        443 => "웹(HTTPS)",
        445 => "Windows 공유",
        502 => "Modbus TCP",
        1025 => "Mitsubishi MC",
        2002 => "LS XG5000",
        2004 => "LS XGT 전용",
        2005 => "LS XGT(UDP 계열)",
        3389 => "원격 데스크톱",
        3510 => "M2I TOP 전송",
        4840 => "OPC UA",
        5000..=5010 => "Mitsubishi/Omron",
        8080 | 8000 | 8081 => "웹(HTTP)",
        9600 => "Omron FINS",
        20000 => "DNP3",
        44818 => "EtherNet/IP",
        _ => "",
    }
}

/// 진단 기록: 로그와 함께 %ProgramData%\OryxRemote\oryx-diag.log에도 남긴다.
/// 원격 기능(서버)은 시스템 계정이라 로그를 사용자가 읽기 어려워서, 드문 Oryx 이벤트만 여기에도 적는다.
pub fn diag(msg: &str) {
    log::info!("Oryx: {msg}");
    #[cfg(windows)]
    {
        use std::io::Write;
        let dir = std::path::PathBuf::from(
            std::env::var("ProgramData").unwrap_or_else(|_| r"C:\ProgramData".to_owned()),
        )
        .join("OryxRemote");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("oryx-diag.log");
        // 1MB를 넘으면 새로 시작한다.
        if std::fs::metadata(&path).map(|m| m.len() > 1 << 20).unwrap_or(false) {
            let _ = std::fs::remove_file(&path);
        }
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
            let ts = hbb_common::chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
            let _ = writeln!(f, "{ts} [{}] {msg}", std::process::id());
        }
    }
}

/// 원격 PC: 장비 IP의 열린 TCP 포트를 찾아 제어 쪽에 결과(JSON)를 보낸다.
/// 1~65535번 전체를 512개 스레드로 확인한다(포트당 최대 0.3초, 응답 없는 장비도 약 40초).
/// 결과: {"ip":"…","open":[{"port":2002,"name":"LS XG5000"}],"secs":3} 또는 {"ip":"…","error":"…"}
pub fn port_scan_reply(ip: String, tx: crate::server::Sender) {
    use base::message_proto::{Message, Misc};
    use std::net::{IpAddr, SocketAddr, TcpStream};
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Mutex,
    };
    diag(&format!("포트 찾기 요청 받음: {ip}"));
    std::thread::spawn(move || {
        let json = match ip.trim().parse::<IpAddr>() {
            Err(_) => hbb_common::serde_json::json!({"ip": ip, "error": "bad-ip"}),
            Ok(addr) => {
                let started = std::time::Instant::now();
                let ports: Vec<u16> = (1..=u16::MAX).collect();
                let next = AtomicUsize::new(0);
                let open = Mutex::new(Vec::new());
                std::thread::scope(|s| {
                    for _ in 0..512 {
                        s.spawn(|| loop {
                            let i = next.fetch_add(1, Ordering::Relaxed);
                            let Some(&port) = ports.get(i) else { break };
                            let sa = SocketAddr::new(addr, port);
                            if TcpStream::connect_timeout(
                                &sa,
                                std::time::Duration::from_millis(300),
                            )
                            .is_ok()
                            {
                                if let Ok(mut v) = open.lock() {
                                    v.push(port);
                                }
                            }
                        });
                    }
                });
                let mut open = open.into_inner().unwrap_or_default();
                open.sort();
                let secs = started.elapsed().as_secs();
                diag(&format!("포트 찾기 {addr} 열린 포트 {open:?} ({secs}초)"));
                let list: Vec<_> = open
                    .iter()
                    .map(|p| hbb_common::serde_json::json!({"port": p, "name": port_name(*p)}))
                    .collect();
                hbb_common::serde_json::json!({"ip": addr.to_string(), "open": list, "secs": secs})
            }
        };
        let mut misc = Misc::new();
        misc.set_oryx_port_scan_result(json.to_string());
        let mut msg = Message::new();
        msg.set_misc(misc);
        let sent = tx
            .send((hbb_common::tokio::time::Instant::now(), std::sync::Arc::new(msg)))
            .is_ok();
        diag(&format!("포트 찾기 결과 보냄: {sent}"));
    });
}
/// 설치 배치: 옛 Oryx 프로세스가 정말 모두 끝날 때까지 기다린다(최대 15초, 1초마다 다시 종료).
/// taskkill은 종료를 기다리지 않아 바로 이어지는 XCOPY가 잠긴 exe·dll 복사에 조용히 실패하고,
/// 옛 버전이 그대로 남는 일이 있었다(서비스가 트레이를 다시 띄우기도 한다). 설치 중인 자기 자신은 빼고 센다.
#[cfg(windows)]
pub fn install_wait_cmds() -> String {
    let pid = std::process::id();
    let exe = format!("{APP_NAME}.exe");
    format!(
        "
set \"ORYX_LOG=%ProgramData%\\OryxRemote\\install.log\"
md \"%ProgramData%\\OryxRemote\" 2>nul
echo ===== %date% %time% install (installer pid {pid}) >> \"%ORYX_LOG%\"
echo [before] >> \"%ORYX_LOG%\"
tasklist /V /FI \"IMAGENAME eq {exe}\" >> \"%ORYX_LOG%\" 2>&1
set /a oryx_n=0
:oryx_wait
tasklist /FI \"IMAGENAME eq {exe}\" /FI \"PID ne {pid}\" /NH | find /I \"{exe}\" >nul || goto oryx_done
set /a oryx_n+=1
if %oryx_n% GEQ 5 goto oryx_done
taskkill /F /IM {exe} /FI \"PID ne {pid}\" >> \"%ORYX_LOG%\" 2>&1
ping -n 2 127.0.0.1 >nul
goto oryx_wait
:oryx_done
echo [after wait] retries=%oryx_n% >> \"%ORYX_LOG%\"
tasklist /FI \"IMAGENAME eq {exe}\" /FI \"PID ne {pid}\" /NH >> \"%ORYX_LOG%\" 2>&1
"
    )
}

/// 새 파일을 미리 복사해 확인하지 못해 설치를 멈췄다. 옛 버전은 건드리지 않은 상태다.
#[cfg(windows)]
pub const INSTALL_STAGE_FAILURE_EXIT_CODE: u32 = 0x4F52_0001;

/// 설치 배치: 옛 버전을 지우기 전에 새 파일을 설치 폴더 옆(`<폴더>.oryxnew`)에 복사해 확인한다.
/// 보안 프로그램 등이 새 파일을 막으면 1분까지 다시 해 보고, 그래도 안 되면 옛 버전을 둔 채 멈춘다.
/// 예전에는 지운 뒤에 복사해서, 복사가 막힌 현장 PC에 아무 버전도 남지 않았다(2026-12-24).
#[cfg(windows)]
pub fn install_stage_cmds(path: &str) -> String {
    let src = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_string_lossy().to_string()))
        .unwrap_or_default();
    stage_cmds(&src, path, 6)
}

#[cfg(windows)]
fn stage_cmds(src: &str, path: &str, tries: u32) -> String {
    let same = |f: String| {
        format!("fc /b \"{src}\\{f}\" \"{path}.oryxnew\\{f}\" >nul 2>&1 || set oryx_bad=1\n")
    };
    let check = same(format!("{APP_NAME}.exe")) + &same("librustdesk.dll".to_owned());
    format!(
        "
set \"ORYX_LOG=%ProgramData%\\OryxRemote\\install.log\"
md \"%ProgramData%\\OryxRemote\" 2>nul
echo ===== %date% %time% [stage] from \"{src}\" to \"{path}.oryxnew\" >> \"%ORYX_LOG%\"
set /a oryx_n=0
:oryx_stage
set /a oryx_n+=1
if exist \"{path}.oryxnew\" rd /s /q \"{path}.oryxnew\" >> \"%ORYX_LOG%\" 2>&1
XCOPY \"{src}\" \"{path}.oryxnew\" /Y /E /H /C /I /K /R /Q >> \"%ORYX_LOG%\" 2>&1
ping -n 3 127.0.0.1 >nul
set oryx_bad=0
{check}echo [stage] try %oryx_n% bad=%oryx_bad% >> \"%ORYX_LOG%\"
if \"%oryx_bad%\"==\"0\" goto oryx_staged
if %oryx_n% GEQ {tries} goto oryx_stage_failed
ping -n 9 127.0.0.1 >nul
goto oryx_stage
:oryx_stage_failed
dir \"{path}.oryxnew\" >> \"%ORYX_LOG%\" 2>&1
rd /s /q \"{path}.oryxnew\" >nul 2>&1
exit /b {INSTALL_STAGE_FAILURE_EXIT_CODE}
:oryx_staged
"
    )
}

/// 설치 배치: 확인해 둔 새 폴더를 설치 폴더 자리로 옮긴다. 옮겼으면 `oryx_placed=1`이고 복사는 건너뛴다.
/// 옛 폴더가 바로 지워지지 않으면 10초까지 기다린다. 끝내 남으면 예전처럼 그 위에 복사한다.
#[cfg(windows)]
pub fn install_place_cmds(path: &str) -> String {
    format!(
        "
set oryx_placed=0
set /a oryx_n=0
:oryx_place
if not exist \"{path}\" move /y \"{path}.oryxnew\" \"{path}\" >> \"%ORYX_LOG%\" 2>&1 && set oryx_placed=1
if \"%oryx_placed%\"==\"1\" goto oryx_place_end
set /a oryx_n+=1
if %oryx_n% GEQ 5 goto oryx_place_end
ping -n 3 127.0.0.1 >nul
rd /s /q \"{path}\" >> \"%ORYX_LOG%\" 2>&1
goto oryx_place
:oryx_place_end
echo [place] placed=%oryx_placed% retries=%oryx_n% >> \"%ORYX_LOG%\"
if \"%oryx_placed%\"==\"0\" XCOPY \"{path}.oryxnew\" \"{path}\" /Y /E /H /C /I /K /R /Q >> \"%ORYX_LOG%\" 2>&1
"
    )
}

/// 설치 배치: 새 폴더를 이미 옮겼으면 원본에서 다시 복사하지 않는다. 그때 막히면 확인해 둔 파일이 상한다.
#[cfg(windows)]
pub fn install_skip_placed_copy(copy_exe: &str) -> String {
    copy_exe.replacen("XCOPY ", "if not \"%oryx_placed%\"==\"1\" XCOPY ", 1)
}

/// 설치 배치: 남은 확인용 폴더를 지운다.
#[cfg(windows)]
pub fn install_unstage_cmds(path: &str) -> String {
    format!("if exist \"{path}.oryxnew\" rd /s /q \"{path}.oryxnew\" >nul 2>&1\n")
}

/// 설치 배치: 끝내지지 않는 옛 프로세스(종료 중 멈춘 상태)가 잡고 있는 파일은 이름을 바꿔 비켜 놓는다.
/// 실행 중인 exe/dll도 이름 바꾸기는 되므로, 그 자리에 새 파일을 복사할 수 있다.
#[cfg(windows)]
pub fn install_unlock_cmds(path: &str) -> String {
    format!(
        "
del /f /q /s \"{path}\\*.oryxold\" >nul 2>&1
if exist \"{path}\\\" for /r \"{path}\" %%f in (*.exe *.dll *.so *.dat) do 2>nul (type nul>>\"%%f\") || (move /y \"%%f\" \"%%f.%random%.oryxold\" >nul 2>&1 && echo [unlock] moved aside %%~nxf >> \"%ORYX_LOG%\")
"
    )
}

/// 설치 배치: 복사 뒤 새 파일과 설치 폴더 파일이 같은지 install.log에 남긴다(옛 버전이 남는 문제 진단).
#[cfg(windows)]
pub fn install_verify_cmds(path: &str) -> String {
    let src = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_string_lossy().to_string()))
        .unwrap_or_default();
    let mut s = format!(
        "set oryx_copy_failed=0\necho [copy check] from \"{src}\" to \"{path}\" >> \"%ORYX_LOG%\"\n"
    );
    for f in [format!("{APP_NAME}.exe"), "librustdesk.dll".to_owned()] {
        s += &format!(
            "fc /b \"{src}\\{f}\" \"{path}\\{f}\" >nul 2>&1 && echo {f} OK >> \"%ORYX_LOG%\" || (echo {f} DIFFERENT ^(copy failed?^) >> \"%ORYX_LOG%\" & set oryx_copy_failed=1)\n"
        );
    }
    // 복사가 실패했으면 설치가 끝난 것처럼 넘어가지 않고 알린다(옛 버전이 그대로 남는다).
    s += "if \"%oryx_copy_failed%\"==\"1\" start \"\" powershell -NoProfile -WindowStyle Hidden -Command \"Add-Type -AssemblyName PresentationFramework; [System.Windows.MessageBox]::Show('Oryx Remote 설치에 실패했습니다 (실행 중인 Oryx Remote가 파일을 잡고 있음). 작업 관리자에서 Oryx Remote를 모두 끝낸 뒤 다시 설치해 주세요.','Oryx Remote')\"\n";
    s
}

/// 원격 PC: 제어 쪽 요청으로 탐색기(내 PC 창)나 화상 키보드를 로그인한 사용자 권한으로 띄운다.
/// 바탕 화면을 잠그는 프로그램이 있어도 데이터를 복사해 올 수 있게 하려는 기능이다.
#[cfg(windows)]
pub fn launch_for_remote(what: &str) {
    let windir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".to_owned());
    let res = match what {
        // '내 PC' 창으로 연다.
        "explorer" => crate::platform::windows::run_exe_in_cur_session(
            &format!(r"{windir}\explorer.exe"),
            vec!["::{20D04FE0-3AEA-1069-A2D8-08002B30309D}"],
            true,
        ),
        // osk.exe는 직접 실행하면 권한 오류가 나므로 셸(start)로 띄운다.
        "osk" => crate::platform::windows::run_exe_in_cur_session(
            &format!(r"{windir}\System32\cmd.exe"),
            vec!["/c", "start", "\"\"", "osk.exe"],
            false,
        ),
        _ => return,
    };
    match res {
        Ok(_) => log::info!("Oryx: 원격 요청으로 {what} 실행"),
        Err(e) => log::warn!("Oryx: {what} 실행 실패 ({e})"),
    }
}

/// '인터넷이 끊기면 1시간 뒤 자동 종료' 옵션(로컬 설정). "Y"일 때만 켜짐.
/// 현장 PC는 인터넷 없이 같은 네트워크로만 접속하기도 하므로 기본은 꺼짐이다(2026-12-15).
pub const OPTION_OFFLINE_QUIT: &str = "oryx-offline-quit";

/// 트레이 프로세스: 창을 닫아 트레이에만 있는 동안 서버(NAS)에 60분 연속 연결되지 않으면
/// 완전 종료한다(현장 PC 메모리 절약). 창이 떠 있거나 한 번이라도 연결되면 다시 센다.
#[cfg(windows)]
pub fn start_offline_quit_watch() {
    use std::time::{Duration, Instant};
    const LIMIT: Duration = Duration::from_secs(60 * 60);
    const STEP: Duration = Duration::from_secs(60);
    std::thread::spawn(|| {
        let mut offline_since: Option<Instant> = None;
        loop {
            std::thread::sleep(STEP);
            // 설정에서 켠 PC만 감시한다. 화면 프로세스가 바꾼 값을 보도록 파일에서 읽는다.
            let enabled =
                config::LocalConfig::get_option_from_file(OPTION_OFFLINE_QUIT) == "Y";
            let online = !enabled || tcp_probe(&config::Config::get_rendezvous_server()).0;
            if online || main_window_visible() {
                if offline_since.take().is_some() {
                    log::info!("Oryx: 서버 연결 회복 또는 창 사용 중, 자동 종료 대기 취소");
                }
                continue;
            }
            let since = *offline_since.get_or_insert_with(|| {
                log::info!("Oryx: 서버에 연결되지 않음(트레이 상태), 60분 뒤 자동 종료");
                Instant::now()
            });
            if since.elapsed() >= LIMIT {
                log::info!("Oryx: 60분 동안 서버에 연결되지 않아 자동 종료");
                quit_all();
            }
        }
    });
}

/// Oryx Remote 메인 창이 화면에 떠 있는가.
#[cfg(windows)]
fn main_window_visible() -> bool {
    use winapi::um::winuser::{FindWindowW, IsWindowVisible};
    let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
    let class = wide("FLUTTER_RUNNER_WIN32_WINDOW");
    let title = wide(APP_NAME);
    unsafe {
        let hwnd = FindWindowW(class.as_ptr(), title.as_ptr());
        !hwnd.is_null() && IsWindowVisible(hwnd) != 0
    }
}

/// 메인 화면이 시작될 때 한 번 호출한다(Flutter `runMainApp`).
/// - 서비스에 업데이트를 바로 확인하라고 알린다(지시서 4-13).
/// - 트레이를 띄우고, 완전 종료로 멈춘 원격 서비스를 다시 켠다(지시서 4-7).
pub fn on_main_start() {
    // 지시서 4-13: 앱을 열면 서비스에 바로 업데이트를 확인하라고 알린다.
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(1));
        let _ = crate::ipc::get_config("oryx-check-update");
    });
    // 트레이(R 아이콘)도 띄운다. 부팅 때 자동으로 뜨지 않으므로 앱을 켤 때 함께 켠다.
    #[cfg(windows)]
    if crate::platform::is_installed() && !crate::check_process("--tray", true) {
        if let Ok(exe) = std::env::current_exe() {
            let _ = std::process::Command::new(exe).arg("--tray").spawn();
        }
    }
    #[cfg(windows)]
    std::thread::spawn(|| {
        // 서비스가 설치되어 있고 멈춰 있으면 시작한다. 권한이 없으면 실패하고 넘어간다.
        if let Err(e) = run_hidden("sc", &["start", APP_NAME]) {
            log::info!("Oryx: 서비스 시작 생략 ({e})");
        }
    });
}

/// 완전 종료(지시서 4-7): 원격 서비스를 멈추고, 이 사용자의 Oryx Remote 프로세스를 모두 끝낸다.
/// 서비스는 삭제하지 않으므로 다음 실행 때 승인 없이 다시 켤 수 있다.
pub fn quit_all() -> ! {
    log::info!("Oryx: 완전 종료");
    #[cfg(windows)]
    {
        // 설치되지 않은 개발 빌드에서는 서비스가 없어 실패하며, 아래 taskkill로 충분하다.
        if let Err(e) = run_hidden("sc", &["stop", APP_NAME]) {
            log::warn!("Oryx: 서비스 중지 실패 ({e})");
        }
        let me = std::process::id().to_string();
        let filter = format!("PID ne {me}");
        let exe = format!("{APP_NAME}.exe");
        let _ = run_hidden("taskkill", &["/F", "/IM", &exe, "/FI", &filter]);
    }
    std::process::exit(0);
}

/// 트레이의 '완전 종료'는 바로 끄지 않고 메인 창의 두 단계 확인으로 넘긴다.
/// 트레이와 메인 창은 다른 프로세스라 임시 폴더의 표시 파일로 알리고, 메인 창이 1초마다 확인한다.
fn quit_request_path() -> std::path::PathBuf {
    std::env::temp_dir().join("OryxRemote-quit-request")
}

pub fn request_quit_from_tray() -> bool {
    match std::fs::write(quit_request_path(), b"1") {
        Ok(()) => true,
        Err(e) => {
            log::warn!("Oryx: 종료 확인 요청 파일을 못 만들어 바로 종료합니다 ({e})");
            false
        }
    }
}

pub fn take_quit_request() -> bool {
    std::fs::remove_file(quit_request_path()).is_ok()
}

/// 이 PC가 원격 접속을 받고 있는지(접속 관리 창 프로세스가 떠 있는지).
pub fn has_remote_session() -> bool {
    #[cfg(windows)]
    return crate::check_process("--cm", true);
    #[cfg(not(windows))]
    return false;
}

/// 서비스 보안 설정: Windows 기본값에 로그온 사용자(IU)의 시작(RP)·중지(WP) 권한만 더한다.
#[cfg(windows)]
const SERVICE_SDDL: &str = "D:(A;;CCLCSWRPWPDTLOCRRC;;;SY)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)(A;;CCLCSWRPWPLOCRRC;;;IU)(A;;CCLCSWLOCRRC;;;SU)";

/// 원격 재부팅 표시(이번 부팅 한 번만 서비스를 자동으로 띄우기 위한 옵션).
const OPTION_REBOOT_PENDING: &str = "oryx-reboot-pending";

/// 서비스 프로세스(시스템 권한)에서 시작할 때 호출한다.
/// - 로그온 사용자에게 서비스 시작·중지 권한을 준다(완전 종료 / 다음 실행 때 재시작).
/// - 'Windows 시작 시 자동 실행'(기본 켜짐)대로 서비스 시작 방식과 로그인 때 트레이를 맞춘다.
///   RustDesk가 만든 시작프로그램 폴더 바로가기는 지우고 HKLM Run 하나로만 관리한다.
/// - 원격 재부팅으로 켜진 경우에는 표시만 지운다(이번 부팅은 그대로 돌아 재연결된다).
#[cfg(windows)]
pub fn on_service_start() {
    ensure_service_acl();
    crate::oryx_wu::on_service_start();
    if config::Config::get_option(OPTION_REBOOT_PENDING) == "Y" {
        log::info!("Oryx: 원격 재부팅 후 자동 시작");
        config::Config::set_option(OPTION_REBOOT_PENDING.to_owned(), "".to_owned());
    }
    // 설정의 'Windows 시작 시 자동 실행'(기본 켜짐)대로 서비스·트레이 자동 시작을 맞춘다.
    apply_autostart(autostart_option_on());
    if let Ok(pd) = std::env::var("PROGRAMDATA") {
        let lnk = std::path::Path::new(&pd)
            .join(r"Microsoft\Windows\Start Menu\Programs\Startup")
            .join(format!("{APP_NAME} Tray.lnk"));
        if lnk.exists() {
            let _ = std::fs::remove_file(&lnk);
            log::info!("Oryx: 트레이 자동 실행 바로가기 삭제");
        }
    }
}

/// 'Windows 시작 시 자동 실행' 옵션(서비스 설정에 저장). 기본은 켜짐이고, 끈 PC만 "N"이다.
const OPTION_AUTOSTART: &str = "oryx-autostart";
#[cfg(windows)]
const RUN_KEY: &str = r"HKLM\Software\Microsoft\Windows\CurrentVersion\Run";

#[cfg(windows)]
fn autostart_option_on() -> bool {
    config::Config::get_option(OPTION_AUTOSTART) != "N"
}

/// 서비스(시스템 권한)에서 옵션대로 적용한다: 서비스 시작 방식과 로그인 때 트레이(HKLM Run).
#[cfg(windows)]
fn apply_autostart(on: bool) {
    let start = if on { "auto" } else { "demand" };
    if let Err(e) = run_hidden("sc", &["config", APP_NAME, "start=", start]) {
        log::warn!("Oryx: 서비스 시작 방식 설정 실패 ({e})");
    }
    if on {
        if let Ok(exe) = std::env::current_exe() {
            let cmd = format!("\"{}\" --tray", exe.display());
            let _ = run_hidden(
                "reg",
                &["add", RUN_KEY, "/v", APP_NAME, "/t", "REG_SZ", "/d", &cmd, "/f"],
            );
        }
    } else {
        let _ = run_hidden("reg", &["delete", RUN_KEY, "/v", APP_NAME, "/f"]);
    }
}

/// 서버 프로세스(시스템 권한): 설정 화면의 스위치.
#[cfg(windows)]
pub fn set_autostart_service(on: bool) {
    config::Config::set_option(
        OPTION_AUTOSTART.to_owned(),
        if on { "Y" } else { "N" }.to_owned(),
    );
    apply_autostart(on);
}

/// 화면 프로세스: 지금 켜져 있는가(서비스에서 동기화된 옵션).
#[cfg(windows)]
pub fn autostart_enabled() -> bool {
    autostart_option_on()
}

/// 화면 프로세스: 서비스에 켜기/끄기를 요청한다.
#[cfg(windows)]
pub fn set_autostart(on: bool) -> Result<(), String> {
    match crate::ipc::get_config(if on { "oryx-autostart-on" } else { "oryx-autostart-off" }) {
        Ok(Some(_)) => {
            config::Config::set_option(
                OPTION_AUTOSTART.to_owned(),
                if on { "Y" } else { "N" }.to_owned(),
            );
            Ok(())
        }
        Ok(None) => Err("no response".to_owned()),
        Err(e) => Err(e.to_string()),
    }
}

/// 메인 화면 시작 직전(설치된 PC): 수동 시작 서비스를 먼저 켜고, 화면 프로세스가 원격 기능을
/// 자기 안에서 켜지 않게 한다. 안에서 켜 두면 곧 올라온 서비스가 "먼저 떠 있는 것은 닫아라"를 보내
/// 화면이 꺼지고 트레이만 남는다. 서비스를 켤 수 없으면 원래 동작(안에서 켜기)을 그대로 쓴다.
#[cfg(windows)]
pub fn before_main_ui(no_server: bool) -> bool {
    if no_server || !crate::platform::is_installed() {
        return no_server;
    }
    let _ = run_hidden("sc", &["start", APP_NAME]);
    use std::os::windows::process::CommandExt;
    let state = std::process::Command::new("sc")
        .args(["query", APP_NAME])
        .creation_flags(0x0800_0000)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default();
    let up = state.contains("RUNNING") || state.contains("START_PENDING");
    log::info!("Oryx: 화면 시작 전 서비스 상태 {}", if up { "켜짐" } else { "꺼짐" });
    up
}

/// 원격 재부팅 직전(서버 프로세스, 시스템 권한): 다음 부팅 한 번만 서비스가 자동으로 켜지게 한다(지시서 4-9).
#[cfg(windows)]
pub fn prepare_remote_reboot() {
    config::Config::set_option(OPTION_REBOOT_PENDING.to_owned(), "Y".to_owned());
    if let Err(e) = run_hidden("sc", &["config", APP_NAME, "start=", "auto"]) {
        log::warn!("Oryx: 재부팅 후 자동 시작 설정 실패 ({e})");
    }
}

#[cfg(windows)]
fn ensure_service_acl() {
    use std::os::windows::process::CommandExt;
    let current = std::process::Command::new("sc")
        .args(["sdshow", APP_NAME])
        .creation_flags(0x0800_0000)
        .output()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        .unwrap_or_default();
    if current.contains("(A;;CCLCSWRPWPLOCRRC;;;IU)") {
        return;
    }
    match run_hidden("sc", &["sdset", APP_NAME, SERVICE_SDDL]) {
        Ok(()) => log::info!("Oryx: 서비스 권한 설정(사용자 시작·중지 허용)"),
        Err(e) => log::warn!("Oryx: 서비스 권한 설정 실패 ({e})"),
    }
}

#[cfg(windows)]
fn run_hidden(program: &str, args: &[&str]) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out = std::process::Command::new(program)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| e.to_string())?;
    if out.status.success() {
        Ok(())
    } else {
        Err(format!(
            "{} {:?} -> {}",
            program,
            args,
            out.status.code().unwrap_or(-1)
        ))
    }
}

/// 브랜드 이름과 서버 설정을 전역 설정에 반영한다. 여러 번 호출해도 결과는 같다.
pub fn apply() {
    *config::APP_NAME.write().unwrap() = APP_NAME.to_owned();

    // 서버 주소와 공개키는 덮어쓰기 설정으로 넣는다. 고객사에서 설정 화면으로 바꿀 수 없다.
    // 값이 비어 있으면(개발 빌드) 아무것도 넣지 않으므로 RustDesk 기본 동작이 그대로 남는다.
    let server = rendezvous_server();
    if !server.is_empty() {
        let mut overwrite = config::OVERWRITE_SETTINGS.write().unwrap();
        overwrite.insert("custom-rendezvous-server".to_owned(), server.to_owned());
        let key = rs_pub_key();
        if !key.is_empty() {
            overwrite.insert("key".to_owned(), key.to_owned());
        }
        let relay = relay_server();
        if !relay.is_empty() {
            overwrite.insert(keys::OPTION_RELAY_SERVER.to_owned(), relay.to_owned());
        }
    } else {
        log::warn!("Oryx Remote: 서버 주소가 빌드에 들어가지 않았습니다(개발 빌드)");
    }

    // Oryx 서버에는 API 서버(21114)가 없다. 이것이 없으면 하트비트·시스템 정보·감사 기록을 계속 보내다 실패하고,
    // 실패할 때마다 21116으로 우회 요청까지 보내 현장 망을 낭비한다(현장 로그에 수천 건). API 주소를 비워 다 멈춘다.
    config::BUILTIN_SETTINGS
        .write()
        .unwrap()
        .insert(keys::OPTION_REGISTER_DEVICE.to_owned(), "N".to_owned());

    // 접속 방식(지시서 4-8): 고정 비밀번호 없이 일회용 접속 코드만 쓴다. 바꿀 수 없다.
    {
        let mut overwrite = config::OVERWRITE_SETTINGS.write().unwrap();
        overwrite.insert(
            keys::OPTION_VERIFICATION_METHOD.to_owned(),
            "use-temporary-password".to_owned(),
        );
        // 'both'여야 현장 화면에 허용 버튼이 보인다. 코드 확인은 connection.rs에서 따로 강제한다.
        overwrite.insert(keys::OPTION_APPROVE_MODE.to_owned(), "both".to_owned());
        // 조작이 없어도 원격 연결을 끊지 않는다(2026-11-30 사용자 요청, 지시서 4-11 삭제). 예전 버전에서 켜 둔 PC도 끈다.
        overwrite.insert(keys::OPTION_ALLOW_AUTO_DISCONNECT.to_owned(), "N".to_owned());
    }

    // 기본값만 정한다. 사용자가 설정에서 바꿀 수 있다.
    let mut defaults = config::DEFAULT_SETTINGS.write().unwrap();
    // 접속 코드는 전화로 불러 주기 쉽게 숫자 6자리로 한다.
    defaults.insert(
        keys::OPTION_ALLOW_NUMERNIC_ONE_TIME_PASSWORD.to_owned(),
        "Y".to_owned(),
    );
    // 같은 LAN에서는 서버 없이 IP로 직접 접속한다(포트 21118).
    defaults.insert(keys::OPTION_DIRECT_SERVER.to_owned(), "Y".to_owned());
    // 지시서 4-13: NAS 자동 업데이트를 기본으로 켠다.
    defaults.insert(keys::OPTION_ALLOW_AUTO_UPDATE.to_owned(), "Y".to_owned());
    // 원격 지원하는 쪽이 현장 PC의 Oryx 설정을 바꿀 수 있게 한다(꺼져 있으면 원격 마우스가 올라간 설정 창이 잠긴다).
    defaults.insert(
        keys::OPTION_ALLOW_REMOTE_CONFIG_MODIFICATION.to_owned(),
        "Y".to_owned(),
    );
    drop(defaults);

    // 메뉴는 한국어를 기본으로 한다.
    config::DEFAULT_LOCAL_SETTINGS
        .write()
        .unwrap()
        .insert(keys::OPTION_LANGUAGE.to_owned(), "ko".to_owned());
}


#[cfg(test)]
mod tests {
    use super::*;

    /// 설치 배치 조각을 실제 cmd로 돌린다. 옛 버전 → (확인 → 지움 → 옮김).
    #[cfg(windows)]
    #[test]
    fn a_blocked_copy_leaves_the_old_version_installed() {
        use std::fs;
        let root = std::env::temp_dir().join(format!("oryx-stage-{}", std::process::id()));
        let (src, dst) = (root.join("새 버전"), root.join("설치 폴더"));
        let run = |tries: u32| {
            let _ = fs::remove_dir_all(&dst);
            fs::create_dir_all(&dst).unwrap();
            fs::write(dst.join("old.txt"), "old").unwrap();
            let (s, d) = (src.to_str().unwrap(), dst.to_str().unwrap());
            let bat = root.join("t.bat");
            let script = format!(
                "@echo off\nset \"ProgramData={}\"\ncall :run\nexit %ERRORLEVEL%\n:run\nchcp 65001 >nul\n{}\nrd /s /q \"{d}\"\n{}\n{}\n{}\nexit /b 0\n",
                root.display(),
                stage_cmds(s, d, tries),
                install_place_cmds(d),
                install_skip_placed_copy(&format!("XCOPY \"{s}\\none\" \"{d}\" /Y /I || exit /b 9")),
                install_unstage_cmds(d)
            );
            fs::write(&bat, script.replace('\n', "\r\n")).unwrap();
            let out = std::process::Command::new("cmd").arg("/c").arg(&bat).output();
            out.unwrap().status.code().unwrap() as u32
        };
        fs::create_dir_all(&src).unwrap();
        fs::write(src.join(format!("{APP_NAME}.exe")), "new").unwrap();

        // librustdesk.dll이 막혀 복사되지 않은 상태
        assert_eq!(run(1), INSTALL_STAGE_FAILURE_EXIT_CODE);
        assert!(dst.join("old.txt").exists());

        fs::write(src.join("librustdesk.dll"), "new").unwrap();
        assert_eq!(run(1), 0);
        assert!(!dst.join("old.txt").exists());
        assert!(dst.join("librustdesk.dll").exists());
        assert!(!root.join("설치 폴더.oryxnew").exists());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn idle_remote_sessions_are_never_auto_disconnected() {
        apply();
        assert_eq!(
            config::Config::get_option(keys::OPTION_ALLOW_AUTO_DISCONNECT),
            "N"
        );
    }

    #[test]
    fn capture_stamp_draws_only_when_requested() {
        let (w, h) = (1920usize, 1080usize);
        let mut img = vec![0u8; w * h * 4];
        stamp_capture("no-request", w, h, &mut img);
        assert!(img.iter().all(|&b| b == 0), "요청이 없으면 그대로 둔다");

        set_capture_stamp("sid-1", "br");
        stamp_capture("sid-1", w, h, &mut img);
        let white_bottom_right = (h / 2..h)
            .flat_map(|y| (w / 2..w).map(move |x| (y * w + x) * 4))
            .any(|i| img[i] == 255);
        let white_top_left = (0..h / 2)
            .flat_map(|y| (0..w / 2).map(move |x| (y * w + x) * 4))
            .any(|i| img[i] == 255);
        assert!(white_bottom_right && !white_top_left, "오른쪽 아래에만 글자가 찍힌다");
    }
}
