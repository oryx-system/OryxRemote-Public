#!/bin/bash
# 패널에서 한 번에 설치한다. 이 파일과 oryxremote_*_arm64.deb를 같은 폴더에 두고 실행한다.
# 사용: sudo bash install.sh [oryxremote-setup 옵션]   예) sudo bash install.sh --auto-approve on
set -euo pipefail
cd "$(dirname "$0")"

if [ "$(id -u)" -ne 0 ]; then
    echo "관리자 권한이 필요합니다: sudo bash install.sh" >&2
    exit 1
fi
if [ "$(dpkg --print-architecture)" != arm64 ]; then
    echo "64비트 Raspberry Pi OS가 아닙니다($(dpkg --print-architecture))." >&2
    exit 1
fi
DEB=$(ls oryxremote_*_arm64.deb 2>/dev/null | sort -V | tail -n 1)
if [ -z "$DEB" ]; then
    echo "이 폴더에 oryxremote_*_arm64.deb가 없습니다." >&2
    exit 1
fi
apt-get update || echo "패키지 목록을 새로 받지 못했습니다. 이미 받은 목록으로 계속합니다."
apt-get install -y "./$DEB"
exec oryxremote-setup "$@"
