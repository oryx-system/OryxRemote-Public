//! Oryx Remote 현장 PC 원본 녹화(지시서 4-5).
//!
//! RustDesk의 현장 녹화는 제어 PC로 보내는 압축 스트림을 그대로 저장해서, 화질이 원격 화면 화질과 같다.
//! Oryx 녹화는 원격 화면용으로 이미 캡처한 원본 프레임을 지정 fps만큼만 복사해서,
//! 별도 스레드의 고화질 인코더(가능하면 하드웨어 H.264: Intel QSV, NVIDIA NVENC 등)로 저장한다.
//! 화면을 한 번 더 캡처하지 않으므로 현장 PC 부하가 적다.
//!
//! 시작과 끝은 제어 쪽 툴바의 녹화 버튼이 보내는 'client record' 신호를 따른다.
//! 그 신호가 바뀌면 화면 서비스 루프가 다시 시작되며, 그때 [`OryxRecorder::start`]와 drop이 일어난다.

use hbb_common::{config, log, ResultType};
use scrap::{
    codec::{Encoder, EncoderCfg},
    record::{RecordState, Recorder, RecorderContext},
    vpxcodec::{VpxEncoderConfig, VpxVideoCodecId},
    CodecFormat, EncodeInput, EncodeYuvFormat, Frame,
};
use std::{
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc::{sync_channel, Receiver, SyncSender, TrySendError},
    },
    time::{Duration, Instant},
};

/// Oryx 원본 녹화 사용 여부. 2026-11-17 시험에서 H.264 하드웨어(QSV) 녹화가 원격 화면 인코더와 함께 돌 때
/// 약 9초 뒤 librustdesk.dll 메모리 접근 오류로 죽었다(VP9 소프트웨어 녹화는 정상).
/// 그래서 기본은 VP9 소프트웨어 녹화(.webm, 15fps)로 켠다. 하드웨어 H.264는 'oryx-record-codec'='h264'일 때만 쓴다.
pub const ENABLED: bool = true;

/// 녹화 fps 옵션 키(현장 PC 설정). 기본 15(소프트웨어 인코딩 부담을 줄인다).
pub const OPTION_RECORD_FPS: &str = "oryx-record-fps";
/// 녹화 코덱 옵션 키. 'h264'면 하드웨어 H.264 우선(위 문제로 기본은 아님), 그 밖에는 VP9.
pub const OPTION_RECORD_CODEC: &str = "oryx-record-codec";
/// 녹화 화질(비트레이트 배율). RustDesk '최고 화질'이 1.5이고, 녹화는 그보다 높게 잡는다.
const RECORD_QUALITY: f32 = 4.0;
/// 인코더 스레드가 밀릴 때 버퍼에 쌓아 둘 최대 프레임 수. 넘치면 프레임을 버린다(현장 PC 보호).
const QUEUE_FRAMES: usize = 3;

static ACTIVE: AtomicUsize = AtomicUsize::new(0);

/// 녹화 때문에 VRAM 인코더를 끈 화면 서비스 이름들.
static VRAM_OFF: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

/// 녹화 시작/중지에 맞춰 VRAM 인코더를 끄거나(Some(true)) 다시 켤지(Some(false)) 알려 준다.
/// Oryx가 끈 경우에만 다시 켜서, 다른 이유로 꺼 둔 설정은 건드리지 않는다.
pub fn vram_switch(name: &str, recording: bool) -> Option<bool> {
    let mut off = VRAM_OFF.lock().unwrap();
    let was_off = off.iter().any(|n| n == name);
    if recording && !was_off {
        off.push(name.to_owned());
        Some(true)
    } else if !recording && was_off {
        off.retain(|n| n != name);
        Some(false)
    } else {
        None
    }
}

/// 지금 녹화 중인 화면 수.
pub fn active_count() -> usize {
    ACTIVE.load(Ordering::Relaxed)
}

/// 제어 쪽이 녹화 신호와 함께 보낸 fps(0이면 없음).
static REQUESTED_FPS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// 원격 PC: 제어 쪽이 원한 녹화 fps를 기억한다.
pub fn set_requested_fps(fps: u32) {
    let fps = if (5..=60).contains(&fps) { fps } else { 0 };
    REQUESTED_FPS.store(fps, Ordering::Relaxed);
}

/// 제어 PC: 캡처 탭의 녹화 fps 설정(로컬 설정, 기본 15).
pub fn requested_fps_setting() -> u32 {
    config::LocalConfig::get_option(OPTION_RECORD_FPS)
        .parse::<u32>()
        .ok()
        .filter(|v| (5..=60).contains(v))
        .unwrap_or(15)
}

pub fn record_fps() -> u32 {
    let requested = REQUESTED_FPS.load(Ordering::Relaxed);
    if requested > 0 {
        return requested;
    }
    config::Config::get_option(OPTION_RECORD_FPS)
        .parse::<u32>()
        .ok()
        .filter(|v| (5..=60).contains(v))
        .unwrap_or(15)
}

pub struct OryxRecorder {
    tx: Option<SyncSender<(Vec<u8>, i64)>>,
    yuvfmt: EncodeYuvFormat,
    interval: Duration,
    last: Option<Instant>,
    start: Instant,
    yuv: Vec<u8>,
    mid: Vec<u8>,
    dropped: usize,
}

impl OryxRecorder {
    /// 녹화를 시작한다. 인코더를 만들지 못하면 None.
    pub fn start(display_idx: usize, width: usize, height: usize) -> Option<Self> {
        let fps = record_fps();
        let (yuv_tx, yuv_rx) = sync_channel::<Option<(EncodeYuvFormat, CodecFormat)>>(1);
        let (frame_tx, frame_rx) = sync_channel::<(Vec<u8>, i64)>(QUEUE_FRAMES);
        // 파일명의 시각은 녹화를 시작한 시각으로 한다. 확장자는 인코더가 정해진 뒤 붙인다.
        // 캡처 파일과 같은 규칙: 녹화_20261117_201530.webm (두 번째 모니터는 _화면2)
        let ts = hbb_common::chrono::Local::now().format("%Y%m%d_%H%M%S");
        let stem = if display_idx == 0 {
            format!("녹화_{ts}.")
        } else {
            format!("녹화_{ts}_화면{}.", display_idx + 1)
        };
        std::thread::Builder::new()
            .name(format!("oryx-record-{display_idx}"))
            .spawn(move || {
                // EncoderCfg는 스레드 간에 넘길 수 없으므로 이 스레드 안에서 만든다.
                let (cfg, format) = Self::encoder_config(width, height, fps);
                let ext = if format == CodecFormat::VP9 { "webm" } else { "mp4" };
                let final_name = format!("{stem}{ext}");
                if let Err(e) = encode_thread(
                    cfg,
                    format,
                    display_idx,
                    width,
                    height,
                    final_name,
                    yuv_tx,
                    frame_rx,
                ) {
                    log::error!("Oryx 녹화 실패: {e}");
                }
            })
            .ok()?;
        let (yuvfmt, format) = yuv_rx.recv_timeout(Duration::from_secs(10)).ok()??;
        ACTIVE.fetch_add(1, Ordering::Relaxed);
        log::info!("Oryx 녹화 시작: 화면{} {width}x{height} {fps}fps {format:?}", display_idx + 1);
        Some(Self {
            tx: Some(frame_tx),
            yuvfmt,
            interval: Duration::from_micros(1_000_000 / fps as u64),
            last: None,
            start: Instant::now(),
            yuv: Vec::new(),
            mid: Vec::new(),
            dropped: 0,
        })
    }

    fn encoder_config(width: usize, height: usize, fps: u32) -> (EncoderCfg, CodecFormat) {
        let keyframe_interval = Some((fps * 2) as usize);
        // 'h264'로 지정한 PC만 하드웨어 인코더를 쓴다(QSV 동시 사용 시 멈춤 문제).
        let force_vp9 = config::Config::get_option(OPTION_RECORD_CODEC) != "h264";
        #[cfg(feature = "hwcodec")]
        if let Some(hw) = scrap::hwcodec::HwRamEncoder::try_get(CodecFormat::H264)
            .filter(|_| !force_vp9)
        {
            return (
                EncoderCfg::HWRAM(scrap::hwcodec::HwRamEncoderConfig {
                    name: hw.name,
                    mc_name: hw.mc_name,
                    width,
                    height,
                    quality: RECORD_QUALITY,
                    keyframe_interval,
                }),
                CodecFormat::H264,
            );
        }
        // 하드웨어 인코더가 없으면 VP9 소프트웨어 인코더를 쓴다(현장 PC 부하가 더 크다).
        (
            EncoderCfg::VPX(VpxEncoderConfig {
                width: width as _,
                height: height as _,
                quality: RECORD_QUALITY,
                codec: VpxVideoCodecId::VP9,
                keyframe_interval,
            }),
            CodecFormat::VP9,
        )
    }

    /// 화면 서비스 루프가 새 프레임을 캡처할 때마다 부른다. 지정 fps 간격일 때만 복사해서 넘긴다.
    /// 화면 변화가 없으면 프레임이 오지 않으므로, 녹화 파일도 그 구간은 마지막 화면을 유지한다.
    pub fn on_frame(&mut self, frame: &Frame) {
        if let Some(last) = self.last {
            if last.elapsed() < self.interval {
                return;
            }
        }
        let Frame::PixelBuffer(_) = frame else {
            // GPU 텍스처 프레임은 복사할 수 없다. 녹화 중에는 화면 서비스가 VRAM 인코더를 끈다.
            return;
        };
        let Some(tx) = self.tx.as_ref() else {
            return;
        };
        self.last = Some(Instant::now());
        let data = match frame.to(self.yuvfmt.clone(), &mut self.yuv, &mut self.mid) {
            Ok(EncodeInput::YUV(yuv)) => yuv.to_vec(),
            Ok(_) => return,
            Err(e) => {
                log::warn!("Oryx 녹화 프레임 변환 실패: {e}");
                return;
            }
        };
        let ms = self.start.elapsed().as_millis() as i64;
        match tx.try_send((data, ms)) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => {
                self.dropped += 1;
            }
            Err(TrySendError::Disconnected(_)) => {
                self.tx = None;
            }
        }
    }
}

impl Drop for OryxRecorder {
    fn drop(&mut self) {
        // 송신 채널을 닫으면 인코더 스레드가 남은 프레임을 처리하고 파일을 마무리한다.
        self.tx.take();
        ACTIVE.fetch_sub(1, Ordering::Relaxed);
        log::info!(
            "Oryx 녹화 중지 ({}초, 밀려서 버린 프레임 {})",
            self.start.elapsed().as_secs(),
            self.dropped
        );
    }
}

fn encode_thread(
    cfg: EncoderCfg,
    format: CodecFormat,
    display_idx: usize,
    width: usize,
    height: usize,
    final_name: String,
    yuv_tx: SyncSender<Option<(EncodeYuvFormat, CodecFormat)>>,
    frame_rx: Receiver<(Vec<u8>, i64)>,
) -> ResultType<()> {
    let mut encoder = match Encoder::new(cfg, false) {
        Ok(e) => e,
        Err(e) => {
            yuv_tx.send(None).ok();
            return Err(e);
        }
    };
    yuv_tx.send(Some((encoder.yuvfmt(), format))).ok();

    let began = Instant::now();
    let dir = crate::oryx::capture_day_dir();
    let (state_tx, state_rx) = std::sync::mpsc::channel();
    let mut recorder = Recorder::new(RecorderContext {
        server: true,
        id: "oryx".to_owned(),
        dir: dir.to_string_lossy().to_string(),
        display_idx,
        camera: false,
        tx: Some(state_tx),
    })?;

    // 진단용: 'encode-only'면 인코딩만 하고 파일에는 쓰지 않는다.
    let encode_only = config::Config::get_option("oryx-record-debug") == "encode-only";
    let mut frames = 0usize;
    while let Ok((yuv, ms)) = frame_rx.recv() {
        match encoder.encode_to_message(EncodeInput::YUV(&yuv), ms) {
            Ok(vf) => {
                if encode_only {
                    frames += 1;
                    continue;
                }
                if let Some(union) = vf.union.as_ref() {
                    if recorder.write_frame(union, width, height).is_ok() {
                        frames += 1;
                    }
                }
            }
            Err(e) => log::debug!("Oryx 녹화 인코딩 건너뜀: {e}"),
        }
    }
    // 녹화기를 먼저 정리해야 파일 끝(trailer)이 기록된다.
    drop(recorder);
    drop(encoder);

    let mut produced = None;
    while let Ok(state) = state_rx.try_recv() {
        if let RecordState::NewFile(path) = state {
            produced = Some(path);
        }
    }
    let Some(produced) = produced else {
        log::warn!("Oryx 녹화 파일이 만들어지지 않았습니다 (프레임 {frames})");
        return Ok(());
    };
    let target = dir.join(&final_name);
    match std::fs::rename(&produced, &target) {
        Ok(()) => {
            log::info!("Oryx 녹화 저장: {} (프레임 {frames})", target.display());
            crate::oryx_record_copy::on_saved(&target, began);
        }
        Err(e) => log::warn!("Oryx 녹화 파일 이름 변경 실패 {produced}: {e}"),
    }
    Ok(())
}
