//! Oryx: 현장 PC 스피커가 음소거(또는 볼륨 0)면 제어 쪽에 소리를 보내지 않는다.
//! 시스템 소리는 WASAPI 루프백으로 받는데, 루프백은 스피커 음소거·볼륨 전 단계의 소리라서
//! 현장에서 소리를 꺼도 제어 쪽에는 그대로 들렸다.

use std::time::{Duration, Instant};

const CHECK_EVERY: Duration = Duration::from_millis(500);

/// 캡처 콜백 안에서 쓴다. 음소거 상태는 0.5초마다 한 번만 확인한다.
pub struct MuteWatch {
    loopback: bool,
    checked: Option<Instant>,
    muted: bool,
}

impl MuteWatch {
    /// `loopback`이 false(마이크 등 입력 장치를 고른 경우)면 아무것도 막지 않는다.
    pub fn new(loopback: bool) -> Self {
        Self {
            loopback,
            checked: None,
            muted: false,
        }
    }

    pub fn muted(&mut self) -> bool {
        if !self.loopback {
            return false;
        }
        if self.checked.map_or(true, |t| t.elapsed() >= CHECK_EVERY) {
            self.checked = Some(Instant::now());
            let muted = match speaker_muted() {
                Ok(m) => m,
                Err(e) => {
                    hbb_common::throttled_log!(
                        Duration::from_secs(600),
                        warn,
                        "Oryx 스피커 음소거 확인 실패(소리는 그대로 보냄): {e}"
                    );
                    false
                }
            };
            if muted != self.muted {
                hbb_common::log::info!(
                    "Oryx 현장 스피커 {}: 제어 쪽 소리 {}",
                    if muted { "음소거" } else { "음소거 해제" },
                    if muted { "멈춤" } else { "다시 보냄" }
                );
                self.muted = muted;
            }
        }
        self.muted
    }
}

/// 기본 출력 장치가 음소거이거나 볼륨이 0인지.
fn speaker_muted() -> windows::core::Result<bool> {
    use windows::Win32::{
        Media::Audio::{
            eConsole, eRender, Endpoints::IAudioEndpointVolume, IMMDeviceEnumerator,
            MMDeviceEnumerator,
        },
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_ALL, COINIT_MULTITHREADED,
        },
    };
    unsafe {
        let init = CoInitializeEx(None, COINIT_MULTITHREADED);
        let result = (|| {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let speaker = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let volume: IAudioEndpointVolume = speaker.Activate(CLSCTX_ALL, None)?;
            Ok(volume.GetMute()?.as_bool() || volume.GetMasterVolumeLevelScalar()? <= 0.0)
        })();
        if init.is_ok() {
            CoUninitialize();
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn microphone_input_is_never_blocked() {
        assert!(!MuteWatch::new(false).muted());
    }
}
