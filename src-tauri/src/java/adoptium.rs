use std::fs;
use std::path::{Path, PathBuf};

use futures_util::StreamExt;
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use uuid::Uuid;

use crate::core::archive::{extract_tar_gz_to, extract_zip_to};
use crate::core::progress::{begin_task, TaskReporter};
use crate::core::storage;
use crate::core::time::now_rfc3339;
use crate::error::AppError;
use crate::state::AppState;

use super::detect::{self, java_executable_name, JavaRuntime};

const ADOPTIUM_LATEST: &str = "https://api.adoptium.net/v3/assets/latest";
const MAX_TEMURIN_ARCHIVE_BYTES: u64 = 512 * 1024 * 1024;

#[derive(Debug, Clone)]
struct TemurinPackage {
    url: String,
    checksum: Option<String>,
    size: Option<u64>,
    version: String,
}

pub fn adoptium_os() -> &'static str {
    if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "mac"
    } else {
        "linux"
    }
}

pub fn adoptium_arch() -> Result<&'static str, AppError> {
    match std::env::consts::ARCH {
        "x86_64" => Ok("x64"),
        "aarch64" => Ok("aarch64"),
        "x86" => Ok("x86"),
        other => Err(AppError::coded(
            "JAVA_DOWNLOAD_FAILED",
            format!("Архитектура {other} не поддерживается для автоматической загрузки Temurin."),
        )),
    }
}

fn download_error(message: impl Into<String>, details: impl Into<String>) -> AppError {
    AppError::coded_details("JAVA_DOWNLOAD_FAILED", message, details)
}

async fn fetch_package(state: &AppState, major: u32) -> Result<TemurinPackage, AppError> {
    let arch = adoptium_arch()?;
    let response = state
        .http
        .get(format!("{ADOPTIUM_LATEST}/{major}/hotspot"))
        .query(&[
            ("architecture", arch),
            ("image_type", "jre"),
            ("os", adoptium_os()),
            ("vendor", "eclipse"),
        ])
        .send()
        .await
        .map_err(|err| download_error("Не удалось обратиться к Adoptium API v3.", err.to_string()))?;
    let status = response.status();
    if !status.is_success() {
        return Err(download_error(
            format!("Adoptium API вернул ошибку {status} для Java {major}."),
            format!("os={}, arch={arch}, image_type=jre", adoptium_os()),
        ));
    }
    let payload: Value = response
        .json()
        .await
        .map_err(|err| download_error("Некорректный ответ Adoptium API.", err.to_string()))?;
    let first = payload
        .as_array()
        .and_then(|items| items.first())
        .ok_or_else(|| download_error("Adoptium не нашёл сборку Temurin для этой платформы.", format!("Java {major}, {} {arch}", adoptium_os())))?;
    let package = &first["binary"]["package"];
    let url = package["link"]
        .as_str()
        .ok_or_else(|| download_error("В ответе Adoptium отсутствует ссылка на архив.", ""))?
        .to_string();
    if !url.starts_with("https://github.com/adoptium/") {
        return Err(download_error(
            "Adoptium API вернул неожиданный URL загрузки архива.",
            url,
        ));
    }
    let checksum = package["checksum"]
        .as_str()
        .map(|value| {
            value
                .rsplit(':')
                .next()
                .unwrap_or(value)
                .trim()
                .to_ascii_lowercase()
        })
        .filter(|value| value.len() == 64 && value.chars().all(|c| c.is_ascii_hexdigit()));
    let size = package["size"].as_u64();
    let version = first["version"]["semver"]
        .as_str()
        .or_else(|| first["release_name"].as_str())
        .or_else(|| package["name"].as_str())
        .unwrap_or("unknown")
        .to_string();
    Ok(TemurinPackage {
        url,
        checksum,
        size,
        version,
    })
}

async fn download_package(
    state: &AppState,
    reporter: &TaskReporter,
    package: &TemurinPackage,
    archive_path: &Path,
) -> Result<String, AppError> {
    let response = state
        .http
        .get(&package.url)
        .send()
        .await
        .map_err(|err| download_error("Не удалось начать загрузку Temurin.", err.to_string()))?;
    let status = response.status();
    if !status.is_success() {
        return Err(download_error(format!("Сервер загрузки Temurin вернул {status}."), &package.url));
    }
    let total_bytes = package
        .size
        .or_else(|| response.content_length())
        .unwrap_or(0);
    reporter.set_totals(1, total_bytes);
    reporter.set_stage("downloading", Some("Скачивание Temurin…"));

    let mut file = tokio::fs::File::create(archive_path)
        .await
        .map_err(|err| download_error("Не удалось создать файл архива Temurin.", err.to_string()))?;
    let mut hasher = Sha256::new();
    let mut stream = response.bytes_stream();
    let mut written: u64 = 0;
    while let Some(chunk) = stream.next().await {
        reporter.check_cancelled()?;
        let bytes = chunk.map_err(|err| download_error("Обрыв при загрузке Temurin.", err.to_string()))?;
        written = written.saturating_add(bytes.len() as u64);
        if let Some(expected_size) = package.size {
            if written > expected_size {
                return Err(download_error(
                    "Архив Temurin превысил заявленный размер.",
                    format!("ожидалось {expected_size} байт"),
                ));
            }
        }
        if written > MAX_TEMURIN_ARCHIVE_BYTES {
            return Err(download_error(
                "Загрузка Temurin превысила допустимый размер.",
                format!("лимит {MAX_TEMURIN_ARCHIVE_BYTES} байт"),
            ));
        }
        file.write_all(&bytes)
            .await
            .map_err(|err| download_error("Не удалось записать архив Temurin.", err.to_string()))?;
        hasher.update(&bytes);
        reporter.add_bytes(bytes.len() as u64);
    }
    file.flush()
        .await
        .map_err(|err| download_error("Не удалось сохранить архив Temurin.", err.to_string()))?;
    let digest: [u8; 32] = hasher.finalize().into();
    Ok(digest.iter().map(|byte| format!("{byte:02x}")).collect())
}

pub fn find_runtime_root(extract_dir: &Path) -> Option<PathBuf> {
    let bin = format!("bin/{}", java_executable_name());
    if extract_dir.join(&bin).is_file() {
        return Some(extract_dir.to_path_buf());
    }
    let entries = fs::read_dir(extract_dir).ok()?;
    let mut directories: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.is_dir())
        .collect();
    directories.sort();
    directories.into_iter().find(|dir| dir.join(&bin).is_file())
}

#[cfg(unix)]
fn make_bin_executable(root: &Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let bin = root.join("bin");
    if let Ok(entries) = fs::read_dir(&bin) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_file() {
                let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o755));
            }
        }
    }
    Ok(())
}

#[cfg(not(unix))]
fn make_bin_executable(_root: &Path) -> std::io::Result<()> {
    Ok(())
}

async fn install_inner(
    state: &AppState,
    major: u32,
    reporter: &TaskReporter,
) -> Result<JavaRuntime, AppError> {
    let arch = adoptium_arch()?;
    let os = adoptium_os();
    let staging = state
        .paths
        .runtimes_dir
        .join(format!(".staging-{}", Uuid::new_v4().simple()));
    tokio::fs::create_dir_all(&staging)
        .await
        .map_err(|err| download_error("Не удалось создать временный каталог для Temurin.", err.to_string()))?;

    let result = async {
        reporter.set_stage("resolving", Some("Получение информации о Temurin…"));
        let package = fetch_package(state, major).await?;
        reporter.check_cancelled()?;

        let archive_path = staging.join(if cfg!(windows) { "temurin.zip" } else { "temurin.tar.gz" });
        // Fail-closed: без SHA-256 из Adoptium API архив не принимаем.
        let expected_sha256 = package.checksum.clone().ok_or_else(|| {
            download_error(
                "Adoptium API не вернул SHA-256 для Temurin. Загрузка остановлена для безопасности.",
                &package.url,
            )
        })?;
        let sha256 = download_package(state, reporter, &package, &archive_path).await?;
        reporter.check_cancelled()?;
        reporter.set_stage("verifying", Some("Проверка SHA-256…"));
        if !expected_sha256.eq_ignore_ascii_case(&sha256) {
            return Err(AppError::coded(
                "HASH_MISMATCH",
                "Контрольная сумма скачанного Temurin не совпала с SHA-256 из Adoptium API.",
            ));
        }

        reporter.set_stage("extracting", Some("Распаковка Temurin…"));
        let extract_dir = staging.join("extract");
        let archive_clone = archive_path.clone();
        let extract_clone = extract_dir.clone();
        let is_zip = cfg!(windows);
        tokio::task::spawn_blocking(move || {
            if is_zip {
                extract_zip_to(&archive_clone, &extract_clone)
            } else {
                extract_tar_gz_to(&archive_clone, &extract_clone)
            }
        })
        .await
        .map_err(|err| download_error("Ошибка потока распаковки Temurin.", err.to_string()))??;
        reporter.check_cancelled()?;

        let root = find_runtime_root(&extract_dir).ok_or_else(|| {
            download_error("В архиве Temurin не найден исполняемый файл bin/java.", extract_dir.display().to_string())
        })?;
        make_bin_executable(&root)
            .map_err(|err| download_error("Не удалось выставить права на bin/java.", err.to_string()))?;

        let final_dir = state
            .paths
            .runtimes_dir
            .join(format!("temurin-{major}-{os}-{arch}"));
        // Атомарная замена: старый рантайм уводим в backup, при ошибке возвращаем на место,
        // чтобы каталог рантайма не исчезал из-под параллельного запуска.
        let backup_dir = state
            .paths
            .runtimes_dir
            .join(format!(".replace-{}", Uuid::new_v4().simple()));
        let had_existing = final_dir.exists();
        if had_existing {
            tokio::fs::rename(&final_dir, &backup_dir)
                .await
                .map_err(|err| download_error("Не удалось заменить старый рантайм Temurin.", err.to_string()))?;
        }
        if let Err(err) = tokio::fs::rename(&root, &final_dir).await {
            if had_existing {
                let _ = tokio::fs::rename(&backup_dir, &final_dir).await;
            }
            return Err(download_error("Не удалось переместить Temurin в runtimes/.", err.to_string()));
        }
        if had_existing {
            let _ = tokio::fs::remove_dir_all(&backup_dir).await;
        }

        let manifest = serde_json::json!({
            "major": major,
            "version": package.version,
            "os": os,
            "arch": arch,
            "vendor": "Eclipse Temurin",
            "executable": format!("bin/{}", java_executable_name()),
            "installed_at": now_rfc3339(),
            "source_url": package.url,
        });
        storage::write_json(&final_dir.join("runtime.json"), &manifest, false)
            .map_err(|err| download_error("Не удалось сохранить runtime.json.", err.to_string()))?;

        let executable = final_dir.join("bin").join(java_executable_name());
        Ok(JavaRuntime {
            executable: detect::clean_path(&executable),
            major,
            version: package.version.clone(),
            arch: arch.to_string(),
            vendor: "Eclipse Temurin".to_string(),
            source: "local".to_string(),
        })
    }
    .await;

    let _ = tokio::fs::remove_dir_all(&staging).await;
    result
}

/// Скачивает, проверяет и устанавливает Eclipse Temurin JRE указанной major-версии.
pub async fn install_temurin(
    state: &AppState,
    major: u32,
    requested_task_id: Option<String>,
) -> Result<JavaRuntime, AppError> {
    if !super::is_supported_major(major) {
        return Err(AppError::coded(
            "JAVA_UNSUPPORTED",
            format!("Поддерживаются только Java 8, 17, 21 и 25 (запрошена Java {major})."),
        ));
    }
    let label = format!("Temurin {major}");
    let (task_id, reporter) = begin_task(state, requested_task_id, "java", &label)?;
    // Сериализует установку рантаймов: исключает параллельное удаление/подмену каталога Temurin.
    let _install_guard = state.java_install_lock.lock().await;

    let paths_for_detect = state.paths.clone();
    let existing = tokio::task::spawn_blocking(move || detect::detect_local_runtimes(&paths_for_detect))
        .await
        .map_err(|err| AppError::internal(format!("Ошибка поиска Java: {err}")))?
        .into_iter()
        .find(|runtime| runtime.major == major && runtime.vendor.to_lowercase().contains("temurin"));
    if let Some(runtime) = existing {
        reporter.finish_ok(Some("Temurin уже установлен."));
        state.finish_task(&task_id);
        return Ok(runtime);
    }

    let result = install_inner(state, major, &reporter).await;
    match &result {
        Ok(runtime) => reporter.finish_ok(Some(&format!("Java {} установлена.", runtime.version))),
        Err(err) => {
            if err.code() == "TASK_CANCELLED" {
                reporter.finish_cancelled();
            } else {
                reporter.finish_error(&err.to_string());
            }
        }
    }
    state.finish_task(&task_id);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use uuid::Uuid;

    #[test]
    fn finds_runtime_root_in_extracted_tree() {
        let root = std::env::temp_dir().join(format!("frostborn-jre-{}", Uuid::new_v4()));
        let nested = root.join("jdk-21.0.5+11-jre");
        fs::create_dir_all(nested.join("bin")).expect("mkdir");
        fs::write(nested.join("bin").join(java_executable_name()), b"fake").expect("write");
        assert_eq!(find_runtime_root(&root).as_deref(), Some(nested.as_path()));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn maps_arch_and_os() {
        assert!(matches!(adoptium_os(), "windows" | "linux" | "mac"));
        assert!(adoptium_arch().is_ok());
    }
}
