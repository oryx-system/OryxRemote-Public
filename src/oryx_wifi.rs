//! Oryx: 현장 PC의 와이파이가 끊겨 서버(NAS)에 닿지 않으면, 마지막으로 연결됐던 와이파이에 계속 다시 연결한다.
//! 서비스(`--server`, 시스템 권한) 안에서 돈다. 서버에 닿는 동안(유선 연결 포함)은 아무것도 하지 않는다.

use hbb_common::{config::Config, log};
use std::time::Duration;
use windows::{
    core::{GUID, PCWSTR},
    Win32::{
        Foundation::HANDLE,
        NetworkManagement::WiFi::{
            dot11_BSS_type_any, wlan_connection_mode_profile, wlan_interface_state_connected,
            wlan_interface_state_disconnected, wlan_intf_opcode_current_connection, WlanCloseHandle,
            WlanConnect, WlanEnumInterfaces, WlanFreeMemory, WlanOpenHandle, WlanQueryInterface,
            WLAN_CONNECTION_ATTRIBUTES, WLAN_CONNECTION_PARAMETERS, WLAN_INTERFACE_INFO_LIST,
        },
    },
};

/// 켜고 끄는 옵션(현장 PC 설정). 비어 있으면 켜짐, "N"이면 꺼짐.
pub const OPTION_WIFI_RECONNECT: &str = "oryx-wifi-reconnect";
/// 마지막으로 연결됐던 와이파이 프로필 이름. 서비스가 다시 시작돼도 기억하도록 설정에 둔다.
const OPTION_LAST_PROFILE: &str = "oryx-wifi-last-profile";
const STEP: Duration = Duration::from_secs(20);

struct Wlan(HANDLE);

impl Wlan {
    fn open() -> Option<Self> {
        let mut version = 0u32;
        let mut h = HANDLE::default();
        let r = unsafe { WlanOpenHandle(2, None, &mut version, &mut h) };
        (r == 0).then_some(Self(h))
    }

    /// (인터페이스 GUID, 연결됨 여부, 끊김 여부) 목록.
    fn interfaces(&self) -> Vec<(GUID, bool, bool)> {
        let mut list: *mut WLAN_INTERFACE_INFO_LIST = std::ptr::null_mut();
        if unsafe { WlanEnumInterfaces(self.0, None, &mut list) } != 0 || list.is_null() {
            return vec![];
        }
        let out = unsafe {
            let n = (*list).dwNumberOfItems as usize;
            std::slice::from_raw_parts((*list).InterfaceInfo.as_ptr(), n)
                .iter()
                .map(|i| {
                    (
                        i.InterfaceGuid,
                        i.isState == wlan_interface_state_connected,
                        i.isState == wlan_interface_state_disconnected,
                    )
                })
                .collect()
        };
        unsafe { WlanFreeMemory(list as _) };
        out
    }

    fn current_profile(&self, guid: &GUID) -> Option<String> {
        let mut size = 0u32;
        let mut data: *mut std::ffi::c_void = std::ptr::null_mut();
        let r = unsafe {
            WlanQueryInterface(
                self.0,
                guid,
                wlan_intf_opcode_current_connection,
                None,
                &mut size,
                &mut data,
                None,
            )
        };
        if r != 0 || data.is_null() {
            return None;
        }
        let name = unsafe {
            let a = &*(data as *const WLAN_CONNECTION_ATTRIBUTES);
            let len = a.strProfileName.iter().position(|&c| c == 0).unwrap_or(0);
            String::from_utf16_lossy(&a.strProfileName[..len])
        };
        unsafe { WlanFreeMemory(data) };
        (!name.is_empty()).then_some(name)
    }

    fn connect(&self, guid: &GUID, profile: &str) -> u32 {
        let wide: Vec<u16> = profile.encode_utf16().chain(Some(0)).collect();
        let params = WLAN_CONNECTION_PARAMETERS {
            wlanConnectionMode: wlan_connection_mode_profile,
            strProfile: PCWSTR(wide.as_ptr()),
            pDot11Ssid: std::ptr::null_mut(),
            pDesiredBssidList: std::ptr::null_mut(),
            dot11BssType: dot11_BSS_type_any,
            dwFlags: 0,
        };
        unsafe { WlanConnect(self.0, guid, &params, None) }
    }
}

impl Drop for Wlan {
    fn drop(&mut self) {
        unsafe { WlanCloseHandle(self.0, None) };
    }
}

pub fn start() {
    static STARTED: std::sync::Once = std::sync::Once::new();
    STARTED.call_once(|| {
        std::thread::spawn(watch);
    });
}

fn watch() {
    let Some(wlan) = Wlan::open() else {
        log::info!("Oryx 와이파이: 무선 랜 서비스가 없어 재연결 감시를 하지 않습니다");
        return;
    };
    loop {
        std::thread::sleep(STEP);
        let interfaces = wlan.interfaces();
        for (guid, connected, _) in &interfaces {
            if !connected {
                continue;
            }
            if let Some(p) = wlan.current_profile(guid) {
                if Config::get_option(OPTION_LAST_PROFILE) != p {
                    log::info!("Oryx 와이파이: 연결된 와이파이 기억 '{p}'");
                    Config::set_option(OPTION_LAST_PROFILE.to_owned(), p);
                }
            }
        }
        if Config::get_option(OPTION_WIFI_RECONNECT) == "N" {
            continue;
        }
        let profile = Config::get_option(OPTION_LAST_PROFILE);
        if profile.is_empty() || interfaces.iter().any(|i| i.1) {
            continue;
        }
        if crate::oryx::tcp_probe(&Config::get_rendezvous_server()).0 {
            continue;
        }
        for (guid, _, disconnected) in &interfaces {
            if *disconnected {
                let r = wlan.connect(guid, &profile);
                hbb_common::throttled_log!(
                    Duration::from_secs(600),
                    info,
                    "Oryx 와이파이: 서버에 닿지 않아 '{}'에 다시 연결 시도 (결과 {})",
                    profile,
                    r
                );
            }
        }
    }
}
