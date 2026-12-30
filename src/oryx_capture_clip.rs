//! Oryx: 원격 화면 캡처(PNG)를 이 PC의 클립보드에 그림으로 넣는다.
//!
//! arboard는 클립보드를 연 채로 PNG를 압축해서 큰 화면이면 중간에 빼앗기고, PNG 형식만 넣으면
//! 그림판 같은 프로그램에 붙지 않는다. 그래서 그림을 먼저 다 만들고, 연 뒤에는 넣기만 한다.

use hbb_common::{anyhow::anyhow, bail, ResultType};
use std::{ptr::null_mut, time::Duration};
use winapi::um::winuser::{
    CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
    CF_DIB,
};
use windows::Win32::{
    Foundation::{GlobalFree, HGLOBAL},
    System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE},
};

/// 24비트 그림(BITMAPINFOHEADER + 아래 줄부터 BGR). 투명도를 빼서 붙여 넣은 그림이 비어 보이지 않게 한다.
fn dib(width: usize, height: usize, rgba: &[u8]) -> Vec<u8> {
    let stride = (width * 3 + 3) & !3;
    let mut out = Vec::with_capacity(40 + stride * height);
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(width as i32).to_le_bytes());
    out.extend_from_slice(&(height as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&((stride * height) as u32).to_le_bytes());
    out.extend_from_slice(&[0; 16]);
    for row in rgba.chunks_exact(width * 4).rev() {
        for p in row.chunks_exact(4) {
            out.extend_from_slice(&[p[2], p[1], p[0]]);
        }
        out.resize(out.len() + stride - width * 3, 0);
    }
    out
}

fn global(data: &[u8]) -> ResultType<HGLOBAL> {
    unsafe {
        let mem = GlobalAlloc(GMEM_MOVEABLE, data.len())?;
        let ptr = GlobalLock(mem) as *mut u8;
        if ptr.is_null() {
            let _ = GlobalFree(Some(mem));
            bail!("GlobalLock failed");
        }
        std::ptr::copy_nonoverlapping(data.as_ptr(), ptr, data.len());
        let _ = GlobalUnlock(mem);
        Ok(mem)
    }
}

/// 클립보드가 열린 상태에서 부른다. 성공하면 메모리는 Windows가 가진다.
unsafe fn put(format: u32, mem: HGLOBAL) -> ResultType<()> {
    if SetClipboardData(format, mem.0 as _).is_null() {
        let e = std::io::Error::last_os_error();
        let _ = GlobalFree(Some(mem));
        bail!("SetClipboardData: {e}");
    }
    Ok(())
}

/// `owner`는 이 그림이 다른 원격 PC들로 다시 전송되지 않게 하는 표시(형식 이름, 값)다.
pub fn set_png(png: &[u8], owner: (&str, &[u8])) -> ResultType<()> {
    let image = image::load_from_memory(png)?.into_rgba8();
    let (w, h) = image.dimensions();
    let picture = dib(w as _, h as _, image.as_raw());
    let name: Vec<u16> = owner.0.encode_utf16().chain([0]).collect();
    let mut last = anyhow!("clipboard is busy");
    for _ in 0..20 {
        unsafe {
            if OpenClipboard(null_mut()) != 0 {
                let done = (|| {
                    let marker = global(owner.1)?;
                    let picture = global(&picture)?;
                    if EmptyClipboard() == 0 {
                        let e = std::io::Error::last_os_error();
                        let _ = GlobalFree(Some(marker));
                        let _ = GlobalFree(Some(picture));
                        bail!("EmptyClipboard: {e}");
                    }
                    let marked = put(RegisterClipboardFormatW(name.as_ptr()), marker);
                    put(CF_DIB, picture)?;
                    marked
                })();
                CloseClipboard();
                match done {
                    Ok(()) => return Ok(()),
                    Err(e) => last = e,
                }
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err(last)
}

#[cfg(test)]
mod tests {
    #[test]
    fn dib_is_bottom_up_bgr_without_alpha() {
        let rgba = [1, 2, 3, 0, 4, 5, 6, 255];
        let d = super::dib(1, 2, &rgba);
        assert_eq!(d.len(), 40 + 8);
        assert_eq!(d[40..], [6, 5, 4, 0, 3, 2, 1, 0]);
    }
}
