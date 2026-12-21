use std::collections::{HashMap, HashSet};
use std::fs;
use std::future::Future;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use axum::body::Body;
use axum::extract::{Path as AxumPath, State as AxumState};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::serve::Listener;
use axum::{Json, Router};
use futures_util::stream::unfold;
use serde::{Deserialize, Serialize};
use sha1::Digest;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard};
use tokio::time::{Instant, Sleep};
use tokio_util::sync::CancellationToken;

use crate::core::instances::{self, Instance, LoaderKind};
use crate::core::progress::begin_task;
use crate::core::time::now_rfc3339;
use crate::error::AppError;
use crate::events::EventSink;
use crate::minecraft::version::game_dir_for_instance;
use crate::p2p::code::encode_share_code;
use crate::p2p::tunnel::{self, TunnelProcess};
use crate::p2p::upnp::{self, UpnpMapping};
use crate::paths::parse_instance_id;
use crate::state::AppState;

pub const P2P_SCHEMA_VERSION: u32 = 1;
pub const MANAGED_DIRS: [&str; 4] = ["mods", "config", "resourcepacks", "shaderpacks"];
pub const MAX_MANIFEST_FILES: usize = 20_000;
pub const MAX_MANIFEST_TOTAL_BYTES: u64 = 8 * 1024 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct P2pLoaderInfo {
    pub kind: LoaderKind,
    pub version: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct P2pProfile {
    pub name: String,
    pub minecraft_version: String,
    pub loader: P2pLoaderInfo,
    pub suggested_java_major: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct P2pFileEntry {
    pub path: String,
    pub size: u64,
    pub sha1: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct P2pManifest {
    pub schema_version: u32,
    pub created_at: String,
    pub profile: P2pProfile,
    pub directories: Vec<String>,
    pub files: Vec<P2pFileEntry>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct P2pHostStatusDto {
    pub active: bool,
    pub state: String,
    pub instance_id: Option<String>,
    pub instance_name: Option<String>,
    pub channel: Option<String>,
    pub local_port: Option<u16>,
    pub url: Option<String>,
    pub code: Option<String>,
    pub warning: Option<String>,
    pub error: Option<String>,
    pub message: Option<String>,
    pub files_count: u32,
    pub files_bytes: u64,
}

impl Default for P2pHostStatusDto {
    fn default() -> Self {
        Self {
            active: false,
            state: "idle".to_string(),
            instance_id: None,
            instance_name: None,
            channel: None,
            local_port: None,
            url: None,
            code: None,
            warning: None,
            error: None,
            message: None,
            files_count: 0,
            files_bytes: 0,
        }
    }
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct P2pClientStatusDto {
    pub state: String,
    pub message: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct P2pStatusResponse {
    pub host: P2pHostStatusDto,
    pub client: P2pClientStatusDto,
}

struct ActiveHost {
    server_shutdown: CancellationToken,
    server_join: Option<tokio::task::JoinHandle<()>>,
    tunnel: Option<Arc<TunnelProcess>>,
    upnp: Option<UpnpMapping>,
    renew_task: Option<tokio::task::JoinHandle<()>>,
    _instance_guard: OwnedMutexGuard<()>,
}

pub struct P2pHub {
    host: Mutex<Option<ActiveHost>>,
    host_status: Mutex<P2pHostStatusDto>,
    client_status: Mutex<P2pClientStatusDto>,
    op_lock: AsyncMutex<()>,
}

impl Default for P2pHub {
    fn default() -> Self {
        Self::new()
    }
}

impl P2pHub {
    pub fn new() -> Self {
        Self {
            host: Mutex::new(None),
            host_status: Mutex::new(P2pHostStatusDto::default()),
            client_status: Mutex::new(P2pClientStatusDto {
                state: "idle".to_string(),
                message: None,
                error: None,
            }),
            op_lock: AsyncMutex::new(()),
        }
    }

    pub fn host_status(&self) -> P2pHostStatusDto {
        self.host_status
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    pub fn client_status(&self) -> P2pClientStatusDto {
        self.client_status
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    fn set_host_status(&self, status: P2pHostStatusDto) {
        *self
            .host_status
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = status;
    }

    fn update_host_status(&self, updater: impl FnOnce(&mut P2pHostStatusDto)) {
        let mut guard = self
            .host_status
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        updater(&mut guard);
    }

    pub(crate) fn set_client_status(
        &self,
        state: &str,
        message: Option<&str>,
        error: Option<&str>,
    ) -> P2pClientStatusDto {
        let status = P2pClientStatusDto {
            state: state.to_string(),
            message: message.map(str::to_string),
            error: error.map(str::to_string),
        };
        *self
            .client_status
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = status.clone();
        status
    }

    /// Аварийное синхронное завершение туннеля/сервера/UPnP при выходе из приложения.
    pub fn force_kill_sync(&self) {
        let active = {
            let mut guard = self
                .host
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.take()
        };
        if let Some(host) = active {
            host.server_shutdown.cancel();
            if let Some(renew) = &host.renew_task {
                renew.abort();
            }
            if let Some(tunnel) = &host.tunnel {
                tunnel.force_kill_sync();
            }
            if let Some(mapping) = host.upnp {
                // Сетевой I/O не блокирует закрытие окна: маппинг снимется в фоне (или истечёт по lease).
                std::thread::spawn(move || upnp::remove_mapping_sync(mapping));
            }
            if let Some(join) = host.server_join {
                join.abort();
            }
            drop(host._instance_guard);
        }
        self.set_host_status(P2pHostStatusDto::default());
    }
}

pub(crate) fn emit_p2p_status(
    events: &Arc<dyn EventSink>,
    role: &str,
    state: &str,
    channel: Option<&str>,
    url: Option<&str>,
    code: Option<&str>,
    local_port: Option<u16>,
    error: Option<&str>,
    message: Option<&str>,
) {
    let payload = serde_json::json!({
        "role": role,
        "state": state,
        "channel": channel,
        "url": url,
        "code": code,
        "localPort": local_port,
        "error": error,
        "message": message,
    });
    events.emit("p2p-status", payload);
}

fn invalid_manifest(message: impl Into<String>) -> AppError {
    AppError::coded("P2P_INVALID_MANIFEST", message)
}

fn is_sha1_hex(value: &str) -> bool {
    value.len() == 40 && value.bytes().all(|b| b.is_ascii_hexdigit()) && value == value.to_ascii_lowercase()
}

/// Сравнение токена за постоянное время (длина токена не секрет, содержимое — секрет).
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Проверяет структуру и безопасность манифеста, полученного от хоста.
pub fn validate_manifest(manifest: &P2pManifest) -> Result<(), AppError> {
    if manifest.schema_version != P2P_SCHEMA_VERSION {
        return Err(invalid_manifest(format!(
            "Неподдерживаемая версия манифеста P2P: {}.",
            manifest.schema_version
        )));
    }
    if manifest.profile.name.trim().is_empty() || manifest.profile.name.chars().count() > 200 {
        return Err(invalid_manifest("Манифест содержит некорректное имя профиля."));
    }
    let mc = manifest.profile.minecraft_version.trim();
    if mc.is_empty()
        || mc.len() > 32
        || !mc.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'))
    {
        return Err(invalid_manifest("Манифест содержит некорректную версию Minecraft."));
    }
    if let Some(version) = &manifest.profile.loader.version {
        if version.len() > 64
            || version.is_empty()
            || !version
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'))
        {
            return Err(invalid_manifest("Манифест содержит некорректную версию загрузчика."));
        }
    }
    if manifest.profile.suggested_java_major == 0 || manifest.profile.suggested_java_major > 64 {
        return Err(invalid_manifest("Манифест содержит некорректную версию Java."));
    }
    let dirs: HashSet<&str> = manifest.directories.iter().map(String::as_str).collect();
    for dir in &manifest.directories {
        if !MANAGED_DIRS.contains(&dir.as_str()) {
            return Err(invalid_manifest(format!("Манифест содержит неизвестный каталог: {dir}.")));
        }
    }
    for required in MANAGED_DIRS {
        if !dirs.contains(required) {
            return Err(invalid_manifest(format!(
                "Манифест не содержит обязательный каталог {required}."
            )));
        }
    }
    if manifest.files.len() > MAX_MANIFEST_FILES {
        return Err(invalid_manifest("Манифест содержит слишком много файлов."));
    }
    let mut seen = HashSet::new();
    // Регистронезависимый набор: на Windows/macOS `mods/A.jar` и `mods/a.jar` — один и тот же файл.
    let mut seen_casefold: HashSet<String> = HashSet::new();
    let mut total = 0u64;
    for file in &manifest.files {
        if file.path.len() > 1024 || file.path.contains('\\') {
            return Err(invalid_manifest("Манифест содержит недопустимый путь файла."));
        }
        let normalized = crate::catalog::validate_game_relative_path(&file.path, "P2P_INVALID_MANIFEST")?;
        let mut components = normalized.components();
        let first = components
            .next()
            .map(|c| c.as_os_str().to_string_lossy().into_owned())
            .unwrap_or_default();
        if !MANAGED_DIRS.contains(&first.as_str()) || components.next().is_none() {
            return Err(invalid_manifest(format!(
                "Файл манифеста находится вне управляемых каталогов: {}.",
                file.path
            )));
        }
        if !is_sha1_hex(&file.sha1) {
            return Err(invalid_manifest(format!(
                "Некорректный SHA-1 для файла {}.",
                file.path
            )));
        }
        if file.size > 4 * 1024 * 1024 * 1024 {
            return Err(invalid_manifest(format!("Слишком большой файл в манифесте: {}.", file.path)));
        }
        if !seen.insert(file.path.as_str()) {
            return Err(invalid_manifest(format!(
                "Манифест содержит повторяющийся путь: {}.",
                file.path
            )));
        }
        if !seen_casefold.insert(file.path.to_lowercase()) {
            return Err(invalid_manifest(format!(
                "Манифест содержит пути, различающиеся только регистром (конфликт на Windows/macOS): {}.",
                file.path
            )));
        }
        total = total.saturating_add(file.size);
    }
    if total > MAX_MANIFEST_TOTAL_BYTES {
        return Err(invalid_manifest("Суммарный объём файлов манифеста превышает допустимый лимит."));
    }
    Ok(())
}

fn hash_file_sync(path: &Path) -> Result<(u64, String), AppError> {
    let mut file = fs::File::open(path).map_err(|err| {
        AppError::storage_io(
            "Не удалось открыть файл сборки для раздачи.",
            Some(format!("{}: {err}", path.display())),
        )
    })?;
    let size = file.metadata().map(|meta| meta.len()).unwrap_or(0);
    let mut hasher = sha1::Sha1::new();
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer).map_err(|err| {
            AppError::storage_io(
                "Ошибка чтения файла сборки для раздачи.",
                Some(format!("{}: {err}", path.display())),
            )
        })?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    let digest: [u8; 20] = hasher.finalize().into();
    Ok((size, digest.iter().map(|b| format!("{b:02x}")).collect()))
}

fn collect_files_recursive(
    root_dir: &Path,
    current: &Path,
    dir_name: &str,
    out: &mut Vec<(String, PathBuf)>,
) -> Result<(), AppError> {
    let entries = fs::read_dir(current).map_err(|err| {
        AppError::storage_io(
            "Не удалось прочитать каталог сборки для раздачи.",
            Some(format!("{}: {err}", current.display())),
        )
    })?;
    for entry in entries {
        let entry = entry.map_err(|err| {
            AppError::storage_io("Ошибка чтения каталога сборки для раздачи.", Some(err.to_string()))
        })?;
        let file_type = entry.file_type().map_err(|err| {
            AppError::storage_io("Ошибка чтения типа файла сборки.", Some(err.to_string()))
        })?;
        if file_type.is_symlink() {
            continue;
        }
        let path = entry.path();
        if file_type.is_dir() {
            collect_files_recursive(root_dir, &path, dir_name, out)?;
        } else if file_type.is_file() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if dir_name == "mods" && !name.ends_with(".jar") {
                continue;
            }
            if name.contains('\\') || name.chars().any(|c| c.is_control()) {
                continue;
            }
            let relative = path.strip_prefix(root_dir).map_err(|_| {
                AppError::internal("Ошибка относительного пути файла раздачи.")
            })?;
            let rel_parts: Vec<String> = relative
                .components()
                .map(|component| component.as_os_str().to_string_lossy().into_owned())
                .collect();
            let manifest_path = format!("{dir_name}/{}", rel_parts.join("/"));
            if crate::catalog::validate_game_relative_path(&manifest_path, "P2P_INVALID_MANIFEST").is_ok() {
                out.push((manifest_path, path));
            }
        }
    }
    Ok(())
}

fn build_manifest_sync(
    instance: &Instance,
    game_dir: &Path,
) -> Result<(P2pManifest, HashMap<String, PathBuf>), AppError> {
    let mut collected: Vec<(String, PathBuf)> = Vec::new();
    for dir_name in MANAGED_DIRS {
        let dir_path = game_dir.join(dir_name);
        if dir_path.is_dir() {
            collect_files_recursive(&dir_path, &dir_path, dir_name, &mut collected)?;
        }
    }
    collected.sort_by(|a, b| a.0.cmp(&b.0));
    let mut files = Vec::with_capacity(collected.len());
    let mut file_map = HashMap::new();
    for (manifest_path, path) in collected {
        let (size, sha1) = hash_file_sync(&path)?;
        file_map.insert(manifest_path.clone(), path);
        files.push(P2pFileEntry {
            path: manifest_path,
            size,
            sha1,
        });
    }
    let manifest = P2pManifest {
        schema_version: P2P_SCHEMA_VERSION,
        created_at: now_rfc3339(),
        profile: P2pProfile {
            name: instance.name.clone(),
            minecraft_version: instance.minecraft_version.clone(),
            loader: P2pLoaderInfo {
                kind: instance.loader.kind,
                version: instance.loader.version.clone(),
            },
            suggested_java_major: crate::java::required_java_major_for_loader(
                &instance.minecraft_version,
                instance.loader.kind,
            ),
        },
        directories: MANAGED_DIRS.iter().map(|dir| dir.to_string()).collect(),
        files,
    };
    validate_manifest(&manifest)?;
    Ok((manifest, file_map))
}

struct HostFileEntry {
    path: PathBuf,
    size: u64,
    sha1: String,
}

struct HostServeState {
    token: String,
    manifest_json: Arc<Vec<u8>>,
    files: HashMap<String, HostFileEntry>,
}

async fn health_handler() -> Json<serde_json::Value> {
    Json(serde_json::json!({
        "ok": true,
        "app": "Frostborn",
    }))
}

async fn manifest_handler(
    AxumState(state): AxumState<Arc<HostServeState>>,
    AxumPath(token): AxumPath<String>,
) -> Response {
    if !constant_time_eq(token.as_bytes(), state.token.as_bytes()) {
        return (StatusCode::NOT_FOUND, "Not found").into_response();
    }
    let mut response = Response::new(Body::from((*state.manifest_json).clone()));
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json; charset=utf-8"),
    );
    response
}

async fn file_handler(
    AxumState(state): AxumState<Arc<HostServeState>>,
    AxumPath((token, path)): AxumPath<(String, String)>,
) -> Response {
    if !constant_time_eq(token.as_bytes(), state.token.as_bytes()) {
        return (StatusCode::NOT_FOUND, "Not found").into_response();
    }
    let lookup_path = path.trim_start_matches('/');
    let Some(entry) = state.files.get(lookup_path) else {
        return (StatusCode::NOT_FOUND, "Not found").into_response();
    };
    let metadata = match tokio::fs::metadata(&entry.path).await {
        Ok(meta) if meta.is_file() => meta,
        _ => return (StatusCode::GONE, "File unavailable").into_response(),
    };
    if metadata.len() != entry.size {
        return (StatusCode::CONFLICT, "File changed during share").into_response();
    }
    let file = match tokio::fs::File::open(&entry.path).await {
        Ok(file) => file,
        Err(_) => return (StatusCode::GONE, "File unavailable").into_response(),
    };
    let stream = unfold(file, |mut file| async move {
        let mut buffer = vec![0u8; 64 * 1024];
        match file.read(&mut buffer).await {
            Ok(0) => None,
            Ok(read) => {
                buffer.truncate(read);
                Some((Ok::<Vec<u8>, std::io::Error>(buffer), file))
            }
            Err(err) => Some((Err(err), file)),
        }
    });
    let mut response = Response::new(Body::from_stream(stream));
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    if let Ok(value) = HeaderValue::from_str(&entry.size.to_string()) {
        headers.insert(header::CONTENT_LENGTH, value);
    }
    if let Ok(value) = HeaderValue::from_str(&entry.sha1) {
        headers.insert("x-content-sha1", value);
    }
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

pub struct LocalServer {
    pub port: u16,
    shutdown: CancellationToken,
    join: Option<tokio::task::JoinHandle<()>>,
}

impl LocalServer {
    #[cfg(test)]
    pub async fn stop(mut self) {
        self.shutdown.cancel();
        if let Some(join) = self.join.take() {
            let _ = tokio::time::timeout(Duration::from_secs(3), join).await;
        }
    }
}

/// Таймауты локального P2P HTTP-сервера (защита от slowloris и «зависших» читателей).
#[derive(Debug, Clone, Copy)]
struct ServerTimeouts {
    /// Общее время на чтение заголовков одного HTTP-запроса.
    header_read: Duration,
    /// Время ожидания прогресса записи ответа (клиент перестал читать).
    write_idle: Duration,
}

impl Default for ServerTimeouts {
    fn default() -> Self {
        Self {
            header_read: Duration::from_secs(15),
            write_idle: Duration::from_secs(60),
        }
    }
}

const MAX_HEADER_SCAN_BYTES: usize = 32 * 1024;
const IDLE_WRITE_TIMER: Duration = Duration::from_secs(86_400);

/// TCP-поток с дедлайном на чтение заголовков запроса: соединение, которое медленно шлёт
/// заголовки (или молчит), закрывается по таймауту. Сервер отдаёт каждый ответ с
/// `Connection: close`, поэтому дедлайн действует на каждый запрос, а не только на первый.
struct HeaderTimeoutStream {
    inner: TcpStream,
    timeouts: ServerTimeouts,
    headers_done: bool,
    scan: Vec<u8>,
    read_deadline: Pin<Box<Sleep>>,
    write_deadline: Pin<Box<Sleep>>,
    write_waiting: bool,
}

impl HeaderTimeoutStream {
    fn new(inner: TcpStream, timeouts: ServerTimeouts) -> Self {
        let deadline = Instant::now() + timeouts.header_read;
        Self {
            inner,
            timeouts,
            headers_done: false,
            scan: Vec::with_capacity(1024),
            read_deadline: Box::pin(tokio::time::sleep_until(deadline)),
            write_deadline: Box::pin(tokio::time::sleep_until(Instant::now() + IDLE_WRITE_TIMER)),
            write_waiting: false,
        }
    }

    fn arm_write_deadline(&mut self, cx: &mut Context<'_>) {
        let deadline = Instant::now() + self.timeouts.write_idle;
        self.write_deadline.as_mut().reset(deadline);
        let _ = self.write_deadline.as_mut().poll(cx);
    }
}

impl AsyncRead for HeaderTimeoutStream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        if !this.headers_done && this.read_deadline.as_mut().poll(cx).is_ready() {
            return Poll::Ready(Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "превышен таймаут чтения заголовков HTTP-запроса",
            )));
        }
        let before = buf.filled().len();
        match Pin::new(&mut this.inner).poll_read(cx, buf) {
            Poll::Ready(Ok(())) => {
                if !this.headers_done {
                    let new_bytes = &buf.filled()[before..];
                    if !new_bytes.is_empty() {
                        this.scan.extend_from_slice(new_bytes);
                        if this.scan.windows(4).any(|window| window == b"\r\n\r\n") {
                            this.headers_done = true;
                            this.scan = Vec::new();
                        } else if this.scan.len() > MAX_HEADER_SCAN_BYTES {
                            return Poll::Ready(Err(io::Error::new(
                                io::ErrorKind::InvalidData,
                                "заголовки HTTP-запроса превысили допустимый размер",
                            )));
                        }
                    }
                }
                Poll::Ready(Ok(()))
            }
            other => other,
        }
    }
}

impl AsyncWrite for HeaderTimeoutStream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        match Pin::new(&mut this.inner).poll_write(cx, buf) {
            Poll::Pending => {
                if !this.write_waiting {
                    this.write_waiting = true;
                    this.arm_write_deadline(cx);
                }
                if this.write_deadline.as_mut().poll(cx).is_ready() {
                    return Poll::Ready(Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "превышен таймаут записи HTTP-ответа",
                    )));
                }
                Poll::Pending
            }
            Poll::Ready(result) => {
                this.write_waiting = false;
                Poll::Ready(result)
            }
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        this.write_waiting = false;
        Pin::new(&mut this.inner).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        this.write_waiting = false;
        Pin::new(&mut this.inner).poll_shutdown(cx)
    }
}

/// Слушатель для `axum::serve`, оборачивающий каждый принятый поток таймаутами.
struct GuardedListener {
    inner: TcpListener,
    timeouts: ServerTimeouts,
}

impl Listener for GuardedListener {
    type Io = HeaderTimeoutStream;
    type Addr = std::net::SocketAddr;

    fn accept(&mut self) -> impl Future<Output = (Self::Io, Self::Addr)> + Send {
        async move {
            loop {
                match self.inner.accept().await {
                    Ok((stream, addr)) => {
                        let _ = stream.set_nodelay(true);
                        return (HeaderTimeoutStream::new(stream, self.timeouts), addr);
                    }
                    Err(err) => {
                        tracing::debug!(error = %err, "Ошибка accept локального P2P-сервера");
                        tokio::time::sleep(Duration::from_millis(50)).await;
                    }
                }
            }
        }
    }

    fn local_addr(&self) -> io::Result<Self::Addr> {
        self.inner.local_addr()
    }
}

pub async fn start_local_server(
    manifest: &P2pManifest,
    token: String,
    file_map: HashMap<String, PathBuf>,
) -> Result<LocalServer, AppError> {
    start_local_server_with_timeouts(manifest, token, file_map, ServerTimeouts::default()).await
}

async fn start_local_server_with_timeouts(
    manifest: &P2pManifest,
    token: String,
    file_map: HashMap<String, PathBuf>,
    timeouts: ServerTimeouts,
) -> Result<LocalServer, AppError> {
    let manifest_json = serde_json::to_vec(manifest)
        .map_err(|err| AppError::internal(format!("Не удалось сериализовать манифест P2P: {err}")))?;
    // Клиент отклоняет манифесты больше 5 МиБ — не начинаем раздачу, которую никто не сможет получить.
    if manifest_json.len() as u64 > 5 * 1024 * 1024 {
        return Err(AppError::coded(
            "P2P_INVALID_MANIFEST",
            "Манифест раздачи превышает допустимый размер 5 МиБ. Уменьшите количество файлов в сборке.",
        ));
    }
    let files: HashMap<String, HostFileEntry> = manifest
        .files
        .iter()
        .filter_map(|file| {
            file_map.get(&file.path).map(|path| {
                (
                    file.path.clone(),
                    HostFileEntry {
                        path: path.clone(),
                        size: file.size,
                        sha1: file.sha1.clone(),
                    },
                )
            })
        })
        .collect();
    let serve_state = Arc::new(HostServeState {
        token,
        manifest_json: Arc::new(manifest_json),
        files,
    });
    let app = Router::new()
        .route("/health", get(health_handler))
        .route("/s/{token}/manifest.json", get(manifest_handler))
        .route("/s/{token}/files/{*path}", get(file_handler))
        .with_state(serve_state)
        .layer(tower_http::limit::RequestBodyLimitLayer::new(64 * 1024))
        .layer(tower_http::trace::TraceLayer::new_for_http())
        .layer(tower_http::set_header::SetResponseHeaderLayer::overriding(
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ))
        // Одно соединение — один запрос: таймаут чтения заголовков действует на каждый запрос.
        .layer(tower_http::set_header::SetResponseHeaderLayer::overriding(
            header::CONNECTION,
            HeaderValue::from_static("close"),
        ));
    let listener = TcpListener::bind("0.0.0.0:0").await.map_err(|err| {
        AppError::coded_details(
            "P2P_TUNNEL_FAILED",
            "Не удалось открыть локальный порт для P2P-сервера.",
            err.to_string(),
        )
    })?;
    let port = listener
        .local_addr()
        .map_err(|err| AppError::internal(format!("Не удалось определить порт P2P-сервера: {err}")))?
        .port();
    let shutdown = CancellationToken::new();
    let shutdown_clone = shutdown.clone();
    let guarded = GuardedListener {
        inner: listener,
        timeouts,
    };
    let join = tokio::spawn(async move {
        let _ = axum::serve(guarded, app)
            .with_graceful_shutdown(shutdown_clone.cancelled_owned())
            .await;
    });
    Ok(LocalServer {
        port,
        shutdown,
        join: Some(join),
    })
}

async fn check_public_health(http: &reqwest::Client, base_url: &str) -> bool {
    let health_url = format!("{}/health", base_url.trim_end_matches('/'));
    for attempt in 0..4u32 {
        if let Ok(response) = http
            .get(&health_url)
            .timeout(Duration::from_secs(2))
            .send()
            .await
        {
            if response.status().is_success() {
                return true;
            }
        }
        if attempt < 3 {
            tokio::time::sleep(Duration::from_millis(900)).await;
        }
    }
    false
}

fn reset_failed_status(hub: &P2pHub, instance_id: Option<&str>, instance_name: Option<&str>, error: &str) {
    let mut status = P2pHostStatusDto::default();
    status.state = "error".to_string();
    status.instance_id = instance_id.map(str::to_string);
    status.instance_name = instance_name.map(str::to_string);
    status.error = Some(error.to_string());
    hub.set_host_status(status);
}

/// Запускает раздачу сборки: локальный сервер → UPnP (если включён) → Cloudflare Quick Tunnel.
pub async fn p2p_start_host(state: &AppState, instance_id: &str) -> Result<P2pHostStatusDto, AppError> {
    let _op_guard = state.p2p_hub.op_lock.lock().await;
    if state
        .p2p_hub
        .host
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .is_some()
    {
        return Err(AppError::coded(
            "P2P_ALREADY_RUNNING",
            "Раздача уже запущена. Остановите текущую раздачу перед запуском новой.",
        ));
    }
    let uuid = parse_instance_id(instance_id)?;

    let mut status = P2pHostStatusDto {
        state: "starting".to_string(),
        message: Some("Подготовка локального сервера…".to_string()),
        ..P2pHostStatusDto::default()
    };
    state.p2p_hub.set_host_status(status.clone());
    emit_p2p_status(
        &state.events,
        "host",
        "starting",
        None,
        None,
        None,
        None,
        None,
        status.message.as_deref(),
    );

    let result: Result<P2pHostStatusDto, AppError> = async {
        let guard = state.try_lock_instance(&uuid)?;
        let instance = instances::load_instance(state, instance_id).await?;
        status.instance_id = Some(instance.id.clone());
        status.instance_name = Some(instance.name.clone());
        state.p2p_hub.update_host_status(|current| {
            current.instance_id = Some(instance.id.clone());
            current.instance_name = Some(instance.name.clone());
        });
        let label = format!("Раздача «{}»", instance.name);
        let (task_id, reporter) = begin_task(state, None, "tunnel", &label)?;
        let task_result: Result<P2pHostStatusDto, AppError> = async {
            reporter.set_stage("preparing", Some("Сбор снимка файлов сборки (SHA-1)…"));
            let game_dir = game_dir_for_instance(&state.paths, &instance.id)?;
            let instance_for_scan = instance.clone();
            let game_for_scan = game_dir.clone();
            let (manifest, file_map) = tokio::task::spawn_blocking(move || {
                build_manifest_sync(&instance_for_scan, &game_for_scan)
            })
            .await
            .map_err(|err| AppError::internal(format!("Ошибка сбора файлов для раздачи: {err}")))??;
            reporter.check_cancelled()?;

            let token = uuid::Uuid::new_v4().simple().to_string();
            let files_count = manifest.files.len() as u32;
            let files_bytes: u64 = manifest.files.iter().map(|file| file.size).sum();
            let empty_warning = if manifest.files.is_empty() {
                Some("В сборке нет файлов в mods/config/resourcepacks/shaderpacks — друзья получат только метаданные профиля без контента.".to_string())
            } else {
                None
            };

            reporter.set_stage("server", Some("Запуск локального HTTP-сервера…"));
            let server = start_local_server(&manifest, token.clone(), file_map).await?;
            let local_port = server.port;
            state.p2p_hub.update_host_status(|current| {
                current.local_port = Some(local_port);
                current.message = Some(format!("Локальный сервер запущен на порту {local_port}"));
            });
            emit_p2p_status(
                &state.events,
                "host",
                "starting",
                None,
                None,
                None,
                Some(local_port),
                None,
                Some("Локальный сервер запущен"),
            );
            status.local_port = Some(local_port);

            let LocalServer {
                shutdown: server_shutdown,
                join: server_join,
                ..
            } = server;
            // Обёртка, чтобы гарантированно остановить сервер при ошибке до регистрации хоста.
            let mut pending_server: Option<(CancellationToken, Option<tokio::task::JoinHandle<()>>)> =
                Some((server_shutdown.clone(), server_join));

            let prefer_upnp = state.config.read().await.p2p.prefer_upnp;
            let mut upnp_mapping: Option<UpnpMapping> = None;
            let mut tunnel_process: Option<Arc<TunnelProcess>> = None;
            let mut channel: Option<String> = None;
            let mut base_url: Option<String> = None;
            let mut notes: Vec<String> = Vec::new();
            if let Some(warning) = empty_warning {
                notes.push(warning);
            }

            if prefer_upnp {
                reporter.set_stage("upnp", Some("Настройка UPnP-маппинга…"));
                match upnp::try_map(local_port).await {
                    Ok(mapping) => {
                        let authority = upnp::mapping_authority(mapping.external_ip, mapping.external_port);
                        let candidate_base = format!("http://{authority}");
                        if check_public_health(&state.http, &candidate_base).await {
                            channel = Some("upnp".to_string());
                            base_url = Some(candidate_base);
                            upnp_mapping = Some(mapping);
                        } else {
                            notes.push("UPnP-порт не прошёл проверку /health (возможно, CGNAT) — используется Cloudflare Tunnel.".to_string());
                            upnp::remove_mapping(mapping).await;
                        }
                    }
                    Err(err) => {
                        notes.push(format!(
                            "UPnP недоступен ({}) — используется Cloudflare Tunnel.",
                            err.details().unwrap_or(err.code())
                        ));
                    }
                }
            }

            if base_url.is_none() {
                reporter.set_stage("tunnel", Some("Подготовка Cloudflare Quick Tunnel…"));
                state.p2p_hub.update_host_status(|current| {
                    current.message = Some("Запуск Cloudflare Quick Tunnel…".to_string());
                });
                emit_p2p_status(
                    &state.events,
                    "host",
                    "starting",
                    Some("cloudflared"),
                    None,
                    None,
                    Some(local_port),
                    None,
                    Some("Запуск Cloudflare Quick Tunnel…"),
                );
                let tunnel_result: Result<(PathBuf, Arc<TunnelProcess>), AppError> = async {
                    let binary = tunnel::ensure_cloudflared(state, Some(reporter.as_ref())).await?;
                    let process = tunnel::start_tunnel(&state.http, &binary, local_port).await?;
                    Ok((binary, Arc::new(process)))
                }
                .await;
                match tunnel_result {
                    Ok((_binary, process)) => {
                        let url = process.url.clone();
                        channel = Some("cloudflared".to_string());
                        base_url = Some(url);
                        tunnel_process = Some(process);
                    }
                    Err(err) => {
                        if let Some((shutdown, join)) = pending_server.take() {
                            shutdown.cancel();
                            stop_server_task(join).await;
                        }
                        if let Some(mapping) = upnp_mapping.take() {
                            upnp::remove_mapping(mapping).await;
                        }
                        return Err(err);
                    }
                }
            }

            let base = base_url
                .as_deref()
                .unwrap_or_default()
                .trim_end_matches('/')
                .to_string();
            let share_url = format!("{base}/s/{token}/");
            let code = match encode_share_code(&share_url) {
                Ok(code) => code,
                Err(err) => {
                    if let Some((shutdown, join)) = pending_server.take() {
                        shutdown.cancel();
                        stop_server_task(join).await;
                    }
                    if let Some(process) = tunnel_process.take() {
                        process.stop().await;
                    }
                    if let Some(mapping) = upnp_mapping.take() {
                        upnp::remove_mapping(mapping).await;
                    }
                    return Err(err);
                }
            };
            let warning = if notes.is_empty() {
                None
            } else {
                Some(notes.join(" "))
            };
            let final_status = P2pHostStatusDto {
                active: true,
                state: "online".to_string(),
                instance_id: Some(instance.id.clone()),
                instance_name: Some(instance.name.clone()),
                channel: channel.clone(),
                local_port: Some(local_port),
                url: Some(share_url.clone()),
                code: Some(code.clone()),
                warning: warning.clone(),
                error: None,
                message: Some("Раздача активна. Передайте другу код или ссылку.".to_string()),
                files_count,
                files_bytes,
            };

            let renew_task = if let Some(mapping) = &upnp_mapping {
                let renewal = mapping.clone();
                let cancel = server_shutdown.clone();
                let hub_for_renew = state.p2p_hub.clone();
                Some(tokio::spawn(async move {
                    loop {
                        tokio::select! {
                            _ = cancel.cancelled() => break,
                            _ = tokio::time::sleep(Duration::from_secs(1800)) => {
                                if let Err(err) = upnp::renew_mapping(&renewal).await {
                                    tracing::warn!(error = %err, "Не удалось продлить UPnP-маппинг");
                                    hub_for_renew.update_host_status(|current| {
                                        if current.channel.as_deref() == Some("upnp") && current.warning.is_none() {
                                            current.warning = Some(
                                                "Не удалось продлить UPnP-маппинг — прямое подключение может стать недоступно.".to_string(),
                                            );
                                        }
                                    });
                                }
                            }
                        }
                    }
                }))
            } else {
                None
            };
            let (shutdown, join) = pending_server.take().ok_or_else(|| {
                AppError::internal("Внутренняя ошибка состояния P2P-сервера.")
            })?;
            let active = ActiveHost {
                server_shutdown: shutdown,
                server_join: join,
                tunnel: tunnel_process,
                upnp: upnp_mapping,
                renew_task,
                _instance_guard: guard,
            };
            {
                let mut guard_host = state
                    .p2p_hub
                    .host
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                *guard_host = Some(active);
            }
            tracing::info!(
                instance_id = %instance.id,
                channel = ?channel,
                files = files_count,
                "P2P-раздача запущена"
            );
            state.p2p_hub.set_host_status(final_status.clone());
            emit_p2p_status(
                &state.events,
                "host",
                "online",
                channel.as_deref(),
                Some(&share_url),
                Some(&code),
                Some(local_port),
                None,
                Some("Раздача активна"),
            );
            reporter.set_stage("online", Some("Раздача активна."));
            Ok(final_status)
        }
        .await;
        match &task_result {
            Ok(_) => reporter.finish_ok(Some("Раздача запущена.")),
            Err(err) => {
                if err.code() == "TASK_CANCELLED" {
                    reporter.finish_cancelled();
                } else {
                    reporter.finish_error(&err.to_string());
                }
            }
        }
        state.finish_task(&task_id);
        task_result
    }
    .await;

    if let Err(err) = &result {
        tracing::warn!(code = err.code(), error = %err, "Не удалось запустить P2P-раздачу");
        let current = state.p2p_hub.host_status();
        reset_failed_status(
            &state.p2p_hub,
            current.instance_id.as_deref(),
            current.instance_name.as_deref(),
            &err.to_string(),
        );
        emit_p2p_status(
            &state.events,
            "host",
            "error",
            None,
            None,
            None,
            current.local_port,
            Some(&err.to_string()),
            None,
        );
    }
    result
}

/// Дожидается остановки локального сервера, а при таймауте принудительно прерывает задачу
/// (иначе `JoinHandle` отсоединяется и сервер продолжает отдавать файлы со старым токеном).
async fn stop_server_task(join: Option<tokio::task::JoinHandle<()>>) {
    let Some(mut join) = join else {
        return;
    };
    if tokio::time::timeout(Duration::from_secs(3), &mut join).await.is_err() {
        join.abort();
        let _ = join.await;
    }
}

pub async fn p2p_stop_host(state: &AppState) -> Result<P2pHostStatusDto, AppError> {
    let _op_guard = state.p2p_hub.op_lock.lock().await;
    let active = {
        let mut guard = state
            .p2p_hub
            .host
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.take()
    };
    let Some(active) = active else {
        let idle = P2pHostStatusDto::default();
        state.p2p_hub.set_host_status(idle.clone());
        return Ok(idle);
    };
    state.p2p_hub.update_host_status(|current| {
        current.state = "stopping".to_string();
        current.message = Some("Остановка раздачи…".to_string());
    });
    emit_p2p_status(
        &state.events,
        "host",
        "stopping",
        None,
        None,
        None,
        None,
        None,
        Some("Остановка раздачи…"),
    );

    let ActiveHost {
        server_shutdown,
        server_join,
        tunnel,
        upnp,
        renew_task,
        _instance_guard,
    } = active;
    if let Some(renew) = renew_task {
        renew.abort();
    }
    if let Some(process) = tunnel {
        process.stop().await;
    }
    if let Some(mapping) = upnp {
        upnp::remove_mapping(mapping).await;
    }
    server_shutdown.cancel();
    stop_server_task(server_join).await;
    drop(_instance_guard);
    tracing::info!("P2P-раздача остановлена");

    let idle = P2pHostStatusDto::default();
    state.p2p_hub.set_host_status(idle.clone());
    emit_p2p_status(
        &state.events,
        "host",
        "idle",
        None,
        None,
        None,
        None,
        None,
        Some("Раздача остановлена"),
    );
    Ok(idle)
}

pub fn p2p_get_status(state: &AppState) -> P2pStatusResponse {
    P2pStatusResponse {
        host: state.p2p_hub.host_status(),
        client: state.p2p_hub.client_status(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TestEnv;

    fn sample_manifest(files: Vec<P2pFileEntry>) -> P2pManifest {
        P2pManifest {
            schema_version: 1,
            created_at: now_rfc3339(),
            profile: P2pProfile {
                name: "Test Pack".into(),
                minecraft_version: "1.21.1".into(),
                loader: P2pLoaderInfo {
                    kind: LoaderKind::Fabric,
                    version: Some("0.16.5".into()),
                },
                suggested_java_major: 21,
            },
            directories: MANAGED_DIRS.iter().map(|dir| dir.to_string()).collect(),
            files,
        }
    }

    #[test]
    fn validates_manifest_paths_and_hashes() {
        let sha = "a".repeat(40);
        let valid = sample_manifest(vec![P2pFileEntry {
            path: "mods/test.jar".into(),
            size: 3,
            sha1: sha.clone(),
        }]);
        validate_manifest(&valid).expect("valid manifest");

        for bad_path in [
            "../evil.jar",
            "/mods/abs.jar",
            "versions/1.21.1/1.21.1.jar",
            "mods/../../evil.jar",
            ".frostborn/content-index.json",
            "mods\\win.jar",
            "mods",
        ] {
            let bad = sample_manifest(vec![P2pFileEntry {
                path: bad_path.into(),
                size: 1,
                sha1: sha.clone(),
            }]);
            assert_eq!(
                validate_manifest(&bad).unwrap_err().code(),
                "P2P_INVALID_MANIFEST",
                "path {bad_path}"
            );
        }
        let bad_hash = sample_manifest(vec![P2pFileEntry {
            path: "mods/test.jar".into(),
            size: 1,
            sha1: "XYZ".into(),
        }]);
        assert_eq!(
            validate_manifest(&bad_hash).unwrap_err().code(),
            "P2P_INVALID_MANIFEST"
        );
        let mut bad_schema = valid.clone();
        bad_schema.schema_version = 2;
        assert_eq!(
            validate_manifest(&bad_schema).unwrap_err().code(),
            "P2P_INVALID_MANIFEST"
        );
        let duplicated = sample_manifest(vec![
            P2pFileEntry { path: "mods/test.jar".into(), size: 1, sha1: sha.clone() },
            P2pFileEntry { path: "mods/test.jar".into(), size: 1, sha1: sha.clone() },
        ]);
        assert_eq!(
            validate_manifest(&duplicated).unwrap_err().code(),
            "P2P_INVALID_MANIFEST"
        );
        // Пути, различающиеся только регистром, конфликтуют на Windows/macOS.
        let case_duplicated = sample_manifest(vec![
            P2pFileEntry { path: "mods/Test.jar".into(), size: 1, sha1: sha.clone() },
            P2pFileEntry { path: "mods/test.jar".into(), size: 1, sha1: sha },
        ]);
        assert_eq!(
            validate_manifest(&case_duplicated).unwrap_err().code(),
            "P2P_INVALID_MANIFEST"
        );
    }

    #[tokio::test]
    async fn closes_slow_header_connection_and_sets_connection_close() {
        let manifest = sample_manifest(vec![]);
        let server = start_local_server_with_timeouts(
            &manifest,
            "0123456789abcdef0123456789abcdef".to_string(),
            HashMap::new(),
            ServerTimeouts {
                header_read: Duration::from_millis(300),
                write_idle: Duration::from_secs(5),
            },
        )
        .await
        .expect("server");
        use tokio::io::AsyncWriteExt;
        let mut stream = TcpStream::connect(("127.0.0.1", server.port))
            .await
            .expect("connect");
        // Медленный клиент: прислал часть заголовков и молчит (классический slowloris).
        stream
            .write_all(b"GET /health HTTP/1.1\r\nHost: localhost\r\n")
            .await
            .expect("partial headers");
        let mut buf = [0u8; 64];
        let read_result = tokio::time::timeout(Duration::from_secs(3), stream.read(&mut buf))
            .await
            .expect("сервер обязан закрыть соединение по таймауту заголовков");
        match read_result {
            Ok(0) | Err(_) => {}
            Ok(n) => panic!("неожиданные данные от сервера: {n} байт"),
        }

        // Обычный запрос после этого обслуживается, ответ помечен Connection: close.
        let client = reqwest::Client::new();
        let response = client
            .get(format!("http://127.0.0.1:{}/health", server.port))
            .send()
            .await
            .expect("health");
        assert!(response.status().is_success());
        assert_eq!(
            response
                .headers()
                .get(reqwest::header::CONNECTION)
                .and_then(|value| value.to_str().ok()),
            Some("close")
        );
        server.stop().await;
    }

    #[tokio::test]
    async fn builds_manifest_and_serves_only_manifest_files() {
        let env = TestEnv::new();
        let created = instances::create_instance(
            &env.state,
            instances::CreateInstanceInput {
                name: "Share Pack".into(),
                minecraft_version: "1.21.1".into(),
                loader_kind: None,
                loader_version: None,
                task_id: None,
            },
        )
        .await
        .unwrap();
        let game_dir = game_dir_for_instance(&env.state.paths, &created.instance.id).unwrap();
        fs::create_dir_all(game_dir.join("config")).unwrap();
        fs::write(game_dir.join("mods/active.jar"), b"active-mod").unwrap();
        fs::write(game_dir.join("mods/off.jar.disabled"), b"disabled-mod").unwrap();
        fs::write(game_dir.join("mods/notes.txt"), b"not-a-jar").unwrap();
        fs::write(game_dir.join("config/settings.toml"), b"a=1").unwrap();
        fs::write(game_dir.join("secret.txt"), b"outside").unwrap();
        let instance = instances::load_instance(&env.state, &created.instance.id).await.unwrap();
        let (manifest, map) = build_manifest_sync(&instance, &game_dir).expect("manifest");
        let paths: Vec<String> = manifest.files.iter().map(|file| file.path.clone()).collect();
        assert_eq!(paths, vec!["config/settings.toml".to_string(), "mods/active.jar".to_string()]);
        validate_manifest(&manifest).expect("validate");

        let token = "0123456789abcdef0123456789abcdef".to_string();
        let server = start_local_server(&manifest, token.clone(), map).await.expect("server");
        let base = format!("http://127.0.0.1:{}", server.port);
        let client = reqwest::Client::new();

        let health: serde_json::Value = client
            .get(format!("{base}/health"))
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(health["ok"], true);
        assert_eq!(health["app"], "Frostborn");

        assert_eq!(
            client.get(format!("{base}/s/wrongtoken/manifest.json")).send().await.unwrap().status().as_u16(),
            404
        );
        let resp = client
            .get(format!("{base}/s/{token}/manifest.json"))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status().as_u16(), 200);
        let served_manifest: P2pManifest = resp.json().await.unwrap();
        assert_eq!(served_manifest, manifest);

        let file_resp = client
            .get(format!("{base}/s/{token}/files/mods/active.jar"))
            .send()
            .await
            .unwrap();
        assert_eq!(file_resp.status().as_u16(), 200);
        assert_eq!(file_resp.headers().get("x-content-sha1").unwrap().to_str().unwrap(), manifest.files[1].sha1);
        let bytes = file_resp.bytes().await.unwrap();
        assert_eq!(&bytes[..], b"active-mod");

        for forbidden in [
            format!("{base}/s/{token}/files/mods/off.jar.disabled"),
            format!("{base}/s/{token}/files/mods/notes.txt"),
            format!("{base}/s/{token}/files/secret.txt"),
            format!("{base}/s/wrongtoken/files/mods/active.jar"),
        ] {
            assert_eq!(client.get(&forbidden).send().await.unwrap().status().as_u16(), 404);
        }

        // Файл изменился на диске после сборки манифеста → 409.
        fs::write(game_dir.join("config/settings.toml"), b"changed-size").unwrap();
        let conflict = client
            .get(format!("{base}/s/{token}/files/config/settings.toml"))
            .send()
            .await
            .unwrap();
        assert_eq!(conflict.status().as_u16(), 409);

        let port = server.port;
        server.stop().await;
        // После остановки сервера порт свободен и соединение не обслуживается.
        assert!(tokio::net::TcpListener::bind(("127.0.0.1", port)).await.is_ok());
    }
}
