//! Oryx: 프라이버시 모드 덮개 창.
//! RustDesk가 따로 배포하는 WindowInjection.dll이 없을 때, 같은 이름·같은 메시지 약속을 지키는 창을
//! 이 프로세스에서 직접 만든다. 현장 모니터마다 검은 화면에 "원격 제어 중"을 보이고,
//! 화면 캡처에서는 빠지므로(Windows 10 2004 이상) 제어하는 쪽에는 원래 화면이 보인다.
use hbb_common::{bail, log, ResultType};
use std::{
    mem::{size_of, zeroed},
    ptr::null_mut,
    sync::{mpsc, Mutex},
    thread::JoinHandle,
    time::Duration,
};
use winapi::{
    shared::{
        minwindef::{BOOL, LPARAM, LRESULT, TRUE, UINT, WPARAM},
        windef::{HBRUSH, HDC, HMONITOR, HWND, RECT},
    },
    um::{
        libloaderapi::GetModuleHandleW, processthreadsapi::GetCurrentThreadId, wingdi::*,
        winuser::*,
    },
};

// win_topmost_window.rs가 찾는 창 이름·메시지와 같아야 한다.
const PRIVACY_WINDOW_CLASS: &str = "RustDeskPrivacyWindowClass";
const PRIVACY_WINDOW_NAME: &str = "RustDeskPrivacyWindow";
const WM_SHOW_COVER: u32 = WM_APP + 3;
const WM_HIDE_COVER: u32 = WM_APP + 4;
const WDA_EXCLUDEFROMCAPTURE: u32 = 0x11;
const TITLE: &str = "원격 제어 중";
const DETAIL: &str =
    "Oryx Remote로 원격 작업을 하고 있습니다.\n작업이 끝날 때까지 PC와 장비의 전원을 끄지 마세요.";

static COVER_THREAD: Mutex<Option<(u32, JoinHandle<()>)>> = Mutex::new(None);

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// 지금 모니터 배치대로 덮개 창을 새로 만든다(숨긴 상태). 보이기·숨기기는 기존 코드가 보내는 메시지로 한다.
pub fn start_windows() -> ResultType<()> {
    let mut cur = COVER_THREAD.lock().unwrap();
    if let Some((tid, handle)) = cur.take() {
        unsafe { PostThreadMessageW(tid, WM_QUIT, 0, 0) };
        let _ = handle.join();
    }
    let (tx, rx) = mpsc::channel();
    let handle = std::thread::spawn(move || unsafe { run_cover_thread(tx) });
    match rx.recv_timeout(Duration::from_secs(3)) {
        Ok(Ok(tid)) => {
            *cur = Some((tid, handle));
            Ok(())
        }
        Ok(Err(e)) => bail!("Oryx privacy cover: {e}"),
        Err(_) => bail!("Oryx privacy cover: window thread did not start"),
    }
}

unsafe fn run_cover_thread(tx: mpsc::Sender<Result<u32, String>>) {
    let hinst = GetModuleHandleW(null_mut());
    let class = wide(PRIVACY_WINDOW_CLASS);
    let name = wide(PRIVACY_WINDOW_NAME);
    let mut wc: WNDCLASSEXW = zeroed();
    wc.cbSize = size_of::<WNDCLASSEXW>() as _;
    wc.style = CS_HREDRAW | CS_VREDRAW;
    wc.lpfnWndProc = Some(cover_proc);
    wc.hInstance = hinst;
    wc.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
    wc.hbrBackground = GetStockObject(BLACK_BRUSH as i32) as HBRUSH;
    wc.lpszClassName = class.as_ptr();
    // 두 번째부터는 이미 등록돼 있다는 오류가 나므로 결과는 보지 않는다.
    RegisterClassExW(&wc);

    let mut rects: Vec<RECT> = Vec::new();
    EnumDisplayMonitors(
        null_mut(),
        null_mut(),
        Some(monitor_proc),
        &mut rects as *mut Vec<RECT> as LPARAM,
    );
    if rects.is_empty() {
        let _ = tx.send(Err("no monitor".to_owned()));
        return;
    }
    let mut hwnds = Vec::new();
    for r in rects {
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class.as_ptr(),
            name.as_ptr(),
            WS_POPUP,
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            null_mut(),
            null_mut(),
            hinst,
            null_mut(),
        );
        if hwnd.is_null() {
            for h in hwnds {
                DestroyWindow(h);
            }
            let _ = tx.send(Err(format!(
                "CreateWindowExW failed ({})",
                std::io::Error::last_os_error()
            )));
            return;
        }
        if SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) == 0 {
            log::warn!(
                "Oryx privacy cover: SetWindowDisplayAffinity failed ({})",
                std::io::Error::last_os_error()
            );
        }
        hwnds.push(hwnd);
    }
    let _ = tx.send(Ok(GetCurrentThreadId()));
    let mut msg: MSG = zeroed();
    while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    for h in hwnds {
        DestroyWindow(h);
    }
}

unsafe extern "system" fn monitor_proc(
    hmon: HMONITOR,
    _hdc: HDC,
    _rect: *mut RECT,
    lparam: LPARAM,
) -> BOOL {
    let rects = &mut *(lparam as *mut Vec<RECT>);
    let mut info: MONITORINFO = zeroed();
    info.cbSize = size_of::<MONITORINFO>() as _;
    if GetMonitorInfoW(hmon, &mut info) != 0 {
        rects.push(info.rcMonitor);
    }
    TRUE
}

unsafe extern "system" fn cover_proc(hwnd: HWND, msg: UINT, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_SHOW_COVER => {
            SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            0
        }
        WM_HIDE_COVER => {
            ShowWindow(hwnd, SW_HIDE);
            0
        }
        WM_MOUSEACTIVATE => MA_NOACTIVATE as _,
        // 현장에서 Alt+F4 등으로 닫히지 않게 한다. 끄는 것은 원격 쪽이 프라이버시 모드를 끌 때뿐이다.
        WM_CLOSE => 0,
        WM_PAINT => {
            paint(hwnd);
            0
        }
        _ => DefWindowProcW(hwnd, msg, w, l),
    }
}

unsafe fn paint(hwnd: HWND) {
    let mut ps: PAINTSTRUCT = zeroed();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut rc: RECT = zeroed();
    GetClientRect(hwnd, &mut rc);
    FillRect(hdc, &rc, GetStockObject(BLACK_BRUSH as i32) as HBRUSH);
    SetBkMode(hdc, TRANSPARENT as _);
    let height = rc.bottom - rc.top;
    let title_h = (height / 12).max(32);
    let detail_h = (height / 40).max(16);
    let face = wide("Malgun Gothic");
    let font = |h: i32, weight: i32| {
        CreateFontW(
            -h,
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            DEFAULT_CHARSET as _,
            OUT_DEFAULT_PRECIS as _,
            CLIP_DEFAULT_PRECIS as _,
            CLEARTYPE_QUALITY as _,
            (DEFAULT_PITCH | FF_DONTCARE) as _,
            face.as_ptr(),
        )
    };
    let title_font = font(title_h, FW_BOLD);
    let detail_font = font(detail_h, FW_NORMAL);
    let mid = rc.top + height / 2;

    let old = SelectObject(hdc, title_font as _);
    SetTextColor(hdc, RGB(240, 240, 240));
    let title = wide(TITLE);
    let mut r1 = RECT {
        left: rc.left,
        top: mid - title_h * 2,
        right: rc.right,
        bottom: mid,
    };
    DrawTextW(
        hdc,
        title.as_ptr(),
        -1,
        &mut r1,
        DT_CENTER | DT_BOTTOM | DT_SINGLELINE,
    );

    SelectObject(hdc, detail_font as _);
    SetTextColor(hdc, RGB(170, 170, 170));
    let detail = wide(DETAIL);
    let mut r2 = RECT {
        left: rc.left + 32,
        top: mid + detail_h,
        right: rc.right - 32,
        bottom: mid + detail_h * 6,
    };
    DrawTextW(hdc, detail.as_ptr(), -1, &mut r2, DT_CENTER | DT_TOP | DT_WORDBREAK);

    SelectObject(hdc, old);
    DeleteObject(title_font as _);
    DeleteObject(detail_font as _);
    EndPaint(hwnd, &ps);
}
