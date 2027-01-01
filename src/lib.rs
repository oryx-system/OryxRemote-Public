#[cfg(any(test, not(target_os = "linux")))]
mod audio_resampler;
mod keyboard;
/// cbindgen:ignore
pub mod platform;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub use platform::{
    clip_cursor, get_cursor, get_cursor_data, get_cursor_pos, get_focused_display,
    set_cursor_pos, start_os_service,
};
#[cfg(not(any(target_os = "ios")))]
/// cbindgen:ignore
mod server;
#[cfg(not(any(target_os = "ios")))]
pub use self::server::*;
mod client;
mod lan;
#[cfg(not(any(target_os = "ios")))]
mod rendezvous_mediator;
#[cfg(not(any(target_os = "ios")))]
pub use self::rendezvous_mediator::*;
/// cbindgen:ignore
pub mod common;
#[cfg(not(any(target_os = "ios")))]
pub mod ipc;
#[cfg(not(any(
    target_os = "android",
    target_os = "ios",
    feature = "flutter"
)))]
pub mod ui;
pub(crate) mod update_metadata;
pub(crate) mod update_hash;
#[cfg(target_os = "macos")]
mod manual_update;
mod version;
pub use version::*;
#[cfg(any(target_os = "android", target_os = "ios", feature = "flutter"))]
mod bridge_generated;
#[cfg(any(target_os = "android", target_os = "ios", feature = "flutter"))]
pub mod flutter;
#[cfg(any(target_os = "android", target_os = "ios", feature = "flutter"))]
pub mod flutter_ffi;
use common::*;
mod auth_2fa;
mod trusted_devices;
#[cfg(not(target_os = "ios"))]
mod clipboard;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub mod core_main;
mod custom_server;
mod lang;
pub mod oryx;
pub mod oryx_clip;
#[cfg(windows)]
mod oryx_capture_clip;
pub mod oryx_dns;
pub mod oryx_udp;
pub mod oryx_logs;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub mod oryx_update;
#[cfg(windows)]
pub mod oryx_wu;
#[cfg(windows)]
pub mod oryx_fw;
#[cfg(windows)]
pub mod oryx_wifi;
#[cfg(windows)]
pub mod oryx_audio;
#[cfg(windows)]
mod oryx_draw;
#[cfg(windows)]
mod oryx_ime;
#[cfg(windows)]
mod oryx_trail;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod oryx_lan;
#[cfg(windows)]
pub mod oryx_history;
#[cfg(windows)]
pub mod oryx_privacy;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
pub mod oryx_record;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod oryx_record_copy;
#[cfg(any(target_os = "android", target_os = "ios"))]
mod oryx_mobile_stub;
#[cfg(any(target_os = "android", target_os = "ios"))]
pub use oryx_mobile_stub::{oryx_record, oryx_update};
#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod port_forward;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod oryx_tunnel;
#[cfg(target_os = "android")]
mod oryx_android;
#[cfg(any(target_os = "android", test))]
mod oryx_usb_lan;
#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod oryx_vlan;
#[cfg(windows)]
pub mod oryx_vlan_win;
mod port_forward_mux;

#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod tray;

#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod whiteboard;

#[cfg(not(any(target_os = "android", target_os = "ios")))]
mod updater;

mod ui_cm_interface;
mod ui_interface;
mod ui_session_interface;

mod hbbs_http;

#[cfg(any(target_os = "windows", target_os = "linux", target_os = "macos"))]
pub mod clipboard_file;

pub mod privacy_mode;

#[cfg(windows)]
pub mod virtual_display_manager;

mod kcp_stream;
