//! 컬렉션 키별 쿠키 jar. `<data>/api-cookies/<sha256(key)>.json`(0600)에 둔다.
//! 도메인·경로·Secure 규칙은 `cookie_store`가 맡는다.
use crate::{ApiError, CookieInfo, CookieList};
use cookie_store::CookieStore;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::unix::fs::DirBuilderExt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

const MAX_JAR_BYTES: u64 = 1024 * 1024;

pub(crate) struct Jars {
    dir: PathBuf,
    open: Mutex<HashMap<String, Arc<Jar>>>,
}

pub(crate) struct Jar {
    dir: PathBuf,
    file_name: String,
    /// Serializes disk persistence/removal (`io_lock -> store` ordering).
    io_lock: Mutex<()>,
    store: Mutex<CookieStore>,
}

fn key_name(key: &str) -> Result<String, ApiError> {
    if key.is_empty() || key.len() > 1024 || key.contains('\0') {
        return Err(ApiError::input("cookieJar", "invalid"));
    }
    Ok(data_encoding::HEXLOWER.encode(&Sha256::digest(key.as_bytes())))
}

impl Jars {
    pub(crate) fn new(dir: PathBuf) -> Self {
        Self {
            dir,
            open: Mutex::default(),
        }
    }

    pub(crate) fn jar(&self, key: &str) -> Result<Arc<Jar>, ApiError> {
        let name = key_name(key)?;
        let mut open = self
            .open
            .lock()
            .map_err(|_| ApiError::input("cookieJar", "busy"))?;
        if let Some(jar) = open.get(&name) {
            return Ok(jar.clone());
        }
        let file_name = format!("{name}.json");
        let store = load_jar_file(&self.dir, &file_name).unwrap_or_default();
        let jar = Arc::new(Jar {
            dir: self.dir.clone(),
            file_name,
            io_lock: Mutex::new(()),
            store: Mutex::new(store),
        });
        open.insert(name, jar.clone());
        Ok(jar)
    }

    pub(crate) fn list(&self, key: &str) -> Result<CookieList, ApiError> {
        let jar = self.jar(key)?;
        let store = jar.lock();
        let cookies = store
            .iter_unexpired()
            .map(|c| CookieInfo {
                name: c.name().to_owned(),
                value: c.value().to_owned(),
                domain: c
                    .domain
                    .as_cow()
                    .map(|d| d.into_owned())
                    .unwrap_or_default(),
                path: c.path.as_ref().to_owned(),
                secure: c.secure().unwrap_or(false),
                http_only: c.http_only().unwrap_or(false),
                expires_ms: match &c.expires {
                    cookie_store::CookieExpiration::AtUtc(t) => {
                        Some((t.unix_timestamp_nanos() / 1_000_000) as i64)
                    }
                    cookie_store::CookieExpiration::SessionEnd => None,
                },
            })
            .collect();
        Ok(CookieList { cookies })
    }

    pub(crate) fn clear(&self, key: &str) -> Result<(), ApiError> {
        let jar = self.jar(key)?;
        let _io = jar.io_lock.lock().unwrap_or_else(|p| p.into_inner());
        jar.lock().clear();
        let dir_fd = match open_dir_nofollow(&jar.dir) {
            Ok(fd) => fd,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(_) => return Err(ApiError::input("cookieJar", "unavailable")),
        };
        match rustix::fs::unlinkat(&dir_fd, &jar.file_name, rustix::fs::AtFlags::empty()) {
            Ok(()) | Err(rustix::io::Errno::NOENT) => Ok(()),
            Err(_) => Err(ApiError::input("cookieJar", "unavailable")),
        }
    }
}

impl Jar {
    fn lock(&self) -> std::sync::MutexGuard<'_, CookieStore> {
        self.store.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// 이 URL에 보낼 jar 쿠키(도메인·경로·Secure 규칙 적용).
    pub(crate) fn values(&self, url: &url::Url) -> Vec<(String, String)> {
        self.lock()
            .get_request_values(url)
            .map(|(n, v)| (n.to_owned(), v.to_owned()))
            .collect()
    }

    pub(crate) fn store(&self, url: &url::Url, headers: &reqwest::header::HeaderMap) {
        let mut store = self.lock();
        for value in headers.get_all(reqwest::header::SET_COOKIE) {
            if let Ok(text) = value.to_str() {
                let _ = store.parse(text, url);
            }
        }
    }

    /// 원자적 교체(0600). 실패는 송신 결과를 바꾸지 않는다.
    pub(crate) fn save(&self) -> std::io::Result<()> {
        let _io = self.io_lock.lock().unwrap_or_else(|p| p.into_inner());
        let mut bytes = Vec::new();
        cookie_store::serde::json::save_incl_expired_and_nonpersistent(&self.lock(), &mut bytes)
            .map_err(|_| std::io::Error::other("serialize cookie jar"))?;
        match std::fs::symlink_metadata(&self.dir) {
            Ok(meta) if meta.file_type().is_symlink() || !meta.is_dir() => {
                return Err(std::io::Error::other("cookie jar directory invalid"));
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                std::fs::DirBuilder::new()
                    .recursive(true)
                    .mode(0o700)
                    .create(&self.dir)?;
            }
            Err(e) => return Err(e),
        }
        let dir_fd = open_dir_nofollow(&self.dir)?;
        let temp_name = format!(".{}.tmp-{}", self.file_name, uuid::Uuid::new_v4().simple());
        let result = (|| -> std::io::Result<()> {
            let fd = rustix::fs::openat(
                &dir_fd,
                &temp_name,
                rustix::fs::OFlags::WRONLY
                    | rustix::fs::OFlags::CREATE
                    | rustix::fs::OFlags::EXCL
                    | rustix::fs::OFlags::NOFOLLOW
                    | rustix::fs::OFlags::CLOEXEC,
                rustix::fs::Mode::from_raw_mode(0o600),
            )
            .map_err(std::io::Error::from)?;
            let mut file = std::fs::File::from(fd);
            file.write_all(&bytes)?;
            file.sync_all()?;
            drop(file);
            rustix::fs::renameat(&dir_fd, &temp_name, &dir_fd, &self.file_name)
                .map_err(std::io::Error::from)?;
            rustix::fs::fsync(&dir_fd).map_err(std::io::Error::from)
        })();
        if result.is_err() {
            let _ = rustix::fs::unlinkat(&dir_fd, &temp_name, rustix::fs::AtFlags::empty());
        }
        result
    }
}

fn open_dir_nofollow(dir: &std::path::Path) -> std::io::Result<rustix::fd::OwnedFd> {
    rustix::fs::open(
        dir,
        rustix::fs::OFlags::RDONLY
            | rustix::fs::OFlags::DIRECTORY
            | rustix::fs::OFlags::NOFOLLOW
            | rustix::fs::OFlags::CLOEXEC,
        rustix::fs::Mode::empty(),
    )
    .map_err(std::io::Error::from)
}

fn load_jar_file(dir: &std::path::Path, file_name: &str) -> Option<CookieStore> {
    let dir_fd = open_dir_nofollow(dir).ok()?;
    let fd = rustix::fs::openat(
        &dir_fd,
        file_name,
        rustix::fs::OFlags::RDONLY
            | rustix::fs::OFlags::NOFOLLOW
            | rustix::fs::OFlags::NONBLOCK
            | rustix::fs::OFlags::CLOEXEC,
        rustix::fs::Mode::empty(),
    )
    .ok()?;
    let file = std::fs::File::from(fd);
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX_JAR_BYTES {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MAX_JAR_BYTES + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MAX_JAR_BYTES {
        return None;
    }
    cookie_store::serde::json::load_all(std::io::Cursor::new(bytes)).ok()
}

/// 요청 Cookie 행을 한 헤더로 순서대로 합친다. jar와 이름이 겹치면 행이 우선한다.
pub(crate) fn header(rows: &[(String, String)], jar: &[(String, String)]) -> Option<String> {
    let mut parts: Vec<String> = jar
        .iter()
        .filter(|(name, _)| !rows.iter().any(|(row, _)| row == name))
        .map(|(n, v)| format!("{n}={v}"))
        .collect();
    parts.extend(rows.iter().map(|(n, v)| format!("{n}={v}")));
    (!parts.is_empty()).then(|| parts.join("; "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn jar_disk_io_serializes_save_and_clear_and_refuses_symlinks() {
        let dir = tempfile::tempdir().expect("tempdir");
        let jars = Jars::new(dir.path().join("cookies"));
        let jar = jars.jar("col").expect("jar");
        let url = url::Url::parse("https://example.invalid/a").expect("url");
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(
            reqwest::header::SET_COOKIE,
            "sid=abc; Path=/".parse().expect("hdr"),
        );
        jar.store(&url, &headers);
        jar.save().expect("save");
        let disk_file = jar.dir.join(&jar.file_name);
        assert!(disk_file.is_file());
        jars.clear("col").expect("clear");
        assert!(!disk_file.exists());

        // A symlink at the cookie jar path is never followed on load.
        let outside = dir.path().join("outside.json");
        std::fs::write(&outside, b"{}").expect("outside");
        let jars2 = Jars::new(dir.path().join("cookies2"));
        std::fs::create_dir_all(dir.path().join("cookies2")).expect("dir");
        let name = key_name("col").expect("key");
        std::os::unix::fs::symlink(
            &outside,
            dir.path().join("cookies2").join(format!("{name}.json")),
        )
        .expect("symlink");
        assert!(jars2.list("col").expect("list").cookies.is_empty());

        // A symlinked parent directory is never followed on load, save, or clear.
        let real_dir = dir.path().join("real-dir");
        std::fs::create_dir_all(&real_dir).expect("real dir");
        let real_file = real_dir.join(format!("{name}.json"));
        std::fs::write(&real_file, b"keep").expect("real file");
        let link_dir = dir.path().join("link-dir");
        std::os::unix::fs::symlink(&real_dir, &link_dir).expect("link dir");
        let jars3 = Jars::new(link_dir);
        let jar3 = jars3.jar("col").expect("jar3");
        assert!(jar3.save().is_err());
        assert!(jars3.clear("col").is_err());
        assert_eq!(std::fs::read(&real_file).expect("untouched"), b"keep");
    }
}
