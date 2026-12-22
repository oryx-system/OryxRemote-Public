//! Oryx: 제어 쪽 '그리기'. 통화하며 설명할 때 제어 쪽이 끈 선과 클릭한 자리(빨간 원)를
//! 현장 PC 화면 맨 위 투명 창(whiteboard)에 그린다. 현장 담당자도 보고, 화면 전송으로 제어 쪽도 본다.
//! 명령(OryxLaunch "draw:..."): on | b,x,y,argb | m,x,y | d,x,y | u | c

use crate::whiteboard::{self, CustomEvent, OryxDraw};
use hbb_common::log;
use std::sync::Mutex;

static REGISTERED: Mutex<Vec<i32>> = Mutex::new(Vec::new());

pub fn handle(conn_id: i32, cmd: &str) {
    if let Some(cmd) = cmd.strip_prefix('t') {
        crate::oryx_trail::handle(conn_id, cmd);
        return;
    }
    if !crate::platform::windows::is_win_10_or_greater() {
        return;
    }
    let key = whiteboard::get_key_oryx_draw(conn_id);
    {
        let mut registered = REGISTERED.lock().unwrap();
        if !registered.contains(&conn_id) {
            registered.push(conn_id);
            whiteboard::register_whiteboard(key.clone());
            log::info!("Oryx 그리기 시작(연결 {conn_id})");
        }
    }
    match parse(cmd) {
        Some(op) => whiteboard::update_whiteboard(key, CustomEvent::OryxDraw(op)),
        None if cmd == "on" => {}
        None => log::trace!("Oryx 그리기: 알 수 없는 명령 {cmd}"),
    }
}

/// 연결이 끝나면 그린 것을 지우고 투명 창 등록을 푼다.
pub fn on_close(conn_id: i32) {
    crate::oryx_trail::on_close(conn_id);
    let mut registered = REGISTERED.lock().unwrap();
    if let Some(i) = registered.iter().position(|&c| c == conn_id) {
        registered.remove(i);
        drop(registered);
        whiteboard::unregister_whiteboard(whiteboard::get_key_oryx_draw(conn_id));
    }
}

fn parse(cmd: &str) -> Option<OryxDraw> {
    let parts: Vec<&str> = cmd.split(',').map(str::trim).collect();
    let num = |i: usize| parts.get(i)?.parse::<f32>().ok();
    Some(match (parts[0], parts.len()) {
        ("b", 4) => OryxDraw::Begin {
            x: num(1)?,
            y: num(2)?,
            argb: parts[3].parse().ok()?,
        },
        ("m", 3) => OryxDraw::To { x: num(1)?, y: num(2)? },
        ("d", 3) => OryxDraw::Dot { x: num(1)?, y: num(2)? },
        ("u", 1) => OryxDraw::Undo,
        ("c", 1) => OryxDraw::ClearAll,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_from_the_controller_parse() {
        assert_eq!(
            parse("b,10,20,4293212469"),
            Some(OryxDraw::Begin { x: 10.0, y: 20.0, argb: 4293212469 })
        );
        assert_eq!(parse("m,11,21"), Some(OryxDraw::To { x: 11.0, y: 21.0 }));
        assert_eq!(parse("d,5,6"), Some(OryxDraw::Dot { x: 5.0, y: 6.0 }));
        assert_eq!(parse("u"), Some(OryxDraw::Undo));
        assert_eq!(parse("c"), Some(OryxDraw::ClearAll));
        assert_eq!(parse("m,1"), None);
        assert_eq!(parse("on"), None);
    }
}
