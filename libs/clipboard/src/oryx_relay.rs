//! Oryx: 원격 PC끼리 파일 복사·붙여넣기. 한 원격 PC에서 복사한 파일 목록을 다른 원격 PC에도 알리고,
//! 그쪽이 붙여넣으면 요청과 내용을 이 PC의 디스크를 거치지 않고 이어 준다.
//! 제어하는 쪽에서만 쓴다. 원격 PC에게는 제어하는 PC에서 복사한 파일과 똑같이 보인다.

use crate::{send_data, send_data_exclude, ClipboardFile, VEC_MSG_CHANNEL};
use hbb_common::log;
use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

const CB_RESPONSE_FAIL: i32 = 2;
/// 이 PC가 만드는 스트림 번호는 1부터 차례로 커진다. 맨 위 비트로 이어 주는 것을 구별한다.
const RELAYED: u32 = 0x8000_0000;
const MAX_STREAMS: usize = 64;
/// 원격 PC가 응답을 기다리는 시간(context_send.rs)과 같다.
const WAIT: Duration = Duration::from_secs(30);

struct Stream {
    id: i32,
    from: i32,
    to: i32,
    original: i32,
}

#[derive(Default)]
struct Relay {
    /// 마지막으로 파일을 복사한 원격 PC. 이 PC에서 복사하면 비운다.
    source: Option<i32>,
    /// 붙여넣는 PC → 그 파일이 있는 PC. 그 사이 다른 것을 복사해도 하던 전송은 이어진다.
    pasting: HashMap<i32, i32>,
    /// 파일 목록을 기다리는 (있는 PC, 붙여넣는 PC, 요청한 때).
    waiting: Vec<(i32, i32, Instant)>,
    streams: Vec<Stream>,
    next: u32,
}

lazy_static::lazy_static! {
    static ref RELAY: Mutex<Relay> = Default::default();
}

/// 원격 PC `from`에서 복사한 파일 목록을 다른 원격 PC들에 알린다.
pub fn offer(from: i32, list: ClipboardFile) {
    RELAY.lock().unwrap().source = Some(from);
    for channel in VEC_MSG_CHANNEL.read().unwrap().iter() {
        if channel.conn_id != from {
            hbb_common::allow_err!(channel.sender.send(list.clone()));
        }
    }
}

/// 이 PC에서 파일을 복사했다. 다음 붙여넣기부터는 이 PC의 파일이다.
pub(crate) fn withdraw() {
    RELAY.lock().unwrap().source = None;
}

/// 원격 PC `conn`에서 온 메시지가 다른 원격 PC로 갈 것이면 보내고 None을 돌려준다.
pub fn route(conn: i32, clip: ClipboardFile) -> Option<ClipboardFile> {
    let mut relay = RELAY.lock().unwrap();
    match clip {
        ClipboardFile::FormatDataRequest { .. } => {
            let Some(from) = relay.source.filter(|s| *s != conn) else {
                relay.pasting.remove(&conn);
                return Some(clip);
            };
            relay.pasting.insert(conn, from);
            if send_data(from, clip).is_ok() {
                relay.waiting.push((from, conn, Instant::now()));
            } else {
                refuse_list(conn);
            }
            None
        }
        ClipboardFile::FormatDataResponse { .. } => {
            relay.waiting.retain(|w| w.2.elapsed() < WAIT);
            // 이 PC도 함께 기다리는 중이면 순서가 바뀔 수 있지만, 같은 목록이라 상관없다.
            let Some(i) = relay.waiting.iter().position(|w| w.0 == conn) else {
                return Some(clip);
            };
            let (_, to, _) = relay.waiting.remove(i);
            log_err(send_data(to, clip));
            None
        }
        ClipboardFile::FileContentsRequest {
            stream_id,
            list_index,
            dw_flags,
            n_position_low,
            n_position_high,
            cb_requested,
            have_clip_data_id,
            clip_data_id,
        } => {
            let Some(from) = relay.pasting.get(&conn).copied() else {
                return Some(clip);
            };
            let request = ClipboardFile::FileContentsRequest {
                stream_id: relay.stream(from, conn, stream_id),
                list_index,
                dw_flags,
                n_position_low,
                n_position_high,
                cb_requested,
                have_clip_data_id,
                clip_data_id,
            };
            if send_data(from, request).is_err() {
                log_err(send_data(
                    conn,
                    ClipboardFile::FileContentsResponse {
                        msg_flags: CB_RESPONSE_FAIL,
                        stream_id,
                        requested_data: vec![],
                    },
                ));
            }
            None
        }
        ClipboardFile::FileContentsResponse {
            msg_flags,
            stream_id,
            requested_data,
        } if stream_id as u32 & RELAYED != 0 => {
            if let Some(s) = relay
                .streams
                .iter()
                .find(|s| s.id == stream_id && s.from == conn)
            {
                log_err(send_data(
                    s.to,
                    ClipboardFile::FileContentsResponse {
                        msg_flags,
                        stream_id: s.original,
                        requested_data,
                    },
                ));
            }
            None
        }
        _ => Some(clip),
    }
}

/// 연결이 끝났다. 그 PC의 파일을 기다리던 쪽에는 바로 실패를 알린다.
pub(crate) fn forget(conn: i32) {
    let mut relay = RELAY.lock().unwrap();
    if relay.source == Some(conn) {
        relay.source = None;
        // 더는 가져올 수 없는 파일이 다른 원격 PC의 클립보드에 남지 않게 한다.
        send_data_exclude(conn, ClipboardFile::TryEmpty);
    }
    relay.pasting.remove(&conn);
    relay.streams.retain(|s| s.from != conn && s.to != conn);
    for (from, to, _) in &relay.waiting {
        if *from == conn {
            refuse_list(*to);
        }
    }
    relay.waiting.retain(|w| w.0 != conn && w.1 != conn);
}

fn refuse_list(to: i32) {
    log_err(send_data(
        to,
        ClipboardFile::FormatDataResponse {
            msg_flags: CB_RESPONSE_FAIL,
            format_data: vec![],
        },
    ));
}

fn log_err(res: Result<(), crate::CliprdrError>) {
    if let Err(e) = res {
        log::trace!("Oryx 원격 간 파일 복사: 보내지 못했다: {e}");
    }
}

impl Relay {
    /// 파일이 있는 PC는 스트림 번호로 열어 둔 파일을 알아본다. 같은 파일에는 같은 번호를 쓴다.
    fn stream(&mut self, from: i32, to: i32, original: i32) -> i32 {
        if let Some(s) = self
            .streams
            .iter()
            .find(|s| s.from == from && s.to == to && s.original == original)
        {
            return s.id;
        }
        if self.streams.len() >= MAX_STREAMS {
            self.streams.remove(0);
        }
        self.next = self.next.wrapping_add(1);
        let id = (self.next | RELAYED) as i32;
        self.streams.push(Stream {
            id,
            from,
            to,
            original,
        });
        id
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{get_rx_cliprdr_client, remove_channel_by_conn_id};

    fn request(stream_id: i32) -> ClipboardFile {
        ClipboardFile::FileContentsRequest {
            stream_id,
            list_index: 0,
            dw_flags: 2,
            n_position_low: 0,
            n_position_high: 0,
            cb_requested: 5,
            have_clip_data_id: true,
            clip_data_id: 9,
        }
    }

    #[test]
    fn files_copied_on_one_remote_paste_on_another() {
        let (a, rx_a) = get_rx_cliprdr_client("oryx-relay-a");
        let (b, rx_b) = get_rx_cliprdr_client("oryx-relay-b");
        let (mut rx_a, mut rx_b) = (rx_a.try_lock().unwrap(), rx_b.try_lock().unwrap());
        let ask = || ClipboardFile::FormatDataRequest {
            requested_format_id: 7,
        };
        let list = || ClipboardFile::FormatDataResponse {
            msg_flags: 1,
            format_data: vec![1, 2],
        };

        assert!(route(b, ask()).is_some());
        offer(
            a,
            ClipboardFile::FormatList {
                format_list: vec![(7, "FileGroupDescriptorW".into())],
            },
        );
        assert!(matches!(
            rx_b.try_recv(),
            Ok(ClipboardFile::FormatList { .. })
        ));
        assert!(rx_a.try_recv().is_err());

        assert!(route(b, ask()).is_none());
        assert!(matches!(
            rx_a.try_recv(),
            Ok(ClipboardFile::FormatDataRequest {
                requested_format_id: 7
            })
        ));
        assert!(route(a, list()).is_none());
        assert!(matches!(
            rx_b.try_recv(),
            Ok(ClipboardFile::FormatDataResponse { format_data, .. }) if format_data == [1, 2]
        ));
        // 이 PC에 붙여넣은 것의 응답은 그대로 이 PC로 온다.
        assert!(route(a, list()).is_some());

        // 이 PC에서 다른 파일을 복사해도 하던 전송은 원래 PC에서 계속 가져온다.
        withdraw();
        assert!(route(b, request(3)).is_none());
        let Ok(ClipboardFile::FileContentsRequest { stream_id, .. }) = rx_a.try_recv() else {
            panic!("요청이 파일이 있는 PC로 가지 않았다");
        };
        assert!(route(b, request(3)).is_none());
        assert!(matches!(
            rx_a.try_recv(),
            Ok(ClipboardFile::FileContentsRequest { stream_id: again, .. }) if again == stream_id
        ));
        let data = ClipboardFile::FileContentsResponse {
            msg_flags: 1,
            stream_id,
            requested_data: b"hello".to_vec(),
        };
        assert!(route(a, data).is_none());
        assert!(matches!(
            rx_b.try_recv(),
            Ok(ClipboardFile::FileContentsResponse { stream_id: 3, requested_data, .. })
                if requested_data == b"hello"
        ));
        assert!(route(b, ask()).is_some());

        // 파일이 있는 PC의 연결이 끊기면 기다리던 쪽이 바로 실패를 받는다.
        offer(
            a,
            ClipboardFile::FormatList {
                format_list: vec![],
            },
        );
        rx_b.try_recv().unwrap();
        assert!(route(b, ask()).is_none());
        remove_channel_by_conn_id(a);
        assert!(matches!(rx_b.try_recv(), Ok(ClipboardFile::TryEmpty)));
        assert!(matches!(
            rx_b.try_recv(),
            Ok(ClipboardFile::FormatDataResponse {
                msg_flags: CB_RESPONSE_FAIL,
                ..
            })
        ));
        assert!(route(b, request(4)).is_none());
        assert!(matches!(
            rx_b.try_recv(),
            Ok(ClipboardFile::FileContentsResponse {
                msg_flags: CB_RESPONSE_FAIL,
                stream_id: 4,
                ..
            })
        ));
        remove_channel_by_conn_id(b);
    }
}
