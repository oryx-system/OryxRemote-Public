"""Oryx Remote 아이콘·로고 생성기.

- 앱 아이콘(실행 파일, 작업 표시줄, 바로가기, 설치 파일): Oryx DataSafe 로고 `datasafe_logo.ico` (2026-11-17 사용자 요청)
- 트레이 아이콘(백그라운드): 파란색 네모 안에 흰색 'R' (지시서 4-7). 폰트 없이 도형으로, 크기별로 따로 그린다.
- 화면 위쪽 로고: DataSafe 방패 + "Oryx Remote" + "by Oryx DataSafe"

실행: 저장소 루트에서 `python oryx/branding/make_icons.py` (Pillow 필요)
"""

import math
import os
import sys

from PIL import Image, ImageDraw, ImageFont

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))

BLUE = (30, 99, 214)  # #1E63D6
WHITE = (255, 255, 255)
TEXT_LIGHT = (31, 41, 55)  # 밝은 테마용 글자색
TEXT_DARK = (255, 255, 255)
SS = 8  # 슈퍼샘플링 배율


def r_shapes(w):
    """100x100 격자 기준 'R' 도형. w는 획 두께. (흰색 도형 목록, 구멍 도형 목록)을 돌려준다."""
    dx = -2  # 가로 가운데 맞춤
    top, bottom = 22, 78
    x0 = 30 + dx
    x1 = x0 + w
    bowl_bottom = 58
    cy = (top + bowl_bottom) / 2
    r_out = (bowl_bottom - top) / 2
    cx = 54 + dx
    white = [
        ("rect", (x0, top, x1, bottom)),
        ("rect", (x0, top, cx, bowl_bottom)),
        ("half", (cx, cy, r_out)),
        # 다리: 볼 아래에서 오른쪽 아래로
        ("poly", [(46 + dx, bowl_bottom - 4), (46 + dx + w * 1.25, bowl_bottom - 4),
                  (75 + dx, bottom), (75 + dx - w * 1.3, bottom)]),
    ]
    r_in = r_out - w
    hole = [
        ("rect", (x1, top + w, cx, bowl_bottom - w)),
        ("half", (cx, cy, r_in)),
    ]
    return white, hole


def half_disk_points(cx, cy, r, steps=48):
    # 오른쪽 반원 (-90° → +90°)
    return [(cx + r * math.cos(a), cy + r * math.sin(a))
            for a in (math.pi * (-0.5 + i / steps) for i in range(steps + 1))]


def draw_shapes(d, shapes, scale, fill):
    for kind, s in shapes:
        if kind == "rect":
            x0, y0, x1, y1 = (v * scale for v in s)
            d.rectangle((x0, y0, x1, y1), fill=fill)
        elif kind == "half":
            cx, cy, r = s
            pts = [(x * scale, y * scale) for x, y in half_disk_points(cx, cy, r)]
            d.polygon(pts, fill=fill)
        elif kind == "poly":
            d.polygon([(x * scale, y * scale) for x, y in s], fill=fill)


def render(size, tray=False):
    """size x size RGBA 아이콘 하나를 그린다."""
    big = size * SS
    img = Image.new("RGBA", (big, big), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    scale = big / 100
    if tray:
        # 트레이: 칸을 꽉 채우고 모서리는 조금만 둥글게
        radius = 12 * scale
        inset = 0
    else:
        radius = 20 * scale
        inset = 2 * scale if size >= 48 else 0
    d.rounded_rectangle((inset, inset, big - inset - 1, big - inset - 1), radius=radius, fill=BLUE)
    # 작은 크기일수록 획을 굵게
    w = 14 if size <= 20 else 13 if size <= 32 else 12
    white, hole = r_shapes(w)
    draw_shapes(d, white, scale, WHITE)
    draw_shapes(d, hole, scale, BLUE)
    return img.resize((size, size), Image.LANCZOS)


def save_ico(path, sizes, tray=False):
    images = [render(s, tray) for s in sizes]
    images[-1].save(path, format="ICO", sizes=[(s, s) for s in sizes], append_images=images[:-1])
    print("wrote", os.path.relpath(path, ROOT), sizes)


def save_png(path, size):
    render(size).save(path)
    print("wrote", os.path.relpath(path, ROOT), size)


def svg_text():
    """같은 도형의 SVG(Flutter 화면용). 구멍은 배경색으로 덮는다."""
    w = 12
    white, hole = r_shapes(w)

    def to_svg(shapes, fill):
        out = []
        for kind, s in shapes:
            if kind == "rect":
                x0, y0, x1, y1 = s
                out.append(f'<rect x="{x0}" y="{y0}" width="{x1 - x0}" height="{y1 - y0}" fill="{fill}"/>')
            else:
                pts = half_disk_points(*s) if kind == "half" else s
                p = " ".join(f"{x:.2f},{y:.2f}" for x, y in pts)
                out.append(f'<polygon points="{p}" fill="{fill}"/>')
        return "\n  ".join(out)

    blue = "#%02X%02X%02X" % BLUE
    return (
        '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">\n'
        f'  <rect x="2" y="2" width="96" height="96" rx="20" fill="{blue}"/>\n'
        f'  {to_svg(white, "#FFFFFF")}\n'
        f'  {to_svg(hole, blue)}\n'
        '</svg>\n'
    )


def save_logo(path, text_color, height=120):
    """화면 상단 로고(아이콘 + 'Oryx Remote'). 최대 300x60으로 표시되므로 2배 크기로 만든다."""
    width = height * 5
    img = Image.new("RGBA", (width, height), (0, 0, 0, 0))
    img.alpha_composite(datasafe(height), (0, 0))
    fonts = os.path.join(os.environ.get("WINDIR", r"C:\Windows"), "Fonts")
    title_font = ImageFont.truetype(os.path.join(fonts, "segoeuib.ttf"), int(height * 0.42))
    sub_font = ImageFont.truetype(os.path.join(fonts, "segoeui.ttf"), int(height * 0.22))
    d = ImageDraw.Draw(img)
    x = height + int(height * 0.12)
    t_box = d.textbbox((0, 0), "Oryx Remote", font=title_font)
    s_box = d.textbbox((0, 0), "by Oryx DataSafe", font=sub_font)
    t_h = t_box[3] - t_box[1]
    s_h = s_box[3] - s_box[1]
    gap = int(height * 0.08)
    top = (height - (t_h + gap + s_h)) // 2
    d.text((x, top - t_box[1]), "Oryx Remote", font=title_font, fill=text_color)
    sub_color = (30, 99, 214) if text_color != TEXT_DARK else (147, 187, 245)
    d.text((x + 2, top + t_h + gap - s_box[1]), "by Oryx DataSafe", font=sub_font, fill=sub_color)
    right = x + max(t_box[2] - t_box[0], s_box[2] - s_box[0]) + 6
    img.crop((0, 0, right, height)).save(path)
    print("wrote", os.path.relpath(path, ROOT))


DATASAFE_ICO = os.path.join(os.path.dirname(__file__), "datasafe_logo.ico")


def datasafe(size):
    """DataSafe 로고를 size x size RGBA로 돌려준다(ico의 가장 큰 그림을 줄인다)."""
    im = Image.open(DATASAFE_ICO)
    im.size = max(im.info["sizes"])
    return im.convert("RGBA").resize((size, size), Image.LANCZOS)


def main():
    p = lambda *a: os.path.join(ROOT, *a)
    # 앱 아이콘(2026-11-18 사용자 제공): 실행 파일은 oryx_rm_exe.ico, 창·작업 표시줄은 oryx_rm_taskbar.ico.
    import shutil
    here = os.path.dirname(__file__)
    for target in (p("res", "icon.ico"),
                   p("flutter", "windows", "runner", "resources", "app_icon.ico"),
                   p("flutter", "assets", "icon.ico")):
        shutil.copyfile(os.path.join(here, "oryx_rm_exe.ico"), target)
        print("copied", os.path.relpath(target, ROOT))
    shutil.copyfile(os.path.join(here, "oryx_rm_taskbar.ico"),
                    p("flutter", "windows", "runner", "resources", "taskbar_icon.ico"))
    # 트레이 아이콘(2026-11-18 사용자 제공): 초록 RM
    shutil.copyfile(os.path.join(here, "oryx_rm_tray.ico"), p("res", "tray-icon.ico"))
    for target, size in ((p("res", "icon.png"), 512), (p("flutter", "assets", "icon.png"), 256),
                         (p("res", "128x128.png"), 128), (p("res", "64x64.png"), 64),
                         (p("res", "32x32.png"), 32), (p("res", "128x128@2x.png"), 256)):
        datasafe(size).save(target)
        print("wrote", os.path.relpath(target, ROOT), size)
    svg = svg_text()
    for target in (p("flutter", "assets", "icon.svg"), p("oryx", "branding", "icon.svg")):
        with open(target, "w", encoding="utf-8") as f:
            f.write(svg)
        print("wrote", os.path.relpath(target, ROOT))
    save_logo(p("flutter", "assets", "logo_light.png"), TEXT_LIGHT)
    save_logo(p("flutter", "assets", "logo_dark.png"), TEXT_DARK)
    # 미리보기(문서 확인용)
    preview = Image.new("RGBA", (16 + 24 + 32 + 48 + 128 + 60, 128), (240, 240, 240, 255))
    x = 0
    for s in (16, 24, 32, 48):
        preview.alpha_composite(render(s, tray=s <= 24), (x, 128 - s))
        x += s + 10
    preview.alpha_composite(render(128), (x, 0))
    preview.save(p("oryx", "branding", "preview.png"))
    print("wrote oryx/branding/preview.png")


if __name__ == "__main__":
    sys.exit(main())
