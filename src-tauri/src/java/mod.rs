pub mod adoptium;
pub mod commands;
pub mod detect;

use std::path::PathBuf;

use crate::core::instances::{Instance, JavaMode, LoaderKind};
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

/// Поддерживаемые major-версии Java, для которых Frostborn умеет скачивать Temurin.
pub fn is_supported_major(major: u32) -> bool {
    matches!(major, 8 | 17 | 21 | 25)
}

/// Требуемая major-версия Java по версии Minecraft:
/// `<= 1.16.5` → 8, `1.17–1.20.4` → 17, `1.20.5–1.21.x` → 21, новые версии `26.x` → 25.
pub fn required_java_major(minecraft_version: &str) -> u32 {
    match parse_release_version(minecraft_version) {
        Some((year, _, _)) if year >= 26 => 25,
        Some(version) if version <= (1, 16, 5) => 8,
        Some(version) if version < (1, 20, 5) => 17,
        _ => 21,
    }
}

/// Требуемая Java с учётом загрузчика: NeoForge для Minecraft 1.20.2–1.20.4 требует Java 21,
/// хотя сама версия игры ещё относится к эпохе Java 17.
pub fn required_java_major_for_loader(minecraft_version: &str, loader: LoaderKind) -> u32 {
    let base = required_java_major(minecraft_version);
    if loader == LoaderKind::Neoforge {
        if let Some(version) = parse_release_version(minecraft_version) {
            if version >= (1, 20, 2) && version < (1, 20, 5) {
                return 21;
            }
        }
    }
    base
}

/// Округляет major из version JSON (например, Java 16 для 1.17) до поддерживаемой LTS.
pub fn normalize_supported_major(raw: u32) -> u32 {
    if raw <= 8 {
        8
    } else if raw <= 17 {
        17
    } else if raw <= 21 {
        21
    } else {
        25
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
    // `detect_all` синхронно запускает `java -version` для найденных кандидатов —
    // выносим в blocking-пул, чтобы не блокировать поток tokio-runtime.
    let paths = state.paths.clone();
    let all_runtimes = tokio::task::spawn_blocking(move || detect::detect_all(&paths))
        .await
        .map_err(|err| AppError::internal(format!("Ошибка поиска Java: {err}")))?;
    let mut matching: Vec<JavaRuntime> = all_runtimes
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
    if !is_supported_major(major) {
        return Err(AppError::coded(
            "JAVA_UNSUPPORTED",
            format!("Поддерживаются только Java 8, 17, 21 и 25 (запрошена Java {major})."),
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
    ensure_runtime_for_resolved(state, instance, None, requested_task_id).await
}

/// Подбирает Java для запуска: приоритет — `javaVersion.majorVersion` из resolved version JSON,
/// иначе эвристика по версии Minecraft и загрузчику.
pub async fn ensure_runtime_for_resolved(
    state: &AppState,
    instance: &Instance,
    resolved_major: Option<u32>,
    requested_task_id: Option<String>,
) -> Result<JavaRuntime, AppError> {
    let major = resolved_major
        .map(normalize_supported_major)
        .unwrap_or_else(|| required_java_major_for_loader(&instance.minecraft_version, instance.loader.kind));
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
        assert_eq!(required_java_major("26.1"), 25);
        assert_eq!(required_java_major("26.4.1"), 25);
        assert!(is_supported_major(25));
        assert!(!is_supported_major(26));
    }

    #[test]
    fn loader_aware_java_requirement_handles_neoforge_1202_to_1204() {
        assert_eq!(required_java_major_for_loader("1.20.1", LoaderKind::Neoforge), 17);
        assert_eq!(required_java_major_for_loader("1.20.2", LoaderKind::Neoforge), 21);
        assert_eq!(required_java_major_for_loader("1.20.4", LoaderKind::Neoforge), 21);
        assert_eq!(required_java_major_for_loader("1.20.5", LoaderKind::Neoforge), 21);
        assert_eq!(required_java_major_for_loader("1.20.4", LoaderKind::Forge), 17);
        assert_eq!(required_java_major_for_loader("1.21.1", LoaderKind::Fabric), 21);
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
        assert_eq!(normalize_supported_major(25), 25);
        assert_eq!(normalize_supported_major(24), 25);
    }
}
