//! Oryx: 원격 PC가 저장한 녹화 파일을 제어 PC로도 가져온다.
//!
//! 녹화가 끝나면 원격 PC가 녹화를 켰던 제어 PC에 파일을 알리고(offer), 제어 PC가 한 조각씩 청해(pull) 받는다.
//! 한 번에 한 조각만 오가고 조각 크기를 회선 속도에 맞추므로, 느린 회선에서도 원격 화면이 오래 밀리지 않는다.
//! 받는 중에 창을 닫거나 끊기면 `.part` 파일이 남고, 다음에 접속할 때 원격 PC가 다시 알려 이어서 받는다.

use crate::client::Data;
use base::message_proto::{Message, Misc, OryxRecordFile, OryxRecordPull};
use hbb_common::{bail, chrono::Local, config::LocalConfig, log, tokio::sync::mpsc, ResultType};
use std::{
    collections::VecDeque,
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc::{Receiver, Sender as StdSender},
        Mutex,
    },
    time::{Duration, Instant},
};

const MIN_CHUNK: u32 = 32 << 10;
const MAX_CHUNK: u32 = 2 << 20;
/// 조각 하나가 오가는 데 이 시간쯤 걸리게 크기를 맞춘다.
const CHUNK_TIME: Duration = Duration::from_millis(100);
/// 가져가지 않은 녹화를 기억하는 최대 개수(예전 버전 제어 PC는 가져가지 않는다).
const MAX_READY: usize = 50;
/// 제어 PC에 남은 받다 만 파일을 지우는 기준.
const PART_KEEP: Duration = Duration::from_secs(14 * 24 * 3600);

// ---- 원격 PC ----

struct Viewer {
    conn: i32,
    owner: String,
    tx: Option<crate::server::Sender>,
    started: Option<Instant>,
    stopped: Option<Instant>,
}

struct Ready {
    id: u64,
    path: PathBuf,
    size: u64,
    owner: String,
}

static VIEWERS: Mutex<Vec<Viewer>> = Mutex::new(Vec::new());
static READY: Mutex<Vec<Ready>> = Mutex::new(Vec::new());

fn send(tx: &crate::server::Sender, set: impl FnOnce(&mut Misc)) {
    let mut misc = Misc::new();
    set(&mut misc);
    let mut msg = Message::new();
    msg.set_misc(misc);
    let _ = tx.send((
        hbb_common::tokio::time::Instant::now(),
        std::sync::Arc::new(msg),
    ));
}

fn offer(tx: &crate::server::Sender, r: &Ready) {
    let name = r.path.file_name().map(|n| n.to_string_lossy().to_string());
    send(tx, |m| {
        m.set_oryx_record_offer(OryxRecordFile {
            id: r.id,
            name: name.unwrap_or_default(),
            size: r.size,
            ..Default::default()
        })
    });
}

/// 제어 PC가 접속했다. 지난번에 다 가져가지 못한 녹화가 있으면 다시 알린다.
pub fn on_login(conn: i32, owner: &str, tx: Option<crate::server::Sender>) {
    if owner.is_empty() {
        return;
    }
    if let Some(tx) = tx.as_ref() {
        for r in READY.lock().unwrap().iter().filter(|r| r.owner == owner) {
            offer(tx, r);
        }
    }
    let mut viewers = VIEWERS.lock().unwrap();
    viewers.retain(|v| {
        v.conn != conn
            && (v.tx.is_some() || v.stopped.map_or(false, |t| t.elapsed().as_secs() < 600))
    });
    viewers.push(Viewer {
        conn,
        owner: owner.to_owned(),
        tx,
        started: None,
        stopped: None,
    });
}

pub fn on_status(conn: i32, recording: bool) {
    if let Some(v) = VIEWERS.lock().unwrap().iter_mut().find(|v| v.conn == conn) {
        if recording {
            v.started = Some(Instant::now());
            v.stopped = None;
        } else {
            v.stopped = Some(Instant::now());
        }
    }
}

pub fn on_close(conn: i32) {
    if let Some(v) = VIEWERS.lock().unwrap().iter_mut().find(|v| v.conn == conn) {
        v.tx = None;
        v.stopped.get_or_insert_with(Instant::now);
    }
}

/// 녹화 파일이 완성됐다. `began`부터 지금까지 녹화를 켜고 있던 제어 PC들에 알린다.
pub fn on_saved(path: &Path, began: Instant) {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let size = match std::fs::metadata(path) {
        Ok(m) => m.len(),
        Err(e) => {
            log::warn!("Oryx 녹화 파일을 읽지 못함 {}: {e}", path.display());
            return;
        }
    };
    let viewers = VIEWERS.lock().unwrap();
    let mut owners: Vec<&str> = viewers
        .iter()
        .filter(|v| v.started.is_some() && v.stopped.map_or(true, |t| t >= began))
        .map(|v| v.owner.as_str())
        .collect();
    owners.sort_unstable();
    owners.dedup();
    let mut ready = READY.lock().unwrap();
    for owner in owners {
        let r = Ready {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            path: path.to_owned(),
            size,
            owner: owner.to_owned(),
        };
        for tx in viewers
            .iter()
            .filter(|v| v.owner == owner)
            .filter_map(|v| v.tx.as_ref())
        {
            offer(tx, &r);
        }
        ready.push(r);
    }
    let extra = ready.len().saturating_sub(MAX_READY);
    ready.drain(..extra);
}

/// 제어 PC가 청한 조각을 보낸다. 자기가 녹화한 파일만 받을 수 있다.
pub fn on_pull(conn: i32, pull: OryxRecordPull) {
    let Some((owner, tx)) = VIEWERS
        .lock()
        .unwrap()
        .iter()
        .find(|v| v.conn == conn)
        .and_then(|v| Some((v.owner.clone(), v.tx.clone()?)))
    else {
        return;
    };
    let path = {
        let mut ready = READY.lock().unwrap();
        let at = ready
            .iter()
            .position(|r| r.id == pull.id && r.owner == owner);
        if pull.done {
            if let Some(at) = at {
                ready.remove(at);
            }
            return;
        }
        at.map(|at| ready[at].path.clone())
    };
    std::thread::spawn(move || {
        let data = path.and_then(|p| match read_chunk(&p, pull.offset, pull.len) {
            Ok(data) => Some(data),
            Err(e) => {
                log::warn!("Oryx 녹화 파일을 읽지 못함 {}: {e}", p.display());
                READY.lock().unwrap().retain(|r| r.id != pull.id);
                None
            }
        });
        send(&tx, |m| {
            m.set_oryx_record_data(OryxRecordFile {
                id: pull.id,
                offset: pull.offset,
                gone: data.is_none(),
                data: data.unwrap_or_default().into(),
                ..Default::default()
            })
        });
    });
}

fn read_chunk(path: &Path, offset: u64, len: u32) -> std::io::Result<Vec<u8>> {
    let mut f = File::open(path)?;
    f.seek(SeekFrom::Start(offset))?;
    let mut data = Vec::new();
    f.take(len.min(MAX_CHUNK) as u64).read_to_end(&mut data)?;
    Ok(data)
}

// ---- 제어 PC ----

enum Incoming {
    Offer(OryxRecordFile),
    Data(OryxRecordFile),
}

/// 접속 하나가 받는 녹화들. 접속이 끝나 이 값이 없어지면 받는 스레드도 멈춘다.
#[derive(Default)]
pub struct Copier {
    tx: Option<StdSender<Incoming>>,
}

impl Copier {
    /// `notify`는 화면에 알릴 말: "start|이름|크기", "done|저장한 경로", "fail|이유".
    pub fn on_offer(
        &mut self,
        file: OryxRecordFile,
        peer: String,
        sender: mpsc::UnboundedSender<Data>,
        notify: impl Fn(String) + Send + 'static,
    ) {
        let pull = move |p: OryxRecordPull| {
            let mut misc = Misc::new();
            misc.set_oryx_record_pull(p);
            let mut msg = Message::new();
            msg.set_misc(misc);
            sender.send(Data::Message(msg)).ok();
        };
        if !auto_save() {
            pull(done(file.id));
            return;
        }
        let tx = self.tx.get_or_insert_with(|| {
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || copy_all(&rx, &local_dir(), &peer, pull, notify));
            tx
        });
        tx.send(Incoming::Offer(file)).ok();
    }

    pub fn on_data(&self, data: OryxRecordFile) {
        if let Some(tx) = self.tx.as_ref() {
            tx.send(Incoming::Data(data)).ok();
        }
    }
}

fn done(id: u64) -> OryxRecordPull {
    OryxRecordPull {
        id,
        done: true,
        ..Default::default()
    }
}

/// 캡처와 같은 설정을 따른다(flutter `oryxCaptureAutoSave`, `oryxLocalCaptureDir`).
fn auto_save() -> bool {
    match LocalConfig::get_option("oryx-capture-autosave").as_str() {
        "" => cfg!(windows),
        v => v == "Y",
    }
}

fn local_dir() -> PathBuf {
    let v = LocalConfig::get_option("oryx-capture-local-dir");
    PathBuf::from(if v.is_empty() {
        crate::oryx::DEFAULT_CAPTURE_DIR.to_owned()
    } else {
        v
    })
}

fn copy_all(
    rx: &Receiver<Incoming>,
    dir: &Path,
    peer: &str,
    pull: impl Fn(OryxRecordPull),
    notify: impl Fn(String),
) {
    let mut waiting = VecDeque::new();
    loop {
        let file = match waiting.pop_front() {
            Some(file) => file,
            None => match rx.recv() {
                Ok(Incoming::Offer(file)) => file,
                Ok(Incoming::Data(_)) => continue,
                Err(_) => return,
            },
        };
        notify(format!("start|{}|{}", file.name, file.size));
        match copy_one(rx, &mut waiting, &file, dir, peer, &pull) {
            Ok(Some(path)) => {
                pull(done(file.id));
                log::info!("Oryx 녹화를 이 PC에 저장: {}", path.display());
                notify(format!("done|{}", path.display()));
            }
            Ok(None) => return,
            Err(e) => {
                log::error!("Oryx 녹화를 이 PC로 가져오지 못함: {e}");
                notify(format!("fail|{e}"));
            }
        }
    }
}

/// 받아서 저장한 경로. 접속이 끝나 다 받지 못했으면 None이고 `.part`를 남긴다.
fn copy_one(
    rx: &Receiver<Incoming>,
    waiting: &mut VecDeque<OryxRecordFile>,
    file: &OryxRecordFile,
    dir: &Path,
    peer: &str,
    pull: &impl Fn(OryxRecordPull),
) -> ResultType<Option<PathBuf>> {
    std::fs::create_dir_all(dir)?;
    remove_old_parts(dir);
    let (day, stem, ext) = checked_name(&file.name);
    let peer: String = peer
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
        .collect();
    let part = dir.join(format!("{stem}.{ext}.{peer}.part"));
    let mut out = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&part)?;
    let mut got = out.metadata()?.len();
    if got > file.size {
        out.set_len(0)?;
        got = 0;
    }
    let mut len = MIN_CHUNK;
    while got < file.size {
        let asked = Instant::now();
        pull(OryxRecordPull {
            id: file.id,
            offset: got,
            len,
            ..Default::default()
        });
        let chunk = loop {
            match rx.recv() {
                Ok(Incoming::Offer(next)) => waiting.push_back(next),
                Ok(Incoming::Data(d)) if d.id == file.id => break d,
                Ok(Incoming::Data(_)) => {}
                Err(_) => return Ok(None),
            }
        };
        if chunk.gone {
            drop(out);
            std::fs::remove_file(&part).ok();
            bail!("the file is no longer on the remote PC");
        }
        let n = chunk.data.len() as u64;
        if chunk.offset != got || n == 0 || n > (len as u64).min(file.size - got) {
            bail!("unexpected data from the remote PC");
        }
        out.write_all(&chunk.data)?;
        got += n;
        let took = asked.elapsed();
        if took < CHUNK_TIME {
            len = (len * 2).min(MAX_CHUNK);
        } else if took > CHUNK_TIME * 2 {
            len = (len / 2).max(MIN_CHUNK);
        }
    }
    drop(out);
    let day = dir.join(day);
    std::fs::create_dir_all(&day)?;
    let mut target = day.join(format!("{stem}.{ext}"));
    let mut n = 2;
    while target.exists() {
        target = day.join(format!("{stem}_{n}.{ext}"));
        n += 1;
    }
    std::fs::rename(&part, &target)?;
    Ok(Some(target))
}

/// 파일명은 원격 PC가 보낸 값이라 `녹화_20261231_093015….webm` 모양이 아니면 쓰지 않는다.
/// 돌려주는 값은 (날짜 폴더, 확장자를 뺀 이름, 확장자).
fn checked_name(name: &str) -> (String, String, &'static str) {
    let ext = if name.ends_with(".mp4") { "mp4" } else { "webm" };
    let stem = name.strip_suffix(ext).and_then(|s| s.strip_suffix('.'));
    if let Some(stem) = stem {
        let day: String = stem
            .strip_prefix("녹화_")
            .unwrap_or_default()
            .chars()
            .take(8)
            .collect();
        if day.len() == 8
            && day.bytes().all(|b| b.is_ascii_digit())
            && stem.len() < 100
            && stem.chars().all(|c| c.is_alphanumeric() || c == '_')
        {
            let day = format!("{}-{}-{}", &day[..4], &day[4..6], &day[6..]);
            return (day, stem.to_owned(), ext);
        }
    }
    let now = Local::now();
    (
        now.format("%Y-%m-%d").to_string(),
        now.format("녹화_%Y%m%d_%H%M%S").to_string(),
        ext,
    )
}

fn remove_old_parts(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .map_or(false, |t| t.elapsed().map_or(false, |d| d > PART_KEEP));
        if old && name.starts_with("녹화_") && name.ends_with(".part") {
            std::fs::remove_file(e.path()).ok();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recording_reaches_the_controlling_pc_even_after_a_disconnect() {
        let root = std::env::temp_dir().join(format!("oryx-record-copy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let src = root.join("녹화_20261231_093015.webm");
        let bytes: Vec<u8> = (0..3_000_000u32).map(|i| (i * 7 % 251) as u8).collect();
        std::fs::write(&src, &bytes).unwrap();
        let mine = root.join("mine");
        let file = OryxRecordFile {
            id: 1,
            name: "녹화_20261231_093015.webm".to_owned(),
            size: bytes.len() as u64,
            ..Default::default()
        };

        // `limit`번째 조각 뒤에 접속이 끊긴다.
        let run = |limit: usize| {
            let (tx, rx) = std::sync::mpsc::channel();
            let tx = std::cell::RefCell::new(Some(tx));
            let asked = std::cell::RefCell::new(Vec::new());
            let pull = |p: OryxRecordPull| {
                asked.borrow_mut().push(p.offset);
                if asked.borrow().len() > limit {
                    tx.borrow_mut().take();
                    return;
                }
                let data = read_chunk(&src, p.offset, p.len).unwrap();
                let reply = OryxRecordFile {
                    id: p.id,
                    offset: p.offset,
                    data: data.into(),
                    ..Default::default()
                };
                if let Some(tx) = tx.borrow().as_ref() {
                    tx.send(Incoming::Data(reply)).unwrap();
                }
            };
            let res = copy_one(&rx, &mut VecDeque::new(), &file, &mine, "123 456", &pull).unwrap();
            let first = asked.borrow()[0];
            (res, first)
        };
        assert_eq!(run(2).0, None);
        let (path, resumed_at) = run(usize::MAX);
        assert!(resumed_at > 0);
        let path = path.unwrap();
        assert_eq!(
            path,
            mine.join("2026-12-31").join("녹화_20261231_093015.webm")
        );
        assert_eq!(std::fs::read(path).unwrap(), bytes);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn file_name_from_the_remote_pc_cannot_leave_the_folder() {
        for bad in [r"..\녹화_20261231_1.webm", "녹화_20261231_a/../b.webm", "a.exe", ""] {
            let (_, stem, ext) = checked_name(bad);
            assert!(stem.starts_with("녹화_") && !stem.contains(['.', '/', '\\']));
            assert_eq!(ext, "webm");
        }
    }
}
