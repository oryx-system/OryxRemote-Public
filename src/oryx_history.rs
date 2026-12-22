//! Oryx: 제어 PC에서 한 원격 작업을 기록하고, 날짜 범위를 골라 보고서(HTML)나 엑셀(CSV)로 뽑는다.
//!
//! 기록은 설정 폴더의 `oryx-history.jsonl`에 한 줄씩 덧붙인다. 같은 id가 여러 번 나오면 마지막 줄이 이긴다.
//! 접속 중에도 바로 적어 두므로, 프로그램이 갑자기 꺼져도 그때까지의 기록은 남는다.

use crate::client::LoginConfigHandler;
use base::message_proto::PeerInfo;
use hbb_common::{
    chrono::{Datelike, Local, NaiveDate, TimeZone},
    config::{Config, LocalConfig, PeerConfig},
    log,
    rendezvous_proto::ConnType,
};
use serde_derive::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    io::Write,
    path::PathBuf,
    sync::Mutex,
};

/// 이보다 짧은 접속은 기록만 하고 메모 창은 띄우지 않는다(잠깐 열었다 닫은 접속까지 묻지 않게).
const PROMPT_MIN_MS: i64 = 60_000;

#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Entry {
    pub id: String,
    pub peer: String,
    /// remote, file, tunnel
    pub kind: String,
    pub site: String,
    pub device: String,
    pub host: String,
    pub start: i64,
    /// 0이면 아직 접속 중이거나 프로그램이 갑자기 꺼졌다.
    pub end: i64,
    pub direct: Option<bool>,
    pub sent: Vec<String>,
    pub received: Vec<String>,
    pub tunnels: Vec<String>,
    pub captures: u32,
    pub records: u32,
    pub logs: u32,
    pub portscans: u32,
    pub draw: bool,
    pub explorer: bool,
    pub osk: bool,
    pub memo: String,
}

lazy_static::lazy_static! {
    static ref ACTIVE: Mutex<HashMap<u64, Entry>> = Default::default();
    static ref PENDING: Mutex<Vec<String>> = Default::default();
    static ref FILE_LOCK: Mutex<()> = Default::default();
}

fn file() -> PathBuf {
    Config::path("oryx-history.jsonl")
}

fn now_ms() -> i64 {
    Local::now().timestamp_millis()
}

fn append(e: &Entry) {
    let _guard = FILE_LOCK.lock().unwrap();
    let line = match hbb_common::serde_json::to_string(e) {
        Ok(l) => l,
        Err(err) => {
            log::warn!("Oryx 작업 이력 변환 실패: {err}");
            return;
        }
    };
    let res = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(file())
        .and_then(|mut f| writeln!(f, "{line}"));
    if let Err(err) = res {
        log::warn!("Oryx 작업 이력 저장 실패: {err}");
    }
}

fn parse(text: &str) -> Vec<Entry> {
    let mut order = Vec::new();
    let mut map: HashMap<String, Entry> = HashMap::new();
    for line in text.lines() {
        // 저장 도중 꺼져 잘린 마지막 줄은 건너뛴다.
        let Ok(e) = hbb_common::serde_json::from_str::<Entry>(line) else {
            continue;
        };
        if !map.contains_key(&e.id) {
            order.push(e.id.clone());
        }
        map.insert(e.id.clone(), e);
    }
    order.into_iter().filter_map(|id| map.remove(&id)).collect()
}

fn load_all() -> Vec<Entry> {
    let _guard = FILE_LOCK.lock().unwrap();
    std::fs::read_to_string(file())
        .map(|t| parse(&t))
        .unwrap_or_default()
}

/// 장비 터널 탭에 저장한 고객사·장비 이름. 없으면 별칭이나 컴퓨터 이름을 쓴다.
fn site_and_device(peer: &str, host: &str) -> (String, String) {
    let equipments = LocalConfig::get_option("oryx-equipments");
    if let Ok(list) = hbb_common::serde_json::from_str::<Vec<hbb_common::serde_json::Value>>(&equipments) {
        for e in list {
            let id = e["peerId"].as_str().unwrap_or_default().replace(' ', "");
            if id == peer {
                return (
                    e["customer"].as_str().unwrap_or_default().to_owned(),
                    e["name"].as_str().unwrap_or_default().to_owned(),
                );
            }
        }
    }
    let alias = PeerConfig::load(peer)
        .options
        .get("alias")
        .cloned()
        .unwrap_or_default();
    if alias.trim().is_empty() {
        (host.to_owned(), String::new())
    } else {
        (alias.trim().to_owned(), host.to_owned())
    }
}

fn update(session: u64, f: impl FnOnce(&mut Entry)) {
    let mut active = ACTIVE.lock().unwrap();
    if let Some(e) = active.get_mut(&session) {
        f(e);
        append(e);
    }
}

/// 원격 화면에서 연 터널은 접속 확인을 건너뛰려고 원격 화면과 같은 session_id를 쓴다.
/// 터널을 닫을 때 원격 화면의 기록이 끝나지 않게 따로 센다.
fn active_key(lc: &LoginConfigHandler) -> u64 {
    match lc.conn_type {
        ConnType::PORT_FORWARD | ConnType::RDP => !lc.session_id,
        _ => lc.session_id,
    }
}

/// 로그인에 성공해 원격 PC 정보를 받았을 때. 다시 연결돼도 같은 창이면 같은 기록을 이어 쓴다.
pub fn on_login(lc: &LoginConfigHandler, pi: &PeerInfo) {
    let session = active_key(lc);
    let direct = lc.direct;
    {
        let mut active = ACTIVE.lock().unwrap();
        if let Some(e) = active.get_mut(&session) {
            if e.direct != direct {
                e.direct = direct;
                append(e);
            }
            return;
        }
    }
    let peer = lc.get_id().to_owned();
    let kind = match lc.conn_type {
        ConnType::FILE_TRANSFER => "file",
        ConnType::PORT_FORWARD | ConnType::RDP => "tunnel",
        _ => "remote",
    };
    let (site, device) = site_and_device(&peer, &pi.hostname);
    let tunnels = if kind == "tunnel" {
        PeerConfig::load(&peer)
            .port_forwards
            .iter()
            .map(|(_, ip, port)| format!("{ip}:{port}"))
            .collect()
    } else {
        Vec::new()
    };
    let start = now_ms();
    let e = Entry {
        id: format!("{start}-{session}"),
        peer,
        kind: kind.to_owned(),
        site,
        device,
        host: pi.hostname.clone(),
        start,
        direct,
        tunnels,
        ..Default::default()
    };
    append(&e);
    ACTIVE.lock().unwrap().insert(session, e);
}

pub fn on_close(lc: &LoginConfigHandler) {
    let session = active_key(lc);
    let Some(mut e) = ACTIVE.lock().unwrap().remove(&session) else {
        return;
    };
    e.end = now_ms();
    append(&e);
    if e.end - e.start >= PROMPT_MIN_MS {
        PENDING.lock().unwrap().push(e.id);
    }
}

/// 그리기·트레일 좌표는 초당 수십 번 오므로 이력 파일에 쓰지 않는다.
fn is_stroke(what: &str) -> bool {
    what.starts_with("draw:") && what != "draw:on"
}

pub fn on_launch(session: u64, what: &str) {
    if is_stroke(what) {
        return;
    }
    update(session, |e| match what {
        "explorer" => e.explorer = true,
        "osk" => e.osk = true,
        "sitelogs" => e.logs += 1,
        "draw:on" => e.draw = true,
        w if w.starts_with("portscan:") => e.portscans += 1,
        _ => {}
    });
}

pub fn on_capture(session: u64) {
    update(session, |e| e.captures += 1);
}

pub fn on_record(session: u64, start: bool) {
    if start {
        update(session, |e| e.records += 1);
    }
}

/// 보낼 때 path는 이쪽 경로, 받을 때는 원격 경로다. 이름만 남긴다.
pub fn on_files(session: u64, path: &str, is_remote: bool) {
    let name = path
        .trim_end_matches(['\\', '/'])
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(path)
        .to_owned();
    update(session, |e| {
        if is_remote {
            e.received.push(name);
        } else {
            e.sent.push(name);
        }
    });
}

fn recent_memos(all: &[Entry], peer: &str, skip: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for e in all.iter().rev() {
        if e.peer == peer && e.id != skip && !e.memo.trim().is_empty() && !out.contains(&e.memo) {
            out.push(e.memo.clone());
            if out.len() == 3 {
                break;
            }
        }
    }
    out
}

fn to_json(e: &Entry, extra: &[(&str, hbb_common::serde_json::Value)]) -> hbb_common::serde_json::Value {
    let mut v = hbb_common::serde_json::to_value(e).unwrap_or_default();
    v["uses"] = uses(e).into();
    for (k, x) in extra {
        v[*k] = x.clone();
    }
    v
}

/// 메모를 물을 접속이 있으면 하나 꺼내 준다(메인 창이 1초마다 묻는다).
pub fn take_prompt() -> String {
    let Some(id) = ({
        let mut p = PENDING.lock().unwrap();
        if p.is_empty() {
            None
        } else {
            Some(p.remove(0))
        }
    }) else {
        return String::new();
    };
    let all = load_all();
    let Some(e) = all.iter().find(|e| e.id == id) else {
        return String::new();
    };
    if !e.memo.is_empty() {
        return String::new();
    }
    to_json(e, &[("recent", recent_memos(&all, &e.peer, &e.id).into())]).to_string()
}

pub fn set_memo(id: &str, memo: &str) -> bool {
    let Some(mut e) = load_all().into_iter().find(|e| e.id == id) else {
        return false;
    };
    e.memo = memo.trim().to_owned();
    {
        let mut active = ACTIVE.lock().unwrap();
        if let Some(a) = active.values_mut().find(|a| a.id == id) {
            a.memo = e.memo.clone();
        }
    }
    append(&e);
    true
}

fn day_of(ms: i64) -> NaiveDate {
    Local
        .timestamp_millis_opt(ms)
        .single()
        .map(|t| t.date_naive())
        .unwrap_or_default()
}

fn in_range(all: Vec<Entry>, from: &str, to: &str) -> Vec<Entry> {
    let (Ok(from), Ok(to)) = (
        NaiveDate::parse_from_str(from, "%Y-%m-%d"),
        NaiveDate::parse_from_str(to, "%Y-%m-%d"),
    ) else {
        return Vec::new();
    };
    let mut out: Vec<Entry> = all
        .into_iter()
        .filter(|e| {
            let d = day_of(e.start);
            d >= from && d <= to
        })
        .collect();
    out.sort_by_key(|e| e.start);
    out
}

/// from, to: "YYYY-MM-DD" (둘 다 포함). 시작 시각 순서의 JSON 배열.
pub fn list(from: &str, to: &str) -> String {
    let v: Vec<_> = in_range(load_all(), from, to)
        .iter()
        .map(|e| to_json(e, &[("minutes", minutes(e).into())]))
        .collect();
    hbb_common::serde_json::Value::from(v).to_string()
}

fn minutes(e: &Entry) -> i64 {
    let end = if e.end > 0 { e.end } else { e.start };
    ((end - e.start) as f64 / 60_000.0).round() as i64
}

fn fmt_minutes(m: i64) -> String {
    match m {
        0 => "1분 미만".to_owned(),
        m if m < 60 => format!("{m}분"),
        m if m % 60 == 0 => format!("{}시간", m / 60),
        m => format!("{}시간 {}분", m / 60, m % 60),
    }
}

/// '사용 기능' 한 줄 요약. 목록·보고서·엑셀이 모두 이 글을 쓴다.
pub fn uses(e: &Entry) -> String {
    let mut v: Vec<String> = Vec::new();
    if !e.sent.is_empty() {
        v.push(format!("파일 {}개 보냄", e.sent.len()));
    }
    if !e.received.is_empty() {
        v.push(format!("파일 {}개 받음", e.received.len()));
    }
    if !e.tunnels.is_empty() {
        v.push(format!("장비 터널 {}", e.tunnels.join(", ")));
    }
    if e.captures > 0 {
        v.push(format!("캡처 {}장", e.captures));
    }
    if e.records > 0 {
        v.push(format!("녹화 {}개", e.records));
    }
    if e.logs > 0 {
        v.push("현장 로그".to_owned());
    }
    if e.portscans > 0 {
        v.push("포트 찾기".to_owned());
    }
    if e.draw {
        v.push("그리기".to_owned());
    }
    if e.explorer {
        v.push("탐색기".to_owned());
    }
    if e.osk {
        v.push("화상 키보드".to_owned());
    }
    if e.kind == "file" && v.is_empty() {
        v.push("파일 전송 창".to_owned());
    }
    v.join(" · ")
}

fn site_label(e: &Entry) -> String {
    if e.site.trim().is_empty() {
        e.peer.clone()
    } else {
        e.site.clone()
    }
}

fn hhmm(ms: i64) -> String {
    Local
        .timestamp_millis_opt(ms)
        .single()
        .map(|t| t.format("%H:%M").to_string())
        .unwrap_or_default()
}

fn weekday(d: NaiveDate) -> &'static str {
    ["월", "화", "수", "목", "금", "토", "일"][d.weekday().num_days_from_monday() as usize]
}

fn day_title(d: NaiveDate) -> String {
    format!("{}년 {}월 {}일 ({})", d.year(), d.month(), d.day(), weekday(d))
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn time_range(e: &Entry) -> String {
    if e.end > 0 {
        format!("{} ~ {}", hhmm(e.start), hhmm(e.end))
    } else {
        format!("{} ~<span class=\"noend\">끝 시각 없음</span>", hhmm(e.start))
    }
}

fn total(list: &[&Entry]) -> i64 {
    list.iter().map(|e| minutes(e)).sum()
}

fn item_html(e: &Entry) -> String {
    let mut auto: Vec<String> = Vec::new();
    if !e.sent.is_empty() {
        auto.push(format!("보낸 파일: {}", esc(&e.sent.join(", "))));
    }
    if !e.received.is_empty() {
        auto.push(format!("받은 파일: {}", esc(&e.received.join(", "))));
    }
    let rest: Vec<String> = uses(&Entry {
        sent: vec![],
        received: vec![],
        ..e.clone()
    })
    .split(" · ")
    .filter(|s| !s.is_empty())
    .map(esc)
    .collect();
    if !rest.is_empty() {
        auto.push(rest.join(" · "));
    }
    let work = if e.memo.trim().is_empty() {
        "<div class=\"work nomemo\">작업 내용 없음</div>".to_owned()
    } else {
        format!("<div class=\"work\">{}</div>", esc(&e.memo).replace('\n', "<br>"))
    };
    format!(
        "<div class=\"item\"><div class=\"tm\">{}<div>{}</div></div><div>{}<div class=\"auto\">{}</div></div></div>",
        time_range(e),
        fmt_minutes(minutes(e)),
        work,
        auto.join("<br>")
    )
}

const STYLE: &str = r#"body{margin:0;background:#f3f4f6;font-family:"Malgun Gothic","Segoe UI",sans-serif;color:#1f2328}
.paper{background:#fff;padding:28px 32px;max-width:780px;margin:16px auto;box-sizing:border-box;box-shadow:0 1px 4px rgba(0,0,0,.15)}
.ph{display:flex;justify-content:space-between;align-items:flex-start;gap:16px;border-bottom:2px solid #1f2328;padding-bottom:12px}
.brand{display:flex;align-items:center;gap:6px;font-size:12px;color:#666;margin-bottom:8px}
.brand img{width:18px;height:18px}
h1{font-size:21px;margin:0}
.meta{font-size:12px;color:#555;margin-top:4px}
.sign{border-collapse:collapse;font-size:12px}
.sign td{border:1px solid #999;width:58px;text-align:center;padding:2px}
.sign tr:last-child td{height:38px}
.totals{display:flex;gap:28px;font-size:13px;margin:14px 0 4px;flex-wrap:wrap}
.totals b{font-size:16px;margin-left:4px}
.target{font-size:14px;margin-top:8px}
.target span{font-size:12px;color:#666;margin-left:6px}
h3{font-size:15px;margin:26px 0 0;padding:6px 8px;background:#f2f4f7}
h3 span{font-weight:400;font-size:12px;color:#666}
.items{margin-top:14px}
.item{display:grid;grid-template-columns:110px 1fr;gap:4px 14px;font-size:13px;margin:0 0 12px;break-inside:avoid}
.tm{font-weight:700;white-space:nowrap}
.tm div{font-weight:400;color:#666;font-size:12px}
.noend{display:block;font-weight:400;color:#999;font-size:12px}
.bar{max-width:780px;margin:16px auto 0;display:flex;justify-content:flex-end;align-items:center;gap:10px;font-size:12px;color:#666}
.bar button{font:inherit;font-size:13px;padding:6px 14px;border:1px solid #1f2328;background:#1f2328;color:#fff;border-radius:4px;cursor:pointer}
.bar button:hover{background:#3a3f45}
.work{margin:3px 0;white-space:pre-wrap}
.auto{font-size:12px;color:#555;line-height:1.6}
.nomemo{color:#999}
.foot{margin-top:18px;font-size:11px;color:#888;border-top:1px solid #e1e4e8;padding-top:6px}
@media print{body{background:#fff}.paper{box-shadow:none;margin:0;max-width:none}.bar{display:none}}"#;

/// 원격 PC 한 대의 보고서. 이름은 그 PC의 가장 최근 기록을 따른다.
fn report_html(list: &[Entry], from: NaiveDate, to: NaiveDate, peer: &str, pc: &str) -> String {
    let refs: Vec<&Entry> = list.iter().collect();
    let daily = from == to;
    let (title, when) = if daily {
        ("원격 지원 일일 보고서", day_title(from))
    } else {
        (
            "원격 지원 기간 보고서",
            format!(
                "{} ~ {} ({}일)",
                day_title(from),
                day_title(to),
                (to - from).num_days() + 1
            ),
        )
    };
    let target = match list.last() {
        Some(e) if !e.device.is_empty() && e.device != site_label(e) => {
            format!("{} · {}", site_label(e), e.device)
        }
        Some(e) => site_label(e),
        None => peer.to_owned(),
    };
    let logo = format!(
        "data:image/png;base64,{}",
        crate::encode64(include_bytes!("../flutter/assets/icon.png"))
    );
    let mut body = format!(
        "<div class=\"ph\"><div><div class=\"brand\"><img src=\"{logo}\">Oryx Remote</div><h1>{title}</h1><div class=\"meta\">{}</div><div class=\"target\">대상 PC <b>{}</b> <span>ID {} · 제어 PC {}</span></div></div><table class=\"sign\"><tr><td>담당</td><td>확인</td></tr><tr><td></td><td></td></tr></table></div><div class=\"totals\"><div>접속<b>{}건</b></div><div>작업 시간<b>{}</b></div></div>",
        esc(&when),
        esc(&target),
        esc(peer),
        esc(pc),
        list.len(),
        fmt_minutes(total(&refs)),
    );
    if list.is_empty() {
        body += "<p>이 기간에 기록된 원격 작업이 없습니다.</p>";
    } else if daily {
        body += "<div class=\"items\">";
        for e in list {
            body += &item_html(e);
        }
        body += "</div>";
    } else {
        let mut d = from;
        while d <= to {
            let day: Vec<&Entry> = list.iter().filter(|e| day_of(e.start) == d).collect();
            if !day.is_empty() {
                body += &format!(
                    "<h3>{} <span>· {}건 · {}</span></h3><div class=\"items\">",
                    day_title(d),
                    day.len(),
                    fmt_minutes(total(&day))
                );
                for e in day {
                    body += &item_html(e);
                }
                body += "</div>";
            }
            match d.succ_opt() {
                Some(n) => d = n,
                None => break,
            }
        }
    }
    body += "<div class=\"foot\">시간과 사용 기능은 Oryx Remote가 자동으로 기록했고, 작업 내용은 담당자가 적었습니다.</div>";
    format!(
        "<!doctype html><html lang=\"ko\"><head><meta charset=\"utf-8\"><title>{title} {}</title><style>{STYLE}</style></head><body><div class=\"bar\">PDF로 받으려면 인쇄 창에서 대상을 'PDF로 저장'으로 고르세요.<button onclick=\"window.print()\">인쇄 / PDF 저장</button></div><div class=\"paper\">{body}</div></body></html>",
        esc(&when)
    )
}

fn csv_field(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

fn report_csv(list: &[Entry]) -> String {
    // 엑셀이 한글을 깨뜨리지 않게 BOM을 붙인다.
    let mut s = String::from("\u{feff}날짜,시작,끝,소요(분),현장,장비,ID,종류,사용 기능,보낸 파일,받은 파일,작업 내용\r\n");
    for e in list {
        let kind = match e.kind.as_str() {
            "file" => "파일 전송",
            "tunnel" => "장비 터널",
            _ => "원격 제어",
        };
        let row = [
            day_of(e.start).format("%Y-%m-%d").to_string(),
            hhmm(e.start),
            if e.end > 0 { hhmm(e.end) } else { String::new() },
            minutes(e).to_string(),
            site_label(e),
            e.device.clone(),
            e.peer.clone(),
            kind.to_owned(),
            uses(e),
            e.sent.join(", "),
            e.received.join(", "),
            e.memo.clone(),
        ];
        s += &row.iter().map(|f| csv_field(f)).collect::<Vec<_>>().join(",");
        s += "\r\n";
    }
    s
}

fn report_dir() -> PathBuf {
    let base = hbb_common::directories_next::UserDirs::new()
        .and_then(|u| u.document_dir().map(|d| d.to_path_buf()))
        .unwrap_or_else(std::env::temp_dir);
    base.join("Oryx Remote 보고서")
}

/// 원격 PC(peer) 한 대의 보고서를 문서 폴더에 저장하고 그 경로를 돌려준다. 실패하면 빈 문자열.
pub fn report(from: &str, to: &str, peer: &str, csv: bool) -> String {
    let (Ok(f), Ok(t)) = (
        NaiveDate::parse_from_str(from, "%Y-%m-%d"),
        NaiveDate::parse_from_str(to, "%Y-%m-%d"),
    ) else {
        return String::new();
    };
    let mut list = in_range(load_all(), from, to);
    list.retain(|e| e.peer == peer);
    let dir = report_dir();
    let span = if f == t {
        from.to_owned()
    } else {
        format!("{from}_{to}")
    };
    let pc_name = match list.last() {
        Some(e) if !e.device.is_empty() => format!("{}_{}", site_label(e), e.device),
        Some(e) => site_label(e),
        None => peer.to_owned(),
    };
    let safe: String = pc_name
        .chars()
        .map(|c| if r#"\/:*?"<>|"#.contains(c) { '_' } else { c })
        .collect();
    let name = format!("원격지원_{safe}_{span}");
    let (path, text) = if csv {
        (dir.join(format!("{name}.csv")), report_csv(&list))
    } else {
        let pc = crate::common::hostname();
        (dir.join(format!("{name}.html")), report_html(&list, f, t, peer, &pc))
    };
    let res = std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&path, text));
    match res {
        Ok(()) => path.to_string_lossy().to_string(),
        Err(err) => {
            log::warn!("Oryx 보고서 저장 실패 {}: {err}", path.display());
            String::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, site: &str, start: i64, mins: i64, memo: &str) -> Entry {
        Entry {
            id: id.to_owned(),
            peer: "123".to_owned(),
            kind: "remote".to_owned(),
            site: site.to_owned(),
            start,
            end: start + mins * 60_000,
            memo: memo.to_owned(),
            ..Default::default()
        }
    }

    #[test]
    fn pointer_positions_are_not_written_to_the_history() {
        assert!(is_stroke("draw:t,10,20"));
        assert!(is_stroke("draw:ton,1,10,1500"));
        assert!(is_stroke("draw:m,10,20"));
        assert!(!is_stroke("draw:on"));
        assert!(!is_stroke("explorer"));
    }

    #[test]
    fn later_lines_win_and_a_cut_off_line_is_skipped() {
        let mut a = entry("a", "OO제약", 1, 47, "");
        let first = hbb_common::serde_json::to_string(&a).unwrap();
        a.memo = "레시피 교체".to_owned();
        let second = hbb_common::serde_json::to_string(&a).unwrap();
        let text = format!("{first}\n{second}\n{{\"id\":\"b\",\"pe");
        let all = parse(&text);
        assert_eq!(all, vec![a]);
    }

    #[test]
    fn daily_report_names_the_remote_pc_and_lists_its_work() {
        let day = NaiveDate::from_ymd_opt(2026, 12, 3).unwrap();
        let t = |h: u32, m: u32| {
            Local
                .from_local_datetime(&day.and_hms_opt(h, m, 0).unwrap())
                .unwrap()
                .timestamp_millis()
        };
        let mut a = entry("a", "OO제약 1공장", t(14, 5), 47, "레시피 파일 교체");
        a.sent = vec!["recipe_A12.csv".to_owned()];
        let b = entry("b", "OO제약 1공장", t(10, 20), 58, "");
        let html = report_html(&[b, a], day, day, "123", "OFFICE-01");
        assert!(html.contains("원격 지원 일일 보고서"));
        assert!(html.contains("대상 PC <b>OO제약 1공장</b> <span>ID 123"));
        assert!(html.contains("2026년 12월 3일 (목)"));
        assert!(html.contains("<b>2건</b>"));
        assert!(html.contains("1시간 45분"));
        assert!(html.contains("레시피 파일 교체"));
        assert!(html.contains("보낸 파일: recipe_A12.csv"));
        assert!(html.contains("작업 내용 없음"));
    }

    #[test]
    fn closing_a_tunnel_opened_from_the_screen_keeps_the_screen_record() {
        let key = |conn_type| {
            let mut lc = LoginConfigHandler::default();
            lc.session_id = 7;
            lc.conn_type = conn_type;
            active_key(&lc)
        };
        assert_ne!(key(ConnType::PORT_FORWARD), key(ConnType::DEFAULT_CONN));
    }
}
