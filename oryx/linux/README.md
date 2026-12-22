# 리눅스 ARM64(라즈베리파이 패널)

대상: Raspberry Pi OS 64-bit 데스크톱(Bookworm, Trixie), CM4·Pi 4 이상. 시제품은 Elecrow Pi Terminal 7"(1024×600).

## 빌드

GitHub Actions의 **Oryx Linux ARM64**를 실행하면 `OryxRemote-linux-arm64`에 `oryxremote_0.1.N_arm64.deb`와 `install.sh`가 나온다. 이 작업은 ARM64 리눅스에 설치해 서비스 등록과 원격 받기 포트(21118)가 열리는지까지 확인한다. 개발 PC(Windows)에서는 빌드할 수 없다.

## 설치

두 파일을 패널의 같은 폴더에 넣고, 패널 사용자로 로그인해 실행한다. 필요한 패키지를 받으므로 처음 한 번은 인터넷이 있어야 한다.

```
sudo bash install.sh
sudo reboot
```

- 화면을 X11로 바꾸고 자동 로그인을 켠다(Wayland에서는 원격 화면이 불안정하다).
- `oryxremote` 서비스를 등록한다. 부팅하면 자동으로 켜지고, 죽으면 5초 뒤 다시 뜬다.
- HMI 런타임이 먼저 CPU를 쓰도록 서비스 우선순위를 낮춰 두었다.

## 접속 승인과 보기 전용

```
sudo oryxremote-setup --keep-display --auto-approve on   # 코드·승인 없이 접속(무인 패널)
sudo oryxremote-setup --keep-display --view-only on      # 보기 전용
sudo oryxremote-setup --status                           # 상태, ID, CPU·메모리
```

기본은 접속 코드를 넣고 패널 화면에서 허용하는 방식이라, 사람이 없는 패널에는 접속할 수 없다. 자동 승인을 켜면 Oryx Remote와 패널 ID를 아는 사람은 누구나 접속할 수 있다.

보기 전용은 원격 화면 조작만 막는다. 장비 터널은 그대로 열린다.

## 장비 터널로 Studio 연결

터널을 받는 쪽은 Windows와 같은 코드다. 사무실 PC의 '장비 터널'에 현장 PC로 패널 ID를 넣고, 기기 IP는 `127.0.0.1`, 포트는 런타임이 쓰는 **TCP** 포트로 등록한다. [장비 연결]을 누르면 나오는 파란 주소를 Studio에 넣는다.

런타임 쪽에서 지켜야 할 것:

- 고정된 TCP 포트를 쓴다. UDP, 자동 찾기, 접속마다 바뀌는 포트(FTP 등)는 터널로 통과하지 못한다.
- Studio가 IP를 직접 입력받을 수 있어야 한다.
- 런타임이 `127.0.0.1`에서도 연결을 받아야 한다.

## Windows 버전과 다른 점

그리기·레이저 트레일, 탐색기·화상 키보드 열기, 현장 로그 가져오기, NAS 자동 업데이트는 Windows 전용이다. 업데이트는 새 `.deb`로 `install.sh`를 다시 실행한다. 화면 캡처와 녹화는 패널의 `~/OryxRemote/Captures`에 저장된다.

## 패널이 오면 확인할 것

1. 사무실 PC에서 화면이 보이고 조작되는가
2. 재부팅하면 다시 접속되는가
3. 랜선을 뺐다 꽂으면 다시 붙는가
4. 터널로 Studio 다운로드·업로드가 되는가
5. HMI 런타임과 함께 돌 때 `--status`의 CPU·메모리와 화면 끊김
6. 접속할 때 패널에 뜨는 접속 관리 창이 키오스크 화면을 가리지 않는가
