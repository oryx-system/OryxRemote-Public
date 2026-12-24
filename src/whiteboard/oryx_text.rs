//! Oryx: 제어 쪽이 넣은 글자. 어떤 화면 위에서도 읽히게 굵은 글씨에 테두리를 두른다.
//! 제어 쪽은 같은 글꼴(맑은 고딕 굵게)로 상자 크기를 재므로 글꼴 순서를 바꾸면 그쪽도 고쳐야 한다
//! (flutter/lib/desktop/widgets/oryx_text_view.dart).

use super::{oryx_layer::paint, win_linux::PathBuilderWrapper};
use hbb_common::log;
use tiny_skia::{FillRule, LineJoin, Path, PathBuilder, PixmapMut, Stroke, Transform};
use ttf_parser::Face;

const FONTS: [&str; 4] = ["malgunbd.ttf", "malgun.ttf", "seguisym.ttf", "arialbd.ttf"];
const MIN_SIZE: f32 = 8.0;
const MAX_SIZE: f32 = 1000.0;
/// 너무 많이 넣어 화면 갱신이 느려지지 않게 하는 개수 상한.
const MAX_TEXTS: usize = 200;

struct Text {
    id: u32,
    argb: u32,
    size: f32,
    path: Path,
}

#[derive(Default)]
pub(super) struct Texts {
    items: Vec<Text>,
    faces: Option<Vec<Face<'static>>>,
}

impl Texts {
    pub(super) fn set(&mut self, id: u32, at: (f32, f32), size: f32, argb: u32, text: &str) {
        let size = size.clamp(MIN_SIZE, MAX_SIZE);
        let faces = self.faces.get_or_insert_with(load_faces);
        let index = self.items.iter().position(|t| t.id == id);
        let Some(path) = outline(faces, text, at, size) else {
            if let Some(i) = index {
                self.items.remove(i);
            }
            return;
        };
        let item = Text { id, argb, size, path };
        match index {
            Some(i) => self.items[i] = item,
            None if self.items.len() < MAX_TEXTS => self.items.push(item),
            None => {}
        }
    }

    pub(super) fn clear(&mut self) {
        self.items.clear();
    }

    pub(super) fn draw(&self, pixmap: &mut PixmapMut) {
        for t in &self.items {
            let mut stroke = Stroke::default();
            stroke.width = (t.size * 0.12).max(2.0);
            stroke.line_join = LineJoin::Round;
            let edge = paint(edge_color(t.argb), 1.0);
            pixmap.stroke_path(&t.path, &edge, &stroke, Transform::identity(), None);
            pixmap.fill_path(
                &t.path,
                &paint(t.argb, 1.0),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }
}

/// 노랑처럼 밝은 글자는 검은 테두리, 나머지는 흰 테두리.
fn edge_color(argb: u32) -> u32 {
    let (r, g, b, _) = super::argb_to_rgba(argb);
    let luma = (r as u32 * 299 + g as u32 * 587 + b as u32 * 114) / 1000;
    if luma > 150 {
        0xFF00_0000
    } else {
        0xFFFF_FFFF
    }
}

fn load_faces() -> Vec<Face<'static>> {
    let dir = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".to_owned());
    let mut faces = Vec::new();
    for name in FONTS {
        let Ok(data) = std::fs::read(format!("{dir}\\Fonts\\{name}")) else {
            continue;
        };
        // 투명 창 프로세스가 끝날 때까지 쓰고, 그 프로세스에서 한 번만 읽는다.
        match Face::parse(Box::leak(data.into_boxed_slice()), 0) {
            Ok(face) => faces.push(face),
            Err(err) => log::error!("Oryx 글자: 글꼴 {name}을 읽지 못함: {err}"),
        }
    }
    if faces.is_empty() {
        log::error!("Oryx 글자: 쓸 수 있는 글꼴이 없음");
    }
    faces
}

fn outline(faces: &[Face<'static>], text: &str, at: (f32, f32), size: f32) -> Option<Path> {
    let main = faces.first()?;
    let baseline = at.1 + main.ascender() as f32 * size / main.units_per_em() as f32;
    let mut x = at.0;
    let mut path_builder = PathBuilder::new();
    for ch in text.chars() {
        let face = faces.iter().find(|f| f.glyph_index(ch).is_some()).unwrap_or(main);
        let glyph = face.glyph_index(ch).unwrap_or_default();
        let scale = size / face.units_per_em() as f32;
        let mut builder = PathBuilderWrapper {
            path_builder: &mut path_builder,
            transform: Transform::from_translate(x, baseline).pre_scale(scale, -scale),
        };
        face.outline_glyph(glyph, &mut builder);
        x += face.glyph_hor_advance(glyph).unwrap_or_default() as f32 * scale;
    }
    path_builder.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_text_is_placed_enlarged_and_removed() {
        let mut texts = Texts::default();
        texts.set(1, (100.0, 50.0), 40.0, 0xFFE5_3935, "밸브");
        let small = texts.items[0].path.bounds();
        assert!(small.left() >= 100.0 && small.top() >= 50.0);

        texts.set(1, (100.0, 50.0), 80.0, 0xFFE5_3935, "밸브");
        assert_eq!(texts.items.len(), 1);
        let ratio = texts.items[0].path.bounds().width() / small.width();
        assert!((ratio - 2.0).abs() < 0.01);

        texts.set(1, (0.0, 0.0), 0.0, 0, "");
        assert!(texts.items.is_empty());
    }
}
