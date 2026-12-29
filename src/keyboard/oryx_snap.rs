//! Oryx: 원격 창에서 윈도우 키+화살표를 이 PC의 윈도우에 넘겨, 다른 창처럼 화면 옆에 붙게 한다.
//! 윈도우 키가 현장 PC로 먼저 가면 떼는 순간 그쪽 시작 메뉴가 열리므로, 다음 키를 볼 때까지 붙잡아 둔다.
//! 화살표가 아니면 붙잡은 윈도우 키를 먼저 보내므로 윈도우+E 등은 그대로 현장 PC로 간다.
//! 전체 화면에서는 붙일 창이 없으므로 화살표도 현장 PC로 간다.

use super::{client, get_keyboard_mode, KEYBOARD_HOOKED};
use rdev::{Event, EventType, Key};
use std::sync::{atomic::Ordering, Mutex};
use winapi::um::winuser::*;

/// 여기서 만들어 넣은 키의 표시. 훅에 다시 들어오면 그대로 윈도우에 넘긴다.
const MARK: usize = 0x4F52_5958;

enum State {
    Idle,
    Held(Event),
    /// 이 PC의 윈도우가 윈도우 키를 받았다. 뗄 때까지 모두 이 PC로 보낸다.
    Local,
}

static STATE: Mutex<State> = Mutex::new(State::Idle);

#[derive(Debug, PartialEq)]
enum Next {
    /// 원래 하던 대로.
    Pass,
    Hold,
    Swallow,
    SendHeldFirst,
    Snap,
    Local,
    LocalEnd,
}

fn next(event: &EventType, held: bool, local: bool) -> Next {
    let win = |k: &Key| matches!(k, Key::MetaLeft | Key::MetaRight);
    match event {
        EventType::KeyRelease(k) if local && win(k) => Next::LocalEnd,
        _ if local => Next::Local,
        EventType::KeyPress(k) if win(k) => {
            if held {
                Next::Swallow
            } else {
                Next::Hold
            }
        }
        EventType::KeyPress(
            Key::LeftArrow | Key::RightArrow | Key::UpArrow | Key::DownArrow,
        ) if held => Next::Snap,
        EventType::KeyPress(_) if held => Next::SendHeldFirst,
        EventType::KeyRelease(k) if held && win(k) => Next::SendHeldFirst,
        _ => Next::Pass,
    }
}

/// Some(true)면 이 PC의 윈도우에만 넘기고, Some(false)면 삼키고, None이면 원래대로 처리한다.
pub fn intercept(event: &Event) -> Option<bool> {
    if event.extra_data == MARK {
        return Some(true);
    }
    let mut state = STATE.lock().unwrap();
    if !KEYBOARD_HOOKED.load(Ordering::SeqCst) {
        // 창이 옮겨져 커서가 벗어났다. 윈도우 키는 떼는 것까지 이 PC가 받는다.
        *state = State::Idle;
        return None;
    }
    let (held, local) = (
        matches!(*state, State::Held(_)),
        matches!(*state, State::Local),
    );
    match next(&event.event_type, held, local) {
        Next::Pass => None,
        Next::Hold => {
            if !can_snap() {
                return None;
            }
            *state = State::Held(event.clone());
            Some(false)
        }
        Next::Swallow => Some(false),
        Next::SendHeldFirst => {
            let old = std::mem::replace(&mut *state, State::Idle);
            drop(state);
            if let State::Held(win) = old {
                client::process_event(&get_keyboard_mode(), &win, None);
            }
            None
        }
        Next::Snap => {
            let old = std::mem::replace(&mut *state, State::Local);
            // SendInput 도중에 훅이 다시 불릴 수 있다.
            drop(state);
            if let State::Held(win) = old {
                press(&[win.platform_code as u16, event.platform_code as u16]);
            }
            Some(false)
        }
        Next::Local => Some(true),
        Next::LocalEnd => {
            *state = State::Idle;
            Some(true)
        }
    }
}

/// 지금 쓰는 창이 전체 화면이 아닌 우리 창이고, 윈도우 PC를 보고 있다.
fn can_snap() -> bool {
    let (alt, ctrl, shift, command) = client::get_modifiers_state(false, false, false, false);
    if alt || ctrl || shift || command {
        return false;
    }
    let sizable = unsafe {
        let hwnd = GetForegroundWindow();
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        pid == std::process::id() && GetWindowLongW(hwnd, GWL_STYLE) as u32 & WS_THICKFRAME != 0
    };
    sizable
        && crate::flutter::get_cur_session().map_or(false, |s| s.peer_platform() == "Windows")
}

fn press(keys: &[u16]) {
    let mut inputs: Vec<INPUT> = keys
        .iter()
        .map(|&vk| unsafe {
            let mut input: INPUT = std::mem::zeroed();
            input.type_ = INPUT_KEYBOARD;
            *input.u.ki_mut() = KEYBDINPUT {
                wVk: vk,
                wScan: MapVirtualKeyW(vk as _, MAPVK_VK_TO_VSC) as _,
                // 윈도우 키와 화살표는 모두 확장 키다.
                dwFlags: KEYEVENTF_EXTENDEDKEY,
                time: 0,
                dwExtraInfo: MARK,
            };
            input
        })
        .collect();
    unsafe {
        SendInput(
            inputs.len() as _,
            inputs.as_mut_ptr(),
            std::mem::size_of::<INPUT>() as _,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_win_arrow_stays_on_this_pc() {
        let (press, release) = (EventType::KeyPress, EventType::KeyRelease);
        let win = Key::MetaLeft;
        assert_eq!(next(&press(win), false, false), Next::Hold);
        assert_eq!(next(&press(Key::LeftArrow), true, false), Next::Snap);
        assert_eq!(next(&press(Key::RightArrow), false, true), Next::Local);
        assert_eq!(next(&release(win), false, true), Next::LocalEnd);
        // 윈도우 키만 눌렀다 떼기, 윈도우+E, 그냥 화살표는 현장 PC로 간다.
        assert_eq!(next(&release(win), true, false), Next::SendHeldFirst);
        assert_eq!(next(&press(Key::KeyE), true, false), Next::SendHeldFirst);
        assert_eq!(next(&press(Key::LeftArrow), false, false), Next::Pass);
    }
}
