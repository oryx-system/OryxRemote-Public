# Oryx Remote 서버 — Synology NAS 설정 순서

지시서 3절과 5절 1단계에 해당합니다. 서버 프로그램을 따로 개발하지 않고, RustDesk가 공개한 서버(hbbs/hbbr)를 NAS의 Docker에 설치합니다.

## 준비물

- Container Manager를 설치할 수 있는 Synology NAS (DSM 7.2 이상)
- 사무실 공유기 관리자 권한(포트포워딩)
- Synology DDNS 주소. 예: `oryx-remote.synology.me`

## 1. 폴더 만들기

File Station에서 `docker/oryx-remote` 폴더를 만듭니다. 그 안에 `data` 폴더를 하나 더 만듭니다. **`data` 폴더를 빠뜨리면** 컨테이너가 "Bind mount failed … does not exist" 오류로 시작하지 않습니다. Container Manager는 이 폴더를 자동으로 만들지 않습니다.

## 2. 컨테이너 실행

1. **Container Manager → 프로젝트 → 생성**을 누릅니다.
2. 이름에 `oryx-remote`를 넣고, 경로는 1단계에서 만든 `docker/oryx-remote`를 고릅니다.
3. 소스는 **docker-compose.yml 만들기**를 고르고, 이 폴더의 [`docker-compose.yml`](docker-compose.yml) 내용을 그대로 붙여 넣습니다.
4. 마침을 누르면 `oryx-hbbs`, `oryx-hbbr` 두 컨테이너가 실행됩니다.

## 3. 공개키 확인

`docker/oryx-remote/data/id_ed25519.pub` 파일을 열어서 한 줄짜리 내용을 복사합니다. 이것이 빌드에 넣을 **공개키**입니다.

옆에 있는 `id_ed25519`는 **개인키**입니다. 외부로 보내거나 지우지 마세요. 지우면 공개키가 바뀌어서, 이미 배포한 Oryx Remote가 모두 접속하지 못하게 됩니다. NAS 백업 대상에도 넣어 두세요.

## 4. 방화벽과 포트포워딩

**DSM 방화벽**을 쓰고 있다면 아래 포트를 허용합니다. **공유기**에서는 같은 포트를 NAS 내부 IP로 포트포워딩합니다.

| 포트 | 프로토콜 | 용도 |
|---|---|---|
| 21115 | TCP | NAT 종류 확인 |
| 21116 | TCP, **UDP** | ID 등록·연결 시작 (UDP도 꼭 열어야 함) |
| 21117 | TCP | 중계 (양쪽이 핫스팟이라 직접 연결이 안 될 때) |
| 21118, 21119 | TCP | 웹소켓 (선택, 지금은 쓰지 않음) |

## 5. DDNS

DSM에서 **제어판 → 외부 액세스 → DDNS**로 들어가 Synology DDNS 주소를 만듭니다. 이미 쓰는 주소가 있으면 그대로 써도 됩니다.

## 6. 외부 접속 확인

사무실 밖(핸드폰 핫스팟 등)에 있는 PC의 PowerShell에서 확인합니다.

```
Test-NetConnection <DDNS 주소> -Port 21116
Test-NetConnection <DDNS 주소> -Port 21117
```

둘 다 `TcpTestSucceeded : True`가 나오면 됩니다.

## 7. 빌드에 넣기

DDNS 주소와 공개키를 개발 담당에게 전달합니다. 받은 값은 [`src/oryx.rs`](../../src/oryx.rs)의 `RENDEZVOUS_SERVER`, `RS_PUB_KEY`에 넣고 빌드합니다. 그러면 Oryx Remote의 "연결 테스트"가 이 서버를 시험하게 되고, 핫스팟에 연결된 현장 PC에도 접속할 수 있습니다.

## 참고

- 같은 사무실 LAN 안에서는 서버 없이 IP로 직접 접속할 수 있습니다(기본 켜짐).
- 서버 버전을 올릴 때는 `docker-compose.yml`의 이미지 태그(`1.1.16`)를 바꾸고 프로젝트를 다시 빌드합니다. `data` 폴더는 그대로 둡니다.
