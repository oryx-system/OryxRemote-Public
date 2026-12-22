#!/bin/bash
# Flutter 리눅스 번들로 Oryx Remote .deb를 만든다.
# 사용: oryx/linux/build_deb.sh <bundle 폴더> <결과 폴더> [arm64|amd64]
#
# build.py의 deb는 이름이 rustdesk라서 쓰지 않는다. 앱은 서비스·프로세스·설정 폴더를
# 앱 이름의 소문자(oryxremote)로 찾으므로(src/platform/linux.rs) 실행 파일과 서비스 이름이 같아야 한다.
set -euo pipefail

BUNDLE=$(realpath "$1")
OUT=$(realpath -m "$2")
ARCH=${3:-arm64}
HERE=$(cd "$(dirname "$0")" && pwd)
ROOT=$(cd "$HERE/../.." && pwd)
VERSION="0.1.$(tr -d '[:space:]' < "$ROOT/oryx/BUILD")"
APP=oryxremote

PKG=$(mktemp -d)
trap 'rm -rf "$PKG"' EXIT
chmod 755 "$PKG"

install -d "$PKG/usr/share/$APP/files" "$PKG/usr/bin" "$PKG/usr/lib/systemd/system" \
    "$PKG/usr/share/applications" "$PKG/usr/share/icons/hicolor/256x256/apps" "$PKG/DEBIAN"
cp -r "$BUNDLE/." "$PKG/usr/share/$APP/"
mv "$PKG/usr/share/$APP/rustdesk" "$PKG/usr/share/$APP/$APP"
# 관리자 권한 확인 창에 쓰는 도우미(build.py와 같음)
printf '#!/bin/sh\n' > "$PKG/usr/share/$APP/files/polkit"
chmod 755 "$PKG/usr/share/$APP/files/polkit"
ln -s "/usr/share/$APP/$APP" "$PKG/usr/bin/$APP"
install -m 755 "$HERE/oryxremote-setup" "$PKG/usr/bin/oryxremote-setup"
install -m 644 "$HERE/oryxremote.service" "$PKG/usr/lib/systemd/system/$APP.service"
install -m 644 "$ROOT/res/128x128@2x.png" "$PKG/usr/share/icons/hicolor/256x256/apps/$APP.png"

cat > "$PKG/usr/share/applications/$APP.desktop" <<DESKTOP
[Desktop Entry]
Name=Oryx Remote
Comment=Remote Desktop
Exec=$APP %u
Icon=$APP
Terminal=false
Type=Application
StartupNotify=true
Categories=Network;RemoteAccess;
MimeType=x-scheme-handler/$APP;
DESKTOP

cat > "$PKG/DEBIAN/control" <<CONTROL
Package: $APP
Section: net
Priority: optional
Version: $VERSION
Architecture: $ARCH
Maintainer: Oryx DataSafe
Installed-Size: $(du -sk "$PKG/usr" | cut -f1)
Depends: libgtk-3-0t64 | libgtk-3-0, libxcb-randr0, libxdo3 | libxdo4, libxfixes3, libxcb-shape0, libxcb-xfixes0, libasound2t64 | libasound2, libsystemd0, curl, libva2, libva-drm2, libva-x11-2, libgstreamer-plugins-base1.0-0, gstreamer1.0-pipewire, procps, sudo
Recommends: libayatana-appindicator3-1, fonts-nanum
Description: Oryx Remote
 Remote control and equipment tunnel.
CONTROL

cat > "$PKG/DEBIAN/postinst" <<'POSTINST'
#!/bin/sh
set -e
if [ "$1" = configure ] && [ -d /run/systemd/system ]; then
    systemctl daemon-reload
    systemctl enable oryxremote
    systemctl restart oryxremote
fi
POSTINST

cat > "$PKG/DEBIAN/prerm" <<'PRERM'
#!/bin/sh
set -e
if [ -d /run/systemd/system ]; then
    systemctl stop oryxremote || true
    if [ "$1" = remove ]; then
        systemctl disable oryxremote || true
    fi
fi
PRERM

cat > "$PKG/DEBIAN/postrm" <<'POSTRM'
#!/bin/sh
set -e
if [ "$1" = purge ]; then
    rm -rf /root/.config/oryxremote
fi
if [ -d /run/systemd/system ]; then
    systemctl daemon-reload || true
fi
POSTRM
chmod 755 "$PKG/DEBIAN/postinst" "$PKG/DEBIAN/prerm" "$PKG/DEBIAN/postrm"

(cd "$PKG" && find usr -type f -print0 | sort -z | xargs -0 md5sum > DEBIAN/md5sums)

mkdir -p "$OUT"
dpkg-deb --root-owner-group -b "$PKG" "$OUT/${APP}_${VERSION}_${ARCH}.deb"
