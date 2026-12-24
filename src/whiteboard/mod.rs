use serde_derive::{Deserialize, Serialize};

mod client;
mod server;

#[cfg(target_os = "windows")]
mod windows;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(any(target_os = "windows", target_os = "linux"))]
mod win_linux;
#[cfg(target_os = "windows")]
mod oryx_layer;
#[cfg(target_os = "windows")]
mod oryx_text;

#[cfg(target_os = "windows")]
use windows::create_event_loop;
#[cfg(target_os = "macos")]
use macos::create_event_loop;
#[cfg(target_os = "linux")]
pub use linux::is_supported;

pub use client::*;
pub use server::*;

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(tag = "t", content = "c")]
pub enum CustomEvent {
    Cursor(Cursor),
    Clear,
    Exit,
    OryxDraw(OryxDraw),
}

/// Oryx: 제어 쪽 '그리기'. 좌표는 원격 마우스와 같은 화면 좌표.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub enum OryxDraw {
    Begin { x: f32, y: f32, argb: u32 },
    To { x: f32, y: f32 },
    Dot { x: f32, y: f32 },
    /// 같은 id가 있으면 바꾼다. `text`가 비었으면 지운다. (x, y)는 글자 상자의 왼쪽 위.
    Text { id: u32, x: f32, y: f32, size: f32, argb: u32, text: String },
    Undo,
    ClearAll,
}

#[inline]
pub fn get_key_oryx_draw(conn_id: i32) -> String {
    format!("{}-oryx-draw", conn_id)
}

#[derive(Debug, Serialize, Deserialize, Clone)]
#[serde(tag = "t")]
pub struct Cursor {
    pub x: f32,
    pub y: f32,
    pub argb: u32,
    pub btns: i32,
    pub text: String,
}
