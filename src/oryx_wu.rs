//! Oryx: 현장 PC의 자동 업데이트(Windows·Edge·스토어 앱·Office) 끄기/켜기.
//!
//! 검증된 현장 PC가 업데이트 뒤 장비 프로그램이 안 되는 일을 막는다.
//! 설치 화면에서 고르면 설치 배치(관리자 권한)에 명령을 덧붙이고, 이후에는 설정에서 서비스(시스템 권한)가 바꾼다.
//! 상태는 정책 값 `NoAutoUpdate=1` 자체로 판단한다. Windows가 서비스를 다시 켜는 경우가 있어
//! Oryx 서비스가 시작될 때마다 끈 상태를 다시 적용한다.

use hbb_common::log;

/// 설치 화면 체크박스가 install 옵션 문자열에 넣는 낱말.
pub const INSTALL_OPTION: &str = "oryx-block-wu";

const WU_KEY: &str = r"HKLM\SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate";
const AU_KEY: &str = r"HKLM\SOFTWARE\Policies\Microsoft\Windows\WindowsUpdate\AU";
const MEDIC_KEY: &str = r"HKLM\SYSTEM\CurrentControlSet\Services\WaaSMedicSvc";
const TASK: &str = r"\Microsoft\Windows\WindowsUpdate\Scheduled Start";
const EDGE_KEY: &str = r"HKLM\SOFTWARE\Policies\Microsoft\EdgeUpdate";
const STORE_KEY: &str = r"HKLM\SOFTWARE\Policies\Microsoft\WindowsStore";
const OFFICE_KEY: &str = r"HKLM\SOFTWARE\Policies\Microsoft\office\16.0\common\officeupdate";
// 작업 이름 끝에 GUID가 붙어 PC마다 달라서 PowerShell로 이름 앞부분을 찾는다.
const EDGE_TASKS: &str = "Get-ScheduledTask -TaskName 'MicrosoftEdgeUpdateTask*' -ErrorAction SilentlyContinue";

fn commands(block: bool) -> Vec<String> {
    if block {
        vec![
            format!("reg add \"{AU_KEY}\" /v NoAutoUpdate /t REG_DWORD /d 1 /f"),
            format!("reg add \"{WU_KEY}\" /v DoNotConnectToWindowsUpdateInternetLocations /t REG_DWORD /d 1 /f"),
            format!("reg add \"{WU_KEY}\" /v DisableOSUpgrade /t REG_DWORD /d 1 /f"),
            "sc stop wuauserv".to_owned(),
            "sc config wuauserv start= disabled".to_owned(),
            "sc stop UsoSvc".to_owned(),
            "sc config UsoSvc start= disabled".to_owned(),
            format!("reg add \"{MEDIC_KEY}\" /v Start /t REG_DWORD /d 4 /f"),
            format!("schtasks /Change /TN \"{TASK}\" /Disable"),
            // Edge 업데이트 정책은 도메인에 묶인 PC에서만 듣기 때문에 서비스와 예약 작업도 끈다.
            format!("reg add \"{EDGE_KEY}\" /v UpdateDefault /t REG_DWORD /d 0 /f"),
            format!("reg add \"{EDGE_KEY}\" /v AutoUpdateCheckPeriodMinutes /t REG_DWORD /d 0 /f"),
            "sc stop edgeupdate".to_owned(),
            "sc config edgeupdate start= disabled".to_owned(),
            "sc stop edgeupdatem".to_owned(),
            "sc config edgeupdatem start= disabled".to_owned(),
            format!("powershell -NoProfile -Command \"{EDGE_TASKS} | Disable-ScheduledTask\""),
            format!("reg add \"{STORE_KEY}\" /v AutoDownload /t REG_DWORD /d 2 /f"),
            format!("reg add \"{OFFICE_KEY}\" /v enableautomaticupdates /t REG_DWORD /d 0 /f"),
        ]
    } else {
        vec![
            format!("reg delete \"{AU_KEY}\" /v NoAutoUpdate /f"),
            format!("reg delete \"{WU_KEY}\" /v DoNotConnectToWindowsUpdateInternetLocations /f"),
            format!("reg delete \"{WU_KEY}\" /v DisableOSUpgrade /f"),
            format!("reg add \"{MEDIC_KEY}\" /v Start /t REG_DWORD /d 3 /f"),
            "sc config wuauserv start= demand".to_owned(),
            "sc config UsoSvc start= delayed-auto".to_owned(),
            "sc start UsoSvc".to_owned(),
            format!("schtasks /Change /TN \"{TASK}\" /Enable"),
            format!("reg delete \"{EDGE_KEY}\" /v UpdateDefault /f"),
            format!("reg delete \"{EDGE_KEY}\" /v AutoUpdateCheckPeriodMinutes /f"),
            "sc config edgeupdate start= delayed-auto".to_owned(),
            "sc config edgeupdatem start= demand".to_owned(),
            format!("powershell -NoProfile -Command \"{EDGE_TASKS} | Enable-ScheduledTask\""),
            format!("reg delete \"{STORE_KEY}\" /v AutoDownload /f"),
            format!("reg delete \"{OFFICE_KEY}\" /v enableautomaticupdates /f"),
        ]
    }
}

/// 설치 배치에 덧붙일 줄. 설치 화면에서 고르지 않았으면 빈 문자열.
pub fn install_cmds(options: &str) -> String {
    if !options.split_whitespace().any(|o| o == INSTALL_OPTION) {
        return String::new();
    }
    commands(true).join("\n")
}

/// 지금 Windows 업데이트가 꺼져 있는가(정책 값 NoAutoUpdate=1).
pub fn is_blocked() -> bool {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("reg")
        .args(["query", AU_KEY, "/v", "NoAutoUpdate"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|o| o.status.success() && String::from_utf8_lossy(&o.stdout).contains("0x1"))
        .unwrap_or(false)
}

/// 시스템 권한(서비스/서버 프로세스)에서 끄거나 켠다. 일부 명령이 실패해도 나머지는 계속한다.
pub fn set_blocked(block: bool) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    for c in commands(block) {
        // raw_arg: 명령 안의 따옴표를 그대로 넘긴다(args는 \"로 바꿔 cmd가 못 읽는다).
        let ok = std::process::Command::new("cmd")
            .raw_arg(format!("/c {c}"))
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if !ok {
            log::debug!("Oryx Windows 업데이트: 실패한 명령 {c}");
        }
    }
    log::info!(
        "Oryx: Windows 업데이트 {}",
        if block { "끔" } else { "켬" }
    );
}

/// Oryx 서비스 시작 때: 꺼 둔 PC면 Windows가 다시 켠 서비스를 다시 끈다.
pub fn on_service_start() {
    if is_blocked() {
        std::thread::spawn(|| set_blocked(true));
    }
}
