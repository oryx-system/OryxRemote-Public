//! Oryx: 휴대폰(안드로이드·iOS)용 빈 대체 모듈. 현장 원본 녹화와 PC 업데이트는 휴대폰에서 쓰지 않는다.
//! 공용 코드가 부르는 이름만 같은 모양으로 둔다.

pub mod oryx_record {
    pub const ENABLED: bool = false;

    pub fn active_count() -> usize {
        0
    }

    pub fn requested_fps_setting() -> u32 {
        15
    }

    pub struct OryxRecorder;

    impl OryxRecorder {
        pub fn start(_display_idx: usize, _width: usize, _height: usize) -> Option<Self> {
            None
        }

        pub fn on_frame(&mut self, _frame: &scrap::Frame) {}
    }
}

pub mod oryx_update {
    pub fn build_number() -> u32 {
        include_str!("../oryx/BUILD").trim().parse().unwrap_or(0)
    }
}
