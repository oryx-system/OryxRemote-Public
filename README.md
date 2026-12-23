# Oryx Remote

현장 PC 화면을 보며 지원하고, 그 PC에 연결된 PLC·HMI까지 이어 주는 Windows용 원격 지원 프로그램입니다. [RustDesk](https://github.com/rustdesk/rustdesk) 1.5.3을 고쳐 만들었습니다.

- 설치 파일: [Releases](https://github.com/oryx-system/OryxRemote-Public/releases)
- 소개: [oryxdatasafe.co.kr](https://oryxdatasafe.co.kr/#free-tools/oryx-remote)

## 회사 PC에 설치하기 전에

원격 접속 프로그램입니다. **전산 담당자의 승인을 받은 뒤 설치하세요.** 검토에 필요한 내용은 아래와 같습니다.

| 항목 | 내용 |
|---|---|
| 디지털 서명 | 없습니다. Windows가 "알 수 없는 게시자"로 표시할 수 있습니다. 릴리스에 적힌 SHA256으로 파일을 확인하세요. |
| 접속 조건 | 기본 설정에서는 일회용 접속 코드가 맞고, 현장 화면에서 허용을 눌러야 접속됩니다. '자동 승인'을 켜면 코드와 허용 없이 접속되므로 필요할 때만 켜세요. |
| 접속 서버 | `oryxdatasafe.synology.me` — TCP 21115~21117, UDP 21116 |
| 업데이트 | `oryxdatasafe.synology.me` TCP 21120에서 새 버전을 확인해 자동으로 설치합니다. 서명을 확인한 파일만 설치합니다. 설정에서 끌 수 있습니다. |
| 같은 네트워크 접속 | TCP 21118. 서버를 거치지 않고 IP로 접속합니다. |
| 설치 | Windows 서비스로 설치되어 PC를 켜면 함께 실행됩니다. |
| 가상 랜카드 | 장비 터널에서 스위치를 켜고 관리자 허용을 눌렀을 때만 Wintun 드라이버로 가상 랜카드를 만듭니다. 끄거나 연결을 끊으면 사라집니다. |

## 사용 방법

1. 현장 PC와 지원하는 PC에 설치합니다.
2. 현장 화면에 보이는 ID와 접속 코드를 지원하는 사람에게 알려 줍니다.
3. 지원하는 사람이 ID와 코드를 입력하면, 현장에서 **허용**을 누릅니다.
4. PLC·HMI에 연결할 때는 원격 화면의 터널 버튼을 누르고, 표시된 주소를 PLC·HMI 프로그램에 입력합니다.

## Android 터널 앱 (Oryx Remote Tunnel)

노트북이 없는 현장에서 휴대폰을 거쳐 PLC·HMI에 접속하게 해 주는 앱입니다. 이름이 `tunnel-v`로 시작하는 릴리스에 있습니다. Google Play에 등록되기 전까지 임시로 APK를 제공합니다.

- 설치와 사용 방법: [oryxdatasafe.co.kr](https://oryxdatasafe.co.kr/#free-tools/oryx-remote-tunnel)
- 개인정보처리방침: [oryxdatasafe.co.kr/oryx-tunnel/privacy](https://oryxdatasafe.co.kr/oryx-tunnel/privacy)
- 접속 서버: `oryxdatasafe.synology.me`. 자동 업데이트는 없습니다.

## 소스 코드와 라이선스

[GNU AGPL-3.0](LICENCE)으로 배포합니다. 이 저장소에는 릴리스한 버전의 소스가 들어 있고, 릴리스와 같은 이름의 태그가 그 버전의 소스입니다.

- RustDesk 원저작권: Copyright © Purslane Tech Pte. Ltd. and RustDesk contributors
- 고친 부분: Copyright © 2026 Oryx Datasafe
- RustDesk의 원래 안내문: [README-RustDesk.md](README-RustDesk.md)
- 가상 랜카드 드라이버(`wintun.dll`): Copyright © WireGuard LLC. 고치지 않은 공식 파일이며 [별도 사용 조건](oryx/wintun/LICENSE.txt)을 따릅니다.
- Windows 빌드 방법: [oryx/BUILD_WINDOWS.md](oryx/BUILD_WINDOWS.md)

`libs/hbb_common`은 서브모듈입니다. `git clone --recursive`로 받으세요.

Oryx Remote는 RustDesk와 별개이며, RustDesk 개발사가 보증하거나 지원하는 제품이 아닙니다. 이 프로그램에는 보증이 없습니다.
