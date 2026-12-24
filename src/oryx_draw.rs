//! Oryx: 제어 쪽 '그리기'. 통화하며 설명할 때 제어 쪽이 끈 선과 클릭한 자리(빨간 원)를
//! 현장 PC 화면 맨 위 투명 창(whiteboard)에 그린다. 현장 담당자도 보고, 화면 전송으로 제어 쪽도 본다.
//! 명령(OryxLaunch "draw:..."): on | b,x,y,argb | m,x,y | d,x,y | u | c
//! 글자: x,id,x,y,크기,argb,글자(넣기·바꾸기) | x,id(지우기)

use crate::whiteboard::{self, CustomEvent, OryxDraw};
use hbb_common::log;
use std::sync::Mutex;

const MAX_TEXT_CHARS: usize = 200;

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
    if let Some(text) = cmd.strip_prefix("x,") {
        return parse_text(text);
    }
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

/// 글자에는 쉼표가 들어갈 수 있어 앞의 다섯 칸만 나눈다.
fn parse_text(cmd: &str) -> Option<OryxDraw> {
    let parts: Vec<&str> = cmd.splitn(6, ',').collect();
    let id = parts[0].parse().ok()?;
    if parts.len() == 1 {
        return Some(OryxDraw::Text { id, x: 0.0, y: 0.0, size: 0.0, argb: 0, text: String::new() });
    }
    let num = |i: usize| parts.get(i)?.parse::<f32>().ok().filter(|v| v.is_finite());
    Some(OryxDraw::Text {
        id,
        x: num(1)?,
        y: num(2)?,
        size: num(3)?,
        argb: parts.get(4)?.parse().ok()?,
        text: parts.get(5)?.chars().take(MAX_TEXT_CHARS).collect(),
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
        assert_eq!(
            parse("x,7,10,20,40,4293212469,밸브, 여기"),
            Some(OryxDraw::Text {
                id: 7,
                x: 10.0,
                y: 20.0,
                size: 40.0,
                argb: 4293212469,
                text: "밸브, 여기".to_owned()
            })
        );
        assert!(matches!(parse("x,7"), Some(OryxDraw::Text { id: 7, text, .. }) if text.is_empty()));
        assert_eq!(parse("x,7,10,20"), None);
        assert_eq!(parse("on"), None);
    }
}
