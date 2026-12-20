pub mod adoptium;
pub mod commands;
pub mod detect;

use std::path::PathBuf;

use crate::core::instances::{Instance, JavaMode};
use crate::error::AppError;
use crate::state::AppState;

pub use detect::JavaRuntime;

/// Разбирает релизную версию Minecraft (`1.20.5-pre1` → `(1, 20, 5)`).
pub fn parse_release_version(input: &str) -> Option<(u32, u32, u32)> {
    let trimmed = input.trim().trim_start_matches('v');
    let mut parts = Vec::new();
    for component in trimmed.split('.') {
        let digits: String = component.chars().take_while(|c| c.is_ascii_digit()).collect();
        if digits.is_empty() {
            break;
        }
        parts.push(digits.parse::<u32>().ok()?);
        if parts.len() == 3 {
            break;
        }
    }
    if parts.is_empty() {
        return None;
    }
    while parts.len() < 3 {
        parts.push(0);
    }
    Some((parts[0], parts[1], parts[2]))
}

/// Требуемая major-версия Java по версии Minecraft:
/// `<= 1.16.5` → 8, `1.17–1.20.4` → 17, `>= 1.20.5` → 21.
pub fn required_java_major(minecraft_version: &str) -> u32 {
    match parse_release_version(minecraft_version) {
        Some(version) if version <= (1, 16, 5) => 8,
        Some(version) if version < (1, 20, 5) => 17,
        _ => 21,
    }
}

/// Округляет major из version JSON (например, Java 16 для 1.17) до поддерживаемой LTS.
/// Используется при запуске снапшотов на Этапе 3.
#[allow(dead_code)]
pub fn normalize_supported_major(raw: u32) -> u32 {
    if raw <= 8 {
        8
    } else if raw <= 17 {
        17
    } else {
        21
    }
}

fn version_key(version: &str) -> Vec<u32> {
    version
        .split(|c: char| !c.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .filter_map(|part| part.parse::<u32>().ok())
        .collect()
}

/// Ищет подходящий рантайм без скачивания. Ручной путь проверяется и должен совпадать по major.
pub async fn find_runtime_for_major(
    state: &AppState,
    major: u32,
    manual_executable: Option<&str>,
) -> Result<Option<JavaRuntime>, AppError> {
    if let Some(path) = manual_executable.map(str::trim).filter(|value| !value.is_empty()) {
        let runtime = detect::inspect_executable(&PathBuf::from(path), "manual").ok_or_else(|| {
            AppError::coded(
                "JAVA_NOT_FOUND",
                format!("Не удалось определить версию Java по пути {path}. Проверьте путь в настройках запуска."),
            )
        })?;
        if runtime.major != major {
            return Err(AppError::coded(
                "JAVA_UNSUPPORTED",
                format!(
                    "Выбранная Java {} не подходит: для этой версии Minecraft требуется Java {major}.",
                    runtime.major
                ),
            ));
        }
        return Ok(Some(runtime));
    }

    let prefer_local = state.config.read().await.java.prefer_local_runtime;
    let source_rank = |runtime: &JavaRuntime| -> u8 {
        match runtime.source.as_str() {
            "local" => {
                if prefer_local {
                    2
                } else {
                    1
                }
            }
            _ => {
                if prefer_local {
                    1
                } else {
                    2
                }
            }
        }
    };
    let mut matching: Vec<JavaRuntime> = detect::detect_all(&state.paths)
        .into_iter()
        .filter(|runtime| runtime.major == major)
        .collect();
    matching.sort_by(|a, b| {
        source_rank(b)
            .cmp(&source_rank(a))
            .then_with(|| version_key(&b.version).cmp(&version_key(&a.version)))
            .then_with(|| a.executable.cmp(&b.executable))
    });
    Ok(matching.into_iter().next())
}

/// Подбирает Java нужной major-версии; при отсутствии скачивает Temurin.
pub async fn ensure_runtime_for_major(
    state: &AppState,
    major: u32,
    manual_executable: Option<&str>,
    requested_task_id: Option<String>,
) -> Result<JavaRuntime, AppError> {
    if !matches!(major, 8 | 17 | 21) {
        return Err(AppError::coded(
            "JAVA_UNSUPPORTED",
            format!("Поддерживаются только Java 8, 17 и 21 (запрошена Java {major})."),
        ));
    }
    if let Some(found) = find_runtime_for_major(state, major, manual_executable).await? {
        return Ok(found);
    }
    adoptium::install_temurin(state, major, requested_task_id).await
}

pub async fn ensure_runtime_for_instance(
    state: &AppState,
    instance: &Instance,
    requested_task_id: Option<String>,
) -> Result<JavaRuntime, AppError> {
    let major = required_java_major(&instance.minecraft_version);
    let manual = if instance.java.mode == JavaMode::Manual {
        instance.java.executable.as_deref()
    } else {
        None
    };
    ensure_runtime_for_major(state, major, manual, requested_task_id).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_minecraft_versions_to_java_major() {
        assert_eq!(required_java_major("1.7.10"), 8);
        assert_eq!(required_java_major("1.9"), 8);
        assert_eq!(required_java_major("1.10.2"), 8);
        assert_eq!(required_java_major("1.16.5"), 8);
        assert_eq!(required_java_major("1.17"), 17);
        assert_eq!(required_java_major("1.18.2"), 17);
        assert_eq!(required_java_major("1.20.4"), 17);
        assert_eq!(required_java_major("1.20.5-pre1"), 21);
        assert_eq!(required_java_major("1.20.5"), 21);
        assert_eq!(required_java_major("1.21.1"), 21);
        assert_eq!(required_java_major("24w14a"), 21);
    }

    #[test]
    fn parses_and_normalizes_release_versions() {
        assert_eq!(parse_release_version("1.20.5-pre1"), Some((1, 20, 5)));
        assert_eq!(parse_release_version("v1.20.4"), Some((1, 20, 4)));
        assert_eq!(parse_release_version("1.21"), Some((1, 21, 0)));
        assert_eq!(parse_release_version(""), None);
        assert_eq!(normalize_supported_major(8), 8);
        assert_eq!(normalize_supported_major(11), 17);
        assert_eq!(normalize_supported_major(16), 17);
        assert_eq!(normalize_supported_major(21), 21);
    }
}
