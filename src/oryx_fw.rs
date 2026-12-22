//! Oryx: 현장 PC의 Windows 방화벽 끄기/켜기.
//!
//! 장비 프로그램(PLC 통신, 작화 전송 등)이 방화벽에 막히지 않게 한다.
//! 설치 화면에서 고르면 설치 배치(관리자 권한)에 명령을 덧붙이고, 이후에는 설정에서 서비스(시스템 권한)가 바꾼다.

use hbb_common::log;

/// 설치 화면 체크박스가 install 옵션 문자열에 넣는 낱말.
pub const INSTALL_OPTION: &str = "oryx-fw-off";

const POLICY_KEY: &str =
    r"HKLM\SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy";
const PROFILES: [&str; 3] = ["DomainProfile", "StandardProfile", "PublicProfile"];

fn command(off: bool) -> String {
    format!(
        "netsh advfirewall set allprofiles state {}",
        if off { "off" } else { "on" }
    )
}

/// 설치 배치에 덧붙일 줄. 설치 화면에서 고르지 않았으면 빈 문자열.
pub fn install_cmds(options: &str) -> String {
    if !options.split_whitespace().any(|o| o == INSTALL_OPTION) {
        return String::new();
    }
    command(true)
}

/// 세 프로필(도메인·개인·공용) 방화벽이 모두 꺼져 있는가.
pub fn is_off() -> bool {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    PROFILES.iter().all(|p| {
        std::process::Command::new("reg")
            .args(["query", &format!(r"{POLICY_KEY}\{p}"), "/v", "EnableFirewall"])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map(|o| o.status.success() && String::from_utf8_lossy(&o.stdout).contains("0x0"))
            .unwrap_or(false)
    })
}

/// 시스템 권한(서비스/서버 프로세스)에서 끄거나 켠다.
pub fn set_off(off: bool) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let c = command(off);
    let ok = std::process::Command::new("cmd")
        .raw_arg(format!("/c {c}"))
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);
    if ok {
        log::info!("Oryx: Windows 방화벽 {}", if off { "끔" } else { "켬" });
    } else {
        log::warn!("Oryx Windows 방화벽: 실패한 명령 {c}");
    }
}
