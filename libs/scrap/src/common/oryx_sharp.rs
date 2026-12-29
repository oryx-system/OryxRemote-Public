// Oryx: with the codec on "auto", send AV1 in 4:4:4 (coloured small text stays sharp) when every
// viewer and this PC are fast enough, and go back to the usual choice when encoding is too slow.
use crate::codec::{Encoder, EncodingUpdate};
use base::message_proto::{supported_decoding::PreferCodec, SupportedDecoding};
use hbb_common::{config::Config, log};
use std::{
    collections::HashMap,
    sync::atomic::{AtomicBool, Ordering::SeqCst},
    time::Duration,
};

const MIN_THREADS: usize = 8;
const WINDOW: u32 = 20;

static TOO_SLOW: AtomicBool = AtomicBool::new(false);
static RECORDING: AtomicBool = AtomicBool::new(false);

pub fn capable() -> bool {
    cfg!(all(windows, target_pointer_width = "64"))
        && std::thread::available_parallelism().map_or(false, |n| n.get() >= MIN_THREADS)
}

pub(crate) fn wanted(viewers: &HashMap<i32, SupportedDecoding>) -> bool {
    if viewers.is_empty() {
        // The next session gets a fresh try: this one may only have hit a busy moment.
        TOO_SLOW.store(false, SeqCst);
        return false;
    }
    viewers_agree(viewers)
        && !TOO_SLOW.load(SeqCst)
        && !RECORDING.load(SeqCst)
        && capable()
        && Config::get_option(base::config::keys::OPTION_AV1_TEST) != "N"
}

fn viewers_agree(viewers: &HashMap<i32, SupportedDecoding>) -> bool {
    viewers.values().all(|v| {
        v.oryx_sharp && v.ability_av1 > 0 && v.i444.av1 && v.prefer == PreferCodec::Auto.into()
    })
}

/// Recordings keep the codec they always had, so the files still open in the usual players.
pub fn set_recording(recording: bool) {
    if RECORDING.swap(recording, SeqCst) != recording {
        Encoder::update(EncodingUpdate::Check);
    }
}

#[derive(Default)]
pub struct Pace {
    frames: u32,
    spent: Duration,
}

impl Pace {
    /// Takes the time one changed frame took; gives up on the sharp mode when it cannot keep up.
    pub fn on_frame(&mut self, spent: Duration, spf: Duration) {
        if let Some(average) = self.too_slow(spent, spf) {
            if !TOO_SLOW.swap(true, SeqCst) {
                log::info!("sharp mode off, encoding takes {average:?} per frame");
                Encoder::update(EncodingUpdate::Check);
            }
        }
    }

    fn too_slow(&mut self, spent: Duration, spf: Duration) -> Option<Duration> {
        self.frames += 1;
        self.spent += spent;
        if self.frames < WINDOW {
            return None;
        }
        let average = std::mem::take(self).spent / WINDOW;
        // The frame interval itself grows when the line is slow; that must not hide a slow PC.
        let limit = spf.min(Duration::from_millis(33)) * 3 / 2;
        (average > limit).then_some(average)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base::message_proto::CodecAbility;

    #[test]
    fn a_slow_pc_goes_back_and_a_fast_one_stays() {
        let run = |ms: u64, spf: u64| {
            let mut pace = Pace::default();
            (0..100).any(|_| {
                pace.too_slow(Duration::from_millis(ms), Duration::from_millis(spf))
                    .is_some()
            })
        };
        assert!(!run(30, 33));
        assert!(run(70, 33));
        assert!(run(70, 200));
    }

    #[test]
    fn every_viewer_must_support_it_on_auto() {
        let new = SupportedDecoding {
            ability_av1: 1,
            i444: Some(CodecAbility {
                av1: true,
                ..Default::default()
            })
            .into(),
            oryx_sharp: true,
            ..Default::default()
        };
        let old = SupportedDecoding {
            oryx_sharp: false,
            ..new.clone()
        };
        let chose_h265 = SupportedDecoding {
            prefer: PreferCodec::H265.into(),
            ..new.clone()
        };
        let agree = |v: Vec<&SupportedDecoding>| {
            viewers_agree(&v.into_iter().cloned().enumerate().map(|(i, d)| (i as i32, d)).collect())
        };
        assert!(agree(vec![&new, &new]));
        assert!(!agree(vec![&new, &old]));
        assert!(!agree(vec![&chose_h265]));
    }
}
