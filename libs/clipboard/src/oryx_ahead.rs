//! Oryx: 붙여넣는 쪽의 미리 받기. 탐색기는 조각을 하나 달라고 하고 그것이 올 때까지 기다린 뒤 다음을
//! 달라고 하므로, 회선이 멀수록 왕복 시간만큼 놀게 된다. 차례로 읽는 것이 보이면 다음 조각들을 미리
//! 청해 두었다가 탐색기가 달라고 할 때 바로 준다. 파일이 여럿이면 다음 파일들의 앞부분도 미리 청한다.
//! 파일을 보내는 쪽은 예전 버전이어도 된다.

use crate::{
    oryx_pack::{self, PACK},
    oryx_stage::{Ask, Stage},
    send_data, ClipboardFile, CliprdrError,
};
use hbb_common::{allow_err, log};
use std::{
    collections::VecDeque,
    sync::Mutex,
    time::{Duration, Instant},
};

const CB_RESPONSE_OK: i32 = 1;
const CB_RESPONSE_FAIL: i32 = 2;
const FILECONTENTS_SIZE: i32 = 1;
const FILECONTENTS_RANGE: i32 = 2;
const DESCRIPTOR_FORMAT: &str = "FileGroupDescriptorW";
/// 상대가 목록을 기다리는 시간(context_send.rs)과 같다.
const LIST_WAIT: Duration = Duration::from_secs(30);
/// 같은 연결로 원격 화면도 오간다. 조각이 작아야 화면이 그 사이에 끼어들 수 있다.
const BLOCK: usize = 256 * 1024;
const MIN_WINDOW: usize = 2;
const MAX_WINDOW: usize = 64;
/// 조각이 줄을 서서 이만큼 늦어지면 회선이 찬 것이다. 더 청하면 원격 화면만 밀린다.
const QUEUE_GROW: Duration = Duration::from_millis(100);
const QUEUE_SHRINK: Duration = Duration::from_millis(250);
const MAX_STREAMS: usize = 8;
/// 미리 청해 두는 다음 파일의 수. 이어 주는 PC(oryx_relay)가 한 번에 기억하는 64개보다 적어야 한다.
const MAX_FILES: usize = 32;
/// 이 파일이 만든 스트림 번호. 탐색기에 준 번호는 1부터, 이어 주는 PC의 번호는 맨 위 비트를 쓴다.
const OWN: i32 = 0x4000_0000;
const DESCRIPTOR: usize = 592;

/// 탐색기에게 줄 답: (msg_flags, 내용).
pub(crate) type Answer = (i32, Vec<u8>);

/// 붙여넣는 중인 파일 목록. 연결마다 마지막 것 하나만 둔다.
struct List {
    conn: i32,
    id: i32,
    /// 폴더와 빈 파일은 청할 것이 없어 0이다.
    sizes: Vec<u64>,
    /// 목록에 번호를 매기는 버전이 보냈다. 크기도 모두 적혀 있다.
    stamped: bool,
    /// 탐색기가 읽고 있는 파일.
    reading: usize,
    /// 압축해 달라고 할 수 있는지 물어본 번호와 그 답.
    asked: i32,
    pack: bool,
    /// 다음 파일들의 앞부분을 이만큼까지 한꺼번에 청한다.
    window: usize,
    fastest: Duration,
}

struct Stream {
    conn: i32,
    id: i32,
    /// 탐색기가 읽는 스트림 번호. 미리 청해 두고 아직 읽지 않은 파일이면 None.
    reader: Option<i32>,
    pack: bool,
    list_index: i32,
    list_id: (bool, i32),
    /// 탐색기가 차례로 읽는다면 다음에 읽을 곳. `ready`의 처음이기도 하다.
    pos: u64,
    /// 다음에 청할 곳.
    next: u64,
    ready: VecDeque<u8>,
    /// 답이 오지 않은 요청의 (크기, 보낸 때). 답은 청한 차례대로 온다.
    waiting: VecDeque<(usize, Instant)>,
    /// `waiting`의 앞에서부터 버릴 답의 수.
    stale: usize,
    want: Option<usize>,
    ahead: bool,
    /// 파일 끝이거나 더 받을 수 없다.
    done: bool,
    failed: bool,
    window: usize,
    fastest: Duration,
}

impl Stream {
    fn new(conn: i32, id: i32, list_index: i32, list_id: (bool, i32)) -> Self {
        Self {
            conn,
            id,
            reader: Some(id),
            pack: false,
            list_index,
            list_id,
            pos: 0,
            next: 0,
            ready: VecDeque::new(),
            waiting: VecDeque::new(),
            stale: 0,
            want: None,
            ahead: false,
            done: false,
            failed: false,
            window: 4,
            fastest: Duration::MAX,
        }
    }

    fn restart(&mut self, pos: u64) {
        self.pos = pos;
        self.next = pos;
        self.ready = VecDeque::new();
        self.stale = self.waiting.len();
        self.want = None;
        self.ahead = false;
        self.done = false;
        self.failed = false;
    }

    /// 지금 청할 (자리, 크기)들.
    fn read(&mut self, pos: u64, size: usize) -> Vec<(u64, usize)> {
        if self.want.is_some() || pos != self.pos || self.next == 0 {
            self.restart(pos);
            self.want = Some(size);
            return vec![self.ask(size)];
        }
        // 미리 청한 첫 조각이 파일 전부일 때가 많다. 다음 조각은 그것을 다 읽은 뒤에 청한다.
        self.ahead = pos > 0 || size > BLOCK;
        self.want = Some(size);
        self.fill()
    }

    fn ask(&mut self, size: usize) -> (u64, usize) {
        let at = self.next;
        self.next += size as u64;
        self.waiting.push_back((size, Instant::now()));
        (at, size)
    }

    fn fill(&mut self) -> Vec<(u64, usize)> {
        let mut asks = vec![];
        let reach = (self.window * BLOCK).max(self.want.unwrap_or(0)) as u64;
        while self.ahead
            && !self.done
            && self.waiting.len() < self.window
            && self.next < self.pos + reach
        {
            asks.push(self.ask(BLOCK));
        }
        asks
    }

    fn send(&self, asks: Vec<(u64, usize)>) -> Result<(), CliprdrError> {
        for (at, size) in asks {
            send_data(
                self.conn,
                ClipboardFile::FileContentsRequest {
                    stream_id: self.id,
                    list_index: self.list_index,
                    dw_flags: FILECONTENTS_RANGE | if self.pack { PACK } else { 0 },
                    n_position_low: at as u32 as i32,
                    n_position_high: (at >> 32) as u32 as i32,
                    cb_requested: size as i32,
                    have_clip_data_id: self.list_id.0,
                    clip_data_id: self.list_id.1,
                },
            )?;
        }
        Ok(())
    }

    fn arrive(&mut self, ok: bool, data: Vec<u8>) {
        let Some((size, sent)) = self.waiting.pop_front() else {
            return;
        };
        if self.stale > 0 {
            self.stale -= 1;
            return;
        }
        if !ok || data.len() > size {
            self.failed = true;
        } else {
            self.ready.extend(&data);
        }
        if self.failed || data.len() < size {
            self.done = true;
            self.stale = self.waiting.len();
        } else if size == BLOCK {
            let took = sent.elapsed();
            self.fastest = self.fastest.min(took);
            let queued = took - self.fastest;
            if queued < QUEUE_GROW {
                self.window = (self.window + 1).min(MAX_WINDOW);
            } else if queued > QUEUE_SHRINK {
                self.window = (self.window - 1).max(MIN_WINDOW);
            }
        }
    }

    fn answer(&mut self) -> Option<Answer> {
        let want = self.want?;
        if self.ready.len() < want && !self.done {
            return None;
        }
        self.want = None;
        let n = want.min(self.ready.len());
        if n == 0 && self.failed {
            return Some((CB_RESPONSE_FAIL, vec![]));
        }
        self.pos += n as u64;
        Some((CB_RESPONSE_OK, self.ready.drain(..n).collect()))
    }
}

/// 답을 기다리는 목록 요청.
struct Asking {
    conn: i32,
    format: i32,
    /// 미리 받으려고 청했다. 답을 탐색기에게 주면 안 된다.
    own: bool,
    sent: Instant,
}

#[derive(Default)]
struct Ahead {
    streams: Vec<Stream>,
    lists: Vec<List>,
    next_id: i32,
    /// 연결마다 하나.
    stages: Vec<Stage>,
    asking: Vec<Asking>,
}

lazy_static::lazy_static! {
    static ref AHEAD: Mutex<Ahead> = Default::default();
}

impl Ahead {
    fn new_id(&mut self) -> i32 {
        self.next_id = (self.next_id + 1) & (OWN - 1);
        OWN | self.next_id
    }

    fn list(&mut self, conn: i32, data: &[u8]) -> Option<i32> {
        // 새로 붙여넣으면 그 사이 바뀐 파일일 수 있으므로 미리 받아 둔 것은 버린다.
        self.streams
            .retain(|s| s.conn != conn || s.reader.is_some());
        self.lists.retain(|l| l.conn != conn);
        let sizes = sizes(data)?;
        let asked = self.new_id();
        self.lists.push(List {
            conn,
            id: list_id(data),
            sizes,
            stamped: data[8..24].iter().any(|b| *b != 0),
            reading: 0,
            asked,
            pack: false,
            window: 2,
            fastest: Duration::MAX,
        });
        Some(asked)
    }

    /// 탐색기가 읽는 스트림의 자리. 미리 청해 둔 파일이면 그것을 이어받는다.
    fn open(&mut self, conn: i32, id: i32, list_index: i32, list_id: (bool, i32)) -> usize {
        let Self { streams, lists, .. } = self;
        if let Some(i) = streams
            .iter()
            .position(|s| s.conn == conn && s.reader == Some(id))
        {
            return i;
        }
        for s in streams.iter_mut().filter(|s| s.reader.is_some()) {
            s.restart(0);
        }
        if streams.iter().filter(|s| s.reader.is_some()).count() >= MAX_STREAMS {
            if let Some(oldest) = streams.iter().position(|s| s.reader.is_some()) {
                streams.remove(oldest);
            }
        }
        // 탐색기가 건너뛴 파일과 받지 못한 파일은 버린다.
        streams.retain(|s| {
            s.conn != conn || s.reader.is_some() || s.list_index >= list_index && !s.failed
        });
        let list = lists
            .iter()
            .find(|l| l.conn == conn && list_id == (true, l.id));
        if let Some(i) = streams.iter().position(|s| {
            s.conn == conn
                && s.reader.is_none()
                && s.list_index == list_index
                && s.list_id == list_id
        }) {
            streams[i].reader = Some(id);
            return i;
        }
        let mut stream = Stream::new(conn, id, list_index, list_id);
        stream.pack = list.map_or(false, |l| l.pack);
        streams.push(stream);
        streams.len() - 1
    }

    /// `conn`에서 지금 읽는 파일의 다음 파일들을 청한다.
    fn next_files(&mut self, conn: i32, list_id: (bool, i32)) -> Result<(), CliprdrError> {
        let Some(l) = self
            .lists
            .iter()
            .position(|l| l.conn == conn && list_id == (true, l.id))
        else {
            return Ok(());
        };
        let list = &self.lists[l];
        let stage = self.stages.iter().find(|s| s.conn == conn && s.id == list.id);
        if stage.map_or(false, |s| s.stream().is_some()) {
            return Ok(());
        }
        let size = |i: usize| list.sizes.get(i).copied().unwrap_or(0) as usize;
        let (mut last, mut files, mut asked) = (list.reading, 0, 0);
        for s in &self.streams {
            if s.conn == conn && s.reader.is_none() {
                let i = s.list_index as usize;
                last = last.max(i);
                files += 1;
                if !s.waiting.is_empty() {
                    asked += size(i).min(BLOCK);
                }
            }
        }
        let mut wanted = vec![];
        for i in last + 1..list.sizes.len() {
            if files >= MAX_FILES || asked >= list.window * BLOCK {
                break;
            }
            if size(i) > 0 && !stage.map_or(false, |s| s.has(i)) {
                files += 1;
                asked += size(i).min(BLOCK);
                wanted.push(i);
            }
        }
        let pack = list.pack;
        for i in wanted {
            let mut stream = Stream::new(conn, self.new_id(), i as i32, list_id);
            stream.reader = None;
            stream.pack = pack;
            let ask = stream.ask(BLOCK);
            stream.send(vec![ask])?;
            self.streams.push(stream);
        }
        Ok(())
    }

    fn arrive(&mut self, i: usize, flags: i32, data: Vec<u8>) {
        let stream = &mut self.streams[i];
        // 미리 청한 파일은 크기가 제각각이라, 줄을 서서 늦어진 것은 목록에서 따로 잰다.
        if stream.reader.is_none() {
            let list = self.lists.iter_mut().find(|l| l.conn == stream.conn);
            if let (Some(l), Some((_, sent))) = (list, stream.waiting.front()) {
                let took = sent.elapsed();
                l.fastest = l.fastest.min(took);
                let queued = took - l.fastest;
                if queued < QUEUE_GROW {
                    l.window = (l.window + 1).min(MAX_FILES);
                } else if queued > QUEUE_SHRINK {
                    l.window = (l.window - 1).max(1);
                }
            }
        }
        match oryx_pack::unpack(flags, data) {
            Some(data) => stream.arrive(flags & !PACK == CB_RESPONSE_OK, data),
            None => stream.arrive(false, vec![]),
        }
    }
}

impl Ahead {
    fn stage(&mut self, conn: i32, own: bool) {
        let Some((id, sizes)) = self
            .lists
            .iter()
            .find(|l| l.conn == conn && l.stamped)
            .map(|l| (l.id, &l.sizes))
        else {
            return;
        };
        if !self.stages.iter().any(|s| s.conn == conn && s.id == id) {
            let stage = Stage::new(conn, id, sizes);
            self.drop_stage(conn);
            self.stages.extend(stage);
        }
        if own {
            let stream = self.new_id();
            if let Some(s) = self.stages.iter_mut().find(|s| s.conn == conn) {
                s.start(stream);
            }
            self.fetch(conn);
        }
    }

    fn drop_stage(&mut self, conn: i32) {
        if let Some(i) = self.stages.iter().position(|s| s.conn == conn) {
            self.stop_fetch(i);
            self.stages.remove(i);
        }
    }

    /// 미리 받기를 그만두고, 탐색기가 기다리던 것은 지금까지의 방식으로 청한다.
    fn stop_fetch(&mut self, i: usize) {
        let (conn, id) = (self.stages[i].conn, self.stages[i].id);
        if let Some((reader, ask)) = self.stages[i].stop() {
            let i = self.open(conn, reader, ask.index as i32, (true, id));
            let stream = &mut self.streams[i];
            let asks = stream.read(ask.pos, ask.size);
            allow_err!(stream.send(asks));
        }
    }

    /// 미리 받을 다음 조각들을 청한다. 탐색기가 직접 받는 중이면 기다린다.
    fn fetch(&mut self, conn: i32) {
        if self.streams.iter().any(|s| {
            s.conn == conn && s.reader.is_some() && (s.want.is_some() || !s.waiting.is_empty())
        }) {
            return;
        }
        let Some(i) = self.stages.iter().position(|s| s.conn == conn) else {
            return;
        };
        let Some(stream_id) = self.stages[i].stream() else {
            return;
        };
        let id = self.stages[i].id;
        let pack = self
            .lists
            .iter()
            .any(|l| l.conn == conn && l.id == id && l.pack);
        for ask in self.stages[i].asks(BLOCK) {
            let sent = send_data(
                conn,
                ClipboardFile::FileContentsRequest {
                    stream_id,
                    list_index: ask.index as i32,
                    dw_flags: FILECONTENTS_RANGE | if pack { PACK } else { 0 },
                    n_position_low: ask.pos as u32 as i32,
                    n_position_high: (ask.pos >> 32) as u32 as i32,
                    cb_requested: ask.size as i32,
                    have_clip_data_id: true,
                    clip_data_id: id,
                },
            );
            if sent.is_err() {
                self.stop_fetch(i);
                return;
            }
        }
    }

    /// 탐색기에게 준 `i`번 스트림의 답을 다음에 또 붙여넣을 때를 위해 둔다.
    fn keep(&mut self, i: usize, answer: &Option<Answer>) {
        let s = &self.streams[i];
        let Some((CB_RESPONSE_OK, data)) = answer else {
            return;
        };
        if let Some(stage) = self
            .stages
            .iter_mut()
            .find(|g| g.conn == s.conn && s.list_id == (true, g.id))
        {
            stage.write(s.list_index as usize, s.pos - data.len() as u64, data);
        }
    }
}

/// 윈도우의 FILEGROUPDESCRIPTORW에서 파일마다의 크기.
fn sizes(data: &[u8]) -> Option<Vec<u64>> {
    const DIRECTORY: u32 = 0x10;
    let files = data.get(4..)?;
    if files.is_empty() || files.len() % DESCRIPTOR != 0 {
        return None;
    }
    let sizes = files.chunks_exact(DESCRIPTOR).map(|d| {
        let u32_at = |at: usize| u32::from_le_bytes([d[at], d[at + 1], d[at + 2], d[at + 3]]);
        let size = (u32_at(64) as u64) << 32 | u32_at(68) as u64;
        // wf_cliprdr.c는 크기를 적으면서 FD_FILESIZE를 켜지 않는다. 크기를 못 읽었으면 0xFFFFFFFF다.
        if u32_at(36) & DIRECTORY != 0 || size as u32 == u32::MAX {
            return 0;
        }
        size
    });
    Some(sizes.collect())
}

/// wf_cliprdr.c의 `wf_cliprdr_file_list_id`와 같다.
fn list_id(data: &[u8]) -> i32 {
    data.iter().fold(2166136261u32, |id, b| {
        (id ^ *b as u32).wrapping_mul(16777619)
    }) as i32
}

/// 원격 PC에서 복사했다. 파일이면 붙여넣기 전에 미리 받는다.
pub fn copied(conn: i32, list: &ClipboardFile) {
    let ClipboardFile::FormatList { format_list } = list else {
        return;
    };
    if let Some((id, _)) = format_list.iter().find(|f| f.1 == DESCRIPTOR_FORMAT) {
        allow_err!(ask_list(conn, *id, true));
    } else {
        AHEAD.lock().unwrap().drop_stage(conn);
    }
}

/// 답은 청한 차례대로 온다. 보내는 차례와 `asking`의 차례가 같도록 잠근 채로 보낸다.
pub(crate) fn ask_list(conn: i32, format: i32, own: bool) -> Result<(), CliprdrError> {
    let mut ahead = AHEAD.lock().unwrap();
    let clip = ClipboardFile::FormatDataRequest {
        requested_format_id: format,
    };
    send_data(conn, clip)?;
    ahead.asking.push(Asking {
        conn,
        format,
        own,
        sent: Instant::now(),
    });
    Ok(())
}

/// 붙여넣을 파일 목록이 왔다. 미리 받으려고 청한 것이면 true이고, 탐색기에게 주면 안 된다.
pub(crate) fn list(conn: i32, data: &[u8]) -> bool {
    let mut ahead = AHEAD.lock().unwrap();
    let asking = &mut ahead.asking;
    asking.retain(|a| a.sent.elapsed() < LIST_WAIT);
    let first = asking.iter().position(|a| a.conn == conn);
    let mut own = false;
    if let Some(first) = first.map(|i| asking.remove(i)) {
        own = first.own;
        // 탐색기도 같은 것을 기다리면 먼저 온 답을 준다.
        let same = |a: &&mut Asking| a.conn == conn && a.format == first.format && !a.own;
        if let Some(a) = asking.iter_mut().find(same).filter(|_| own) {
            a.own = true;
            own = false;
        }
    }
    if let Some(asked) = ahead.list(conn, data) {
        // 답이 없으면 압축하지 않을 뿐이다.
        let _ = oryx_pack::ask(conn, asked, list_id(data));
        ahead.stage(conn, own);
    }
    own
}

/// 연결이 끝났다.
pub(crate) fn forget(conn: i32) {
    let mut ahead = AHEAD.lock().unwrap();
    ahead.streams.retain(|s| s.conn != conn);
    ahead.lists.retain(|l| l.conn != conn);
    ahead.stages.retain(|s| s.conn != conn);
    ahead.asking.retain(|a| a.conn != conn);
}

/// 탐색기의 요청 대신 필요한 요청을 보낸다. 미리 받아 둔 것으로 되면 답을 돌려준다.
pub(crate) fn request(conn: i32, clip: ClipboardFile) -> Result<Option<Answer>, CliprdrError> {
    if let ClipboardFile::FileContentsRequest {
        list_index,
        dw_flags: FILECONTENTS_SIZE,
        have_clip_data_id: true,
        clip_data_id,
        ..
    } = &clip
    {
        let ahead = AHEAD.lock().unwrap();
        if let Some(size) = ahead
            .lists
            .iter()
            .find(|l| l.conn == conn && l.id == *clip_data_id && l.stamped)
            .and_then(|l| l.sizes.get(*list_index as u32 as usize))
        {
            return Ok(Some((CB_RESPONSE_OK, size.to_le_bytes().to_vec())));
        }
    }
    let ClipboardFile::FileContentsRequest {
        stream_id,
        list_index,
        dw_flags: FILECONTENTS_RANGE,
        n_position_low,
        n_position_high,
        cb_requested,
        have_clip_data_id,
        clip_data_id,
    } = clip
    else {
        return send_data(conn, clip).map(|_| None);
    };
    let mut ahead = AHEAD.lock().unwrap();
    let list_id = (have_clip_data_id, clip_data_id);
    if let Some(l) = ahead
        .lists
        .iter_mut()
        .find(|l| l.conn == conn && list_id == (true, l.id))
    {
        l.reading = list_index as u32 as usize;
    }
    let pos = (n_position_high as u32 as u64) << 32 | n_position_low as u32 as u64;
    if let Some(s) = ahead
        .stages
        .iter_mut()
        .find(|s| s.conn == conn && list_id == (true, s.id))
    {
        let ask = Ask {
            index: list_index as u32 as usize,
            pos,
            size: cb_requested as u32 as usize,
        };
        if let Some(data) = s.read(ask) {
            return Ok(Some((CB_RESPONSE_OK, data)));
        }
        if s.wait_for(stream_id, ask) {
            ahead.fetch(conn);
            return Ok(None);
        }
    }
    let i = ahead.open(conn, stream_id, list_index, list_id);
    let stream = &mut ahead.streams[i];
    // 보내는 차례가 `waiting`의 차례와 같아야 하므로 잠근 채로 보낸다.
    let asks = stream.read(pos, cb_requested as u32 as usize);
    if let Err(e) = stream.send(asks) {
        ahead.streams.remove(i);
        return Err(e);
    }
    let answer = stream.answer();
    ahead.keep(i, &answer);
    // 연결이 끊겨 못 보내면 탐색기의 다음 요청이 같은 까닭으로 실패한다.
    let _ = ahead.next_files(conn, list_id);
    Ok(answer)
}

/// 온 답을 받아 둔다. 탐색기가 기다리던 것이 다 모였으면 탐색기의 스트림 번호와 함께 돌려준다.
pub(crate) fn response(
    conn: i32,
    stream_id: i32,
    flags: i32,
    data: Vec<u8>,
) -> Option<(i32, Answer)> {
    let mut ahead = AHEAD.lock().unwrap();
    let Ahead { streams, lists, .. } = &mut *ahead;
    if let Some(l) = lists
        .iter_mut()
        .find(|l| l.conn == conn && l.asked == stream_id)
    {
        l.pack = flags == CB_RESPONSE_OK | PACK;
        // 탐색기는 이 답을 기다리지 않고 이미 읽기 시작했을 수 있다.
        for s in streams.iter_mut() {
            if s.conn == conn && s.list_id == (true, l.id) {
                s.pack = l.pack;
            }
        }
        return None;
    }
    if let Some(i) = ahead
        .stages
        .iter()
        .position(|s| s.conn == conn && s.stream() == Some(stream_id))
    {
        let data = oryx_pack::unpack(flags, data).filter(|_| flags & !PACK == CB_RESPONSE_OK);
        if !ahead.stages[i].arrive(data, QUEUE_GROW, QUEUE_SHRINK) {
            ahead.stop_fetch(i);
            return None;
        }
        let answer = ahead.stages[i].answer();
        ahead.fetch(conn);
        return answer.map(|(reader, data)| (reader, (CB_RESPONSE_OK, data)));
    }
    let Some(i) = ahead
        .streams
        .iter()
        .position(|s| s.conn == conn && s.id == stream_id && !s.waiting.is_empty())
    else {
        return (stream_id & OWN == 0).then_some((stream_id, (flags, data)));
    };
    ahead.arrive(i, flags, data);
    let stream = &mut ahead.streams[i];
    let answer = stream.answer();
    let asks = stream.fill();
    if stream.send(asks).is_err() {
        // 연결이 끊겼다. 탐색기의 다음 요청이 같은 까닭으로 실패한다.
        stream.done = true;
    }
    let (reader, list_id) = (stream.reader, stream.list_id);
    ahead.keep(i, &answer);
    let _ = ahead.next_files(conn, list_id);
    ahead.fetch(conn);
    Some((reader?, answer?))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 보내는 쪽을 흉내 내 `sizes`대로 읽고, 읽은 내용과 한꺼번에 떠 있던 요청의 최댓값을 돌려준다.
    fn read_all(file: &[u8], size: usize, seek_at: Option<u64>) -> (Vec<u8>, usize) {
        let mut stream = Stream::new(1, 1, 0, (true, 9));
        let mut line = VecDeque::new();
        let (mut out, mut most, mut seek_at) = (vec![], 0, seek_at);
        let mut pos = 0;
        loop {
            line.extend(stream.read(pos, size));
            let (flags, data) = loop {
                most = most.max(line.len());
                if let Some(answer) = stream.answer() {
                    break answer;
                }
                let (at, n) = line.pop_front().expect("기다리는데 청한 것이 없다");
                let from = (at as usize).min(file.len());
                let to = (from + n).min(file.len());
                stream.arrive(true, file[from..to].to_vec());
                line.extend(stream.fill());
            };
            assert_eq!(flags, CB_RESPONSE_OK);
            out.truncate(pos as usize);
            pos += data.len() as u64;
            out.extend(&data);
            if data.len() < size {
                return (out, most);
            }
            if seek_at.map_or(false, |at| pos >= at) {
                seek_at = None;
                pos = size as u64;
            }
        }
    }

    #[test]
    fn reading_ahead_gives_the_same_file() {
        let file: Vec<u8> = (0..5_000_003u32).map(|i| (i * 7 + i / 251) as u8).collect();
        for size in [4096, 65536, BLOCK, 1_000_000, 16 << 20] {
            for seek_at in [None, Some(2_000_000)] {
                let (out, most) = read_all(&file, size, seek_at);
                assert!(out == file, "{size} {seek_at:?}");
                assert!(size > file.len() || most > 1, "{size}: 미리 청하지 않았다");
            }
        }
        // 작은 파일에는 필요 없는 요청을 더 보내지 않는다.
        assert_eq!(read_all(&file[..1000], 65536, None).1, 1);
    }

    fn requested(
        rx: &mut hbb_common::tokio::sync::mpsc::UnboundedReceiver<ClipboardFile>,
    ) -> Vec<(i32, i32, i32)> {
        let mut asks = vec![];
        while let Ok(clip) = rx.try_recv() {
            // 함께 도는 다른 시험이 모든 연결에 보내는 알림은 건너뛴다.
            if let ClipboardFile::FileContentsRequest {
                stream_id,
                list_index,
                dw_flags,
                ..
            } = clip
            {
                asks.push((stream_id, list_index, dw_flags));
            }
        }
        asks
    }

    #[test]
    fn next_files_are_asked_before_they_are_read() {
        let (conn, rx) = crate::get_rx_cliprdr_client("oryx-ahead-files");
        let mut rx = rx.try_lock().unwrap();
        // 파일, 폴더, 빈 파일, 파일
        let mut names = 4u32.to_le_bytes().to_vec();
        for (attributes, size) in [(0x80u32, 5u32), (0x10, 0), (0x80, 0), (0x80, 40_000)] {
            let mut d = vec![0; DESCRIPTOR];
            d[..4].copy_from_slice(&0x4024u32.to_le_bytes());
            d[36..40].copy_from_slice(&attributes.to_le_bytes());
            d[68..72].copy_from_slice(&size.to_le_bytes());
            names.extend(d);
        }
        let read = |stream_id, list_index| {
            let clip = ClipboardFile::FileContentsRequest {
                stream_id,
                list_index,
                dw_flags: FILECONTENTS_RANGE,
                n_position_low: 0,
                n_position_high: 0,
                cb_requested: BLOCK as i32,
                have_clip_data_id: true,
                clip_data_id: list_id(&names),
            };
            request(conn, clip).unwrap()
        };
        let text = b"oryx ".repeat(8000);

        for (turn, new_version) in [true, false].into_iter().enumerate() {
            let turn = turn as i32 * 10;
            list(conn, &names);
            let ask = requested(&mut rx)[0];
            assert_eq!(ask.2 & PACK, PACK);
            let flags = if new_version {
                CB_RESPONSE_OK | PACK
            } else {
                CB_RESPONSE_FAIL
            };
            assert!(response(conn, ask.0, flags, vec![]).is_none());

            assert!(read(turn + 1, 0).is_none());
            let asks = requested(&mut rx);
            assert_eq!(asks.iter().map(|a| a.1).collect::<Vec<_>>(), [0, 3]);
            assert!(asks.iter().all(|a| (a.2 & PACK != 0) == new_version));
            let (flags, data) = if new_version {
                (CB_RESPONSE_OK | PACK, hbb_common::compress::compress(&text))
            } else {
                (CB_RESPONSE_OK, text.clone())
            };
            assert_eq!(
                response(conn, asks[0].0, CB_RESPONSE_OK, b"hello".to_vec()),
                Some((turn + 1, (CB_RESPONSE_OK, b"hello".to_vec())))
            );
            assert!(response(conn, asks[1].0, flags, data).is_none());
            assert_eq!(read(turn + 4, 3), Some((CB_RESPONSE_OK, text.clone())));
            assert!(requested(&mut rx).is_empty());
        }
        drop(rx);
        crate::remove_channel_by_conn_id(conn);
    }

    #[test]
    fn copied_files_are_received_before_the_paste() {
        let (conn, rx) = crate::get_rx_cliprdr_client("oryx-ahead-copied");
        let mut rx = rx.try_lock().unwrap();
        let old: Vec<u8> = (0..700_001u32).map(|i| (i * 7 + i / 251) as u8).collect();
        let new: Vec<u8> = old.iter().map(|b| b ^ 0x5a).collect();
        let names = |stamp: u8| {
            let mut d = vec![0; DESCRIPTOR];
            // wf_cliprdr.c가 보내는 그대로 FD_FILESIZE(0x40)는 켜지 않는다.
            d[..4].copy_from_slice(&0x4024u32.to_le_bytes());
            d[4..20].fill(stamp);
            d[36..40].copy_from_slice(&0x80u32.to_le_bytes());
            d[68..72].copy_from_slice(&(old.len() as u32).to_le_bytes());
            [1u32.to_le_bytes().to_vec(), d].concat()
        };
        // 원격 PC처럼 답하고, 파일 내용을 몇 번 청했는지 돌려준다.
        let mut serve = |file: &[u8], fail_first: bool| {
            let (mut asks, mut answers) = (0, vec![]);
            while let Ok(clip) = rx.try_recv() {
                let ClipboardFile::FileContentsRequest {
                    stream_id,
                    dw_flags: FILECONTENTS_RANGE,
                    n_position_low,
                    cb_requested,
                    ..
                } = clip
                else {
                    continue;
                };
                asks += 1;
                let from = (n_position_low as usize).min(file.len());
                let to = (from + cb_requested as usize).min(file.len());
                let flags = if fail_first && from == 0 && stream_id & OWN != 0 {
                    CB_RESPONSE_FAIL
                } else {
                    CB_RESPONSE_OK
                };
                answers.extend(response(conn, stream_id, flags, file[from..to].to_vec()));
            }
            (asks, answers)
        };
        let read = |names: &[u8], stream_id, pos: usize| {
            let clip = ClipboardFile::FileContentsRequest {
                stream_id,
                list_index: 0,
                dw_flags: FILECONTENTS_RANGE,
                n_position_low: pos as i32,
                n_position_high: 0,
                cb_requested: 300_000,
                have_clip_data_id: true,
                clip_data_id: list_id(names),
            };
            request(conn, clip).unwrap()
        };
        let copy = ClipboardFile::FormatList {
            format_list: vec![(7, DESCRIPTOR_FORMAT.to_owned())],
        };

        copied(conn, &copy);
        assert!(list(conn, &names(1)));
        assert_eq!(serve(&old, false).0, 3);
        for stream_id in [1, 2] {
            ask_list(conn, 7, false).unwrap();
            assert!(!list(conn, &names(1)));
            for pos in (0..old.len()).step_by(300_000) {
                let part = old[pos..].iter().copied().take(300_000).collect();
                assert!(read(&names(1), stream_id, pos) == Some((CB_RESPONSE_OK, part)));
            }
            assert_eq!(serve(&old, false).0, 0);
        }

        // 원본이 바뀌었으면 새로 받는다.
        ask_list(conn, 7, false).unwrap();
        assert!(!list(conn, &names(2)));
        assert!(read(&names(2), 3, 0).is_none());
        let first = (3, (CB_RESPONSE_OK, new[..300_000].to_vec()));
        assert!(serve(&new, false).1 == [first]);

        // 미리 받다가 실패해도 붙여넣기는 이어진다.
        copied(conn, &copy);
        assert!(list(conn, &names(3)));
        assert!(read(&names(3), 4, 0).is_none());
        let first = (4, (CB_RESPONSE_OK, new[..300_000].to_vec()));
        assert!(serve(&new, true).1 == [first]);
        crate::remove_channel_by_conn_id(conn);
    }
}
