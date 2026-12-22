//! Oryx Remote 자동 업데이트(지시서 4-13).
//!
//! RustDesk의 업데이트는 RustDesk 서버와 GitHub, RustDesk 서명 키에 고정되어 있다.
//! Oryx는 NAS가 내려주는 `oryx-update.json`을 읽고, Oryx 전용 키(ed25519)로 서명을 검증한 뒤
//! 단일 설치 exe를 받아 SHA-256을 확인한다. 설치 실행은 RustDesk의 `update_new_version`을 재사용한다
//! (서비스 권한으로 `설치exe --update`).
//!
//! 배포: `python oryx/release.py` (빌드 번호 증가 → 빌드 → 설치 exe → 서명 → NAS 업로드)

use hbb_common::{
    base64::{engine::general_purpose::STANDARD as B64, Engine},
    bail, log,
    sha2::{Digest, Sha256},
    sodiumoxide::crypto::sign,
    ResultType,
};
use std::{io::Read, path::PathBuf};

/// NAS의 업데이트 파일 제공 포트(oryx-remote 프로젝트의 nginx 컨테이너).
pub const UPDATE_PORT: u16 = 21120;

/// 업데이트 서명 공개키. 개인키는 배포 PC의 `%USERPROFILE%\.oryx\update_signing_key`에만 있다.
const UPDATE_PUBKEY: &str = "oUCNp3jXL5xO1KoX9JDP7rV0UIP22QfHzz1Vy8Ile2s=";

/// 이 빌드의 번호(`oryx/BUILD`). 배포할 때마다 1씩 올린다.
pub fn build_number() -> u32 {
    include_str!("../oryx/BUILD").trim().parse().unwrap_or(0)
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct Manifest {
    pub build: u32,
    pub version: String,
    pub file: String,
    pub size: u64,
    pub sha256: String,
    pub sig: String,
}

impl Manifest {
    /// 서명 대상 문자열. oryx/release.py와 반드시 같아야 한다.
    fn signed_message(&self) -> String {
        format!(
            "oryx-update\n{}\n{}\n{}\n{}\n{}",
            self.build,
            self.version,
            self.file,
            self.size,
            self.sha256.to_lowercase()
        )
    }

    fn verify(&self) -> ResultType<()> {
        let pk_bytes = B64.decode(UPDATE_PUBKEY)?;
        let Some(pk) = sign::PublicKey::from_slice(&pk_bytes) else {
            bail!("invalid update public key");
        };
        let sig_bytes = B64.decode(self.sig.trim())?;
        let Ok(sig) = sign::Signature::from_bytes(&sig_bytes) else {
            bail!("invalid signature encoding");
        };
        if !sign::verify_detached(&sig, self.signed_message().as_bytes(), &pk) {
            bail!("update signature verification failed");
        }
        // 파일 이름에 경로 문자가 섞이면 거부한다.
        if self.file.is_empty()
            || self.file.contains(['/', '\\', ':'])
            || self.file.contains("..")
            || !self.file.to_lowercase().ends_with(".exe")
        {
            bail!("invalid update file name: {}", self.file);
        }
        if self.sha256.len() != 64 || !self.sha256.chars().all(|c| c.is_ascii_hexdigit()) {
            bail!("invalid sha256");
        }
        Ok(())
    }
}

fn base_url() -> Option<String> {
    let server = crate::oryx::rendezvous_server();
    let host = server.split(':').next().unwrap_or("").trim();
    if host.is_empty() {
        return None;
    }
    Some(format!("http://{host}:{UPDATE_PORT}"))
}

/// NAS에 이 빌드보다 새 버전이 있고 서명이 맞으면 그 정보를 돌려준다.
pub fn fetch_newer() -> ResultType<Option<Manifest>> {
    let Some(base) = base_url() else {
        log::info!("Oryx 업데이트: 서버 주소가 없어 확인하지 않습니다");
        return Ok(None);
    };
    let url = format!("{base}/oryx-update.json");
    let client = crate::hbbs_http::create_http_client_with_url(&url);
    let resp = client.get(&url).send()?;
    if !resp.status().is_success() {
        bail!("{} -> {}", url, resp.status());
    }
    let mut text = String::new();
    resp.take(64 * 1024).read_to_string(&mut text)?;
    let m: Manifest = hbb_common::serde_json::from_str(&text)?;
    m.verify()?;
    let current = build_number();
    log::info!(
        "Oryx 업데이트: 현재 빌드 {current}, NAS 빌드 {} ({})",
        m.build,
        m.version
    );
    if m.build <= current {
        return Ok(None);
    }
    Ok(Some(m))
}

fn file_sha256(path: &PathBuf) -> ResultType<String> {
    let mut f = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

/// 설치 exe를 받아 크기와 SHA-256을 확인한 뒤 경로를 돌려준다. 이미 받아 둔 파일이 맞으면 다시 받지 않는다.
pub fn download(m: &Manifest) -> ResultType<PathBuf> {
    let Some(base) = base_url() else {
        bail!("no server");
    };
    let dir = std::env::temp_dir().join("OryxRemoteUpdate");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(&m.file);
    let expected = m.sha256.to_lowercase();
    if path.is_file() && file_sha256(&path).ok().as_deref() == Some(expected.as_str()) {
        return Ok(path);
    }
    let url = format!("{base}/{}", m.file);
    let client = crate::hbbs_http::create_http_client_with_url(&url);
    let resp = client.get(&url).send()?;
    if !resp.status().is_success() {
        bail!("{} -> {}", url, resp.status());
    }
    let tmp = dir.join(format!("{}.part", m.file));
    {
        let mut out = std::fs::File::create(&tmp)?;
        let copied = std::io::copy(&mut resp.take(m.size + 1), &mut out)?;
        if copied != m.size {
            let _ = std::fs::remove_file(&tmp);
            bail!("size mismatch: expected {}, got {copied}", m.size);
        }
    }
    let got = file_sha256(&tmp)?;
    if got != expected {
        let _ = std::fs::remove_file(&tmp);
        bail!("sha256 mismatch");
    }
    let _ = std::fs::remove_file(&path);
    std::fs::rename(&tmp, &path)?;
    log::info!("Oryx 업데이트: {} 받음", path.display());
    Ok(path)
}
