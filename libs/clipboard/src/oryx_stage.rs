//! Oryx: 받은 파일 내용을 이 PC의 임시 파일에 두었다가 붙여넣을 때 바로 준다. 원격 PC에서 복사하면
//! 붙여넣기 전에 미리 받고, 한 번 붙여넣은 파일을 또 붙여넣을 때는 다시 받지 않는다.
//! 목록 번호(oryx_ahead의 `list_id`)에는 복사할 때마다 다른 값과 파일의 크기·시각이 들어 있다.
//! 붙여넣을 때마다 목록을 새로 받으므로, 그 사이 파일이 바뀌었으면 번호가 달라져 쓰이지 않는다.

use hbb_common::log;
use std::{
    collections::VecDeque,
    fs::{File, OpenOptions},
    io,
    os::windows::{
        ffi::OsStrExt,
        fs::{FileExt, OpenOptionsExt},
    },
    path::Path,
    sync::atomic::{AtomicU32, Ordering},
    time::{Duration, Instant},
};

/// 붙여넣지 않을 수도 있는 것을 미리 받는 한도.
const MAX_FETCH: u64 = 1 << 30;
const MAX_KEEP: u64 = 4 << 30;
const MIN_FREE: u64 = 5 << 30;

/// 미리 받는 조각 하나.
#[derive(Clone, Copy)]
pub(crate) struct Ask {
    pub index: usize,
    pub pos: u64,
    pub size: usize,
}

struct Fetch {
    stream: i32,
    /// 다음에 청할 곳.
    index: usize,
    pos: u64,
    /// 답은 청한 차례대로 온다.
    waiting: VecDeque<(Ask, Instant)>,
    window: usize,
    fastest: Duration,
    /// 탐색기가 기다리는 (스트림 번호, 조각).
    want: Option<(i32, Ask)>,
}

pub(crate) struct Stage {
    pub conn: i32,
    pub id: i32,
    sizes: Vec<u64>,
    /// 임시 파일에서 각 파일이 시작하는 곳.
    starts: Vec<u64>,
    /// 각 파일을 앞에서부터 받아 둔 만큼.
    got: Vec<u64>,
    file: File,
    fetch: Option<Fetch>,
}

fn temp_file() -> io::Result<File> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    const FILE_ATTRIBUTE_TEMPORARY: u32 = 0x100;
    // 프로그램이 갑자기 꺼져도 윈도우가 지운다.
    const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
    let name = format!(
        "oryx-paste-{}-{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .share_mode(0)
        .attributes(FILE_ATTRIBUTE_TEMPORARY)
        .custom_flags(FILE_FLAG_DELETE_ON_CLOSE)
        .open(std::env::temp_dir().join(name))
}

fn free_space(dir: &Path) -> u64 {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetDiskFreeSpaceExW(dir: *const u16, free: *mut u64, a: *mut u64, b: *mut u64) -> i32;
    }
    let dir: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
    let mut free = 0;
    let null = std::ptr::null_mut();
    if unsafe { GetDiskFreeSpaceExW(dir.as_ptr(), &mut free, null, null) } == 0 {
        return 0;
    }
    free
}

impl Stage {
    pub fn new(conn: i32, id: i32, sizes: &[u64]) -> Option<Self> {
        let mut total = 0u64;
        let mut starts = Vec::with_capacity(sizes.len());
        for size in sizes {
            starts.push(total);
            total = total.checked_add(*size)?;
        }
        if total == 0
            || total > MAX_KEEP
            || free_space(&std::env::temp_dir()) < MIN_FREE + 2 * total
        {
            return None;
        }
        let file = match temp_file() {
            Ok(file) => file,
            Err(e) => {
                log::warn!("no paste cache: {e}");
                return None;
            }
        };
        Some(Self {
            conn,
            id,
            got: vec![0; sizes.len()],
            sizes: sizes.to_vec(),
            starts,
            file,
            fetch: None,
        })
    }

    pub fn has(&self, index: usize) -> bool {
        self.sizes
            .get(index)
            .map_or(false, |size| self.got[index] == *size)
    }

    /// 청한 만큼(파일 끝이면 끝까지)을 다 받아 두었을 때만 돌려준다.
    pub fn read(&self, ask: Ask) -> Option<Vec<u8>> {
        let size = *self.sizes.get(ask.index)?;
        let end = ask.pos.checked_add(ask.size as u64)?.min(size);
        if size == 0 || ask.pos > end || self.got[ask.index] < end {
            return None;
        }
        let mut data = vec![0; (end - ask.pos) as usize];
        let (mut done, start) = (0, self.starts[ask.index] + ask.pos);
        while done < data.len() {
            match self.file.seek_read(&mut data[done..], start + done as u64) {
                Ok(n) if n > 0 => done += n,
                _ => return None,
            }
        }
        Some(data)
    }

    /// `pos`부터의 내용을 받아 둔다. 앞이 비어 있으면 두지 않는다.
    pub fn write(&mut self, index: usize, pos: u64, data: &[u8]) -> bool {
        let Some(size) = self.sizes.get(index) else {
            return false;
        };
        let end = pos + data.len() as u64;
        if pos > self.got[index] || end > *size {
            return false;
        }
        let (mut done, start) = (0, self.starts[index] + pos);
        while done < data.len() {
            match self.file.seek_write(&data[done..], start + done as u64) {
                Ok(n) if n > 0 => done += n,
                _ => return false,
            }
        }
        self.got[index] = self.got[index].max(end);
        true
    }

    pub fn start(&mut self, stream: i32) {
        if self.fetch.is_none() && self.sizes.iter().sum::<u64>() <= MAX_FETCH {
            self.fetch = Some(Fetch {
                stream,
                index: 0,
                pos: 0,
                waiting: VecDeque::new(),
                window: 4,
                fastest: Duration::MAX,
                want: None,
            });
        }
    }

    pub fn stream(&self) -> Option<i32> {
        self.fetch.as_ref().map(|f| f.stream)
    }

    /// 지금 청할 조각들. 다 받았으면 끝낸다.
    pub fn asks(&mut self, block: usize) -> Vec<Ask> {
        let mut asks = vec![];
        let Some(f) = &mut self.fetch else {
            return asks;
        };
        while f.waiting.len() < f.window && f.index < self.sizes.len() {
            f.pos = f.pos.max(self.got[f.index]);
            let left = self.sizes[f.index].saturating_sub(f.pos);
            if left == 0 {
                f.index += 1;
                f.pos = 0;
                continue;
            }
            let ask = Ask {
                index: f.index,
                pos: f.pos,
                size: left.min(block as u64) as usize,
            };
            f.pos += ask.size as u64;
            f.waiting.push_back((ask, Instant::now()));
            asks.push(ask);
        }
        if f.waiting.is_empty() && f.index == self.sizes.len() {
            self.fetch = None;
        }
        asks
    }

    /// 탐색기가 청한 조각을 곧 받게 되면 기억해 두고 true.
    pub fn wait_for(&mut self, reader: i32, ask: Ask) -> bool {
        let Some(f) = &mut self.fetch else {
            return false;
        };
        let coming = f.index == ask.index || f.waiting.iter().any(|(a, _)| a.index == ask.index);
        if coming {
            f.want = Some((reader, ask));
        }
        coming
    }

    /// 미리 청한 답이 왔다. 원하던 것이 아니면 false이고, 더 미리 받을 수 없다.
    pub fn arrive(&mut self, data: Option<Vec<u8>>, grow: Duration, shrink: Duration) -> bool {
        let Some(f) = &mut self.fetch else {
            return false;
        };
        let Some((ask, sent)) = f.waiting.pop_front() else {
            return false;
        };
        let took = sent.elapsed();
        f.fastest = f.fastest.min(took);
        let queued = took - f.fastest;
        if queued < grow {
            f.window = (f.window + 1).min(64);
        } else if queued > shrink {
            f.window = (f.window - 1).max(2);
        }
        match data {
            Some(data) if data.len() == ask.size => self.write(ask.index, ask.pos, &data),
            _ => false,
        }
    }

    /// 탐색기가 기다리던 조각이 다 왔으면 돌려준다.
    pub fn answer(&mut self) -> Option<(i32, Vec<u8>)> {
        let (reader, ask) = self.fetch.as_ref()?.want?;
        let data = self.read(ask)?;
        self.fetch.as_mut()?.want = None;
        Some((reader, data))
    }

    /// 미리 받기를 그만둔다. 탐색기가 기다리던 것이 있으면 돌려준다.
    pub fn stop(&mut self) -> Option<(i32, Ask)> {
        self.fetch.take()?.want
    }
}
