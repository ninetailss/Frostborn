use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::core::time::now_rfc3339;
use crate::java::required_java_major;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CulpritMod {
    pub name: String,
    pub file_name: Option<String>,
    pub reason: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CrashAnalysis {
    pub category: String,
    pub title: String,
    pub summary: String,
    pub culprit_mods: Vec<CulpritMod>,
    pub recommendations: Vec<String>,
    pub evidence: Vec<String>,
    pub report_path: Option<String>,
    pub log_path: Option<String>,
    pub exit_code: Option<i32>,
    pub analyzed_at: String,
    /// Требуемая major-версия Java для категории `JAVA_INCOMPATIBLE`.
    #[serde(default)]
    pub required_java_major: Option<u32>,
}

fn read_limited(path: &Path, max_bytes: u64) -> Option<String> {
    let metadata = fs::metadata(path).ok()?;
    if !metadata.is_file() {
        return None;
    }
    let file = File::open(path).ok()?;
    let mut data = Vec::new();
    file.take(max_bytes).read_to_end(&mut data).ok()?;
    Some(String::from_utf8_lossy(&data).into_owned())
}

pub fn newest_crash_report(game_dir: &Path) -> Option<PathBuf> {
    let reports_dir = game_dir.join("crash-reports");
    let entries = fs::read_dir(&reports_dir).ok()?;
    let mut best: Option<(SystemTime, PathBuf)> = None;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let modified = entry
            .metadata()
            .ok()
            .and_then(|meta| meta.modified().ok())
            .unwrap_or(SystemTime::UNIX_EPOCH);
        if best.as_ref().map(|(time, _)| modified > *time).unwrap_or(true) {
            best = Some((modified, path));
        }
    }
    best.map(|(_, path)| path)
}

fn read_metadata_text(archive: &mut zip::ZipArchive<File>, file_name: &str) -> Option<String> {
    let mut entry = archive.by_name(file_name).ok()?;
    if entry.size() > 512 * 1024 {
        return None;
    }
    let mut text = String::new();
    entry.read_to_string(&mut text).ok()?;
    Some(text)
}

fn parse_toml_mod_ids(text: &str, out: &mut BTreeSet<String>) {
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("").trim();
        if let Some(rest) = line.strip_prefix("modId") {
            if let Some((_, value)) = rest.split_once('=') {
                let id = value.trim().trim_matches('"').trim_matches('\'').trim();
                if !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.')) {
                    out.insert(id.to_string());
                }
            }
        }
    }
}

/// Строит карту `mod id → имя .jar` по метаданным Fabric/Quilt/Forge/NeoForge.
pub fn read_mod_ids(game_dir: &Path) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let mods_dir = game_dir.join("mods");
    let Ok(entries) = fs::read_dir(&mods_dir) else {
        return map;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let file_name = entry.file_name().to_string_lossy().into_owned();
        if !file_name.to_ascii_lowercase().ends_with(".jar") {
            continue;
        }
        let Ok(file) = File::open(&path) else {
            continue;
        };
        let Ok(mut archive) = zip::ZipArchive::new(file) else {
            continue;
        };
        let mut ids = BTreeSet::new();
        if let Some(text) = read_metadata_text(&mut archive, "fabric.mod.json") {
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) {
                if let Some(id) = value.get("id").and_then(|v| v.as_str()) {
                    ids.insert(id.to_string());
                }
            }
        }
        if let Some(text) = read_metadata_text(&mut archive, "quilt.mod.json") {
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) {
                if let Some(id) = value
                    .get("quilt_loader")
                    .and_then(|v| v.get("id"))
                    .and_then(|v| v.as_str())
                    .or_else(|| value.get("id").and_then(|v| v.as_str()))
                {
                    ids.insert(id.to_string());
                }
            }
        }
        for meta in ["META-INF/mods.toml", "META-INF/neoforge.mods.toml"] {
            if let Some(text) = read_metadata_text(&mut archive, meta) {
                parse_toml_mod_ids(&text, &mut ids);
            }
        }
        for id in ids {
            map.entry(id).or_insert_with(|| file_name.clone());
        }
    }
    map
}

fn contains_identifier(text: &str, identifier: &str) -> bool {
    if identifier.is_empty() {
        return false;
    }
    let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    let bytes = text.as_bytes();
    let needle = identifier.as_bytes();
    let mut start = 0;
    while let Some(position) = text[start..].find(identifier) {
        let index = start + position;
        let before_ok = index == 0 || !is_word(bytes[index - 1] as char);
        let end = index + needle.len();
        let after_ok = end >= bytes.len() || !is_word(bytes[end] as char);
        if before_ok && after_ok {
            return true;
        }
        start = index + 1;
    }
    false
}

fn collect_explicit_mod_ids(text: &str) -> BTreeSet<String> {
    let mut ids = BTreeSet::new();
    let patterns = [
        r#"(?i)\bmod\s+['"]?([a-z][a-z0-9_.-]{2,})['"]?\s+(?:requires|is missing|failed|has failed|crashed)"#,
        r#"(?i)\bmodid\s*[:=]\s*['"]?([a-z][a-z0-9_.-]{2,})"#,
    ];
    for pattern in patterns {
        if let Ok(regex) = Regex::new(pattern) {
            for captures in regex.captures_iter(text) {
                if let Some(id) = captures.get(1) {
                    ids.insert(id.as_str().to_string());
                }
            }
        }
    }
    if let Ok(regex) = Regex::new(r"(?im)^\s*Suspected Mods:\s*(.+)$") {
        for captures in regex.captures_iter(text) {
            if let Some(list) = captures.get(1) {
                for token in list.as_str().split(|c: char| c == ',' || c.is_whitespace()) {
                    let token = token.trim().trim_matches(|c| c == '(' || c == ')' || c == '\'' || c == '"');
                    if token.len() >= 3
                        && token.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
                        && token.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
                        && token != "unknown"
                    {
                        ids.insert(token.to_string());
                    }
                }
            }
        }
    }
    ids
}

fn is_suspicious_line(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    [
        "exception",
        "error",
        "fatal",
        "mixin",
        "suspected mods",
        "incompatible",
        "requires",
        "missing",
        "duplicate mods",
        "conflict",
        "caused by",
        "\tat ",
        "outofmemory",
        "unsupported",
        "failed",
    ]
    .iter()
    .any(|keyword| lower.contains(keyword))
}

fn collect_evidence(crash_text: &str, log_text: &str, stderr_lines: &[String]) -> Vec<String> {
    let mut evidence = Vec::new();
    let mut seen = BTreeSet::new();
    let mut push = |line: &str| {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.len() > 400 {
            return;
        }
        if seen.insert(trimmed.to_string()) && evidence.len() < 12 {
            evidence.push(trimmed.to_string());
        }
    };
    for line in crash_text.lines() {
        if is_suspicious_line(line) || line.contains("Suspected Mods") || line.contains("Mixin") {
            push(line);
        }
    }
    for line in log_text.lines().rev().take(4000) {
        let lower = line.to_ascii_lowercase();
        if is_suspicious_line(line) || lower.contains("crash") || lower.contains("out of memory") {
            push(line);
        }
    }
    for line in stderr_lines.iter().rev().take(200) {
        if is_suspicious_line(line) || line.contains("Unsupported") || line.contains("Java") {
            push(line);
        }
    }
    if evidence.is_empty() {
        if let Some(last) = crash_text.lines().rev().find(|line| !line.trim().is_empty()) {
            evidence.push(last.trim().chars().take(300).collect());
        } else if let Some(last) = stderr_lines.iter().rev().find(|line| !line.trim().is_empty()) {
            evidence.push(last.trim().chars().take(300).collect());
        } else if let Some(last) = log_text.lines().rev().find(|line| !line.trim().is_empty()) {
            evidence.push(last.trim().chars().take(300).collect());
        }
    }
    evidence.truncate(8);
    evidence
}

fn class_version_required_java(text: &str) -> Option<u32> {
    let regex = Regex::new(r"class file version (\d+)").ok()?;
    let captures = regex.captures(text)?;
    let class_major: u32 = captures.get(1)?.as_str().parse().ok()?;
    if class_major > 44 {
        Some(class_major - 44)
    } else {
        None
    }
}

/// Fabric/Quilt пишут `compatibility level JAVA_25` — извлекаем требуемую major-версию.
fn java_level_required_java(text: &str) -> Option<u32> {
    let regex = Regex::new(r"(?i)\bJAVA_(\d{2})\b").ok()?;
    for captures in regex.captures_iter(text) {
        if let Some(parsed) = captures.get(1).and_then(|value| value.as_str().parse::<u32>().ok()) {
            if (8..=99).contains(&parsed) {
                return Some(parsed);
            }
        }
    }
    None
}

pub fn analyze_crash(
    mc_version: &str,
    game_dir: &Path,
    exit_code: Option<i32>,
    stderr_tail: &[String],
) -> CrashAnalysis {
    let report_path = newest_crash_report(game_dir);
    let log_path = {
        let path = game_dir.join("logs").join("latest.log");
        path.is_file().then_some(path)
    };
    let crash_text = report_path
        .as_ref()
        .and_then(|path| read_limited(path, 2 * 1024 * 1024))
        .unwrap_or_default();
    let log_text = log_path
        .as_ref()
        .and_then(|path| read_limited(path, 4 * 1024 * 1024))
        .unwrap_or_default();
    let stderr_text = stderr_tail.join("\n");
    let combined = format!("{crash_text}\n{log_text}\n{stderr_text}");
    let full_lower = combined.to_lowercase();
    let evidence = collect_evidence(&crash_text, &log_text, stderr_tail);
    let analyzed_at = now_rfc3339();
    let report_string = report_path.as_ref().map(|path| path.to_string_lossy().into_owned());
    let log_string = log_path.as_ref().map(|path| path.to_string_lossy().into_owned());

    // 1) Нехватка ОЗУ.
    let oom_signals = [
        "java.lang.outofmemoryerror",
        "outofmemoryerror",
        "java heap space",
        "gc overhead limit exceeded",
        "metaspace",
        "could not reserve enough space for object heap",
        "there is insufficient memory for the java runtime",
        "insufficient memory",
    ];
    if oom_signals.iter().any(|signal| full_lower.contains(signal)) {
        let mut recommendations = vec![
            "Увеличьте максимальный объём памяти (-Xmx) в разделе «Настройки запуска» сборки.".to_string(),
            "Закройте другие тяжёлые приложения перед запуском игры.".to_string(),
        ];
        if full_lower.contains("32-bit") || full_lower.contains("x86") {
            recommendations.push("Проверьте разрядность Java: 32-битная JVM ограничена ~1.5 ГиБ heap.".to_string());
        }
        recommendations.push("Если проблема повторяется на большой сборке, снизьте дальность прорисовки или количество модов.".to_string());
        return CrashAnalysis {
            category: "OUT_OF_MEMORY".to_string(),
            title: "Недостаточно оперативной памяти".to_string(),
            summary: "Игра завершилась из-за нехватки памяти (OutOfMemoryError / Java heap space).".to_string(),
            culprit_mods: Vec::new(),
            recommendations,
            evidence,
            report_path: report_string,
            log_path: log_string,
            exit_code,
            analyzed_at,
            required_java_major: None,
        };
    }

    // 2) Несовместимая версия Java.
    let java_signals = [
        "unsupportedclassversionerror",
        "compiled by a more recent version of the java runtime",
        "unsupported java",
        "class file version",
        "java is required",
        "requires java",
        "unsupportedclassversion",
        "compatibility level java_",
        "level is not supported by the active jre",
    ];
    if java_signals.iter().any(|signal| full_lower.contains(signal)) {
        let detected = class_version_required_java(&combined)
            .or_else(|| java_level_required_java(&combined));
        let need = detected.unwrap_or_else(|| required_java_major(mc_version));
        let summary = if detected.is_some() {
            format!("Игра запущена на слишком старой Java: для неё нужна Java {need}.")
        } else {
            format!(
                "Похоже, выбрана неподходящая версия Java. Для Minecraft {mc_version} нужна Java {need}."
            )
        };
        return CrashAnalysis {
            category: "JAVA_INCOMPATIBLE".to_string(),
            title: "Нужна другая версия Java".to_string(),
            summary,
            culprit_mods: Vec::new(),
            recommendations: vec![
                format!(
                    "Нажмите «Скачать Java {need} и перезапустить» — Frostborn установит её сам."
                ),
                "Если Java выбрана вручную, переключите её на режим «Авто» в настройках запуска."
                    .to_string(),
                format!("Для Minecraft {mc_version} нужна Java {need}."),
            ],
            evidence,
            report_path: report_string,
            log_path: log_string,
            exit_code,
            analyzed_at,
            required_java_major: Some(need),
        };
    }

    // 3) Моды: определяем подозреваемых по метаданным JAR и явным упоминаниям.
    let suspicious_regex = Regex::new(r"(?i)(?:requires|missing|unsupported|incompatible|mixin|conflict|duplicate|suspected|failed to load|mod file)").ok();
    let mut suspicious_text = crash_text.clone();
    for line in log_text.lines().chain(stderr_tail.iter().map(String::as_str)) {
        let is_suspicious = suspicious_regex
            .as_ref()
            .map(|regex| regex.is_match(line))
            .unwrap_or(false);
        if is_suspicious {
            suspicious_text.push_str(line);
            suspicious_text.push('\n');
        }
    }
    let known_mods = read_mod_ids(game_dir);
    let mut explicit_ids = collect_explicit_mod_ids(&suspicious_text);
    explicit_ids.extend(collect_explicit_mod_ids(&combined));
    for id in known_mods.keys() {
        if contains_identifier(&suspicious_text, id) && suspicious_text.to_ascii_lowercase().contains(&id.to_ascii_lowercase()) {
            explicit_ids.insert(id.clone());
        }
    }
    let suspicious_lower = suspicious_text.to_lowercase();
    let mut culprits: Vec<CulpritMod> = Vec::new();
    for id in explicit_ids {
        let file_name = known_mods.get(&id).cloned();
        let reason = if suspicious_lower.contains("missing") || suspicious_lower.contains("requires") && suspicious_lower.contains("not installed") {
            "Упомянут в сообщении о нехватке зависимости или несовместимой версии".to_string()
        } else if suspicious_lower.contains("mixin") || suspicious_lower.contains("duplicate") || suspicious_lower.contains("conflict") {
            "Упомянут в ошибке Mixin или конфликте модов".to_string()
        } else {
            "Упомянут в отчёте о краше как подозреваемый мод".to_string()
        };
        if culprits.len() < 6 {
            culprits.push(CulpritMod {
                name: id,
                file_name,
                reason,
            });
        }
    }

    let dependency_signal = full_lower.contains("missing or unsupported mandatory dependencies")
        || full_lower.contains("requires mod")
        || full_lower.contains("mod file is missing")
        || (full_lower.contains("requires") && (full_lower.contains("not installed") || full_lower.contains("which is missing")));
    let conflict_signal = full_lower.contains("mixin apply failed")
        || full_lower.contains("incompatible mods found")
        || full_lower.contains("duplicate mods")
        || full_lower.contains("suspected mods")
        || full_lower.contains("mod conflict")
        || full_lower.contains("conflicting mods")
        || full_lower.contains("failed to load mod")
        || full_lower.contains("mod loading has failed")
        || full_lower.contains("incompatible mod set");

    if dependency_signal || (conflict_signal && !culprits.is_empty() && full_lower.contains("requires")) {
        let names: Vec<String> = culprits.iter().map(|mod_| mod_.name.clone()).collect();
        let summary = if names.is_empty() {
            "Игра сообщила об отсутствующей или несовместимой обязательной зависимости мода.".to_string()
        } else {
            format!("Похоже, не хватает обязательной зависимости или подходящей версии для: {}.", names.join(", "))
        };
        return CrashAnalysis {
            category: "MOD_DEPENDENCY".to_string(),
            title: "Нехватка зависимости мода".to_string(),
            summary,
            culprit_mods: culprits,
            recommendations: vec![
                "Установите или обновите отсутствующие обязательные моды через «Каталог контента».".to_string(),
                "Проверьте, что все моды собраны под одну версию Minecraft и один загрузчик.".to_string(),
                "Убедитесь, что нужные моды включены (не имеют расширения .jar.disabled).".to_string(),
            ],
            evidence,
            report_path: report_string,
            log_path: log_string,
            exit_code,
            analyzed_at,
            required_java_major: None,
        };
    }
    if conflict_signal || !culprits.is_empty() {
        let names: Vec<String> = culprits.iter().map(|mod_| mod_.name.clone()).collect();
        let summary = if names.is_empty() {
            "В логе или отчёте о краше обнаружены признаки конфликта модов или ошибки Mixin.".to_string()
        } else {
            format!("Наиболее вероятные виновники краша: {}. Проверьте их совместимость и версии.", names.join(", "))
        };
        return CrashAnalysis {
            category: "MOD_CONFLICT".to_string(),
            title: "Конфликт или ошибка модов".to_string(),
            summary,
            culprit_mods: culprits,
            recommendations: vec![
                "Отключите или удалите подозреваемые моды во вкладке «Моды» и запустите игру снова.".to_string(),
                "Проверьте, что версии модов соответствуют версии Minecraft и загрузчику.".to_string(),
                "Установите обязательные зависимости и обновите конфликтующие моды через каталог.".to_string(),
            ],
            evidence,
            report_path: report_string,
            log_path: log_string,
            exit_code,
            analyzed_at,
            required_java_major: None,
        };
    }

    let last_error = evidence.last().cloned();
    CrashAnalysis {
        category: "UNKNOWN".to_string(),
        title: "Неизвестная причина краша".to_string(),
        summary: match (&exit_code, last_error) {
            (Some(code), Some(line)) => format!("Игра завершилась с кодом {code}. Автоматически определить причину не удалось. Последняя ошибка: {line}"),
            (Some(code), None) => format!("Игра завершилась с кодом {code}. Автоматически определить причину не удалось."),
            (None, _) => "Игра завершилась аварийно. Автоматически определить причину не удалось.".to_string(),
        },
        culprit_mods: Vec::new(),
        recommendations: vec![
            "Откройте вкладку «Консоль» и найдите последние строки с ERROR или исключением.".to_string(),
            "Проверьте файлы в logs/latest.log и crash-reports/.".to_string(),
            "Попробуйте отключить недавно установленные моды или сбросить настройки Java.".to_string(),
        ],
        evidence,
        report_path: report_string,
        log_path: log_string,
        exit_code,
        analyzed_at,
        required_java_major: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use uuid::Uuid;

    fn temp_game() -> PathBuf {
        let root = std::env::temp_dir().join(format!("frostborn-crash-{}", Uuid::new_v4()));
        fs::create_dir_all(root.join("crash-reports")).expect("mkdir");
        fs::create_dir_all(root.join("logs")).expect("mkdir");
        fs::create_dir_all(root.join("mods")).expect("mkdir");
        root
    }

    fn write_mod_jar(game: &Path, file_name: &str, mod_id: &str) {
        let file = File::create(game.join("mods").join(file_name)).expect("jar");
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        writer.start_file("fabric.mod.json", options).expect("start");
        writer
            .write_all(format!("{{\"schemaVersion\":1,\"id\":\"{mod_id}\",\"version\":\"1.0.0\"}}").as_bytes())
            .expect("write");
        writer.finish().expect("finish");
    }

    #[test]
    fn detects_out_of_memory() {
        let game = temp_game();
        fs::write(
            game.join("logs/latest.log"),
            "[12:00:00] [main/ERROR]: java.lang.OutOfMemoryError: Java heap space\n",
        )
        .expect("log");
        let analysis = analyze_crash("1.21.1", &game, Some(1), &[]);
        assert_eq!(analysis.category, "OUT_OF_MEMORY");
        assert!(!analysis.recommendations.is_empty());
        assert!(!analysis.evidence.is_empty());
        let _ = fs::remove_dir_all(game);
    }

    #[test]
    fn detects_java_class_version_mismatch() {
        let game = temp_game();
        let analysis = analyze_crash(
            "1.20.4",
            &game,
            Some(1),
            &["java.lang.UnsupportedClassVersionError: net/minecraft/client/main/Main has been compiled by a more recent version of the Java Runtime (class file version 65.0)".to_string()],
        );
        assert_eq!(analysis.category, "JAVA_INCOMPATIBLE");
        assert!(analysis.summary.contains("Java 21"));
        assert_eq!(analysis.required_java_major, Some(21));
        let _ = fs::remove_dir_all(game);
    }

    #[test]
    fn detects_java_25_requirement_for_minecraft_26_and_fabric_mixin() {
        let game = temp_game();
        let analysis = analyze_crash(
            "26.4.1",
            &game,
            Some(1),
            &["[main/ERROR]: MixinInitialisationError: The requested compatibility level JAVA_25 could not be set. Level is not supported by the active JRE or ASM version (Java 21.0)".to_string()],
        );
        assert_eq!(analysis.category, "JAVA_INCOMPATIBLE");
        assert_eq!(analysis.required_java_major, Some(25));
        assert!(analysis.summary.contains("Java 25"));
        assert!(analysis.recommendations.iter().any(|item| item.contains("Скачать Java 25")));
        let _ = fs::remove_dir_all(game);
    }

    #[test]
    fn fallback_java_requirement_uses_minecraft_version() {
        let game = temp_game();
        let analysis = analyze_crash(
            "26.4.1",
            &game,
            Some(1),
            &["java.lang.UnsupportedClassVersionError: class file version 69.0".to_string()],
        );
        assert_eq!(analysis.category, "JAVA_INCOMPATIBLE");
        assert_eq!(analysis.required_java_major, Some(25));
        let _ = fs::remove_dir_all(game);
    }

    #[test]
    fn detects_mod_conflict_and_culprit_from_jar_metadata() {
        let game = temp_game();
        write_mod_jar(&game, "examplemod-1.0.jar", "examplemod");
        fs::write(
            game.join("crash-reports/crash-2026-12-20_12.00.00-client.txt"),
            "---- Minecraft Crash Report ----\nSuspected Mods: examplemod\norg.spongepowered.asm.mixin.throwables.MixinApplyError: Mixin apply failed\n",
        )
        .expect("report");
        let analysis = analyze_crash("1.21.1", &game, Some(-1), &[]);
        assert_eq!(analysis.category, "MOD_CONFLICT");
        assert_eq!(analysis.culprit_mods.first().map(|m| m.name.as_str()), Some("examplemod"));
        assert_eq!(
            analysis.culprit_mods.first().and_then(|m| m.file_name.as_deref()),
            Some("examplemod-1.0.jar")
        );
        let _ = fs::remove_dir_all(game);
    }

    #[test]
    fn detects_missing_dependency() {
        let game = temp_game();
        fs::write(
            game.join("logs/latest.log"),
            "[12:00:00] [main/ERROR]: Mod fabric-api requires mod fabricloader which is missing\n",
        )
        .expect("log");
        let analysis = analyze_crash("1.21.1", &game, Some(1), &[]);
        assert_eq!(analysis.category, "MOD_DEPENDENCY");
        assert!(!analysis.culprit_mods.is_empty());
        let _ = fs::remove_dir_all(game);
    }

    #[test]
    fn falls_back_to_unknown() {
        let game = temp_game();
        let analysis = analyze_crash("1.21.1", &game, Some(42), &["something odd happened".to_string()]);
        assert_eq!(analysis.category, "UNKNOWN");
        assert!(analysis.summary.contains("42"));
        let _ = fs::remove_dir_all(game);
    }
}
