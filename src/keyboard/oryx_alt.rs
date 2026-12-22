//! Oryx: 왼쪽 Alt를 누르고 있는 동안만 나오는 트레일.
//! Alt만 눌렸을 때는 현장 PC로 바로 보내지 않고 붙잡아 둔다. 트레일에 쓰면 끝까지 보내지 않아
//! 현장 프로그램의 메뉴가 열리지 않는다. 다른 키·클릭·휠이 오면 그 앞에 Alt를 보내고, 그냥 떼면 눌렀다 뗀 것으로 보낸다.

use super::{event_to_key_events, get_keyboard_mode_enum};
use hbb_common::{config::LocalConfig, SessionID};
use rdev::{Event, EventType, Key};
use std::sync::Mutex;

const OPTION: &str = "oryx-alt-trail";

struct Held {
    session_id: SessionID,
    event: Event,
    keyboard_mode: String,
    lock_modes: Option<i32>,
    /// 트레일에 썼다. 떼도 현장 PC에는 보내지 않는다.
    used: bool,
}

static HELD: Mutex<Option<Held>> = Mutex::new(None);

#[derive(Debug, PartialEq)]
enum Next {
    Pass,
    Hold,
    /// 이미 붙잡은 Alt의 자동 반복이거나 트레일에 쓴 Alt를 뗀 것.
    Consume,
    /// 붙잡은 Alt를 먼저 보낸 뒤 이 입력을 보낸다.
    SendAltFirst,
}

/// `held`는 붙잡고 있으면 Some(트레일에 썼는지).
fn next(event: &EventType, held: Option<bool>) -> Next {
    match (event, held) {
        (EventType::KeyPress(Key::Alt), None) => Next::Hold,
        (EventType::KeyPress(Key::Alt), Some(_)) => Next::Consume,
        (EventType::KeyRelease(Key::Alt), Some(true)) => Next::Consume,
        (EventType::KeyRelease(Key::Alt), Some(false)) | (EventType::KeyPress(_), Some(_)) => {
            Next::SendAltFirst
        }
        _ => Next::Pass,
    }
}

/// true면 이 키를 현장 PC로 보내지 않는다.
pub fn intercept(
    session_id: &SessionID,
    event: &Event,
    keyboard_mode: &str,
    lock_modes: Option<i32>,
) -> bool {
    let mut held = HELD.lock().unwrap();
    if held.as_ref().map_or(false, |h| h.session_id != *session_id) {
        *held = None;
    }
    match next(&event.event_type, held.as_ref().map(|h| h.used)) {
        Next::Pass => false,
        Next::Hold => {
            if !can_hold(session_id) {
                return false;
            }
            *held = Some(Held {
                session_id: *session_id,
                event: event.clone(),
                keyboard_mode: keyboard_mode.to_owned(),
                lock_modes,
                used: false,
            });
            drop(held);
            notify(session_id, true);
            true
        }
        Next::Consume => {
            if matches!(event.event_type, EventType::KeyRelease(_)) {
                *held = None;
                drop(held);
                notify(session_id, false);
            }
            true
        }
        Next::SendAltFirst => {
            let alt = held.take();
            drop(held);
            send_alt(alt);
            false
        }
    }
}

fn can_hold(session_id: &SessionID) -> bool {
    use winapi::um::winuser::{GetAsyncKeyState, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON};

    let (alt, ctrl, shift, command) = super::client::get_modifiers_state(false, false, false, false);
    if alt || ctrl || shift || command || LocalConfig::get_option(OPTION) == "N" {
        return false;
    }
    // 끌던 중에 누른 Alt는 끄는 동작에 쓰는 것이다.
    let dragging = [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON]
        .iter()
        .any(|&vk| unsafe { GetAsyncKeyState(vk) } < 0);
    !dragging
        && crate::flutter::sessions::get_session_by_session_id(session_id)
            .map_or(false, |s| s.peer_platform() == "Windows")
}

fn send_alt(held: Option<Held>) {
    let Some(h) = held else { return };
    notify(&h.session_id, false);
    if let Some(session) = crate::flutter::sessions::get_session_by_session_id(&h.session_id) {
        let peer = session.peer_platform().to_lowercase();
        let mode = get_keyboard_mode_enum(&h.keyboard_mode);
        for key_event in event_to_key_events(peer, &h.event, mode, h.lock_modes) {
            session.send_key_event(&key_event);
        }
    }
}

/// 클릭·휠을 보내기 직전에 부른다. Alt+클릭, Alt+휠이 그대로 되게 한다.
pub fn before_mouse(session_id: &SessionID, kind: Option<&str>) {
    if !matches!(kind, Some("down" | "wheel" | "trackpad")) {
        return;
    }
    let mut held = HELD.lock().unwrap();
    if held.as_ref().map_or(false, |h| h.session_id == *session_id) {
        let alt = held.take();
        drop(held);
        send_alt(alt);
    }
}

/// 제어 쪽이 현장 PC로 보내는 그리기 명령을 보고, 붙잡은 Alt를 트레일에 썼는지 안다.
pub fn on_launch(session_id: &SessionID, what: &str) {
    if !what.starts_with("draw:ton,") {
        return;
    }
    if let Some(h) = HELD.lock().unwrap().as_mut() {
        if h.session_id == *session_id {
            h.used = true;
        }
    }
}

/// 원격 창을 벗어나면 Alt를 떼는 것을 못 받으므로 잊는다. 현장 PC에는 보낸 적이 없다.
pub fn cancel() {
    let held = HELD.lock().unwrap().take();
    if let Some(h) = held {
        notify(&h.session_id, false);
    }
}

fn notify(session_id: &SessionID, down: bool) {
    if let Some(session) = crate::flutter::sessions::get_session_by_session_id(session_id) {
        session.ui_handler.push_event_to(
            "oryx_alt",
            &[("down", if down { "Y" } else { "N" })],
            &[session_id],
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alt_reaches_the_site_unless_it_was_used_for_the_trail() {
        let (press, release) = (EventType::KeyPress, EventType::KeyRelease);
        assert_eq!(next(&press(Key::Alt), None), Next::Hold);
        // 트레일에 썼으면 메뉴가 열리지 않게 끝까지 보내지 않는다.
        assert_eq!(next(&release(Key::Alt), Some(true)), Next::Consume);
        // Alt만 눌렀다 떼기, Alt+Tab은 그대로 간다.
        assert_eq!(next(&release(Key::Alt), Some(false)), Next::SendAltFirst);
        assert_eq!(next(&press(Key::Tab), Some(false)), Next::SendAltFirst);
        assert_eq!(next(&press(Key::Tab), Some(true)), Next::SendAltFirst);
        // 한/영(오른쪽 Alt)은 건드리지 않는다.
        assert_eq!(next(&press(Key::AltGr), None), Next::Pass);
        assert_eq!(next(&release(Key::AltGr), None), Next::Pass);
    }
}
