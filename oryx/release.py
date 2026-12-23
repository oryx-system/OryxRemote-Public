#!/usr/bin/env python3
"""Oryx Remote 배포 스크립트 (지시서 4-13 자동 업데이트).

하는 일
  1. oryx/BUILD 빌드 번호를 1 올린다(--no-bump 이면 그대로).
  2. 앱을 빌드한다(build.py).
  3. 단일 설치 exe를 만든다(libs/portable/generate.py → rustdesk-portable-packer.exe).
  4. oryx/dist/OryxRemote-<버전>-<날짜>-<시간>.exe 로 복사하고 SHA-256을 계산한다.
  5. Oryx 개인키(%USERPROFILE%\\.oryx\\update_signing_key)로 서명한 oryx/dist/oryx-update.json 을 만든다.
  6. --upload 를 주면 NAS 공유 폴더(기본 \\\\192.168.0.55\\docker\\oryx-remote\\update)로 복사한다.
     설치 exe를 먼저, oryx-update.json을 마지막에 복사해서 PC들이 반쯤 올라간 파일을 받지 않게 한다.

사용
  python oryx/release.py --upload          # 보통 이렇게
  python oryx/release.py --no-build        # 이미 빌드한 결과로 설치 exe·서명만 다시
  python oryx/release.py --upload-only     # dist 결과를 NAS에 올리기만
  python oryx/release.py --android --upload  # 안드로이드: 빌드해 둔 APK들을 NAS에 올린다

안드로이드(--android)
  flutter build apk --release --split-per-abi 로 만든 app-<ABI>-release.apk 들을
  oryx/dist/android 로 옮기고 oryx-update-android.json 을 만든다. 앱은 versionCode가 커야 받으므로
  배포할 때마다 flutter/pubspec.yaml 의 version 뒤 +번호를 1 올리고 빌드한다.
  APK는 이전 버전과 같은 키로 서명되어 있어야 한다(앱이 서명이 다른 APK는 설치 화면을 띄우지 않는다).

필요: Python 패키지 pynacl, brotli  (python -m pip install --user pynacl brotli)
서명 대상 문자열은 src/oryx_update.rs 의 Manifest::signed_message 와 반드시 같아야 한다.
"""

import argparse
import base64
import datetime
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys

ROOT = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
BUILD_FILE = os.path.join(ROOT, "oryx", "BUILD")
DIST = os.path.join(ROOT, "oryx", "dist")
RELEASE_DIR = os.path.join(ROOT, "flutter", "build", "windows", "x64", "runner", "Release")
PACKER = os.path.join(ROOT, "target", "release", "rustdesk-portable-packer.exe")
KEY_FILE = os.path.join(os.environ.get("USERPROFILE", ""), ".oryx", "update_signing_key")
DEFAULT_NAS_DIR = r"\\192.168.0.55\docker\oryx-remote\update"
KEEP_OLD = 2  # NAS에 남겨 둘 이전 설치 exe 개수
APK_DIR = os.path.join(ROOT, "flutter", "build", "app", "outputs", "flutter-apk")
ANDROID_DIST = os.path.join(DIST, "android")
ANDROID_MANIFEST = "oryx-update-android.json"
AAPT_GLOB = r"C:\Android\sdk\build-tools\*\aapt.exe"


def run(cmd, cwd=ROOT, env=None):
    print(">", " ".join(cmd))
    subprocess.run(cmd, cwd=cwd, env=env, check=True)


def app_version():
    with open(os.path.join(ROOT, "Cargo.toml"), encoding="utf-8") as f:
        m = re.search(r'^version\s*=\s*"([^"]+)"', f.read(), re.M)
    return m.group(1) if m else "0.0.0"


def build_env():
    env = dict(os.environ)
    env.setdefault("VCPKG_ROOT", r"C:\vcpkg")
    env.setdefault("LIBCLANG_PATH", r"C:\Program Files\LLVM\bin")
    flutter_bin = r"C:\src\flutter\bin"
    if flutter_bin.lower() not in env.get("PATH", "").lower():
        env["PATH"] = flutter_bin + os.pathsep + env.get("PATH", "")
    return env


def sha256_of(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def sign_manifest(build, version, file, size, sha):
    try:
        import nacl.signing
    except ImportError:
        sys.exit("pynacl 이 필요합니다: python -m pip install --user pynacl")
    if not os.path.isfile(KEY_FILE):
        sys.exit(f"서명 개인키가 없습니다: {KEY_FILE}")
    sk = nacl.signing.SigningKey(base64.b64decode(open(KEY_FILE).read().strip()))
    msg = f"oryx-update\n{build}\n{version}\n{file}\n{size}\n{sha.lower()}".encode()
    sig = sk.sign(msg).signature
    return base64.b64encode(sig).decode()


def remove_printer_driver():
    """원격 인쇄는 쓰지 않는다. 예전 빌드가 남긴 프린터 드라이버를 빌드 결과 폴더에서 지운다."""
    shutil.rmtree(os.path.join(RELEASE_DIR, "drivers"), ignore_errors=True)
    dll = os.path.join(RELEASE_DIR, "printer_driver_adapter.dll")
    if os.path.isfile(dll):
        os.remove(dll)

def upload(nas_dir, exe_path, manifest_path):
    if not os.path.isdir(nas_dir):
        sys.exit(
            f"NAS 폴더에 접근할 수 없습니다: {nas_dir}\n"
            "파일 탐색기에서 이 주소를 열어 로그인한 뒤 다시 실행하거나, "
            "File Station으로 oryx/dist 의 두 파일을 올려 주세요(설치 exe 먼저, json 나중)."
        )
    print(f"NAS로 복사: {nas_dir}")
    shutil.copy2(exe_path, os.path.join(nas_dir, os.path.basename(exe_path)))
    shutil.copy2(manifest_path, os.path.join(nas_dir, "oryx-update.json"))
    # 오래된 설치 exe 정리
    # 예전 이름(OryxRemote-3-install.exe)과 새 이름(OryxRemote-0.1.3-20261117-1157.exe)을 모두 빌드 번호로 정렬한다.
    pat = re.compile(r"OryxRemote-(?:0\.1\.)?(\d+)(?:-\d{8}-\d{4})?(?:-install)?\.exe")
    olds = sorted(
        (f for f in os.listdir(nas_dir) if pat.fullmatch(f)),
        key=lambda f: int(pat.fullmatch(f).group(1)),
    )
    for f in olds[:-(KEEP_OLD + 1)]:
        print("이전 파일 삭제:", f)
        os.remove(os.path.join(nas_dir, f))


def apk_info(aapt, path):
    out = subprocess.run([aapt, "dump", "badging", path], capture_output=True, text=True,
                         encoding="utf-8", errors="replace", check=True).stdout
    pkg = re.search(r"^package: name='([^']+)' versionCode='(\d+)' versionName='([^']*)'", out, re.M)
    abi = re.search(r"^native-code: '([^']+)'", out, re.M)
    if not pkg or not abi:
        sys.exit(f"APK 정보를 읽지 못했습니다: {path}")
    return pkg.group(1), int(pkg.group(2)), pkg.group(3), abi.group(1)


def release_android(apk_dir, do_upload, nas_dir):
    """나눠 빌드한 APK들로 oryx-update-android.json 을 만든다(OryxApkUpdate.kt가 읽는다)."""
    import glob
    aapts = sorted(glob.glob(AAPT_GLOB))
    if not aapts:
        sys.exit(f"aapt 가 없습니다: {AAPT_GLOB}")
    apks = sorted(glob.glob(os.path.join(apk_dir, "app-*-release.apk")))
    if not apks:
        sys.exit(f"APK가 없습니다: {apk_dir}")
    os.makedirs(ANDROID_DIST, exist_ok=True)
    manifest_path = os.path.join(ANDROID_DIST, ANDROID_MANIFEST)
    old = {}
    if os.path.isfile(manifest_path):
        old = json.load(open(manifest_path, encoding="utf-8")).get("apks", {})
    entries, version = {}, ""
    for path in apks:
        pkg, code, name, abi = apk_info(aapts[-1], path)
        if abi in old and code <= old[abi]["build"]:
            sys.exit(f"{abi} versionCode {code} 가 이전 배포({old[abi]['build']})보다 크지 않습니다. "
                     "flutter/pubspec.yaml 의 +번호를 올려 다시 빌드하세요.")
        version = f"{name}+{code % 1000}"
        file = f"OryxRemote-android-{version}-{abi}.apk"
        dest = os.path.join(ANDROID_DIST, file)
        shutil.copy2(path, dest)
        entries[abi] = {"file": file, "size": os.path.getsize(dest), "sha256": sha256_of(dest),
                        "build": code}
        print(f"{abi}: {file} (versionCode {code}, {pkg})")
    manifest = {"version": version, "apks": entries}
    with open(manifest_path, "w", encoding="utf-8") as f:
        json.dump(manifest, f, ensure_ascii=False, indent=2)
    print(f"완료: {manifest_path}")
    if not do_upload:
        return
    if not os.path.isdir(nas_dir):
        sys.exit(f"NAS 폴더에 접근할 수 없습니다: {nas_dir}")
    print(f"NAS로 복사: {nas_dir}")
    for e in entries.values():
        shutil.copy2(os.path.join(ANDROID_DIST, e["file"]), os.path.join(nas_dir, e["file"]))
    shutil.copy2(manifest_path, os.path.join(nas_dir, ANDROID_MANIFEST))
    # ABI마다 이전 APK를 KEEP_OLD개만 남긴다.
    pat = re.compile(r"OryxRemote-android-.+\+(\d+)-(.+)\.apk")
    by_abi = {}
    for f in os.listdir(nas_dir):
        m = pat.fullmatch(f)
        if m:
            by_abi.setdefault(m.group(2), []).append((int(m.group(1)), f))
    for files in by_abi.values():
        for _, f in sorted(files)[:-(KEEP_OLD + 1)]:
            print("이전 파일 삭제:", f)
            os.remove(os.path.join(nas_dir, f))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--no-bump", action="store_true", help="빌드 번호를 올리지 않는다")
    ap.add_argument("--no-build", action="store_true", help="앱 빌드를 건너뛴다")
    ap.add_argument("--upload", action="store_true", help="끝나면 NAS로 복사한다")
    ap.add_argument("--upload-only", action="store_true", help="dist 결과를 NAS로 복사만 한다")
    ap.add_argument("--nas-dir", default=DEFAULT_NAS_DIR)
    ap.add_argument("--android", action="store_true", help="안드로이드 APK 배포(Windows 빌드는 하지 않음)")
    ap.add_argument("--apk-dir", default=APK_DIR, help="app-<ABI>-release.apk 들이 있는 폴더")
    a = ap.parse_args()

    if a.android:
        release_android(a.apk_dir, a.upload, a.nas_dir)
        return

    os.makedirs(DIST, exist_ok=True)
    manifest_path = os.path.join(DIST, "oryx-update.json")

    if a.upload_only:
        m = json.load(open(manifest_path, encoding="utf-8"))
        upload(a.nas_dir, os.path.join(DIST, m["file"]), manifest_path)
        return

    build = int(open(BUILD_FILE).read().strip())
    if not a.no_bump and not a.no_build:
        build += 1
        with open(BUILD_FILE, "w") as f:
            f.write(f"{build}\n")
        print(f"빌드 번호: {build}")

    env = build_env()
    if not a.no_build:
        run([sys.executable, "build.py", "--portable", "--flutter", "--skip-portable-pack",
             "--hwcodec", "--vram"], env=env)
        if not os.path.isfile(os.path.join(RELEASE_DIR, "OryxRemote.exe")):
            sys.exit("빌드 결과가 없습니다")

    remove_printer_driver()
    # 가상 랜카드(src/oryx_vlan_win.rs) 드라이버. 사용 조건은 같은 폴더의 LICENSE.txt에 있다.
    shutil.copy2(os.path.join(ROOT, "oryx", "wintun", "wintun.dll"), RELEASE_DIR)
    run([sys.executable, "generate.py", "-f", RELEASE_DIR, "-o", ".",
         "-e", os.path.join(RELEASE_DIR, "OryxRemote.exe")],
        cwd=os.path.join(ROOT, "libs", "portable"), env=env)

    version = f"0.1.{build}"  # 앱의 oryx::version()과 같아야 한다
    stamp = datetime.datetime.now().strftime("%Y%m%d-%H%M")  # 만든 날짜·시간
    file = f"OryxRemote-{version}-{stamp}.exe"
    exe_path = os.path.join(DIST, file)
    shutil.copy2(PACKER, exe_path)
    size = os.path.getsize(exe_path)
    sha = sha256_of(exe_path)
    manifest = {
        "build": build,
        "version": version,
        "file": file,
        "size": size,
        "sha256": sha,
        "sig": sign_manifest(build, version, file, size, sha),
    }
    with open(manifest_path, "w", encoding="utf-8") as f:
        json.dump(manifest, f, ensure_ascii=False, indent=2)
    print(f"완료: {exe_path} ({size / 1048576:.1f} MB)\n      {manifest_path}")

    if a.upload:
        upload(a.nas_dir, exe_path, manifest_path)


if __name__ == "__main__":
    main()
