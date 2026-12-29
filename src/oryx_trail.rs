//! Oryx: 레이저 포인터 '트레일'. 제어 쪽 마우스를 따라 현장 화면에 점과 꼬리를 그린다.
//! 꼬리는 끝으로 갈수록 옅고 가늘어지며, 시간이 지나면 이 PC의 시계로 스스로 사라진다.
//! 움직이는 부분만 덮는 작은 투명 창을 쓰고, 화면 캡처에서는 뺀다(Windows 10 2004 이상).
//! 제어 쪽은 자기 화면에 직접 그리므로 캡처에 들어가면 두 줄로 보인다.
//! 명령(OryxLaunch "draw:t..."): ton,argb,굵기,ms | t,x,y | th | toff

use hbb_common::log;
use std::{
    collections::VecDeque,
    mem::{size_of, zeroed},
    ptr::null_mut,
    sync::{
        mpsc::{self, Receiver, RecvTimeoutError, Sender},
        Mutex,
    },
    time::{Duration, Instant},
};
use winapi::{
    shared::{
        minwindef::{BOOL, FALSE, TRUE},
        windef::{HBITMAP, HDC, HGDIOBJ, HWND, POINT, SIZE},
    },
    um::{libloaderapi::*, wingdi::*, winuser::*},
};

const WDA_EXCLUDEFROMCAPTURE: u32 = 0x11;
const FRAME: Duration = Duration::from_millis(16);
const IDLE: Duration = Duration::from_millis(200);
/// 제어 쪽은 1초마다 위치를 다시 보낸다. 이보다 오래 소식이 없으면 끊긴 것으로 보고 모두 지운다.
const STALE: Duration = Duration::from_secs(3);
const MAX_POINTS: usize = 600;
/// 현장에서 마우스를 이만큼(픽셀) 움직이면 쓰는 중으로 보고, 멈춘 뒤 이 시간까지 포인터를 보여 준다.
const POINTER_MOVE: i32 = 8;
const POINTER_REST: Duration = Duration::from_secs(1);

static TRAILS: Mutex<Vec<(i32, Sender<Op>)>> = Mutex::new(Vec::new());

#[derive(Debug, Clone, Copy, PartialEq)]
enum Op {
    On { argb: u32, width: f32, ms: u64 },
    To { x: f32, y: f32 },
    Hide,
    Off,
}

fn parse(cmd: &str) -> Option<Op> {
    let parts: Vec<&str> = cmd.split(',').map(str::trim).collect();
    let num = |i: usize| parts[i].parse::<f32>().ok().filter(|v| v.is_finite());
    Some(match (parts[0], parts.len()) {
        ("on", 4) => Op::On {
            argb: parts[1].parse().ok()?,
            width: num(2)?.clamp(2.0, 40.0),
            ms: parts[3].parse::<u64>().ok()?.clamp(200, 5000),
        },
        ("", 3) => Op::To {
            x: num(1)?,
            y: num(2)?,
        },
        ("h", 1) => Op::Hide,
        ("off", 1) => Op::Off,
        _ => return None,
    })
}

pub fn handle(conn_id: i32, cmd: &str) {
    let Some(op) = parse(cmd) else {
        log::trace!("Oryx 트레일: 알 수 없는 명령 {cmd}");
        return;
    };
    if op == Op::Off {
        on_close(conn_id);
        return;
    }
    let mut trails = TRAILS.lock().unwrap();
    if let Some(i) = trails.iter().position(|t| t.0 == conn_id) {
        if trails[i].1.send(op).is_ok() {
            return;
        }
        trails.remove(i);
    }
    if matches!(op, Op::On { .. }) {
        let (tx, rx) = mpsc::channel();
        if tx.send(op).is_ok() {
            std::thread::spawn(move || run(rx));
            trails.push((conn_id, tx));
            log::info!("Oryx 트레일 시작(연결 {conn_id})");
        }
    }
}

/// 보내는 쪽이 없어지면 창 스레드가 창을 지우고 끝난다.
pub fn on_close(conn_id: i32) {
    TRAILS.lock().unwrap().retain(|t| t.0 != conn_id);
}

struct Point {
    x: f32,
    y: f32,
    at: Instant,
    /// 새 꼬리의 시작. 앞 점과 잇지 않는다.
    start: bool,
}

/// 그릴 꼬리의 마디. `s`는 세기로, 포인터 쪽이 1이고 꼬리 끝이 0이다.
#[derive(Clone, Copy)]
struct Node {
    x: f32,
    y: f32,
    s: f32,
}

struct Trail {
    argb: u32,
    width: f32,
    life: Duration,
    points: VecDeque<Point>,
    dot: Option<(f32, f32)>,
    start: bool,
    heard: Instant,
}

impl Trail {
    fn new(now: Instant) -> Self {
        Self {
            argb: 0xFFE5_3935,
            width: 10.0,
            life: Duration::from_millis(1000),
            points: VecDeque::new(),
            dot: None,
            start: true,
            heard: now,
        }
    }

    fn apply(&mut self, op: Op, now: Instant) {
        self.heard = now;
        match op {
            Op::On { argb, width, ms } => {
                self.argb = argb;
                self.width = width;
                self.life = Duration::from_millis(ms);
            }
            Op::To { x, y } => {
                if self.dot == Some((x, y)) {
                    return;
                }
                self.dot = Some((x, y));
                if self.points.len() >= MAX_POINTS {
                    self.points.pop_front();
                }
                self.points.push_back(Point {
                    x,
                    y,
                    at: now,
                    start: self.start,
                });
                self.start = false;
            }
            Op::Hide | Op::Off => {
                self.dot = None;
                self.start = true;
            }
        }
    }

    fn expire(&mut self, now: Instant) {
        if now.duration_since(self.heard) > STALE {
            self.points.clear();
            self.dot = None;
            self.start = true;
        }
        // 다음 점도 다 사라졌을 때만 버려야 꼬리 끝이 뚝 끊기지 않는다.
        while self.points.len() > 1 && self.strength(&self.points[1], now) <= 0.0 {
            self.points.pop_front();
        }
        if self.points.len() == 1 && self.strength(&self.points[0], now) <= 0.0 && self.dot.is_none()
        {
            self.points.clear();
        }
    }

    fn strength(&self, p: &Point, now: Instant) -> f32 {
        (1.0 - now.duration_since(p.at).as_secs_f32() / self.life.as_secs_f32()).clamp(0.0, 1.0)
    }

    fn fading(&self, now: Instant) -> bool {
        self.points.back().map_or(false, |p| self.strength(p, now) > 0.0)
    }

    /// 드문드문 온 점 사이를 부드러운 곡선(Catmull-Rom)으로 채운 선분들.
    fn segments(&self, now: Instant) -> Vec<(Node, Node)> {
        let pts = &self.points;
        let node = |i: usize| Node {
            x: pts[i].x,
            y: pts[i].y,
            s: self.strength(&pts[i], now),
        };
        let mut out = Vec::new();
        for i in 1..pts.len() {
            if pts[i].start {
                continue;
            }
            let (b, c) = (node(i - 1), node(i));
            let a = if pts[i - 1].start || i < 2 { b } else { node(i - 2) };
            let d = if i + 1 < pts.len() && !pts[i + 1].start {
                node(i + 1)
            } else {
                c
            };
            let len = (c.x - b.x).hypot(c.y - b.y);
            let steps = ((len / 8.0).ceil() as usize).clamp(1, 8);
            let mut prev = b;
            for k in 1..=steps {
                let t = k as f32 / steps as f32;
                let curve = |a: f32, b: f32, c: f32, d: f32| {
                    0.5 * (2.0 * b
                        + (c - a) * t
                        + (2.0 * a - 5.0 * b + 4.0 * c - d) * t * t
                        + (3.0 * b - a - 3.0 * c + d) * t * t * t)
                };
                let next = Node {
                    x: curve(a.x, b.x, c.x, d.x),
                    y: curve(a.y, b.y, c.y, d.y),
                    s: b.s + (c.s - b.s) * t,
                };
                out.push((prev, next));
                prev = next;
            }
        }
        out
    }

    /// 꼬리 반지름. 끝으로 갈수록 가늘어진다.
    fn radius(&self, s: f32) -> f32 {
        self.width * 0.5 * (0.2 + 0.8 * s)
    }
}

/// 화면 좌표 (left, top)에서 시작하는 w×h 조각. 픽셀은 알파를 미리 곱한 BGRA다.
struct Canvas<'a> {
    px: &'a mut [u32],
    stride: usize,
    left: i32,
    top: i32,
    w: i32,
    h: i32,
}

impl Canvas<'_> {
    /// 굵기와 투명도가 a에서 b로 변하는 선분. 겹치는 곳은 더 진한 쪽만 남겨 얼룩이 생기지 않는다.
    fn capsule(&mut self, argb: u32, a: (f32, f32, f32, f32), b: (f32, f32, f32, f32)) {
        let (ax, ay, ar, aa) = a;
        let (bx, by, br, ba) = b;
        let pad = ar.max(br) + 1.0;
        let x0 = ((ax.min(bx) - pad).floor() as i32 - self.left).max(0);
        let x1 = ((ax.max(bx) + pad).ceil() as i32 - self.left).min(self.w);
        let y0 = ((ay.min(by) - pad).floor() as i32 - self.top).max(0);
        let y1 = ((ay.max(by) + pad).ceil() as i32 - self.top).min(self.h);
        let (dx, dy) = (bx - ax, by - ay);
        let len2 = dx * dx + dy * dy;
        for y in y0..y1 {
            for x in x0..x1 {
                let px = (x + self.left) as f32 + 0.5 - ax;
                let py = (y + self.top) as f32 + 0.5 - ay;
                let t = if len2 > 0.0 {
                    ((px * dx + py * dy) / len2).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                let dist = (px - dx * t).hypot(py - dy * t);
                let cover = (ar + (br - ar) * t + 0.5 - dist).clamp(0.0, 1.0);
                let alpha = ((aa + (ba - aa) * t) * cover * 255.0) as u32;
                let i = y as usize * self.stride + x as usize;
                if alpha > self.px[i] >> 24 {
                    let mul = |shift: u32| (argb >> shift & 0xFF) * alpha / 255;
                    self.px[i] = alpha << 24 | mul(16) << 16 | mul(8) << 8 | mul(0);
                }
            }
        }
    }
}

/// 꼬리와 점을 모두 담는 화면 좌표 사각형(left, top, right, bottom).
fn bounds(
    trail: &Trail,
    segments: &[(Node, Node)],
    screen: (i32, i32, i32, i32),
) -> Option<(i32, i32, i32, i32)> {
    let pad = trail.width + 2.0;
    let mut r: Option<(f32, f32, f32, f32)> = None;
    let nodes = segments.iter().flat_map(|(a, b)| [(a.x, a.y), (b.x, b.y)]);
    for (x, y) in nodes.chain(trail.dot) {
        let (l, t, rt, b) = r.unwrap_or((x, y, x, y));
        r = Some((l.min(x), t.min(y), rt.max(x), b.max(y)));
    }
    let (l, t, rt, b) = r?;
    let r = (
        ((l - pad).floor() as i32).max(screen.0),
        ((t - pad).floor() as i32).max(screen.1),
        ((rt + pad).ceil() as i32).min(screen.2),
        ((b + pad).ceil() as i32).min(screen.3),
    );
    (r.0 < r.2 && r.1 < r.3).then_some(r)
}

fn paint(trail: &Trail, segments: &[(Node, Node)], canvas: &mut Canvas) {
    for (a, b) in segments {
        canvas.capsule(
            trail.argb,
            (a.x, a.y, trail.radius(a.s), a.s),
            (b.x, b.y, trail.radius(b.s), b.s),
        );
    }
    if let Some((x, y)) = trail.dot {
        let dot = (x, y, trail.width * 0.8, 1.0);
        canvas.capsule(trail.argb, dot, dot);
    }
}

fn run(rx: Receiver<Op>) {
    let Some(mut window) = (unsafe { Window::new() }) else {
        log::error!(
            "Oryx 트레일 창을 만들지 못했다: {}",
            std::io::Error::last_os_error()
        );
        return;
    };
    let mut pointer = unsafe { Pointer::new() };
    let mut trail = Trail::new(Instant::now());
    let mut drawn = Instant::now();
    let mut dirty = false;
    loop {
        let wait = if dirty || trail.fading(Instant::now()) {
            FRAME.saturating_sub(drawn.elapsed())
        } else {
            IDLE
        };
        match rx.recv_timeout(wait) {
            Ok(op) => {
                trail.apply(op, Instant::now());
                dirty = true;
                if drawn.elapsed() < FRAME {
                    continue;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        let now = Instant::now();
        trail.expire(now);
        unsafe {
            window.pump();
            window.draw(&trail, now);
            if let Some(pointer) = &mut pointer {
                pointer.update(trail.dot.is_some(), now);
            }
        }
        drawn = now;
        dirty = false;
    }
}

/// 제어 쪽이 가리키는 동안 현장의 마우스 포인터를 숨길지 정한다.
/// 가리키기가 끝나면 제어 쪽이 포인터를 그 자리로 옮기므로 꼬리가 남아 있어도 바로 보인다.
#[derive(Default)]
struct Rest {
    anchor: Option<(i32, i32)>,
    moved: Option<Instant>,
}

impl Rest {
    fn hides(&mut self, trail: bool, pos: (i32, i32), now: Instant) -> bool {
        if !trail {
            *self = Self::default();
            return false;
        }
        let (x, y) = *self.anchor.get_or_insert(pos);
        if (pos.0 - x).abs().max((pos.1 - y).abs()) > POINTER_MOVE {
            self.anchor = Some(pos);
            self.moved = Some(now);
        }
        self.moved.map_or(true, |t| now.duration_since(t) >= POINTER_REST)
    }
}

/// 돋보기 API로 포인터를 숨긴다. 커서 그림을 바꾸는 방식과 달리 이 프로세스가 죽으면 저절로 되돌아온다.
struct Pointer {
    show: unsafe extern "system" fn(BOOL) -> BOOL,
    uninit: unsafe extern "system" fn() -> BOOL,
    hidden: bool,
    rest: Rest,
}

impl Pointer {
    unsafe fn new() -> Option<Self> {
        let name: Vec<u16> = "Magnification.dll\0".encode_utf16().collect();
        let lib = LoadLibraryExW(name.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        if lib.is_null() {
            return None;
        }
        let init = GetProcAddress(lib, b"MagInitialize\0".as_ptr() as _);
        let uninit = GetProcAddress(lib, b"MagUninitialize\0".as_ptr() as _);
        let show = GetProcAddress(lib, b"MagShowSystemCursor\0".as_ptr() as _);
        if init.is_null() || uninit.is_null() || show.is_null() {
            return None;
        }
        let init: unsafe extern "system" fn() -> BOOL = std::mem::transmute(init);
        if init() == FALSE {
            log::warn!(
                "Oryx 트레일: 포인터를 숨길 수 없다: {}",
                std::io::Error::last_os_error()
            );
            return None;
        }
        Some(Self {
            show: std::mem::transmute(show),
            uninit: std::mem::transmute(uninit),
            hidden: false,
            rest: Rest::default(),
        })
    }

    unsafe fn update(&mut self, trail: bool, now: Instant) {
        let mut pos = POINT { x: 0, y: 0 };
        let known = GetCursorPos(&mut pos) != FALSE;
        let hide = self.rest.hides(trail && known, (pos.x, pos.y), now);
        if hide != self.hidden && (self.show)(!hide as BOOL) != FALSE {
            self.hidden = hide;
        }
    }
}

impl Drop for Pointer {
    fn drop(&mut self) {
        unsafe {
            if self.hidden {
                (self.show)(TRUE);
            }
            (self.uninit)();
        }
    }
}

/// 클릭이 통과하는 맨 위 투명 창과, 거기에 올릴 비트맵.
struct Window {
    hwnd: HWND,
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u32,
    size: (i32, i32),
    visible: bool,
}

impl Window {
    unsafe fn new() -> Option<Self> {
        let hinst = GetModuleHandleW(null_mut());
        let class: Vec<u16> = "OryxTrailWindow\0".encode_utf16().collect();
        let mut wc: WNDCLASSEXW = zeroed();
        wc.cbSize = size_of::<WNDCLASSEXW>() as _;
        wc.lpfnWndProc = Some(DefWindowProcW);
        wc.hInstance = hinst;
        wc.lpszClassName = class.as_ptr();
        // 두 번째부터는 이미 등록돼 있다는 오류가 나므로 결과는 보지 않는다.
        RegisterClassExW(&wc);
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class.as_ptr(),
            class.as_ptr(),
            WS_POPUP,
            0,
            0,
            0,
            0,
            null_mut(),
            null_mut(),
            hinst,
            null_mut(),
        );
        if hwnd.is_null() {
            return None;
        }
        if SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE) == 0 {
            log::warn!(
                "Oryx 트레일을 화면 캡처에서 빼지 못했다: {}",
                std::io::Error::last_os_error()
            );
        }
        let dc = CreateCompatibleDC(null_mut());
        if dc.is_null() {
            DestroyWindow(hwnd);
            return None;
        }
        Some(Self {
            hwnd,
            dc,
            bitmap: null_mut(),
            old: null_mut(),
            bits: null_mut(),
            size: (0, 0),
            visible: false,
        })
    }

    unsafe fn pump(&self) {
        let mut msg: MSG = zeroed();
        while PeekMessageW(&mut msg, self.hwnd, 0, 0, PM_REMOVE) != 0 {
            DispatchMessageW(&msg);
        }
    }

    unsafe fn free_bitmap(&mut self) {
        if !self.bitmap.is_null() {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bitmap as _);
            self.bitmap = null_mut();
            self.size = (0, 0);
        }
    }

    /// 비트맵은 모자랄 때만 키운다.
    unsafe fn reserve(&mut self, w: i32, h: i32) -> bool {
        if w <= self.size.0 && h <= self.size.1 {
            return true;
        }
        let (w, h) = (w.max(self.size.0), h.max(self.size.1));
        self.free_bitmap();
        let mut info: BITMAPINFO = zeroed();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as _;
        info.bmiHeader.biWidth = w;
        info.bmiHeader.biHeight = -h;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        info.bmiHeader.biCompression = BI_RGB;
        let mut bits = null_mut();
        let bitmap = CreateDIBSection(self.dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if bitmap.is_null() || bits.is_null() {
            return false;
        }
        self.old = SelectObject(self.dc, bitmap as _);
        self.bitmap = bitmap;
        self.bits = bits as _;
        self.size = (w, h);
        true
    }

    unsafe fn hide(&mut self) {
        if self.visible {
            ShowWindow(self.hwnd, SW_HIDE);
            self.visible = false;
        }
    }

    unsafe fn draw(&mut self, trail: &Trail, now: Instant) {
        let (x, y) = (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
        );
        let screen = (
            x,
            y,
            x + GetSystemMetrics(SM_CXVIRTUALSCREEN),
            y + GetSystemMetrics(SM_CYVIRTUALSCREEN),
        );
        let segments = trail.segments(now);
        let Some((left, top, right, bottom)) = bounds(trail, &segments, screen) else {
            self.hide();
            return;
        };
        let (w, h) = (right - left, bottom - top);
        if !self.reserve(w, h) {
            self.hide();
            return;
        }
        let stride = self.size.0 as usize;
        let px = std::slice::from_raw_parts_mut(self.bits, stride * self.size.1 as usize);
        for row in px.chunks_mut(stride).take(h as usize) {
            row[..w as usize].fill(0);
        }
        paint(
            trail,
            &segments,
            &mut Canvas {
                px,
                stride,
                left,
                top,
                w,
                h,
            },
        );
        let mut pos = POINT { x: left, y: top };
        let mut size = SIZE { cx: w, cy: h };
        let mut src = POINT { x: 0, y: 0 };
        let mut blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA,
        };
        UpdateLayeredWindow(
            self.hwnd,
            null_mut(),
            &mut pos,
            &mut size,
            self.dc,
            &mut src,
            0,
            &mut blend,
            ULW_ALPHA,
        );
        if !self.visible {
            SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
            self.visible = true;
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            self.free_bitmap();
            DeleteDC(self.dc);
            DestroyWindow(self.hwnd);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: u32 = 0xFFE5_3935;

    fn alphas(trail: &Trail, now: Instant, xs: &[i32]) -> Vec<u32> {
        let mut px = vec![0u32; 300 * 40];
        let mut canvas = Canvas {
            px: &mut px,
            stride: 300,
            left: 0,
            top: 0,
            w: 300,
            h: 40,
        };
        paint(trail, &trail.segments(now), &mut canvas);
        xs.iter().map(|&x| px[20 * 300 + x as usize] >> 24).collect()
    }

    #[test]
    fn commands_from_the_controller_parse() {
        let on = Op::On {
            argb: RED,
            width: 10.0,
            ms: 1000,
        };
        assert_eq!(parse(&format!("on,{RED},10,1000")), Some(on));
        assert_eq!(parse(",10,-20"), Some(Op::To { x: 10.0, y: -20.0 }));
        assert_eq!(parse("h"), Some(Op::Hide));
        assert_eq!(parse("off"), Some(Op::Off));
        assert_eq!(parse(",1"), None);
        assert_eq!(parse(",NaN,1"), None);
    }

    #[test]
    fn tail_fades_toward_its_end_and_only_the_dot_stays() {
        let t0 = Instant::now();
        let mut trail = Trail::new(t0);
        for i in 0..=20u64 {
            let x = 20.0 + i as f32 * 12.0;
            trail.apply(Op::To { x, y: 20.0 }, t0 + Duration::from_millis(i * 40));
        }
        let end = t0 + Duration::from_millis(800);
        let a = alphas(&trail, end, &[40, 100, 160, 220, 260]);
        assert!(a.windows(2).all(|w| w[0] < w[1]), "{a:?}");

        let later = end + Duration::from_millis(1100);
        trail.expire(later);
        let a = alphas(&trail, later, &[40, 100, 160, 220, 260]);
        assert_eq!(&a[..4], &[0, 0, 0, 0]);
        assert_eq!(a[4], 255);
    }

    #[test]
    fn nothing_stays_on_screen_when_the_controller_goes_silent() {
        let t0 = Instant::now();
        let mut trail = Trail::new(t0);
        trail.apply(Op::To { x: 20.0, y: 20.0 }, t0);
        let later = t0 + STALE + Duration::from_millis(1);
        trail.expire(later);
        assert!(bounds(&trail, &trail.segments(later), (0, 0, 300, 40)).is_none());
    }

    #[test]
    fn the_site_pointer_hides_unless_someone_there_moves_it() {
        let t0 = Instant::now();
        let at = |ms| t0 + Duration::from_millis(ms);
        let mut rest = Rest::default();
        assert!(!rest.hides(false, (10, 10), t0));
        assert!(rest.hides(true, (10, 10), at(100)));
        assert!(rest.hides(true, (13, 10), at(200)));
        assert!(!rest.hides(true, (60, 10), at(300)));
        assert!(!rest.hides(true, (60, 10), at(1200)));
        assert!(rest.hides(true, (60, 10), at(1300)));
        assert!(!rest.hides(true, (90, 10), at(1400)));
        assert!(!rest.hides(false, (90, 10), at(1500)));
        assert!(rest.hides(true, (90, 10), at(1600)));
    }
}
