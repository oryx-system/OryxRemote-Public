//! Oryx: 복사하는 파일 내용을 압축해서 보낸다. 받는 쪽이 `PACK`을 붙여 물어보고, 그렇다고 답한 PC에만
//! 압축해 달라고 한다. 예전 버전은 모르는 요청이라고 거절하므로 지금까지처럼 그대로 받는다.

use crate::{send_data, ClipboardFile, CliprdrError};
use hbb_common::compress::{compress, decompress};
use std::cell::Cell;

/// 요청의 dw_flags와 답의 msg_flags에 붙인다. 답에서는 내용이 압축되어 있다는 뜻이다.
pub(crate) const PACK: i32 = 0x100;
const FILECONTENTS_SIZE: i32 = 1;
const CB_RESPONSE_OK: i32 = 1;
const SAMPLE: usize = 16 * 1024;

thread_local! {
    static PACKING: Cell<bool> = Cell::new(false);
}

/// 압축해서 보낼 수 있는지 묻는다. 파일 내용은 오가지 않는다.
pub(crate) fn ask(conn: i32, stream_id: i32, list_id: i32) -> Result<(), CliprdrError> {
    send_data(
        conn,
        ClipboardFile::FileContentsRequest {
            stream_id,
            list_index: 0,
            dw_flags: FILECONTENTS_SIZE | PACK,
            n_position_low: 0,
            n_position_high: 0,
            cb_requested: 8,
            have_clip_data_id: true,
            clip_data_id: list_id,
        },
    )
}

/// 받은 요청에서 `PACK`을 뗀 dw_flags를 돌려준다. 묻는 요청이면 바로 답하고 None을 돌려준다.
pub(crate) fn begin(conn: i32, stream_id: i32, dw_flags: i32) -> Option<i32> {
    PACKING.with(|p| p.set(dw_flags & PACK != 0));
    if dw_flags != FILECONTENTS_SIZE | PACK {
        return Some(dw_flags & !PACK);
    }
    let _ = send_data(
        conn,
        ClipboardFile::FileContentsResponse {
            msg_flags: CB_RESPONSE_OK | PACK,
            stream_id,
            requested_data: vec![],
        },
    );
    None
}

/// `begin`한 요청의 답을 같은 스레드에서 만들 때 부른다.
pub(crate) fn pack(msg_flags: i32, data: Vec<u8>) -> (i32, Vec<u8>) {
    if msg_flags != CB_RESPONSE_OK || !PACKING.with(|p| p.get()) {
        return (msg_flags, data);
    }
    // 이미 압축된 파일은 앞부분만 해 보고 그만둔다. 빠른 회선에서 헛수고로 느려지지 않게 한다.
    if data.len() > 2 * SAMPLE && !smaller(&compress(&data[..SAMPLE]), SAMPLE) {
        return (msg_flags, data);
    }
    let packed = compress(&data);
    if smaller(&packed, data.len()) {
        (msg_flags | PACK, packed)
    } else {
        (msg_flags, data)
    }
}

fn smaller(packed: &[u8], len: usize) -> bool {
    !packed.is_empty() && packed.len() < len / 10 * 9
}

/// 받은 답을 원래 내용으로 되돌린다. 깨졌으면 None.
pub(crate) fn unpack(flags: i32, data: Vec<u8>) -> Option<Vec<u8>> {
    if flags & PACK == 0 {
        return Some(data);
    }
    Some(decompress(&data)).filter(|d| !d.is_empty())
}
