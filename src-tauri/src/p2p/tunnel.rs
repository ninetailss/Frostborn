use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use futures_util::StreamExt;
use regex::Regex;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, Command};
use tokio::sync::Mutex as AsyncMutex;
use uuid::Uuid;

use crate::core::progress::TaskReporter;
use crate::error::AppError;
use crate::state::AppState;

pub const DOWNLOAD_TIMEOUT_SECONDS: u64 = 600;
pub const URL_WAIT_TIMEOUT_SECONDS: u64 = 45;
const CLOUDFLARED_RELEASE_API: &str =
    "https://api.github.com/repos/cloudflare/cloudflared/releases/latest";
const CLOUDFLARED_GITHUB_PREFIX: &str = "https://github.com/cloudflare/cloudflared/releases/download/";
const MAX_CLOUDFLARED_DOWNLOAD_BYTES: u64 = 256 * 1024 * 1024;
const MAX_CLOUDFLARED_ENTRY_BYTES: u64 = 512 * 1024 * 1024;

pub fn cloudflared_binary_name() -> &'static str {
    if cfg!(windows) {
        "cloudflared.exe"
    } else {
        "cloudflared"
    }
}

pub fn cloudflared_path(state: &AppState) -> PathBuf {
    state.paths.tools_dir.join(cloudflared_binary_name())
}

fn cloudflared_asset(os: &str, arch: &str) -> Result<(String, bool), AppError> {
    let normalized_arch = match arch {
        "x86_64" | "amd64" => "amd64",
        "aarch64" | "arm64" => "arm64",
        _ => {
            return Err(AppError::coded(
                "P2P_TUNNEL_FAILED",
                format!("Архитектура {arch} не поддерживается для автоматической загрузки cloudflared."),
            ))
        }
    };
    let (asset, tgz) = match (os, normalized_arch) {
        ("windows", "amd64") => ("cloudflared-windows-amd64.exe".to_string(), false),
        ("windows", _) => {
            return Err(AppError::coded(
                "P2P_TUNNEL_FAILED",
                "Для Windows доступен только cloudflared amd64. Установите cloudflared вручную в tools/.",
            ))
        }
        ("linux", "amd64") => ("cloudflared-linux-amd64".to_string(), false),
        ("linux", "arm64") => ("cloudflared-linux-arm64".to_string(), false),
        ("macos", "amd64") => ("cloudflared-darwin-amd64.tgz".to_string(), true),
        ("macos", "arm64") => ("cloudflared-darwin-arm64.tgz".to_string(), true),
        _ => {
            return Err(AppError::coded(
                "P2P_TUNNEL_FAILED",
                format!("ОС {os} ({arch}) не поддерживается для автоматической загрузки cloudflared."),
            ))
        }
    };
    Ok((asset, tgz))
}

/// Находит ассет последнего релиза cloudflared и его SHA-256 из digest GitHub Releases API.
/// Без подтверждённой контрольной суммы загрузка и запуск бинарника запрещены (fail-closed).
async fn resolve_release_asset(
    http: &reqwest::Client,
    asset_name: &str,
) -> Result<(String, String), AppError> {
    let response = http
        .get(CLOUDFLARED_RELEASE_API)
        .header("Accept", "application/vnd.github+json")
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(|err| {
            AppError::coded_details(
                "P2P_TUNNEL_FAILED",
                "Не удалось получить информацию о релизе cloudflared с GitHub.",
                err.to_string(),
            )
        })?;
    let status = response.status();
    if !status.is_success() {
        return Err(AppError::coded_details(
            "P2P_TUNNEL_FAILED",
            format!("GitHub API вернул ошибку {} при проверке релиза cloudflared.", status.as_u16()),
            CLOUDFLARED_RELEASE_API,
        ));
    }
    let value: serde_json::Value = response.json().await.map_err(|err| {
        AppError::coded_details(
            "P2P_TUNNEL_FAILED",
            "GitHub API вернул некорректное описание релиза cloudflared.",
            err.to_string(),
        )
    })?;
    let asset = value
        .get("assets")
        .and_then(|assets| assets.as_array())
        .and_then(|assets| {
            assets
                .iter()
                .find(|item| item.get("name").and_then(|name| name.as_str()) == Some(asset_name))
        })
        .ok_or_else(|| {
            AppError::coded(
                "P2P_TUNNEL_FAILED",
                format!("В последнем релизе cloudflared не найден файл {asset_name}."),
            )
        })?;
    let url = asset
        .get("browser_download_url")
        .and_then(|url| url.as_str())
        .filter(|url| url.starts_with(CLOUDFLARED_GITHUB_PREFIX))
        .ok_or_else(|| {
            AppError::coded(
                "P2P_TUNNEL_FAILED",
                "Релиз cloudflared содержит неожиданный URL загрузки.",
            )
        })?;
    let digest = asset
        .get("digest")
        .and_then(|digest| digest.as_str())
        .and_then(|digest| digest.strip_prefix("sha256:"))
        .map(str::trim)
        .filter(|digest| digest.len() == 64 && digest.chars().all(|c| c.is_ascii_hexdigit()))
        .ok_or_else(|| {
            AppError::coded(
                "P2P_TUNNEL_FAILED",
                "GitHub не вернул SHA-256 для cloudflared. Загрузка остановлена для безопасности.",
            )
        })?;
    Ok((url.to_string(), digest.to_ascii_lowercase()))
}

pub fn cloudflared_args(local_port: u16) -> Vec<String> {
    vec![
        "tunnel".to_string(),
        "--url".to_string(),
        format!("http://localhost:{local_port}"),
        "--no-autoupdate".to_string(),
    ]
}

pub fn extract_trycloudflare_url(line: &str) -> Option<String> {
    static URL_RE: OnceLock<Regex> = OnceLock::new();
    let regex = URL_RE.get_or_init(|| {
        Regex::new(r"https://[a-z0-9-]+\.trycloudflare\.com").expect("корректный regex trycloudflare")
    });
    regex.find(line).map(|mat| mat.as_str().to_string())
}

async fn binary_works(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    let mut command = Command::new(path);
    command
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    {
        command.creation_flags(0x0800_0000);
    }
    match tokio::time::timeout(Duration::from_secs(6), command.output()).await {
        Ok(Ok(output)) => output.status.success(),
        _ => false,
    }
}

#[cfg(unix)]
fn make_executable(path: &Path) -> Result<(), AppError> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).map_err(|err| {
        AppError::coded_details(
            "P2P_TUNNEL_FAILED",
            "Не удалось выставить права на выполнение для cloudflared.",
            err.to_string(),
        )
    })
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) -> Result<(), AppError> {
    Ok(())
}

fn extract_tgz_binary_sync(archive_path: &Path, output_path: &Path) -> Result<(), AppError> {
    let file = std::fs::File::open(archive_path).map_err(|err| {
        AppError::coded_details(
            "P2P_TUNNEL_FAILED",
            "Не удалось открыть архив cloudflared.",
            err.to_string(),
        )
    })?;
    let decoder = flate2::read::GzDecoder::new(file);
    let mut archive = tar::Archive::new(decoder);
    let entries = archive.entries().map_err(|err| {
        AppError::coded_details("P2P_TUNNEL_FAILED", "Архив cloudflared повреждён.", err.to_string())
    })?;
    for entry in entries {
        let mut entry = entry.map_err(|err| {
            AppError::coded_details("P2P_TUNNEL_FAILED", "Ошибка чтения архива cloudflared.", err.to_string())
        })?;
        let path = entry
            .path()
            .map_err(|err| {
                AppError::coded_details("P2P_TUNNEL_FAILED", "Некорректный путь в архиве cloudflared.", err.to_string())
            })?
            .into_owned();
        let is_binary = path
            .file_name()
            .and_then(|name| name.to_str())
            .map(|name| name == "cloudflared")
            .unwrap_or(false);
        if !is_binary || !entry.header().entry_type().is_file() {
            continue;
        }
        let mut out = std::fs::File::create(output_path).map_err(|err| {
            AppError::coded_details("P2P_TUNNEL_FAILED", "Не удалось создать файл cloudflared.", err.to_string())
        })?;
        let mut limited = (&mut entry).take(MAX_CLOUDFLARED_ENTRY_BYTES + 1);
        let copied = std::io::copy(&mut limited, &mut out).map_err(|err| {
            AppError::coded_details("P2P_TUNNEL_FAILED", "Не удалось распаковать cloudflared.", err.to_string())
        })?;
        if copied > MAX_CLOUDFLARED_ENTRY_BYTES {
            return Err(AppError::coded(
                "P2P_TUNNEL_FAILED",
                "Исполняемый файл в архиве cloudflared превысил допустимый размер.",
            ));
        }
        return Ok(());
    }
    Err(AppError::coded(
        "P2P_TUNNEL_FAILED",
        "В архиве cloudflared не найден исполняемый файл.",
    ))
}

async fn download_cloudflared(
    state: &AppState,
    target_path: &Path,
    reporter: Option<&TaskReporter>,
) -> Result<(), AppError> {
    let (asset, is_tgz) = cloudflared_asset(std::env::consts::OS, std::env::consts::ARCH)?;
    let (url, expected_sha256) = resolve_release_asset(&state.http, &asset).await?;
    let tools_dir = state.paths.tools_dir.clone();
    tokio::fs::create_dir_all(&tools_dir).await.map_err(|err| {
        AppError::storage_io("Не удалось создать каталог tools.", Some(err.to_string()))
    })?;
    let download_path = tools_dir.join(format!(".cloudflared-download-{}", Uuid::new_v4().simple()));
    let bin_tmp = tools_dir.join(format!(".cloudflared-bin-{}", Uuid::new_v4().simple()));

    let download_result: Result<(), AppError> = async {
        if let Some(rep) = reporter {
            rep.set_stage("downloading", Some("Скачивание cloudflared…"));
        }
        let response = state
            .http
            .get(&url)
            .timeout(Duration::from_secs(DOWNLOAD_TIMEOUT_SECONDS))
            .send()
            .await
            .map_err(|err| {
                AppError::coded_details(
                    "P2P_TUNNEL_FAILED",
                    "Не удалось скачать cloudflared с GitHub Releases.",
                    err.to_string(),
                )
            })?;
        let status = response.status();
        if !status.is_success() {
            return Err(AppError::coded_details(
                "P2P_TUNNEL_FAILED",
                format!("GitHub Releases вернул ошибку {} при загрузке cloudflared.", status.as_u16()),
                url.clone(),
            ));
        }
        let total = response.content_length().unwrap_or(0);
        if let Some(rep) = reporter {
            rep.set_totals(1, total);
        }
        let mut file = tokio::fs::File::create(&download_path).await.map_err(|err| {
            AppError::coded_details(
                "P2P_TUNNEL_FAILED",
                "Не удалось создать временный файл cloudflared.",
                err.to_string(),
            )
        })?;
        let mut stream = response.bytes_stream();
        let mut written = 0u64;
        let mut hasher = Sha256::new();
        while let Some(chunk) = stream.next().await {
            if let Some(rep) = reporter {
                rep.check_cancelled()?;
            }
            let bytes = chunk.map_err(|err| {
                AppError::coded_details(
                    "P2P_TUNNEL_FAILED",
                    "Обрыв при загрузке cloudflared.",
                    err.to_string(),
                )
            })?;
            let next_written = written.saturating_add(bytes.len() as u64);
            if next_written > MAX_CLOUDFLARED_DOWNLOAD_BYTES {
                return Err(AppError::coded(
                    "P2P_TUNNEL_FAILED",
                    "Загрузка cloudflared превысила допустимый размер.",
                ));
            }
            file.write_all(&bytes).await.map_err(|err| {
                AppError::coded_details(
                    "P2P_TUNNEL_FAILED",
                    "Не удалось записать cloudflared.",
                    err.to_string(),
                )
            })?;
            hasher.update(&bytes);
            written = next_written;
            if let Some(rep) = reporter {
                rep.add_bytes(bytes.len() as u64);
            }
        }
        file.flush().await.map_err(|err| {
            AppError::coded_details(
                "P2P_TUNNEL_FAILED",
                "Не удалось сохранить cloudflared.",
                err.to_string(),
            )
        })?;
        drop(file);
        if written == 0 {
            return Err(AppError::coded(
                "P2P_TUNNEL_FAILED",
                "Скачанный файл cloudflared пуст.",
            ));
        }
        let actual_sha256: String = hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        if !actual_sha256.eq_ignore_ascii_case(&expected_sha256) {
            return Err(AppError::coded_details(
                "P2P_TUNNEL_FAILED",
                "Скачанный cloudflared не прошёл проверку SHA-256. Загрузка отменена.",
                format!("ожидалось {expected_sha256}, получено {actual_sha256}"),
            ));
        }
        if is_tgz {
            let archive_clone = download_path.clone();
            let output_clone = bin_tmp.clone();
            tokio::task::spawn_blocking(move || extract_tgz_binary_sync(&archive_clone, &output_clone))
                .await
                .map_err(|err| AppError::internal(format!("Ошибка распаковки cloudflared: {err}")))??;
            let _ = tokio::fs::remove_file(&download_path).await;
        } else {
            if bin_tmp.exists() {
                let _ = tokio::fs::remove_file(&bin_tmp).await;
            }
            tokio::fs::rename(&download_path, &bin_tmp).await.map_err(|err| {
                AppError::coded_details(
                    "P2P_TUNNEL_FAILED",
                    "Не удалось подготовить файл cloudflared.",
                    err.to_string(),
                )
            })?;
        }
        make_executable(&bin_tmp)?;
        if !binary_works(&bin_tmp).await {
            return Err(AppError::coded(
                "P2P_TUNNEL_FAILED",
                "Скачанный cloudflared не запускается (--version завершился ошибкой).",
            ));
        }
        if target_path.exists() {
            let _ = tokio::fs::remove_file(target_path).await;
        }
        tokio::fs::rename(&bin_tmp, target_path).await.map_err(|err| {
            AppError::coded_details(
                "P2P_TUNNEL_FAILED",
                "Не удалось сохранить cloudflared в папку tools.",
                err.to_string(),
            )
        })?;
        if let Some(rep) = reporter {
            rep.item_done();
        }
        Ok(())
    }
    .await;

    if let Err(err) = &download_result {
        let _ = tokio::fs::remove_file(&download_path).await;
        let _ = tokio::fs::remove_file(&bin_tmp).await;
        let _ = err;
    }
    download_result
}

/// Находит cloudflared в `<DATA_DIR>/tools/` или скачивает официальный бинарник для текущей ОС.
pub async fn ensure_cloudflared(
    state: &AppState,
    reporter: Option<&TaskReporter>,
) -> Result<PathBuf, AppError> {
    let target = cloudflared_path(state);
    if target.is_file() && binary_works(&target).await {
        return Ok(target);
    }
    let mut last_error: Option<AppError> = None;
    for attempt in 1..=3u32 {
        if let Some(rep) = reporter {
            rep.check_cancelled()?;
        }
        match download_cloudflared(state, &target, reporter).await {
            Ok(()) => {
                // Никогда не возвращаем путь к бинарнику, который не запускается.
                if binary_works(&target).await {
                    return Ok(target);
                }
                last_error = Some(AppError::coded(
                    "P2P_TUNNEL_FAILED",
                    "Скачанный cloudflared не запускается (--version завершился ошибкой).",
                ));
            }
            Err(err) if err.code() == "TASK_CANCELLED" => return Err(err),
            Err(err) => last_error = Some(err),
        }
        if attempt < 3 {
            tokio::time::sleep(Duration::from_millis(1200 * attempt as u64)).await;
        }
    }
    Err(last_error.unwrap_or_else(|| {
        AppError::coded(
            "P2P_TUNNEL_FAILED",
            "Не удалось скачать cloudflared с GitHub Releases после нескольких попыток.",
        )
    }))
}

async fn terminate_child(mut child: Child, pid: Option<u32>) {
    if matches!(child.try_wait(), Ok(Some(_))) {
        return;
    }
    let _ = child.start_kill();
    if tokio::time::timeout(Duration::from_secs(3), child.wait()).await.is_err() {
        let _ = child.kill().await;
        let _ = tokio::time::timeout(Duration::from_secs(2), child.wait()).await;
    }
    #[cfg(windows)]
    if let Some(pid) = pid {
        let _ = tokio::task::spawn_blocking(move || {
            let _ = std::process::Command::new("taskkill")
                .args(["/PID", &pid.to_string(), "/T", "/F"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .output();
        })
        .await;
    }
    #[cfg(unix)]
    if let Some(pid) = pid {
        let _ = std::process::Command::new("kill")
            .args(["-9", &pid.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .output();
    }
}

fn kill_pid_sync(pid: u32) {
    #[cfg(windows)]
    {
        let _ = std::process::Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .output();
    }
    #[cfg(unix)]
    {
        let _ = std::process::Command::new("kill")
            .args(["-9", &pid.to_string()])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .output();
    }
}

/// Запущенный процесс Cloudflare Quick Tunnel с гарантированным завершением.
pub struct TunnelProcess {
    pub url: String,
    child: Arc<AsyncMutex<Option<Child>>>,
    pid: Option<u32>,
    reader_tasks: Vec<tokio::task::JoinHandle<()>>,
}

impl TunnelProcess {
    pub async fn stop(&self) {
        let taken = { self.child.lock().await.take() };
        if let Some(child) = taken {
            terminate_child(child, self.pid).await;
        } else if let Some(pid) = self.pid {
            let _ = tokio::task::spawn_blocking(move || kill_pid_sync(pid)).await;
        }
        for task in &self.reader_tasks {
            task.abort();
        }
    }

    /// Синхронное аварийное завершение при выходе из приложения.
    pub fn force_kill_sync(&self) {
        if let Ok(mut guard) = self.child.try_lock() {
            if let Some(mut child) = guard.take() {
                let _ = child.start_kill();
            }
        }
        if let Some(pid) = self.pid {
            kill_pid_sync(pid);
        }
        for task in &self.reader_tasks {
            task.abort();
        }
    }
}

async fn check_tunnel_health(http: &reqwest::Client, url: &str) -> bool {
    let health_url = format!("{}/health", url.trim_end_matches('/'));
    // Новый trycloudflare-хостнейм становится доступен через несколько секунд после печати URL
    // (сначала возможны 530/таймауты DNS), поэтому ждём до ~60 секунд.
    for attempt in 0..30u32 {
        if let Ok(response) = http
            .get(&health_url)
            .timeout(Duration::from_secs(5))
            .send()
            .await
        {
            if response.status().is_success() {
                return true;
            }
        }
        if attempt < 29 {
            tokio::time::sleep(Duration::from_millis(1500)).await;
        }
    }
    false
}

/// Запускает `cloudflared tunnel --url http://localhost:<port> --no-autoupdate`,
/// ждёт URL `*.trycloudflare.com` из stderr и проверяет `/health`.
pub async fn start_tunnel(
    http: &reqwest::Client,
    binary: &Path,
    local_port: u16,
) -> Result<TunnelProcess, AppError> {
    let mut command = Command::new(binary);
    command
        .args(cloudflared_args(local_port))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    #[cfg(windows)]
    {
        command.creation_flags(0x0800_0000);
    }
    let mut child = command.spawn().map_err(|err| {
        AppError::coded_details(
            "P2P_TUNNEL_FAILED",
            "Не удалось запустить cloudflared.",
            err.to_string(),
        )
    })?;
    let pid = child.id();
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();
    let child_arc = Arc::new(AsyncMutex::new(Some(child)));
    let (url_tx, mut url_rx) = tokio::sync::watch::channel::<Option<String>>(None);
    let mut reader_tasks = Vec::new();

    if let Some(stdout) = stdout {
        reader_tasks.push(tokio::spawn(async move {
            let mut lines = BufReader::new(stdout).lines();
            while let Ok(Some(_line)) = lines.next_line().await {}
        }));
    }
    if let Some(stderr) = stderr {
        let tx = url_tx.clone();
        reader_tasks.push(tokio::spawn(async move {
            let mut lines = BufReader::new(stderr).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if let Some(url) = extract_trycloudflare_url(&line) {
                    if tx.borrow().is_none() {
                        let _ = tx.send_replace(Some(url));
                    }
                }
            }
        }));
    }
    drop(url_tx);

    let wait_for_url = async {
        loop {
            let current = { url_rx.borrow().clone() };
            if let Some(url) = current {
                return Some(url);
            }
            if url_rx.changed().await.is_err() {
                return None;
            }
        }
    };
    let url = match tokio::time::timeout(
        Duration::from_secs(URL_WAIT_TIMEOUT_SECONDS),
        wait_for_url,
    )
    .await
    {
        Ok(Some(url)) => url,
        _ => {
            let taken = { child_arc.lock().await.take() };
            if let Some(child) = taken {
                terminate_child(child, pid).await;
            }
            for task in &reader_tasks {
                task.abort();
            }
            return Err(AppError::coded(
                "P2P_TUNNEL_FAILED",
                "cloudflared не выдал публичный URL trycloudflare.com за 45 секунд. Повторите попытку.",
            ));
        }
    };

    if !check_tunnel_health(http, &url).await {
        let taken = { child_arc.lock().await.take() };
        if let Some(child) = taken {
            terminate_child(child, pid).await;
        }
        for task in &reader_tasks {
            task.abort();
        }
        return Err(AppError::coded_details(
            "P2P_TUNNEL_FAILED",
            "Туннель Cloudflare создан, но не прошёл проверку /health. Повторите попытку.",
            url,
        ));
    }

    Ok(TunnelProcess {
        url: url.trim_end_matches('/').to_string(),
        child: child_arc,
        pid,
        reader_tasks,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_trycloudflare_urls_and_builds_args() {
        assert_eq!(
            extract_trycloudflare_url("2024-01-01T00:00:00Z INF |  https://frost-born-test.trycloudflare.com  |"),
            Some("https://frost-born-test.trycloudflare.com".to_string())
        );
        assert_eq!(
            extract_trycloudflare_url("|  https://abc123.trycloudflare.com/health  |"),
            Some("https://abc123.trycloudflare.com".to_string())
        );
        assert_eq!(extract_trycloudflare_url("https://example.com"), None);
        assert_eq!(
            extract_trycloudflare_url("http://abc.trycloudflare.com"),
            None
        );
        assert_eq!(
            cloudflared_args(25565),
            vec![
                "tunnel".to_string(),
                "--url".to_string(),
                "http://localhost:25565".to_string(),
                "--no-autoupdate".to_string()
            ]
        );
    }

    #[test]
    fn maps_cloudflared_assets_and_rejects_unknown() {
        assert_eq!(
            cloudflared_asset("windows", "x86_64").expect("win"),
            ("cloudflared-windows-amd64.exe".to_string(), false)
        );
        assert_eq!(
            cloudflared_asset("linux", "aarch64").expect("linux arm"),
            ("cloudflared-linux-arm64".to_string(), false)
        );
        assert_eq!(
            cloudflared_asset("macos", "aarch64").expect("mac arm"),
            ("cloudflared-darwin-arm64.tgz".to_string(), true)
        );
        assert!(cloudflared_asset("freebsd", "x86_64").is_err());
        let (asset, is_tgz) = cloudflared_asset("windows", "x86_64").expect("win");
        assert_eq!(asset, "cloudflared-windows-amd64.exe");
        assert!(!is_tgz);
    }

    #[tokio::test]
    async fn terminate_child_kills_long_running_process() {
        #[cfg(windows)]
        let mut command = {
            let mut cmd = Command::new("cmd");
            cmd.args(["/C", "ping", "-n", "30", "127.0.0.1"]);
            cmd.creation_flags(0x0800_0000);
            cmd
        };
        #[cfg(not(windows))]
        let mut command = {
            let mut cmd = Command::new("sleep");
            cmd.arg("30");
            cmd
        };
        command.stdout(Stdio::null()).stderr(Stdio::null());
        let mut child = command.spawn().expect("spawn child");
        let pid = child.id();
        assert!(child.try_wait().expect("try_wait").is_none());
        terminate_child(child, pid).await;
        // После завершения процесс не должен оставаться в списке (повторный taskkill завершится ошибкой).
        #[cfg(windows)]
        if let Some(pid) = pid {
            tokio::time::sleep(Duration::from_millis(150)).await;
            let output = std::process::Command::new("tasklist")
                .args(["/FI", &format!("PID eq {pid}"), "/NH"])
                .output()
                .expect("tasklist");
            let text = String::from_utf8_lossy(&output.stdout);
            assert!(!text.contains(&format!(" {pid} ")), "процесс {pid} всё ещё жив: {text}");
        }
    }
}
