"""Oryx Tunnel(터널 전용 앱) 아이콘 생성기. Oryx Remote 아이콘에서 오른쪽 아래 RM 표시만 TN으로 바꾼다.

실행: 저장소 루트에서 `python oryx/branding/make_android_tunnel_icons.py` (Pillow 필요)
"""

import os

from PIL import ImageDraw, ImageFont

import make_android_icons as base

RES = os.path.join(base.ROOT, "flutter", "android", "app", "src", "oryxTunnel", "res")
BADGE = (131, 160, 252, 251)
ORANGE = (217, 98, 12, 255)
WHITE = (255, 255, 255, 255)


def main():
    src = base.source()
    d = ImageDraw.Draw(src)
    d.rounded_rectangle(BADGE, radius=24, fill=WHITE, outline=ORANGE, width=11)
    font = ImageFont.truetype("arialbd.ttf", 58)
    center = ((BADGE[0] + BADGE[2]) / 2, (BADGE[1] + BADGE[3]) / 2)
    d.text(center, "TN", font=font, fill=ORANGE, anchor="mm")
    for name, k in base.DENSITY.items():
        out = os.path.join(RES, f"mipmap-{name}")
        os.makedirs(out, exist_ok=True)
        launcher = round(48 * k)
        base.on_shape(src, launcher, 0.82, False).save(os.path.join(out, "ic_launcher.png"))
        base.on_shape(src, launcher, 0.72, True).save(os.path.join(out, "ic_launcher_round.png"))
        base.foreground(src, round(108 * k)).save(os.path.join(out, "ic_launcher_foreground.png"))
        base.monochrome(src, round(108 * k)).save(os.path.join(out, "ic_launcher_monochrome.png"))
        base.ink(src, round(24 * k)).save(os.path.join(out, "ic_stat_logo.png"))


if __name__ == "__main__":
    main()
