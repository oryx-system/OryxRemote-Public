//! Oryx Remote: Windows 탐색기 형식(CF_HDROP)의 '복사한 파일' 클립보드 읽기·쓰기.
//!
//! - 파일 전송 창에서 Ctrl+V: 탐색기에서 복사한 파일을 원격으로 올린다(읽기).
//! - 원격 화면에 끌어다 놓기: 놓은 파일을 클립보드에 '복사한 파일'로 넣고 원격에 Ctrl+V를 보내
//!   RustDesk의 파일 복사·붙여넣기(cliprdr) 경로로 전송한다(쓰기).

#[cfg(windows)]
mod imp {
    use std::ptr::null_mut;
    use winapi::um::winuser::{
        CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable,
        OpenClipboard, SetClipboardData, CF_HDROP,
    };
    use windows::Win32::{
        Foundation::{GlobalFree, HGLOBAL, POINT},
        System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE},
        UI::Shell::{DragQueryFileW, DROPFILES, HDROP},
    };

    /// 클립보드를 잠깐 연다. 다른 프로그램이 열고 있으면 몇 번 다시 시도한다.
    fn open_clipboard() -> bool {
        for _ in 0..10 {
            if unsafe { OpenClipboard(null_mut()) } != 0 {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        false
    }

    pub fn get_files() -> Vec<String> {
        let mut out = Vec::new();
        unsafe {
            if IsClipboardFormatAvailable(CF_HDROP) == 0 || !open_clipboard() {
                return out;
            }
            let h = GetClipboardData(CF_HDROP);
            if !h.is_null() {
                let hdrop = HDROP(h as _);
                let n = DragQueryFileW(hdrop, u32::MAX, None);
                for i in 0..n {
                    let len = DragQueryFileW(hdrop, i, None) as usize;
                    let mut buf = vec![0u16; len + 1];
                    let got = DragQueryFileW(hdrop, i, Some(&mut buf)) as usize;
                    out.push(String::from_utf16_lossy(&buf[..got.min(len)]));
                }
            }
            CloseClipboard();
        }
        out
    }

    pub fn set_files(paths: &[String]) -> Result<(), String> {
        if paths.is_empty() {
            return Err("no files".to_owned());
        }
        // DROPFILES 헤더 + UTF-16 경로들(각각 NUL 끝) + 마지막 NUL
        let mut wide: Vec<u16> = Vec::new();
        for p in paths {
            wide.extend(p.encode_utf16());
            wide.push(0);
        }
        wide.push(0);
        let header = std::mem::size_of::<DROPFILES>();
        let total = header + wide.len() * 2;
        unsafe {
            let hmem: HGLOBAL =
                GlobalAlloc(GMEM_MOVEABLE, total).map_err(|e| format!("GlobalAlloc: {e}"))?;
            let ptr = GlobalLock(hmem) as *mut u8;
            if ptr.is_null() {
                let _ = GlobalFree(Some(hmem));
                return Err("GlobalLock failed".to_owned());
            }
            let df = DROPFILES {
                pFiles: header as u32,
                pt: POINT { x: 0, y: 0 },
                fNC: false.into(),
                fWide: true.into(),
            };
            std::ptr::copy_nonoverlapping(&df as *const DROPFILES as *const u8, ptr, header);
            std::ptr::copy_nonoverlapping(wide.as_ptr() as *const u8, ptr.add(header), wide.len() * 2);
            let _ = GlobalUnlock(hmem);

            if !open_clipboard() {
                let _ = GlobalFree(Some(hmem));
                return Err("OpenClipboard failed".to_owned());
            }
            EmptyClipboard();
            // 성공하면 메모리 소유권이 클립보드로 넘어가므로 해제하지 않는다.
            let ok = !SetClipboardData(CF_HDROP, hmem.0 as _).is_null();
            CloseClipboard();
            if !ok {
                let _ = GlobalFree(Some(hmem));
                return Err("SetClipboardData failed".to_owned());
            }
        }
        Ok(())
    }
}

/// 클립보드에 '복사한 파일'이 있으면 그 경로들을 돌려준다(Windows 외에는 빈 목록).
pub fn clipboard_files() -> Vec<String> {
    #[cfg(windows)]
    return imp::get_files();
    #[cfg(not(windows))]
    return Vec::new();
}

/// 클립보드에 파일 경로들을 '복사한 파일'로 넣는다.
pub fn set_clipboard_files(paths: &[String]) -> Result<(), String> {
    #[cfg(windows)]
    return imp::set_files(paths);
    #[cfg(not(windows))]
    {
        let _ = paths;
        Err("not supported".to_owned())
    }
}

/// 원격 PC에서 복사한 파일을 붙여넣기 전에 미리 받는다. 현장에 있는 사람이 복사한 것까지 받지 않도록
/// 이 PC에서 방금 키보드나 마우스를 썼을 때만 한다.
#[cfg(windows)]
pub fn receive_ahead(conn_id: i32, list: &clipboard::ClipboardFile) {
    use winapi::um::{
        sysinfoapi::GetTickCount,
        winuser::{GetLastInputInfo, LASTINPUTINFO},
    };
    const RECENT_MS: u32 = 5000;
    let mut last = LASTINPUTINFO {
        cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32,
        dwTime: 0,
    };
    let recent = unsafe {
        GetLastInputInfo(&mut last) != 0
            && GetTickCount().wrapping_sub(last.dwTime) < RECENT_MS
    };
    if recent {
        clipboard::oryx_ahead::copied(conn_id, list);
    }
}
