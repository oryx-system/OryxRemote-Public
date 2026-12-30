//! 터널마다 열려 있는지, 붙은 프로그램이 있는지, 데이터가 오가는지를 센다.
//! '장비 터널' 화면이 `status`를 읽어 '통신 중'을 보여 준다.

#[cfg(windows)]
use hbb_common::{
    bail, log,
    tokio::{select, time::sleep},
};
use hbb_common::{
    tokio::{
        io::{AsyncRead, AsyncWrite, ReadBuf},
        net::tcp::{OwnedReadHalf, OwnedWriteHalf},
    },
    ResultType,
};
#[cfg(windows)]
use std::{path::PathBuf, time::Duration};
use std::{
    collections::HashMap,
    future::Future,
    net::SocketAddr,
    pin::Pin,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc, Mutex,
    },
    task::{Context, Poll},
};

#[derive(Default)]
struct Stat {
    conns: AtomicU64,
    bytes: AtomicU64,
}

lazy_static::lazy_static! {
    static ref OPEN: Mutex<HashMap<SocketAddr, Arc<Stat>>> = Default::default();
}

/// 입구 하나가 열려 있는 동안 들고 있는다.
pub struct Listening(SocketAddr, Arc<Stat>);

pub fn listening(addr: SocketAddr) -> Listening {
    let stat = Arc::new(Stat::default());
    OPEN.lock().unwrap().insert(addr, stat.clone());
    Listening(addr, stat)
}

impl Drop for Listening {
    fn drop(&mut self) {
        let mut open = OPEN.lock().unwrap();
        // 같은 입구를 다시 열었으면 새 것을 지우지 않는다.
        if open.get(&self.0).map_or(false, |s| Arc::ptr_eq(s, &self.1)) {
            open.remove(&self.0);
        }
    }
}

/// 그 입구에 붙은 접속 하나. `entry`는 접속의 이쪽(입구) 주소다.
pub struct Conn(Option<Arc<Stat>>);

pub fn conn(entry: std::io::Result<SocketAddr>) -> Conn {
    let stat = entry
        .ok()
        .and_then(|a| OPEN.lock().unwrap().get(&a).cloned());
    if let Some(s) = &stat {
        s.conns.fetch_add(1, Ordering::Relaxed);
    }
    Conn(stat)
}

impl Conn {
    pub fn add(&self, n: usize) {
        if let Some(s) = &self.0 {
            s.bytes.fetch_add(n as u64, Ordering::Relaxed);
        }
    }
}

impl Drop for Conn {
    fn drop(&mut self) {
        if let Some(s) = &self.0 {
            s.conns.fetch_sub(1, Ordering::Relaxed);
        }
    }
}

/// 오가는 양을 세면서 그대로 넘긴다.
pub struct Metered<T>(T, Arc<Conn>);

pub fn meter(
    (r, w): (OwnedReadHalf, OwnedWriteHalf),
) -> (Metered<OwnedReadHalf>, Metered<OwnedWriteHalf>) {
    let c = Arc::new(conn(r.local_addr()));
    (Metered(r, c.clone()), Metered(w, c))
}

impl<T: AsyncRead + Unpin> AsyncRead for Metered<T> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let before = buf.filled().len();
        let res = Pin::new(&mut self.0).poll_read(cx, buf);
        self.1.add(buf.filled().len().saturating_sub(before));
        res
    }
}

impl<T: AsyncWrite + Unpin> AsyncWrite for Metered<T> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        let res = Pin::new(&mut self.0).poll_write(cx, buf);
        if let Poll::Ready(Ok(n)) = &res {
            self.1.add(*n);
        }
        res
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.0).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Pin::new(&mut self.0).poll_shutdown(cx)
    }
}

/// `{"127.128.0.2:2002": [붙은 접속 수, 오간 바이트 합]}`. 열려 있는 입구만 나온다.
pub fn status() -> String {
    let open = OPEN.lock().unwrap();
    let map: HashMap<String, [u64; 2]> = open
        .iter()
        .map(|(a, s)| {
            let v = [
                s.conns.load(Ordering::Relaxed),
                s.bytes.load(Ordering::Relaxed),
            ];
            (a.to_string(), v)
        })
        .collect();
    serde_json::to_string(&map).unwrap_or_default()
}

/// 업데이트가 시작되면 터널을 닫고 오류로 끝난다. 업데이트 때 끝내지지 않고 남은 옛 프로세스가
/// 입구를 계속 잡고 있어서, PC를 재시작할 때까지 터널을 못 여는 일이 있었다(2026-12-29).
pub async fn until_update(tunnel: impl Future<Output = ResultType<()>>) -> ResultType<()> {
    #[cfg(windows)]
    if let Some(staged) = staged_dir() {
        return close_when_staged(tunnel, staged).await;
    }
    tunnel.await
}

/// 설치 배치(`install_stage_cmds`)가 옛 버전을 끄기 몇 초 전에 새 파일을 복사해 두는 폴더.
#[cfg(windows)]
fn staged_dir() -> Option<PathBuf> {
    let mut dir = std::env::current_exe().ok()?.parent()?.as_os_str().to_owned();
    dir.push(".oryxnew");
    Some(dir.into())
}

#[cfg(windows)]
async fn close_when_staged(
    tunnel: impl Future<Output = ResultType<()>>,
    staged: PathBuf,
) -> ResultType<()> {
    // 설치가 도중에 끊겨 남은 폴더 때문에 터널이 영영 안 열리면 안 되므로, 오래된 폴더는 무시한다.
    let updating = || {
        std::fs::metadata(&staged)
            .and_then(|m| m.created())
            .map_or(false, |t| t.elapsed().map_or(true, |e| e < Duration::from_secs(180)))
    };
    let update = async {
        while !updating() {
            sleep(Duration::from_millis(300)).await;
        }
    };
    select! {
        biased;
        _ = update => {
            log::info!("Oryx: update started, tunnel closed");
            bail!("oryx-tunnel-updating")
        }
        res = tunnel => res,
    }
}

/// 오릭스가 띄우는 다른 프로그램이 이 소켓을 물려받지 않게 한다. 물려받으면 오릭스가 터널을 닫거나
/// 꺼져도 그 프로그램이 끝날 때까지 입구가 풀리지 않는다.
#[cfg(windows)]
pub fn keep_from_children(socket: &impl std::os::windows::io::AsRawSocket) {
    use windows::Win32::Foundation::{
        SetHandleInformation, HANDLE, HANDLE_FLAGS, HANDLE_FLAG_INHERIT,
    };
    let handle = HANDLE(socket.as_raw_socket() as _);
    if let Err(e) = unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0)) } {
        log::warn!("Oryx: tunnel socket stays inheritable: {e}");
    }
}

/// 그 입구를 이미 쓰고 있는 다른 프로그램의 이름. Windows에서는 그대로 열어도 오류가 나지 않고
/// 접속만 그 프로그램으로 가므로, 열기 전에 확인한다.
#[cfg(windows)]
pub fn taken_by(addr: SocketAddr) -> Option<String> {
    use windows::Win32::NetworkManagement::IpHelper::{
        GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER,
    };
    const AF_INET: u32 = 2;
    let SocketAddr::V4(addr) = addr else {
        return None;
    };
    // u32로 잡아야 표의 정렬이 맞는다. 표 앞에는 줄 수(u32)가 있다.
    let mut table: Vec<u32> = Vec::new();
    let mut size = 0u32;
    loop {
        let out = (!table.is_empty()).then(|| table.as_mut_ptr().cast());
        let res = unsafe {
            GetExtendedTcpTable(out, &mut size, false, AF_INET, TCP_TABLE_OWNER_PID_LISTENER, 0)
        };
        match res {
            0 if !table.is_empty() => break,
            0 | 122 => table = vec![0; size as usize / 4 + 64], // ERROR_INSUFFICIENT_BUFFER
            e => {
                log::warn!("Oryx: cannot list listening programs: {e}");
                return None;
            }
        }
        size = (table.len() * 4) as u32;
    }
    let rows = unsafe {
        std::slice::from_raw_parts(
            table.as_ptr().add(1).cast::<MIB_TCPROW_OWNER_PID>(),
            table[0] as usize,
        )
    };
    let ip = u32::from_ne_bytes(addr.ip().octets());
    let pid = rows
        .iter()
        .find(|r| {
            r.dwLocalAddr == ip
                && u16::from_be(r.dwLocalPort as u16) == addr.port()
                && r.dwOwningPid != std::process::id()
        })?
        .dwOwningPid;
    Some(program_name(pid).unwrap_or_else(|| format!("PID {pid}")))
}

#[cfg(windows)]
fn program_name(pid: u32) -> Option<String> {
    use windows::{
        core::PWSTR,
        Win32::{
            Foundation::CloseHandle,
            System::Threading::{
                OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32,
                PROCESS_QUERY_LIMITED_INFORMATION,
            },
        },
    };
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let res = QueryFullProcessImageNameW(
            process,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        );
        CloseHandle(process).ok();
        res.ok()?;
    }
    let path = String::from_utf16_lossy(&buf[..len as usize]);
    path.rsplit('\\').next().map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use hbb_common::tokio::{
        self,
        io::{AsyncReadExt, AsyncWriteExt},
        net::{TcpListener, TcpStream},
    };

    fn stat(addr: &SocketAddr) -> Option<Vec<u64>> {
        let all: HashMap<String, Vec<u64>> = serde_json::from_str(&status()).unwrap();
        all.get(&addr.to_string()).cloned()
    }

    #[tokio::test]
    async fn status_follows_an_entry_from_open_to_close() {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        let open = listening(addr);
        assert_eq!(stat(&addr), Some(vec![0, 0]));

        let mut program = TcpStream::connect(addr).await.unwrap();
        let (mut r, mut w) = meter(l.accept().await.unwrap().0.into_split());
        program.write_all(b"hello").await.unwrap();
        let mut buf = [0u8; 5];
        r.read_exact(&mut buf).await.unwrap();
        w.write_all(b"ok").await.unwrap();
        assert_eq!(stat(&addr), Some(vec![1, 7]));

        drop((r, w));
        assert_eq!(stat(&addr), Some(vec![0, 7]));
        drop(open);
        assert_eq!(stat(&addr), None);
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn an_update_frees_the_entry() {
        let dir = std::env::temp_dir().join(format!("oryx-staged-{}", std::process::id()));
        let l = TcpListener::bind("127.128.0.250:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        keep_from_children(&l);
        let tunnel = async move {
            loop {
                l.accept().await?;
            }
        };
        let closed = tokio::spawn(close_when_staged(tunnel, dir.clone()));
        sleep(Duration::from_millis(500)).await;
        assert!(TcpStream::connect(addr).await.is_ok());

        std::fs::create_dir(&dir).unwrap();
        let res = tokio::time::timeout(Duration::from_secs(2), closed).await;
        std::fs::remove_dir(&dir).unwrap();
        assert!(res.unwrap().unwrap().is_err());
        assert!(TcpListener::bind(addr).await.is_ok());
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn a_program_started_by_oryx_does_not_hold_the_entry() {
        let l = TcpListener::bind("127.128.0.252:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        keep_from_children(&l);
        let program = TcpStream::connect(addr).await.unwrap();
        let (conn, _) = l.accept().await.unwrap();
        keep_from_children(&conn);
        let mut child = std::process::Command::new("ping")
            .args(["-n", "30", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        drop((l, conn));
        let mut buf = [0u8; 1];
        let closed = tokio::time::timeout(Duration::from_secs(2), async {
            let mut program = program;
            program.read(&mut buf).await
        })
        .await;
        let reopened = TcpListener::bind(addr).await;
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(closed.is_ok(), "the connection stayed open");
        assert!(reopened.is_ok(), "the entry stayed taken");
    }

    #[cfg(windows)]
    #[test]
    fn an_entry_used_by_another_program_names_it() {
        use std::io::{BufRead, BufReader};
        use std::process::{Command, Stdio};
        let script = "$l=[Net.Sockets.TcpListener]::new([Net.IPAddress]'127.128.0.250',0);\
                      $l.Start();$l.LocalEndpoint.Port;Start-Sleep 30";
        let mut other = Command::new("powershell")
            .args(["-NoProfile", "-Command", script])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut port = String::new();
        BufReader::new(other.stdout.take().unwrap())
            .read_line(&mut port)
            .unwrap();
        let port: u16 = port.trim().parse().unwrap();
        let used = taken_by(SocketAddr::from(([127, 128, 0, 250], port)));
        let free = taken_by(SocketAddr::from(([127, 128, 0, 251], port)));
        other.kill().unwrap();
        other.wait().unwrap();
        assert_eq!(used.unwrap().to_lowercase(), "powershell.exe");
        assert_eq!(free, None);
    }
}
