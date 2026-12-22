//! Oryx: 제어 쪽 메뉴 '현장 로그 가져오기'. 현장 PC가 최근 로그를 모아 압축해 보내고, 제어 쪽이 파일로 저장한다.
//! 끊김 원인을 찾을 때 현장에서 로그를 따로 모으지 않아도 되게 한다.

use hbb_common::{compress, config::Config, log};
use std::{
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

/// 이 기간 안에 바뀐 로그 파일만 보낸다.
const RECENT: Duration = Duration::from_secs(3 * 24 * 3600);
/// 압축 전 합계 상한. 넘으면 오래된 파일부터 뺀다(로그는 압축하면 수십 분의 일로 준다).
const MAX_RAW: u64 = 40 << 20;
const SITES_DIR: &str = "sites";

fn recent_files(dir: &Path, out: &mut Vec<(SystemTime, PathBuf)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let now = SystemTime::now();
    for e in entries.flatten() {
        let path = e.path();
        let Ok(meta) = e.metadata() else { continue };
        if meta.is_dir() {
            // 예전에 받아 둔 현장 로그(sites)는 내 로그가 아니므로 뺀다.
            if e.file_name() != SITES_DIR {
                recent_files(&path, out);
            }
        } else if let Ok(modified) = meta.modified() {
            if now.duration_since(modified).map_or(true, |d| d <= RECENT) {
                out.push((modified, path));
            }
        }
    }
}

/// 로그 폴더(서비스·서버 등)와 Oryx 진단 파일을 최신 순으로 묶는다. 각 파일 앞에 경로 머리줄을 붙인 텍스트 하나.
fn bundle() -> Vec<u8> {
    let mut dirs = vec![Config::log_path()];
    #[cfg(windows)]
    dirs.push(
        PathBuf::from(std::env::var("ProgramData").unwrap_or_else(|_| r"C:\ProgramData".to_owned()))
            .join("OryxRemote"),
    );
    let mut files = Vec::new();
    for d in &dirs {
        recent_files(d, &mut files);
    }
    files.sort_by(|a, b| b.0.cmp(&a.0));
    let mut out = Vec::new();
    for (_, path) in files {
        let Ok(data) = std::fs::read(&path) else { continue };
        if (out.len() + data.len()) as u64 > MAX_RAW {
            continue;
        }
        out.extend_from_slice(format!("\n===== {} =====\n", path.display()).as_bytes());
        out.extend_from_slice(&data);
    }
    out
}

/// 현장 PC: 로그를 모아 압축해 제어 쪽에 보낸다.
pub fn site_logs_reply(tx: crate::server::Sender) {
    use base::message_proto::{Message, Misc};
    std::thread::spawn(move || {
        let raw = bundle();
        let packed = compress::compress(&raw);
        crate::oryx::diag(&format!(
            "현장 로그 보냄: {} bytes (압축 {} bytes)",
            raw.len(),
            packed.len()
        ));
        let mut misc = Misc::new();
        misc.set_oryx_site_logs(packed.into());
        let mut msg = Message::new();
        msg.set_misc(misc);
        let _ = tx.send((
            hbb_common::tokio::time::Instant::now(),
            std::sync::Arc::new(msg),
        ));
    });
}

/// 제어 쪽: 받은 현장 로그와 같은 기간의 내 PC 로그를 내 로그 폴더의 `sites` 아래에 나란히 저장한다.
/// 돌려주는 값은 "현장 파일|내 PC 파일" 경로. 화면이 둘을 사용자가 고른 폴더로 옮긴다.
pub fn save_site_logs(peer_id: &str, packed: &[u8]) -> hbb_common::ResultType<String> {
    let raw = compress::decompress(packed);
    if raw.is_empty() {
        hbb_common::bail!("empty site logs");
    }
    let dir = Config::log_path().join(SITES_DIR);
    std::fs::create_dir_all(&dir)?;
    let ts = hbb_common::chrono::Local::now().format("%Y%m%d-%H%M%S");
    let id: String = peer_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .collect();
    let site = dir.join(format!("{id}-{ts}-site.log"));
    std::fs::write(&site, &raw)?;
    let mine = dir.join(format!("{id}-{ts}-mine.log"));
    std::fs::write(&mine, bundle())?;
    log::info!("Oryx: 현장 로그 저장 {} ({} bytes)", site.display(), raw.len());
    Ok(format!("{}|{}", site.display(), mine.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_site_logs_match_what_the_site_sent() {
        let raw = b"\n===== server.log =====\nhello site".to_vec();
        let paths = save_site_logs("123 456", &compress::compress(&raw)).unwrap();
        let (site, mine) = paths.split_once('|').unwrap();
        assert!(site.contains("123456-") && site.ends_with("-site.log"));
        assert!(mine.ends_with("-mine.log") && std::path::Path::new(mine).exists());
        assert_eq!(std::fs::read(site).unwrap(), raw);
        let _ = std::fs::remove_file(site);
        let _ = std::fs::remove_file(mine);
    }
}
