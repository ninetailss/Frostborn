use std::collections::HashSet;
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use futures_util::stream::{self, StreamExt};
use sha2::{Digest, Sha256, Sha512};
use tokio::io::AsyncWriteExt;
use uuid::Uuid;

use crate::core::progress::TaskReporter;
use crate::error::AppError;

/// Жёсткий предел на один скачиваемый файл (защита от переполнения диска
/// вредоносным/сломанным сервером, если размер не заявлен в задании).
pub const MAX_SINGLE_FILE_BYTES: u64 = 8 * 1024 * 1024 * 1024;

#[derive(Clone)]
pub struct DownloadJob {
    pub url: String,
    pub destination: PathBuf,
    pub sha1: Option<String>,
    pub sha256: Option<String>,
    pub sha512: Option<String>,
    pub size: Option<u64>,
    pub label: Option<String>,
    /// API-ключ CurseForge для заголовка `x-api-key` (CDN с июля 2026 требует ключ).
    pub api_key: Option<String>,
}

// Ручной Debug: ключ не должен попадать в логи даже при отладочном выводе задания.
impl std::fmt::Debug for DownloadJob {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DownloadJob")
            .field("url", &self.url)
            .field("destination", &self.destination)
            .field("sha1", &self.sha1)
            .field("sha256", &self.sha256)
            .field("sha512", &self.sha512)
            .field("size", &self.size)
            .field("label", &self.label)
            .field("api_key", &self.api_key.as_ref().map(|_| "***"))
            .finish()
    }
}

/// URL указывает на CDN CurseForge (`edge.forgecdn.net`, `mediafilez.forgecdn.net` и т.п.).
pub fn is_curseforge_cdn_url(raw_url: &str) -> bool {
    url::Url::parse(raw_url)
        .ok()
        .and_then(|parsed| parsed.host_str().map(str::to_ascii_lowercase))
        .is_some_and(|host| host == "forgecdn.net" || host.ends_with(".forgecdn.net"))
}

impl DownloadJob {
    #[cfg(test)]
    pub fn new(url: impl Into<String>, destination: PathBuf) -> Self {
        Self {
            url: url.into(),
            destination,
            sha1: None,
            sha256: None,
            sha512: None,
            size: None,
            label: None,
            api_key: None,
        }
    }

    pub fn label_text(&self) -> String {
        self.label
            .clone()
            .unwrap_or_else(|| {
                self.destination
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| self.destination.display().to_string())
            })
    }
}

#[derive(Debug, Clone, Default)]
pub struct DownloadSummary {
    pub downloaded: u64,
    #[allow(dead_code)] // читаются в отчётах и тестах
    pub skipped: u64,
    #[allow(dead_code)]
    pub total: u64,
}

pub fn hex_encode(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn hash_file_sync(path: &Path, algo: &str) -> io::Result<String> {
    let mut file = File::open(path)?;
    let mut buffer = [0u8; 64 * 1024];
    if algo == "sha1" {
        let mut hasher = sha1::Sha1::new();
        loop {
            let read = file.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
        }
        let digest: [u8; 20] = hasher.finalize().into();
        Ok(hex_encode(&digest))
    } else if algo == "sha256" {
        let mut hasher = Sha256::new();
        loop {
            let read = file.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
        }
        let digest: [u8; 32] = hasher.finalize().into();
        Ok(hex_encode(&digest))
    } else {
        let mut hasher = Sha512::new();
        loop {
            let read = file.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            hasher.update(&buffer[..read]);
        }
        let digest: [u8; 64] = hasher.finalize().into();
        Ok(hex_encode(&digest))
    }
}

pub async fn sha1_file_hex(path: &Path) -> Result<String, AppError> {
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || hash_file_sync(&path, "sha1"))
        .await
        .map_err(|err| AppError::internal(format!("Ошибка задачи хеширования: {err}")))?
        .map_err(|err| {
            AppError::coded_details(
                "STORAGE_IO",
                "Не удалось вычислить SHA-1 файла.",
                err.to_string(),
            )
        })
}

fn hash_matches(actual: &str, expected: &str) -> bool {
    actual.eq_ignore_ascii_case(expected.trim())
}

/// Проверяет файл по размеру и всем заданным хешам.
pub async fn job_is_valid(job: &DownloadJob) -> bool {
    let path = job.destination.clone();
    let meta = match tokio::fs::metadata(&path).await {
        Ok(meta) if meta.is_file() => meta,
        _ => return false,
    };
    if let Some(size) = job.size {
        if meta.len() != size {
            return false;
        }
    }
    let has_hashes = job.sha1.is_some() || job.sha256.is_some() || job.sha512.is_some();
    if !has_hashes {
        return job.size.is_some() || meta.len() > 0;
    }
    let checks = (
        job.sha1.clone().map(|value| ("sha1", value)),
        job.sha256.clone().map(|value| ("sha256", value)),
        job.sha512.clone().map(|value| ("sha512", value)),
    );
    tokio::task::spawn_blocking(move || {
        for (algo, expected) in [checks.0, checks.1, checks.2].into_iter().flatten() {
            match hash_file_sync(&path, algo) {
                Ok(actual) if hash_matches(&actual, &expected) => {}
                _ => return false,
            }
        }
        true
    })
    .await
    .unwrap_or(false)
}

fn part_path(destination: &Path) -> PathBuf {
    let name = destination
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "download".to_string());
    // Уникальный суффикс: параллельные загрузки в один каталог не делят один `.part`.
    let suffix = Uuid::new_v4().simple().to_string();
    destination.with_file_name(format!(".{name}.{}.part", &suffix[..8]))
}

/// Удаляет временный `.part` при любом раннем выходе (ошибка, отмена, дроп future).
struct PartFileGuard {
    path: PathBuf,
    keep: bool,
}

impl PartFileGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, keep: false }
    }

    fn disarm(&mut self) {
        self.keep = true;
    }
}

impl Drop for PartFileGuard {
    fn drop(&mut self) {
        if !self.keep {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

fn download_error(message: impl Into<String>, job: &DownloadJob, details: impl Into<String>) -> AppError {
    AppError::coded_details("DOWNLOAD_FAILED", message, format!("{}: {}", job.label_text(), details.into()))
}

async fn download_attempt(
    http: &reqwest::Client,
    reporter: &TaskReporter,
    job: &DownloadJob,
) -> Result<bool, AppError> {
    reporter.check_cancelled()?;
    if job.url.trim().is_empty() {
        return Err(download_error("Не указан URL файла.", job, "empty url"));
    }
    let mut request = http.get(&job.url);
    if let Some(api_key) = job.api_key.as_deref().map(str::trim).filter(|v| !v.is_empty()) {
        request = request.header("x-api-key", api_key);
    }
    let response = request.send().await.map_err(|err| {
        AppError::coded_details(
            "DOWNLOAD_FAILED_RETRY",
            "Сетевая ошибка при загрузке файла.",
            format!("{}: {err}", job.label_text()),
        )
    })?;
    let status = response.status();
    if !status.is_success() {
        if matches!(status.as_u16(), 401 | 403) && is_curseforge_cdn_url(&job.url) {
            return Err(AppError::coded_details(
                "DOWNLOAD_FAILED",
                "CurseForge отклонил загрузку файла: требуется действительный CurseForge API key.",
                format!("{}: HTTP {status}", job.label_text()),
            ));
        }
        let retryable = status.is_server_error();
        let mut error = download_error(
            format!("Сервер вернул ошибку {status}."),
            job,
            job.url.clone(),
        );
        if retryable {
            error = AppError::coded_details(
                "DOWNLOAD_FAILED_RETRY",
                "Временная ошибка сервера загрузки.",
                format!("{}: {status}", job.label_text()),
            );
        }
        return Err(error);
    }

    if let Some(parent) = job.destination.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|err| download_error("Не удалось создать каталог назначения.", job, err.to_string()))?;
    }
    if let (Some(expected), Some(length)) = (job.size, response.content_length()) {
        if length != expected {
            return Err(AppError::coded_details(
                "HASH_MISMATCH",
                "Размер файла на сервере не совпал с ожидаемым.",
                format!("{}: Content-Length {length}, ожидалось {expected}", job.label_text()),
            ));
        }
    }
    let part = part_path(&job.destination);
    // Guard объявлен ДО файла: при раннем выходе файл закрывается раньше, чем удаляется `.part`.
    let mut part_guard = PartFileGuard::new(part.clone());
    let mut file = tokio::fs::File::create(&part)
        .await
        .map_err(|err| download_error("Не удалось создать временный файл.", job, err.to_string()))?;
    let mut sha1_hasher = job.sha1.as_ref().map(|_| sha1::Sha1::new());
    let mut sha256_hasher = job.sha256.as_ref().map(|_| Sha256::new());
    let mut sha512_hasher = job.sha512.as_ref().map(|_| Sha512::new());
    let mut stream = response.bytes_stream();
    let mut total_read: u64 = 0;
    while let Some(chunk) = stream.next().await {
        if reporter.check_cancelled().is_err() {
            return Err(AppError::coded("TASK_CANCELLED", "Операция отменена."));
        }
        let bytes = match chunk {
            Ok(bytes) => bytes,
            Err(err) => {
                return Err(AppError::coded_details(
                    "DOWNLOAD_FAILED_RETRY",
                    "Обрыв соединения при загрузке файла.",
                    format!("{}: {err}", job.label_text()),
                ));
            }
        };
        let next_total = total_read.saturating_add(bytes.len() as u64);
        // Обрываем поток сразу при превышении заявленного размера или жёсткого лимита.
        if let Some(expected) = job.size {
            if next_total > expected {
                return Err(AppError::coded_details(
                    "HASH_MISMATCH",
                    "Размер скачанного файла превысил ожидаемый.",
                    format!("{}: ожидалось {expected}", job.label_text()),
                ));
            }
        }
        if next_total > MAX_SINGLE_FILE_BYTES {
            return Err(download_error(
                "Файл превысил допустимый размер загрузки.",
                job,
                format!("лимит {MAX_SINGLE_FILE_BYTES} байт"),
            ));
        }
        if let Err(err) = file.write_all(&bytes).await {
            return Err(download_error("Не удалось записать файл.", job, err.to_string()));
        }
        if let Some(hasher) = sha1_hasher.as_mut() {
            hasher.update(&bytes);
        }
        if let Some(hasher) = sha256_hasher.as_mut() {
            hasher.update(&bytes);
        }
        if let Some(hasher) = sha512_hasher.as_mut() {
            hasher.update(&bytes);
        }
        total_read = next_total;
        reporter.add_bytes(bytes.len() as u64);
    }
    file.flush()
        .await
        .map_err(|err| download_error("Не удалось сохранить файл.", job, err.to_string()))?;
    drop(file);

    if let Some(expected) = &job.size {
        if total_read != *expected {
            return Err(AppError::coded_details(
                "HASH_MISMATCH",
                "Размер скачанного файла не совпал с ожидаемым.",
                format!("{}: получено {total_read}, ожидалось {expected}", job.label_text()),
            ));
        }
    }
    if let (Some(hasher), Some(expected)) = (sha1_hasher, &job.sha1) {
        let digest: [u8; 20] = hasher.finalize().into();
        if !hash_matches(&hex_encode(&digest), expected) {
            return Err(AppError::coded_details(
                "HASH_MISMATCH",
                "SHA-1 скачанного файла не совпал с ожидаемым.",
                format!("{}: ожидался {expected}", job.label_text()),
            ));
        }
    }
    if let (Some(hasher), Some(expected)) = (sha256_hasher, &job.sha256) {
        let digest: [u8; 32] = hasher.finalize().into();
        if !hash_matches(&hex_encode(&digest), expected) {
            return Err(AppError::coded_details(
                "HASH_MISMATCH",
                "SHA-256 скачанного файла не совпал с ожидаемым.",
                format!("{}: ожидался {expected}", job.label_text()),
            ));
        }
    }
    if let (Some(hasher), Some(expected)) = (sha512_hasher, &job.sha512) {
        let digest: [u8; 64] = hasher.finalize().into();
        if !hash_matches(&hex_encode(&digest), expected) {
            return Err(AppError::coded_details(
                "HASH_MISMATCH",
                "SHA-512 скачанного файла не совпал с ожидаемым.",
                format!("{}: ожидался {expected}", job.label_text()),
            ));
        }
    }

    if let Some(parent) = job.destination.parent() {
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(|err| download_error("Не удалось создать каталог назначения.", job, err.to_string()))?;
    }
    if tokio::fs::rename(&part, &job.destination).await.is_err() {
        let _ = tokio::fs::remove_file(&job.destination).await;
        tokio::fs::rename(&part, &job.destination)
            .await
            .map_err(|err| download_error("Не удалось переместить скачанный файл.", job, err.to_string()))?;
    }
    part_guard.disarm();
    Ok(true)
}

/// Скачивает один файл с проверкой хешей и до 3 попыток для временных сетевых ошибок.
pub async fn download_single(
    http: &reqwest::Client,
    reporter: &TaskReporter,
    job: &DownloadJob,
) -> Result<bool, AppError> {
    reporter.check_cancelled()?;
    if job_is_valid(job).await {
        return Ok(false);
    }
    let mut last_error: Option<AppError> = None;
    for attempt in 1..=3u32 {
        reporter.check_cancelled()?;
        match download_attempt(http, reporter, job).await {
            Ok(downloaded) => return Ok(downloaded),
            Err(err) => {
                if err.code() == "TASK_CANCELLED" {
                    return Err(err);
                }
                let retryable = err.code() == "DOWNLOAD_FAILED_RETRY";
                last_error = Some(err);
                if !retryable || attempt == 3 {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(450 * attempt as u64)).await;
            }
        }
    }
    let error = last_error.unwrap_or_else(|| AppError::coded("DOWNLOAD_FAILED", "Не удалось скачать файл."));
    if error.code() == "DOWNLOAD_FAILED_RETRY" {
        Err(AppError::coded_details(
            "DOWNLOAD_FAILED",
            "Не удалось скачать файл после нескольких попыток.",
            error.to_string(),
        ))
    } else {
        Err(error)
    }
}

fn dedupe_jobs(jobs: Vec<DownloadJob>) -> Vec<DownloadJob> {
    let mut seen = HashSet::new();
    let mut out = Vec::with_capacity(jobs.len());
    for job in jobs {
        let key = job.destination.to_string_lossy().to_ascii_lowercase();
        if seen.insert(key) {
            out.push(job);
        }
    }
    out
}

/// Пакетная загрузка с ограничением конкурентности (для файлов Minecraft — 16).
pub async fn download_jobs(
    http: &reqwest::Client,
    reporter: &Arc<TaskReporter>,
    jobs: Vec<DownloadJob>,
    concurrency: usize,
) -> Result<DownloadSummary, AppError> {
    let jobs = dedupe_jobs(jobs);
    let total = jobs.len() as u64;
    let total_bytes: u64 = jobs.iter().filter_map(|job| job.size).sum();
    reporter.set_totals(total, total_bytes);

    let futures = jobs.into_iter().map(|job| {
        let http = http.clone();
        let reporter = reporter.clone();
        async move {
            let downloaded = download_single(&http, &reporter, &job).await;
            match downloaded {
                Ok(was_downloaded) => {
                    if !was_downloaded {
                        let size = job.size.unwrap_or_else(|| {
                            std::fs::metadata(&job.destination).map(|meta| meta.len()).unwrap_or(0)
                        });
                        reporter.add_bytes(size);
                    }
                    reporter.item_done();
                    Ok(was_downloaded)
                }
                Err(err) => Err(err),
            }
        }
    });
    let mut stream = stream::iter(futures).buffer_unordered(concurrency.max(1));

    let mut downloaded = 0u64;
    let mut skipped = 0u64;
    let mut first_error: Option<AppError> = None;
    // При первой ошибке/отмене прекращаем пакет: незавершённые future дропаются,
    // а их PartFileGuard удаляет временные `.part`-файлы.
    while let Some(result) = stream.next().await {
        match result {
            Ok(true) => downloaded += 1,
            Ok(false) => skipped += 1,
            Err(err) => {
                first_error = Some(err);
                break;
            }
        }
    }
    drop(stream);
    if let Some(err) = first_error {
        return Err(err);
    }
    Ok(DownloadSummary {
        downloaded,
        skipped,
        total,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::progress::begin_task;
    use crate::test_support::TestEnv;
    use uuid::Uuid;

    async fn start_http_server(body: &'static str) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt as _};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                tokio::spawn(async move {
                    let mut buffer = [0u8; 1024];
                    let _ = socket.read(&mut buffer).await;
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = socket.write_all(response.as_bytes()).await;
                });
            }
        });
        format!("http://{addr}")
    }

    #[test]
    fn hashes_are_stable() {
        let root = std::env::temp_dir().join(format!("frostborn-hash-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&root).expect("mkdir");
        let file = root.join("hello.txt");
        std::fs::write(&file, b"hello").expect("write");
        assert_eq!(
            hash_file_sync(&file, "sha1").expect("sha1"),
            "aaf4c61ddcc5e8a2dabede0f3b482cd9aea9434d"
        );
        assert_eq!(
            hash_file_sync(&file, "sha256").expect("sha256"),
            "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn downloads_verifies_and_skips_existing_file() {
        let env = TestEnv::new();
        let base = start_http_server("hello").await;
        let (_task_id, reporter) = begin_task(&env.state, None, "test", "Загрузка").expect("task");
        let destination = env.root.join("nested").join("hello.txt");
        let job = DownloadJob {
            url: format!("{base}/hello.txt"),
            destination: destination.clone(),
            sha1: Some("aaf4c61ddcc5e8a2dabede0f3b482cd9aea9434d".to_string()),
            sha256: None,
            sha512: None,
            size: Some(5),
            label: None,
            api_key: None,
        };
        let first = download_jobs(&env.state.http, &reporter, vec![job.clone()], 16)
            .await
            .expect("download");
        assert_eq!(first.downloaded, 1);
        assert_eq!(std::fs::read(&destination).expect("read"), b"hello");
        let second = download_jobs(&env.state.http, &reporter, vec![job], 16)
            .await
            .expect("skip");
        assert_eq!(second.downloaded, 0);
        assert_eq!(second.skipped, 1);
    }

    #[tokio::test]
    async fn rejects_wrong_hash_and_cleans_temp_files() {
        let env = TestEnv::new();
        let base = start_http_server("hello").await;
        let (_task_id, reporter) = begin_task(&env.state, None, "test", "Загрузка").expect("task");
        let destination = env.root.join("bad.bin");
        let job = DownloadJob {
            url: format!("{base}/bad.bin"),
            destination: destination.clone(),
            sha1: Some("0000000000000000000000000000000000000000".to_string()),
            sha256: None,
            sha512: None,
            size: None,
            label: Some("bad.bin".to_string()),
            api_key: None,
        };
        let error = download_jobs(&env.state.http, &reporter, vec![job], 16)
            .await
            .expect_err("hash mismatch");
        assert_eq!(error.code(), "HASH_MISMATCH");
        assert!(!destination.exists());
        let leftovers: Vec<String> = std::fs::read_dir(&env.root)
            .expect("read_dir")
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.contains(".part"))
            .collect();
        assert!(leftovers.is_empty(), "временные .part не удалены: {leftovers:?}");
    }

    #[tokio::test]
    async fn aborts_stream_that_exceeds_declared_size() {
        let env = TestEnv::new();
        let base = start_http_server("hello-world").await;
        let (_task_id, reporter) = begin_task(&env.state, None, "test", "Загрузка").expect("task");
        let destination = env.root.join("big.bin");
        let job = DownloadJob {
            url: format!("{base}/big.bin"),
            destination: destination.clone(),
            sha1: None,
            sha256: None,
            sha512: None,
            size: Some(3),
            label: Some("big.bin".to_string()),
            api_key: None,
        };
        let error = download_jobs(&env.state.http, &reporter, vec![job], 4)
            .await
            .expect_err("oversized");
        assert_eq!(error.code(), "HASH_MISMATCH");
        assert!(!destination.exists());
        let leftovers: Vec<String> = std::fs::read_dir(&env.root)
            .expect("read_dir")
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.contains(".part"))
            .collect();
        assert!(leftovers.is_empty(), "временные .part не удалены: {leftovers:?}");
    }

    #[tokio::test]
    async fn sends_curseforge_api_key_header_and_redacts_it_in_debug() {
        use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
        let env = TestEnv::new();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        let (tx, rx) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.expect("accept");
            let mut buffer = [0u8; 2048];
            let read = socket.read(&mut buffer).await.expect("read");
            let request = String::from_utf8_lossy(&buffer[..read]).to_ascii_lowercase();
            let _ = tx.send(request);
            let _ = socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nok")
                .await;
        });
        let (_task_id, reporter) = begin_task(&env.state, None, "test", "Загрузка").expect("task");
        let destination = env.root.join("keyed.bin");
        let job = DownloadJob {
            url: format!("http://{addr}/file.bin"),
            destination: destination.clone(),
            sha1: None,
            sha256: None,
            sha512: None,
            size: Some(2),
            label: Some("keyed.bin".to_string()),
            api_key: Some("secret-api-key".to_string()),
        };
        assert!(!format!("{job:?}").contains("secret-api-key"));
        download_single(&env.state.http, &reporter, &job)
            .await
            .expect("download");
        let request = rx.await.expect("request");
        assert!(
            request.contains("\r\nx-api-key: secret-api-key\r\n"),
            "заголовок ключа CurseForge не отправлен: {request}"
        );
        assert_eq!(std::fs::read(&destination).expect("read"), b"ok");
        assert!(is_curseforge_cdn_url(
            "https://edge.forgecdn.net/files/10139/634/file.jar"
        ));
        assert!(!is_curseforge_cdn_url("https://example.com/forgecdn.net"));
    }
}
