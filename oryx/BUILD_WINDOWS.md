# Oryx Remote — Windows 빌드 환경

RustDesk `1.5.3` 태그에서 만든 `oryx` 브랜치를 기준으로 합니다. 도구 버전은 upstream CI(`.github/workflows/flutter-build.yml`, `bridge.yml`)에 맞춥니다. upstream을 새 태그로 올릴 때는 이 버전들을 다시 확인하세요.

## 도구 버전

| 도구 | 버전 | 위치 |
|---|---|---|
| Visual Studio Build Tools 2022 | MSVC 14.44, Windows SDK 10.0.26100 | 기본 위치 |
| Rust | 1.75 (프로젝트 폴더에 `rustup override` 설정됨) | `~/.rustup` |
| LLVM | 15.0.6 (`winget install LLVM.LLVM --version 15.0.6`) | `C:\Program Files\LLVM` |
| Flutter | 3.24.5 + RustDesk 전용 엔진 + 드롭다운 패치 | `C:\src\flutter` |
| vcpkg | 커밋 `9e593bb18ea69cc5095e012465dcd675a822ed0d`, triplet `x64-windows-static` | `C:\vcpkg` |
| flutter_rust_bridge_codegen | 1.80.1 (`--features uuid`) | `~/.cargo/bin` |
| cargo-expand | 1.0.95 | `~/.cargo/bin` |

Windows **개발자 모드**가 켜져 있어야 합니다. Flutter가 플러그인 심볼릭 링크를 만들 때 필요합니다.

## 처음 한 번만 하는 설정

1. **Flutter 엔진 교체:** `flutter precache --windows`를 실행한 뒤 `https://github.com/rustdesk/engine/releases/download/main/windows-x64-release.zip`의 내용을 `C:\src\flutter\bin\cache\artifacts\engine\windows-x64-release\`에 덮어씁니다.
2. **Flutter 패치:** `C:\src\flutter`에서 `git apply <repo>/.github/patches/flutter_3.24.4_dropdown_menu_enableFilter.diff`를 실행합니다.
3. **vcpkg 라이브러리:** 저장소 루트에서 실행합니다. 처음에는 약 30분 걸립니다.
   ```
   C:\vcpkg\vcpkg install --triplet x64-windows-static --x-install-root=C:\vcpkg\installed
   ```
   이때 `VCPKG_DEFAULT_HOST_TRIPLET=x64-windows-static`를 설정해 둡니다.

## 브리지 코드 생성

`src/flutter_ffi.rs`를 바꿨을 때만 다시 생성합니다. 생성된 파일은 git에서 무시됩니다.

```
cd flutter && flutter pub get && cd ..
flutter_rust_bridge_codegen --rust-input ./src/flutter_ffi.rs --dart-output ./flutter/lib/generated_bridge.dart --c-output ./flutter/macos/Runner/bridge_generated.h
```

## 빌드

환경 변수를 설정합니다. 예시는 PowerShell 기준입니다.

```
$env:VCPKG_ROOT = "C:\vcpkg"
$env:LIBCLANG_PATH = "C:\Program Files\LLVM\bin"
$env:Path = "C:\src\flutter\bin;" + $env:Path
python build.py --portable --flutter --skip-portable-pack --hwcodec --vram
```

결과물은 `flutter\build\windows\x64\runner\Release\`에 생깁니다. 실행 파일은 `rustdesk.exe`이고, 핵심 라이브러리 `librustdesk.dll`은 약 41MB입니다.

## 서버 주소·공개키 넣기

[`src/oryx.rs`](../src/oryx.rs)의 `RENDEZVOUS_SERVER`, `RS_PUB_KEY`, `RELAY_SERVER`에 값을 넣습니다. 소스를 고치지 않고 빌드할 때 환경 변수 `ORYX_RENDEZVOUS_SERVER`, `ORYX_RS_PUB_KEY`, `ORYX_RELAY_SERVER`로 넣을 수도 있으며, 이때는 환경 변수 값이 우선합니다.

- 공개키는 NAS hbbs 데이터 폴더의 `id_ed25519.pub` 내용입니다. 공개키라서 소스에 넣어도 됩니다.
- 이 값들은 덮어쓰기 설정으로 들어가서, 고객사에서 설정 화면으로 바꿀 수 없습니다.
- 값이 비어 있으면 개발 빌드로 취급합니다. 이때는 RustDesk 공용 서버를 쓰고, 로그에 경고를 남깁니다.

## 브랜딩

| 항목 | 값 | 위치 |
|---|---|---|
| 내부 이름 | `OryxRemote`: 서비스 이름, 설치 폴더, 설정 폴더(`%APPDATA%\OryxRemote`), 설치된 exe | `src/oryx.rs` `APP_NAME` |
| 표시 이름 | `Oryx Remote`: 번역 문구 안의 "RustDesk"를 이 이름으로 바꿈 | `src/oryx.rs` `DISPLAY_NAME`, `src/lang.rs` |
| 빌드 exe | `OryxRemote.exe` | `flutter/windows/CMakeLists.txt` `BINARY_NAME` |
| 파일 속성 | Oryx Datasafe / Oryx Remote | `flutter/windows/runner/Runner.rc` |
| 강조 색 | `#1E63D6` | `flutter/lib/common.dart` `MyTheme` |
| 아이콘·로고 | 파란 네모 안의 흰색 R | `python oryx/branding/make_icons.py`로 다시 생성 (Pillow 필요) |

내부 이름에 띄어쓰기를 넣으면 안 됩니다. 서비스를 다루는 명령(`sc start {이름}`)이 이름을 따옴표로 감싸지 않기 때문입니다.

기본값도 바꿨습니다. LAN 직접 IP 접속(`direct-server`)은 켜짐, 언어는 한국어가 기본이며, 둘 다 사용자가 바꿀 수 있습니다.

## 확인 기록

- 2026-11-16: 브랜딩을 적용한 빌드로 `OryxRemote.exe`가 실행되는 것을 확인했습니다. 설정은 `%APPDATA%\OryxRemote\config\OryxRemote*.toml`에 저장되고, LAN 직접 접속 포트 21118이 열립니다. 서버 값이 아직 비어 있어서 `rs-ny.rustdesk.com`에 연결합니다. exe 이름을 바꾼 뒤에는 `flutter\build\windows`를 한 번 지워야 합니다. 지우지 않으면 CMake 캐시에 남은 옛 이름 `rustdesk` 때문에 빌드가 실패합니다.
- 2026-11-16: 원본 1.5.3 빌드에 성공했습니다. 16코어 PC에서 처음 빌드할 때 cargo는 11분, Flutter는 3분 걸렸습니다. `rustdesk.exe`를 실행하면 창이 정상적으로 뜨고, 메모리는 약 176MB를 씁니다.
