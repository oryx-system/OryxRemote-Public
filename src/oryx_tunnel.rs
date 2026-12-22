//! 터널마다 열려 있는지, 붙은 프로그램이 있는지, 데이터가 오가는지를 센다.
//! '장비 터널' 화면이 `status`를 읽어 '통신 중'을 보여 준다.

use hbb_common::tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    net::tcp::{OwnedReadHalf, OwnedWriteHalf},
};
use std::{
    collections::HashMap,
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

/// `{"127.0.0.2:2002": [붙은 접속 수, 오간 바이트 합]}`. 열려 있는 입구만 나온다.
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
}
