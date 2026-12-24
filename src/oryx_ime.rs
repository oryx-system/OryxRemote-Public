//! Oryx: 원격으로 친 한글이 'ㄴㅔㅌㅡ'처럼 풀리지 않게 한다.
//!
//! 양쪽 PC의 CapsLock이 다르면 글자마다 CapsLock을 껐다 켜는데, 이전 버전 Microsoft 한글 입력기는
//! 그때마다 조합 중인 글자를 끝내 버린다. 앞 창이 한국어 자판이면 한 번만 맞추고 그대로 둔다.

use base::message_proto::{key_event, ControlKey, KeyEvent, KeyboardMode};

pub fn is_korean_layout() -> bool {
    use winapi::um::winuser::{GetForegroundWindow, GetKeyboardLayout, GetWindowThreadProcessId};
    const LANG_KOREAN: usize = 0x0412;
    let layout = unsafe {
        GetKeyboardLayout(GetWindowThreadProcessId(
            GetForegroundWindow(),
            std::ptr::null_mut(),
        ))
    };
    layout as usize & 0xFFFF == LANG_KOREAN
}

/// 보내는 쪽은 글자 키에만 CapsLock 상태를 붙인다. 띄어쓰기·지우기에 표시가 없다고 꺼진 것은 아니다.
pub fn has_caps_lock_state(evt: &KeyEvent) -> bool {
    if evt.modifiers.contains(&ControlKey::CapsLock.into()) {
        return true;
    }
    match evt.union {
        Some(key_event::Union::Chr(code)) => {
            if evt.mode.enum_value_or(KeyboardMode::Legacy) == KeyboardMode::Legacy {
                char::from_u32(code).map_or(false, char::is_alphabetic)
            } else {
                let key = crate::keyboard::keycode_to_rdev_key(code);
                crate::keyboard::is_letter_rdev_key(&key)
                    || crate::keyboard::is_letter_rdev_key_ex(&key)
            }
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map_key(scancode: u32) -> KeyEvent {
        let mut evt = KeyEvent::new();
        evt.mode = KeyboardMode::Map.into();
        evt.set_chr(scancode);
        evt
    }

    #[test]
    fn only_letter_keys_tell_caps_lock_state() {
        assert!(has_caps_lock_state(&map_key(0x1F))); // S(ㄴ)
        assert!(!has_caps_lock_state(&map_key(0x39))); // 띄어쓰기
        assert!(!has_caps_lock_state(&map_key(0x0E))); // 지우기
    }
}
