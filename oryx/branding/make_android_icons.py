"""Oryx Remote 안드로이드 앱 아이콘 생성기.

앱 아이콘은 Windows와 같은 `oryx_rm_exe.ico`(2026-11-18 사용자 제공)를 쓴다.
- ic_launcher / ic_launcher_round: 옛 런처용(흰 바탕 둥근 네모 / 흰 원 위에 아이콘)
- ic_launcher_foreground: 적응형 아이콘 앞면(108dp 중 가운데 58dp, 뒤는 흰색)
- ic_launcher_monochrome: 테마 아이콘(단색)용 실루엣
- ic_stat_logo: 알림 아이콘(투명 바탕 흰색 실루엣, 안드로이드 규칙)

실행: 저장소 루트에서 `python oryx/branding/make_android_icons.py` (Pillow 필요)
"""

import os

from PIL import Image, ImageDraw

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), "..", ".."))
RES = os.path.join(ROOT, "flutter", "android", "app", "src", "main", "res")
ICO = os.path.join(os.path.dirname(__file__), "oryx_rm_exe.ico")
DENSITY = {"mdpi": 1, "hdpi": 1.5, "xhdpi": 2, "xxhdpi": 3, "xxxhdpi": 4}


def source():
    im = Image.open(ICO)
    im.size = max(im.info["sizes"])
    return im.convert("RGBA")


def fit(src, box):
    return src.resize((box, box), Image.LANCZOS)


def on_shape(src, size, ratio, round_):
    img = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    d = ImageDraw.Draw(img)
    if round_:
        d.ellipse((0, 0, size - 1, size - 1), fill=(255, 255, 255, 255))
    else:
        d.rounded_rectangle((0, 0, size - 1, size - 1), radius=size // 6, fill=(255, 255, 255, 255))
    box = int(size * ratio)
    off = (size - box) // 2
    img.alpha_composite(fit(src, box), (off, off))
    return img


def foreground(src, size):
    img = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    # 런처가 원·둥근 네모로 잘라도 방패 끝이 테두리에 닿지 않게 안전 영역(66dp)보다 조금 작게 둔다.
    box = int(size * 58 / 108)
    off = (size - box) // 2
    img.alpha_composite(fit(src, box), (off, off))
    return img


def ink(src, size):
    """흰 바탕을 뺀 그림 부분만 흰색으로 남긴다(원본 ico는 흰 바탕이 꽉 차 있다)."""
    im = fit(src, size)
    gray = im.convert("L")
    alpha = im.getchannel("A")
    mask = Image.eval(gray, lambda v: 255 if v < 200 else 0)
    mask = Image.composite(mask, Image.new("L", im.size, 0), alpha.point(lambda a: 255 if a > 96 else 0))
    img = Image.new("RGBA", im.size, (255, 255, 255, 0))
    img.putalpha(mask)
    return img


def monochrome(src, size):
    img = Image.new("RGBA", (size, size), (0, 0, 0, 0))
    box = int(size * 66 / 108)
    off = (size - box) // 2
    img.alpha_composite(ink(src, box), (off, off))
    return img


def main():
    src = source()
    for name, k in DENSITY.items():
        d = os.path.join(RES, f"mipmap-{name}")
        launcher = round(48 * k)
        on_shape(src, launcher, 0.82, False).save(os.path.join(d, "ic_launcher.png"))
        on_shape(src, launcher, 0.72, True).save(os.path.join(d, "ic_launcher_round.png"))
        foreground(src, round(108 * k)).save(os.path.join(d, "ic_launcher_foreground.png"))
        monochrome(src, round(108 * k)).save(os.path.join(d, "ic_launcher_monochrome.png"))
        ink(src, round(24 * k)).save(os.path.join(d, "ic_stat_logo.png"))
        print("wrote", os.path.relpath(d, ROOT))


if __name__ == "__main__":
    main()
