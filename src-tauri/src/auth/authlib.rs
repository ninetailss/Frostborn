use std::path::{Path, PathBuf};

use futures_util::StreamExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use uuid::Uuid;

use crate::core::storage;
use crate::core::time::now_rfc3339;
use crate::error::AppError;
use crate::state::AppState;

pub const AUTHLIB_METADATA_URL: &str = "https://authlib-injector.yushi.moe/artifact/latest.json";
pub const AUTHLIB_GITHUB_RELEASE_URL: &str =
    "https://api.github.com/repos/yushijinhun/authlib-injector/releases/latest";
pub const AUTHLIB_JAR_NAME: &str = "authlib-injector.jar";
pub const AUTHLIB_META_NAME: &str = "authlib-injector.json";
const MAX_AUTHLIB_JAR_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AuthlibMetadata {
    pub version: String,
    #[serde(default)]
    pub build_number: Option<u64>,
    #[serde(default)]
    pub release_time: Option<String>,
    pub download_url: String,
    #[serde(default)]
    pub sha256: Option<String>,
    #[serde(default)]
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthlibInstalledMeta {
    #[serde(flatten)]
    pub artifact: AuthlibMetadata,
    pub downloaded_at: String,
    pub jar_sha256: String,
}

pub fn parse_artifact_metadata(value: &serde_json::Value) -> Result<AuthlibMetadata, AppError> {
    let version = value
        .get("version")
        .and_then(|v| v.as_str())
        .filter(|v| !v.trim().is_empty())
        .ok_or_else(|| AppError::coded("DOWNLOAD_FAILED", "Метаданные authlib-injector не содержат версии."))?
        .to_string();
    let download_url = value
        .get("download_url")
        .and_then(|v| v.as_str())
        .filter(|v| v.starts_with("https://"))
        .ok_or_else(|| AppError::coded("DOWNLOAD_FAILED", "Метаданные authlib-injector не содержат URL загрузки."))?
        .to_string();
    let build_number = value.get("build_number").and_then(|v| v.as_u64());
    let release_time = value.get("release_time").and_then(|v| v.as_str()).map(str::to_string);
    let sha256 = value
        .get("checksums")
        .and_then(|v| v.get("sha256"))
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| s.len() == 64);
    Ok(AuthlibMetadata {
        version,
        build_number,
        release_time,
        download_url,
        sha256,
        source: "authlib-injector.yushi.moe".to_string(),
    })
}

fn parse_github_release_metadata(value: &serde_json::Value) -> Result<AuthlibMetadata, AppError> {
    let tag = value
        .get("tag_name")
        .and_then(|v| v.as_str())
        .ok_or_else(|| AppError::coded("DOWNLOAD_FAILED", "GitHub Release authlib-injector не содержит тега."))?;
    let version = tag.trim_start_matches('v').to_string();
    let asset = value
        .get("assets")
        .and_then(|v| v.as_array())
        .and_then(|assets| {
            assets.iter().find(|asset| {
                asset
                    .get("name")
                    .and_then(|name| name.as_str())
                    .map(|name| name.ends_with(".jar") && name.contains("authlib-injector"))
                    .unwrap_or(false)
            })
        })
        .ok_or_else(|| AppError::coded("DOWNLOAD_FAILED", "В релизе authlib-injector не найден JAR-файл."))?;
    let download_url = asset
        .get("browser_download_url")
        .and_then(|v| v.as_str())
        .filter(|v| v.starts_with("https://"))
        .ok_or_else(|| AppError::coded("DOWNLOAD_FAILED", "Не найден URL JAR-файла authlib-injector."))?
        .to_string();
    // GitHub Releases отдаёт digest вида `sha256:<hex>`; без него fallback не пройдёт проверку.
    let sha256 = asset
        .get("digest")
        .and_then(|v| v.as_str())
        .and_then(|v| v.strip_prefix("sha256:"))
        .map(|v| v.trim().to_ascii_lowercase())
        .filter(|v| v.len() == 64 && v.chars().all(|c| c.is_ascii_hexdigit()));
    Ok(AuthlibMetadata {
        version,
        build_number: None,
        release_time: value
            .get("published_at")
            .and_then(|v| v.as_str())
            .map(str::to_string),
        download_url,
        sha256,
        source: "github.com/yushijinhun/authlib-injector".to_string(),
    })
}

/// Проверяет, что файл является валидным JAR (ZIP с `META-INF/MANIFEST.MF`).
pub fn is_valid_jar(path: &Path) -> bool {
    let Ok(file) = std::fs::File::open(path) else {
        return false;
    };
    let Ok(mut archive) = zip::ZipArchive::new(file) else {
        return false;
    };
    let valid = archive.by_name("META-INF/MANIFEST.MF").is_ok();
    valid
}

pub fn injector_path(state: &AppState) -> PathBuf {
    state.paths.tools_dir.join(AUTHLIB_JAR_NAME)
}

async fn fetch_metadata(state: &AppState) -> Result<AuthlibMetadata, AppError> {
    let primary = state.http.get(AUTHLIB_METADATA_URL).send().await;
    let primary_error = match primary {
        Ok(response) if response.status().is_success() => {
            let value: serde_json::Value = response.json().await.map_err(|err| {
                AppError::coded_details(
                    "DOWNLOAD_FAILED",
                    "Некорректные метаданные authlib-injector.",
                    err.to_string(),
                )
            })?;
            match parse_artifact_metadata(&value) {
                Ok(meta) => return Ok(meta),
                Err(err) => err,
            }
        }
        Ok(response) => AppError::coded_details(
            "DOWNLOAD_FAILED",
            "Сервер authlib-injector вернул ошибку.",
            format!("HTTP {}", response.status().as_u16()),
        ),
        Err(err) => AppError::coded_details(
            "DOWNLOAD_FAILED",
            "Не удалось получить метаданные authlib-injector.",
            err.to_string(),
        ),
    };
    // Резервный источник — GitHub Releases.
    let fallback_metadata = async {
        let response = state
            .http
            .get(AUTHLIB_GITHUB_RELEASE_URL)
            .header("Accept", "application/vnd.github+json")
            .send()
            .await
            .ok()?;
        if !response.status().is_success() {
            return None;
        }
        let value: serde_json::Value = response.json().await.ok()?;
        parse_github_release_metadata(&value).ok()
    }
    .await;
    match fallback_metadata {
        Some(meta) => Ok(meta),
        None => Err(primary_error),
    }
}

async fn download_to_file(
    state: &AppState,
    metadata: &AuthlibMetadata,
    part_path: &Path,
) -> Result<String, AppError> {
    let response = state
        .http
        .get(&metadata.download_url)
        .send()
        .await
        .map_err(|err| {
            AppError::coded_details(
                "AUTH_NETWORK",
                "Не удалось скачать authlib-injector.jar.",
                err.to_string(),
            )
        })?;
    let status = response.status();
    if !status.is_success() {
        return Err(AppError::coded_details(
            "DOWNLOAD_FAILED",
            "Сервер загрузки authlib-injector.jar вернул ошибку.",
            format!("HTTP {}", status.as_u16()),
        ));
    }
    let mut file = tokio::fs::File::create(part_path).await.map_err(|err| {
        AppError::coded_details(
            "STORAGE_IO",
            "Не удалось создать временный файл authlib-injector.jar.",
            err.to_string(),
        )
    })?;
    let mut hasher = Sha256::new();
    let mut stream = response.bytes_stream();
    let mut total: u64 = 0;
    while let Some(chunk) = stream.next().await {
        let bytes = chunk.map_err(|err| {
            AppError::coded_details(
                "AUTH_NETWORK",
                "Обрыв при загрузке authlib-injector.jar.",
                err.to_string(),
            )
        })?;
        total = total.saturating_add(bytes.len() as u64);
        if total > MAX_AUTHLIB_JAR_BYTES {
            return Err(AppError::coded(
                "DOWNLOAD_FAILED",
                "Загрузка authlib-injector.jar превысила допустимый размер.",
            ));
        }
        file.write_all(&bytes).await.map_err(|err| {
            AppError::coded_details(
                "STORAGE_IO",
                "Не удалось записать authlib-injector.jar.",
                err.to_string(),
            )
        })?;
        hasher.update(&bytes);
    }
    file.flush().await.map_err(|err| {
        AppError::coded_details(
            "STORAGE_IO",
            "Не удалось сохранить authlib-injector.jar.",
            err.to_string(),
        )
    })?;
    drop(file);
    let digest: [u8; 32] = hasher.finalize().into();
    Ok(digest.iter().map(|byte| format!("{byte:02x}")).collect())
}

/// Гарантирует наличие валидного authlib-injector.jar в `<DATA_DIR>/tools/`.
/// При наличии кэша сеть не используется; при его отсутствии JAR скачивается и проверяется.
pub async fn ensure_injector(state: &AppState) -> Result<PathBuf, AppError> {
    let jar_path = injector_path(state);
    ensure_injector_in(state, &jar_path).await
}

async fn ensure_injector_in(state: &AppState, jar_path: &Path) -> Result<PathBuf, AppError> {
    if jar_path.is_file() {
        let jar_clone = jar_path.to_path_buf();
        let valid = tokio::task::spawn_blocking(move || is_valid_jar(&jar_clone))
            .await
            .unwrap_or(false);
        if valid {
            return Ok(jar_path.to_path_buf());
        }
    }
    let metadata = fetch_metadata(state).await.map_err(|err| {
        AppError::coded_details(
            "AUTH_NETWORK",
            "authlib-injector.jar не найден локально, а загрузить его не удалось. Проверьте подключение к интернету.",
            err.details().unwrap_or(err.code()).to_string(),
        )
    })?;
    // Fail-closed: без ожидаемого SHA-256 (ни primary, ни GitHub digest) JAR не принимаем.
    let expected_sha256 = metadata.sha256.clone().ok_or_else(|| {
        AppError::coded(
            "DOWNLOAD_FAILED",
            "Метаданные authlib-injector не содержат SHA-256. Загрузка остановлена для безопасности.",
        )
    })?;
    if let Some(parent) = jar_path.parent() {
        tokio::fs::create_dir_all(parent).await.map_err(|err| {
            AppError::storage_io("Не удалось создать каталог tools.", Some(err.to_string()))
        })?;
    }
    let part_path = jar_path.with_extension(format!("jar.part-{}", Uuid::new_v4().simple()));
    let sha256 = match download_to_file(state, &metadata, &part_path).await {
        Ok(value) => value,
        Err(err) => {
            let _ = tokio::fs::remove_file(&part_path).await;
            return Err(err);
        }
    };
    let cleanup = |path: PathBuf| async move {
        let _ = tokio::fs::remove_file(path).await;
    };
    if !expected_sha256.eq_ignore_ascii_case(&sha256) {
        cleanup(part_path.clone()).await;
        return Err(AppError::coded_details(
            "HASH_MISMATCH",
            "Скачанный authlib-injector.jar не прошёл проверку SHA-256.",
            format!("ожидалось {expected_sha256}, получено {sha256}"),
        ));
    }
    let part_for_check = part_path.clone();
    let valid = tokio::task::spawn_blocking(move || is_valid_jar(&part_for_check))
        .await
        .unwrap_or(false);
    if !valid {
        cleanup(part_path.clone()).await;
        return Err(AppError::coded(
            "DOWNLOAD_FAILED",
            "Скачанный authlib-injector.jar не является валидным JAR-файлом.",
        ));
    }
    if jar_path.exists() {
        let _ = tokio::fs::remove_file(jar_path).await;
    }
    tokio::fs::rename(&part_path, jar_path).await.map_err(|err| {
        AppError::storage_io(
            "Не удалось сохранить authlib-injector.jar.",
            Some(err.to_string()),
        )
    })?;
    let installed = AuthlibInstalledMeta {
        artifact: metadata,
        downloaded_at: now_rfc3339(),
        jar_sha256: sha256,
    };
    let meta_path = jar_path.with_file_name(AUTHLIB_META_NAME);
    let _ = storage::write_json(&meta_path, &installed, false);
    Ok(jar_path.to_path_buf())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TestEnv;

    fn write_jar(path: &Path, with_manifest: bool) {
        let file = std::fs::File::create(path).expect("create jar");
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        writer.start_file("META-INF/MANIFEST.MF", options).expect("manifest");
        use std::io::Write;
        writer.write_all(b"Manifest-Version: 1.0\r\n").expect("write manifest");
        if with_manifest {
            writer.start_file("com/example/Main.class", options).expect("class");
            writer.write_all(&[0xCA, 0xFE, 0xBA, 0xBE]).expect("write class");
        }
        writer.finish().expect("finish jar");
    }

    #[test]
    fn validates_jar_and_parses_metadata() {
        let root = std::env::temp_dir().join(format!("frostborn-authlib-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&root).expect("mkdir");
        let good = root.join("good.jar");
        write_jar(&good, true);
        assert!(is_valid_jar(&good));

        let not_jar = root.join("bad.jar");
        std::fs::write(&not_jar, b"not a zip").expect("write");
        assert!(!is_valid_jar(&not_jar));

        let missing_manifest = root.join("no-manifest.jar");
        {
            let file = std::fs::File::create(&missing_manifest).expect("create");
            let mut writer = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default();
            writer.start_file("some.txt", options).expect("file");
            writer.finish().expect("finish");
        }
        assert!(!is_valid_jar(&missing_manifest));

        let meta = parse_artifact_metadata(&serde_json::json!({
            "build_number": 56,
            "version": "1.2.8",
            "release_time": "2026-07-11T17:14:13Z",
            "download_url": "https://authlib-injector.yushi.moe/artifact/56/authlib-injector-1.2.8.jar",
            "checksums": {"sha256": "9C7F4343E6C82034958FFB48C14A2CB0C85928BE7283103CE17DA00C6D5A7B10"}
        }))
        .expect("metadata");
        assert_eq!(meta.version, "1.2.8");
        assert_eq!(meta.build_number, Some(56));
        assert_eq!(meta.sha256.as_deref().map(str::len), Some(64));
        assert!(parse_artifact_metadata(&serde_json::json!({"version": "1"})).is_err());

        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn reuses_cached_valid_jar_without_network() {
        let env = TestEnv::new();
        let jar = env.state.paths.tools_dir.join(AUTHLIB_JAR_NAME);
        write_jar(&jar, true);
        let path = ensure_injector(&env.state).await.expect("cached jar");
        assert_eq!(path, jar);
    }
}
