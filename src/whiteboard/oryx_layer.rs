//! Oryx: 현장 화면 맨 위 투명 창에 제어 쪽이 그린 선과 빨간 원(포인트 강조)을 그린다.
//! 선은 [모두 지우기]나 접속이 끝날 때까지 남고, 빨간 원은 1초 동안 번지다 사라진다.

use super::{oryx_text::Texts, OryxDraw};
use std::time::{Duration, Instant};
use tiny_skia::{FillRule, LineCap, LineJoin, Paint, PathBuilder, PixmapMut, Stroke, Transform};

const DOT_DURATION: Duration = Duration::from_millis(1000);
const DOT_RADIUS: f32 = 70.0;
const LINE_WIDTH: f32 = 5.0;
/// 너무 많이 그려 화면 갱신이 느려지지 않게 하는 점 개수 상한.
const MAX_POINTS: usize = 100_000;
const RED: u32 = 0xFFE5_3935;

pub(super) fn is_draw_key(k: &str) -> bool {
    k.ends_with("-oryx-draw")
}

pub(super) struct OryxLayer {
    origin: (f32, f32),
    strokes: Vec<(u32, Vec<(f32, f32)>)>,
    dots: Vec<(f32, f32, Instant)>,
    points: usize,
    texts: Texts,
}

impl OryxLayer {
    /// `origin`: 투명 창의 왼쪽 위(여러 모니터를 합친 화면의 최소 좌표).
    pub(super) fn new(origin: (i32, i32)) -> Self {
        Self {
            origin: (origin.0 as f32, origin.1 as f32),
            strokes: Vec::new(),
            dots: Vec::new(),
            points: 0,
            texts: Texts::default(),
        }
    }

    fn local(&self, x: f32, y: f32) -> (f32, f32) {
        (x - self.origin.0, y - self.origin.1)
    }

    pub(super) fn apply(&mut self, op: OryxDraw) {
        match op {
            OryxDraw::Begin { x, y, argb } => {
                if self.points < MAX_POINTS {
                    let p = self.local(x, y);
                    self.strokes.push((argb, vec![p]));
                    self.points += 1;
                }
            }
            OryxDraw::To { x, y } => {
                if self.points >= MAX_POINTS {
                    return;
                }
                let p = self.local(x, y);
                match self.strokes.last_mut() {
                    Some((_, line)) => line.push(p),
                    // 시작 신호를 놓쳤으면(투명 창이 막 뜬 때) 빨간 선으로 새로 시작한다.
                    None => self.strokes.push((RED, vec![p])),
                }
                self.points += 1;
            }
            OryxDraw::Dot { x, y } => {
                let (x, y) = self.local(x, y);
                self.dots.push((x, y, Instant::now()));
            }
            OryxDraw::Text { id, x, y, size, argb, text } => {
                let at = self.local(x, y);
                self.texts.set(id, at, size, argb, &text);
            }
            OryxDraw::Undo => {
                if let Some((_, line)) = self.strokes.pop() {
                    self.points -= line.len();
                }
            }
            OryxDraw::ClearAll => self.clear(),
        }
    }

    pub(super) fn clear(&mut self) {
        self.strokes.clear();
        self.dots.clear();
        self.texts.clear();
        self.points = 0;
    }

    pub(super) fn draw(&mut self, pixmap: &mut PixmapMut) {
        let mut stroke = Stroke::default();
        stroke.width = LINE_WIDTH;
        stroke.line_cap = LineCap::Round;
        stroke.line_join = LineJoin::Round;
        for (argb, line) in &self.strokes {
            let Some(&(x0, y0)) = line.first() else {
                continue;
            };
            let mut pb = PathBuilder::new();
            pb.move_to(x0, y0);
            if line.len() == 1 {
                pb.line_to(x0 + 0.1, y0);
            }
            for &(x, y) in &line[1..] {
                pb.line_to(x, y);
            }
            if let Some(path) = pb.finish() {
                pixmap.stroke_path(&path, &paint(*argb, 1.0), &stroke, Transform::identity(), None);
            }
        }

        self.texts.draw(pixmap);

        self.dots.retain(|d| d.2.elapsed() < DOT_DURATION);
        let mut ring = Stroke::default();
        ring.width = 4.0;
        for &(x, y, start) in &self.dots {
            let t = start.elapsed().as_secs_f32() / DOT_DURATION.as_secs_f32();
            let radius = 8.0 + (DOT_RADIUS - 8.0) * t;
            let mut pb = PathBuilder::new();
            pb.push_circle(x, y, radius);
            if let Some(path) = pb.finish() {
                let fade = 1.0 - t;
                pixmap.fill_path(
                    &path,
                    &paint(RED, 0.35 * fade),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
                pixmap.stroke_path(&path, &paint(RED, fade), &ring, Transform::identity(), None);
            }
        }
    }
}

pub(super) fn paint(argb: u32, alpha: f32) -> Paint<'static> {
    let (r, g, b, a) = super::argb_to_rgba(argb);
    let mut paint = Paint::default();
    // 이 창의 버퍼는 실제로 BGRA 순서라 빨강·파랑을 바꿔 넣는다(windows.rs와 같음).
    paint.set_color_rgba8(b, g, r, (a as f32 * alpha.clamp(0.0, 1.0)) as u8);
    paint.anti_alias = true;
    paint
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn undo_removes_only_the_last_line_and_clear_removes_all() {
        let mut layer = OryxLayer::new((0, 0));
        layer.apply(OryxDraw::Begin { x: 1.0, y: 1.0, argb: RED });
        layer.apply(OryxDraw::To { x: 2.0, y: 2.0 });
        layer.apply(OryxDraw::Begin { x: 5.0, y: 5.0, argb: RED });
        layer.apply(OryxDraw::Undo);
        assert_eq!(layer.strokes.len(), 1);
        assert_eq!(layer.points, 2);
        layer.apply(OryxDraw::ClearAll);
        assert!(layer.strokes.is_empty());
    }
}
