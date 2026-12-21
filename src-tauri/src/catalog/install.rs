use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use uuid::Uuid;

use crate::catalog::curseforge;
use crate::catalog::modrinth;
use crate::catalog::{
    find_index_entry, load_content_index, sanitize_download_filename, save_content_index,
    upsert_index_entry, CatalogDependency, CatalogInstallResult, CatalogSource, CatalogVersion,
    ContentIndexEntry, ContentType,
};
use crate::core::instances::{self, Instance, LoaderKind};
use crate::core::progress::{begin_task, TaskReporter};
use crate::core::time::now_rfc3339;
use crate::error::AppError;
use crate::events::entities;
use crate::minecraft::download::{download_jobs, sha1_file_hex, DownloadJob};
use crate::minecraft::version::game_dir_for_instance;
use crate::paths::parse_instance_id;
use crate::state::AppState;

const MAX_DEPENDENCY_DEPTH: usize = 16;
const MAX_DEPENDENCY_NODES: usize = 64;
const MAX_CONTENT_FILE_SIZE: u64 = 2 * 1024 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct ResolvedTarget {
    #[allow(dead_code)] // тип контента фиксируется вызывающим модулем для относительного каталога и резолвинга
    pub content_type: ContentType,
    pub relative_dir: String,
    pub version: CatalogVersion,
    /// Имя файла в целевом каталоге (для обновления может содержать `.disabled`).
    pub dest_file_name: String,
    pub display_title: String,
    pub is_dependency: bool,
}

fn target_dir_for(content_type: ContentType) -> Result<String, AppError> {
    content_type
        .target_dir()
        .map(str::to_string)
        .ok_or_else(|| AppError::invalid_input("Модпаки устанавливаются через импорт модпака, а не как контент."))
}

fn loader_filter(content_type: ContentType, instance: &Instance) -> Option<LoaderKind> {
    match content_type {
        ContentType::Mod | ContentType::Modpack => Some(instance.loader.kind),
        ContentType::Resourcepack | ContentType::Shader => None,
    }
}

fn dependency_error(project_id: &str, err: AppError) -> AppError {
    AppError::coded_details(
        "MOD_DEPENDENCY_FAILED",
        format!("Не удалось установить обязательную зависимость {project_id}: {err}"),
        err.code(),
    )
}

fn validate_target_filename(name: &str) -> Result<(), AppError> {
    if crate::catalog::is_safe_component(name) {
        Ok(())
    } else {
        Err(AppError::coded(
            "DOWNLOAD_FAILED",
            "Недопустимое имя файла для установки контента.",
        ))
    }
}

/// Подбирает совместимую версию проекта (указанную или последнюю подходящую).
pub(crate) async fn select_version(
    state: &AppState,
    instance: &Instance,
    source: CatalogSource,
    content_type: ContentType,
    project_id: &str,
    version_id: Option<&str>,
    api_key: &str,
    dependency: bool,
) -> Result<CatalogVersion, AppError> {
    let mc = instance.minecraft_version.as_str();
    let loader = loader_filter(content_type, instance);
    let error_code = |err: AppError| -> AppError {
        if dependency {
            dependency_error(project_id, err)
        } else {
            err
        }
    };
    match source {
        CatalogSource::Modrinth => match version_id {
            Some(vid) => {
                let version = modrinth::get_version(&state.http, vid).await.map_err(error_code)?;
                if !modrinth::version_is_compatible(&version, Some(mc), loader) {
                    let message = format!(
                        "Версия {} несовместима с Minecraft {} и выбранным загрузчиком.",
                        version.version_number, mc
                    );
                    return Err(if dependency {
                        AppError::coded("MOD_DEPENDENCY_FAILED", format!("Зависимость {project_id}: {message}"))
                    } else {
                        AppError::coded("VERSION_NOT_FOUND", message)
                    });
                }
                Ok(version)
            }
            None => {
                let versions = modrinth::list_versions(&state.http, project_id, Some(mc), loader)
                    .await
                    .map_err(error_code)?;
                versions.into_iter().next().ok_or_else(|| {
                    let message = format!(
                        "Нет совместимой версии проекта {project_id} для Minecraft {mc}{}.",
                        loader_label_suffix(loader)
                    );
                    if dependency {
                        AppError::coded("MOD_DEPENDENCY_FAILED", format!("Зависимость {project_id}: {message}"))
                    } else {
                        AppError::coded("VERSION_NOT_FOUND", message)
                    }
                })
            }
        },
        CatalogSource::Curseforge => {
            if api_key.trim().is_empty() {
                return Err(curseforge_key_missing());
            }
            match version_id {
                Some(vid) => {
                    let version = curseforge::get_file(&state.http, api_key, project_id, vid)
                        .await
                        .map_err(error_code)?;
                    if !curseforge::cf_version_is_compatible(&version, Some(mc), loader) {
                        let message = format!(
                            "Файл {} несовместим с Minecraft {} и выбранным загрузчиком.",
                            version.version_number, mc
                        );
                        return Err(if dependency {
                            AppError::coded("MOD_DEPENDENCY_FAILED", format!("Зависимость {project_id}: {message}"))
                        } else {
                            AppError::coded("VERSION_NOT_FOUND", message)
                        });
                    }
                    Ok(version)
                }
                None => {
                    let versions = curseforge::list_files(&state.http, api_key, project_id, Some(mc), loader)
                        .await
                        .map_err(error_code)?;
                    versions.into_iter().next().ok_or_else(|| {
                        let message = format!(
                            "Нет совместимых файлов проекта {project_id} для Minecraft {mc}{}.",
                            loader_label_suffix(loader)
                        );
                        if dependency {
                            AppError::coded("MOD_DEPENDENCY_FAILED", format!("Зависимость {project_id}: {message}"))
                        } else {
                            AppError::coded("VERSION_NOT_FOUND", message)
                        }
                    })
                }
            }
        }
    }
}

fn curseforge_key_missing() -> AppError {
    AppError::coded(
        "CURSEFORGE_KEY_MISSING",
        "Не задан CurseForge API key. Укажите ключ в «Общих настройках» — без него каталог работает через Modrinth.",
    )
}

fn loader_label_suffix(loader: Option<LoaderKind>) -> String {
    match loader {
        Some(LoaderKind::Fabric) => " (Fabric)".to_string(),
        Some(LoaderKind::Quilt) => " (Quilt)".to_string(),
        Some(LoaderKind::Forge) => " (Forge)".to_string(),
        Some(LoaderKind::Neoforge) => " (NeoForge)".to_string(),
        _ => String::new(),
    }
}

async fn dependency_already_installed(
    game_dir: &Path,
    index: &[ContentIndexEntry],
    relative_dir: &str,
    version: &CatalogVersion,
) -> bool {
    // Доверяем индексу только если файл действительно существует на диске.
    if index.iter().any(|entry| {
        entry.source == version.source
            && entry.project_id == version.project_id
            && entry.relative_dir == relative_dir
            && game_dir.join(relative_dir).join(&entry.file_name).is_file()
    }) {
        return true;
    }
    if let Some(sha1) = &version.file.sha1 {
        if index.iter().any(|entry| entry.sha1.eq_ignore_ascii_case(sha1)) {
            return true;
        }
        if let Ok(name) = sanitize_download_filename(&version.file.filename) {
            let path = game_dir.join(relative_dir).join(name);
            if path.is_file() {
                if let Ok(actual) = sha1_file_hex(&path).await {
                    if actual.eq_ignore_ascii_case(sha1) {
                        return true;
                    }
                }
            }
        }
    }
    false
}

/// Рекурсивно разрешает обязательные зависимости. Возвращает цели к установке и имена уже установленных зависимостей.
pub(crate) async fn resolve_required_dependencies(
    state: &AppState,
    instance: &Instance,
    game_dir: &Path,
    index: &[ContentIndexEntry],
    api_key: &str,
    content_type: ContentType,
    root: &CatalogVersion,
) -> Result<(Vec<ResolvedTarget>, Vec<String>), AppError> {
    let relative_dir = target_dir_for(content_type)?;
    let source = root.source;
    let mut seen: HashSet<(CatalogSource, String)> = HashSet::new();
    seen.insert((source, root.project_id.clone()));
    let mut queue: VecDeque<(CatalogDependency, usize)> = VecDeque::new();
    for dep in &root.dependencies {
        if dep.dependency_type == "required" {
            queue.push_back((dep.clone(), 1));
        }
    }
    let mut targets: Vec<ResolvedTarget> = Vec::new();
    let mut skipped = Vec::new();
    let mut reserved_names: HashSet<(String, String)> = HashSet::new();
    if let Ok(root_name) = sanitize_download_filename(&root.file.filename) {
        // Корневой файл не входит в targets, но учитываем его имя при поиске дублей между зависимостями.
        let _ = root_name;
    }

    while let Some((dep, depth)) = queue.pop_front() {
        if depth > MAX_DEPENDENCY_DEPTH || seen.len() >= MAX_DEPENDENCY_NODES {
            return Err(AppError::coded(
                "MOD_DEPENDENCY_FAILED",
                "Цепочка обязательных зависимостей слишком глубокая или большая.",
            ));
        }
        let project_id = match dep.project_id.clone() {
            Some(id) if !id.trim().is_empty() => id,
            _ => {
                // У Modrinth зависимость может быть задана только version_id.
                if source == CatalogSource::Modrinth {
                    if let Some(vid) = dep.version_id.as_deref() {
                        let version = modrinth::get_version(&state.http, vid)
                            .await
                            .map_err(|err| dependency_error("(version_id)", err))?;
                        version.project_id
                    } else {
                        return Err(AppError::coded(
                            "MOD_DEPENDENCY_FAILED",
                            "Обязательная зависимость не содержит идентификатор проекта.",
                        ));
                    }
                } else {
                    return Err(AppError::coded(
                        "MOD_DEPENDENCY_FAILED",
                        "Обязательная зависимость CurseForge не содержит modId.",
                    ));
                }
            }
        };
        if seen.contains(&(source, project_id.clone())) {
            continue;
        }
        let selected = select_version(
            state,
            instance,
            source,
            content_type,
            &project_id,
            dep.version_id.as_deref(),
            api_key,
            true,
        )
        .await?;
        seen.insert((source, project_id.clone()));
        let file_name = sanitize_download_filename(&selected.file.filename)
            .map_err(|err| dependency_error(&project_id, err))?;
        if dependency_already_installed(game_dir, index, &relative_dir, &selected).await {
            skipped.push(file_name);
            continue;
        }
        if !reserved_names.insert((relative_dir.clone(), file_name.clone())) {
            return Err(AppError::coded(
                "MOD_CONFLICT",
                format!("Две зависимости претендуют на один файл «{file_name}»."),
            ));
        }
        targets.push(ResolvedTarget {
            content_type,
            relative_dir: relative_dir.clone(),
            display_title: selected.name.clone(),
            version: selected.clone(),
            dest_file_name: file_name,
            is_dependency: true,
        });
        for child in &selected.dependencies {
            if child.dependency_type == "required" {
                queue.push_back((child.clone(), depth + 1));
            }
        }
    }
    Ok((targets, skipped))
}

/// Проверяет конфликты имён с другими проектами и неотслеживаемыми файлами до скачивания.
pub(crate) fn precheck_conflicts(
    game_dir: &Path,
    index: &[ContentIndexEntry],
    targets: &[ResolvedTarget],
) -> Result<(), AppError> {
    let mut destinations: HashSet<(String, String)> = HashSet::new();
    for target in targets {
        validate_target_filename(&target.dest_file_name)?;
        if !destinations.insert((target.relative_dir.clone(), target.dest_file_name.clone())) {
            return Err(AppError::coded(
                "MOD_CONFLICT",
                format!(
                    "Несколько файлов претендуют на одно имя «{}/{}».",
                    target.relative_dir, target.dest_file_name
                ),
            ));
        }
        let dest = game_dir.join(&target.relative_dir).join(&target.dest_file_name);
        match find_index_entry(index, &target.relative_dir, &target.dest_file_name) {
            Some(entry) => {
                if entry.source != target.version.source || entry.project_id != target.version.project_id {
                    return Err(AppError::coded(
                        "MOD_CONFLICT",
                        format!(
                            "Файл «{}» уже установлен из другого проекта. Удалите или переименуйте его вручную.",
                            target.dest_file_name
                        ),
                    ));
                }
            }
            None => {
                if dest.exists() {
                    return Err(AppError::coded(
                        "MOD_CONFLICT",
                        format!(
                            "Файл «{}» уже существует в папке {} и не отслеживается Frostborn. Удалите или переименуйте его вручную.",
                            target.dest_file_name, target.relative_dir
                        ),
                    ));
                }
            }
        }
        if let Some(size) = target.version.file.size {
            if size > MAX_CONTENT_FILE_SIZE {
                return Err(AppError::coded(
                    "DOWNLOAD_FAILED",
                    format!("Файл «{}» слишком большой для установки.", target.dest_file_name),
                ));
            }
        }
    }
    Ok(())
}

fn stage_segment(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .take(48)
        .collect();
    if cleaned.is_empty() {
        Uuid::new_v4().simple().to_string()
    } else {
        format!("{cleaned}-{}", &Uuid::new_v4().simple().to_string()[..8])
    }
}

pub(crate) fn staging_dir_for(game_dir: &Path, task_id: &str) -> PathBuf {
    game_dir
        .join(".frostborn")
        .join("staging")
        .join(stage_segment(task_id))
}

/// Откат частично применённой установки: удаляет перенесённые новые файлы и возвращает старые из backup.
async fn rollback_moves(moved_new: &mut Vec<PathBuf>, backups: &mut Vec<(PathBuf, PathBuf)>) {
    for path in moved_new.drain(..) {
        let _ = tokio::fs::remove_file(&path).await;
    }
    for (original, backup) in backups.drain(..).rev() {
        if let Some(parent) = original.parent() {
            let _ = tokio::fs::create_dir_all(parent).await;
        }
        let _ = tokio::fs::rename(&backup, &original).await;
    }
}

/// Скачивает цели в staging, проверяет хеши/размеры, переносит в целевые каталоги и обновляет индекс.
pub(crate) async fn install_targets(
    state: &AppState,
    game_dir: &Path,
    index: &mut Vec<ContentIndexEntry>,
    targets: &[ResolvedTarget],
    reporter: &Arc<TaskReporter>,
    staging_dir: &Path,
) -> Result<Vec<String>, AppError> {
    if targets.is_empty() {
        return Ok(Vec::new());
    }
    precheck_conflicts(game_dir, index, targets)?;
    if staging_dir.exists() {
        let _ = tokio::fs::remove_dir_all(staging_dir).await;
    }
    tokio::fs::create_dir_all(staging_dir).await.map_err(|err| {
        AppError::storage_io("Не удалось создать staging-каталог для установки.", Some(err.to_string()))
    })?;

    let curseforge_api_key = state.config.read().await.effective_curseforge_api_key();
    let result: Result<Vec<String>, AppError> = async {
        let mut jobs = Vec::new();
        for target in targets {
            let staged = staging_dir
                .join(&target.relative_dir)
                .join(&target.dest_file_name);
            jobs.push(DownloadJob {
                url: target.version.file.url.clone(),
                destination: staged,
                sha1: target.version.file.sha1.clone(),
                sha256: None,
                sha512: target.version.file.sha512.clone(),
                size: target.version.file.size,
                label: Some(format!(
                    "{} ({})",
                    target.display_title, target.dest_file_name
                )),
                api_key: (target.version.source == crate::catalog::CatalogSource::Curseforge)
                    .then(|| curseforge_api_key.clone()),
            });
        }
        reporter.set_stage("downloading", Some("Скачивание файлов…"));
        download_jobs(&state.http, reporter, jobs, 6).await?;

        reporter.set_stage("verifying", Some("Проверка файлов и перенос…"));
        let mut prepared: Vec<(ResolvedTarget, PathBuf, String)> = Vec::new();
        for target in targets {
            reporter.check_cancelled()?;
            let staged = staging_dir
                .join(&target.relative_dir)
                .join(&target.dest_file_name);
            let metadata = tokio::fs::metadata(&staged).await.map_err(|err| {
                AppError::coded_details(
                    "DOWNLOAD_FAILED",
                    format!("Скачанный файл «{}» не найден в staging.", target.dest_file_name),
                    err.to_string(),
                )
            })?;
            if metadata.len() > MAX_CONTENT_FILE_SIZE {
                return Err(AppError::coded(
                    "DOWNLOAD_FAILED",
                    format!("Файл «{}» слишком большой.", target.dest_file_name),
                ));
            }
            let sha1 = match &target.version.file.sha1 {
                Some(expected) => expected.to_ascii_lowercase(),
                None => sha1_file_hex(&staged).await?,
            };
            prepared.push((target.clone(), staged, sha1));
        }

        // Транзакционное применение: старые файлы не удаляются, а уводятся в backup внутри staging;
        // при ошибке переноса или сохранения индекса все изменения откатываются.
        let backup_dir = staging_dir.join(".backup");
        let mut moved_new: Vec<PathBuf> = Vec::new();
        let mut backups: Vec<(PathBuf, PathBuf)> = Vec::new();
        let mut prepared_targets_meta: Vec<(ResolvedTarget, String)> = Vec::new();
        for (target, staged, _sha1) in prepared {
            let target_dir = game_dir.join(&target.relative_dir);
            if let Err(err) = tokio::fs::create_dir_all(&target_dir).await {
                rollback_moves(&mut moved_new, &mut backups).await;
                return Err(AppError::storage_io(
                    "Не удалось создать целевой каталог контента.",
                    Some(err.to_string()),
                ));
            }
            // Старый файл этого же проекта (если имя изменилось) + существующий dest — в backup.
            let old_entries: Vec<ContentIndexEntry> = index
                .iter()
                .filter(|entry| {
                    entry.relative_dir == target.relative_dir
                        && entry.source == target.version.source
                        && entry.project_id == target.version.project_id
                        && entry.file_name != target.dest_file_name
                })
                .cloned()
                .collect();
            let dest = target_dir.join(&target.dest_file_name);
            let mut to_backup: Vec<PathBuf> = Vec::new();
            for old in &old_entries {
                if crate::catalog::is_safe_component(&old.file_name) {
                    let old_path = target_dir.join(&old.file_name);
                    if old_path.is_file() && old_path != dest {
                        to_backup.push(old_path);
                    }
                }
            }
            if dest.exists() {
                to_backup.push(dest.clone());
            }
            let mut backup_failed: Option<AppError> = None;
            for source_path in to_backup {
                let Some(file_name) = source_path.file_name() else {
                    continue;
                };
                let backup_path = backup_dir.join(&target.relative_dir).join(file_name);
                if let Some(parent) = backup_path.parent() {
                    if let Err(err) = tokio::fs::create_dir_all(parent).await {
                        backup_failed = Some(AppError::storage_io(
                            "Не удалось подготовить резервную копию заменяемого файла.",
                            Some(err.to_string()),
                        ));
                        break;
                    }
                }
                if let Err(err) = tokio::fs::rename(&source_path, &backup_path).await {
                    backup_failed = Some(AppError::storage_io(
                        "Не удалось подготовить заменяемый файл к обновлению.",
                        Some(format!("{}: {err}", source_path.display())),
                    ));
                    break;
                }
                backups.push((source_path, backup_path));
            }
            if let Some(err) = backup_failed {
                rollback_moves(&mut moved_new, &mut backups).await;
                return Err(err);
            }
            if let Err(err) = tokio::fs::rename(&staged, &dest).await {
                rollback_moves(&mut moved_new, &mut backups).await;
                return Err(AppError::storage_io(
                    "Не удалось перенести скачанный файл в каталог сборки.",
                    Some(format!("{}: {err}", dest.display())),
                ));
            }
            moved_new.push(dest);
            index.retain(|entry| {
                !(entry.relative_dir == target.relative_dir
                    && entry.source == target.version.source
                    && entry.project_id == target.version.project_id)
            });
            prepared_targets_meta.push((target, _sha1));
        }

        let installed_at = now_rfc3339();
        let mut installed_names = Vec::new();
        for (target, sha1) in &prepared_targets_meta {
            upsert_index_entry(
                index,
                ContentIndexEntry {
                    file_name: target.dest_file_name.clone(),
                    relative_dir: target.relative_dir.clone(),
                    source: target.version.source,
                    project_id: target.version.project_id.clone(),
                    version_id: target.version.id.clone(),
                    version_number: target.version.version_number.clone(),
                    sha1: sha1.clone(),
                    installed_at: installed_at.clone(),
                },
            );
            installed_names.push(format!("{}/{}", target.relative_dir, target.dest_file_name));
        }
        if let Err(err) = save_content_index(game_dir, index) {
            rollback_moves(&mut moved_new, &mut backups).await;
            return Err(err);
        }
        Ok(installed_names)
    }
    .await;

    let _ = tokio::fs::remove_dir_all(staging_dir).await;
    result
}

/// Установка контента из каталога в один клик с обязательными зависимостями.
pub async fn catalog_install(
    state: &AppState,
    instance_id: &str,
    source: CatalogSource,
    content_type: ContentType,
    project_id: &str,
    version_id: Option<String>,
    task_id: Option<String>,
) -> Result<CatalogInstallResult, AppError> {
    if content_type == ContentType::Modpack {
        return Err(AppError::invalid_input(
            "Модпаки устанавливаются через импорт модпака (файл .mrpack или .zip).",
        ));
    }
    if project_id.trim().is_empty() {
        return Err(AppError::invalid_input("Не указан идентификатор проекта."));
    }
    let uuid = parse_instance_id(instance_id)?;
    let (_task_id, reporter) = begin_task(
        state,
        task_id,
        "mod",
        &format!("Установка: {}", content_type.label()),
    )?;
    let result: Result<CatalogInstallResult, AppError> = async {
        let _guard = state.try_lock_instance(&uuid)?;
        let instance = instances::load_instance(state, instance_id).await?;
        let game_dir = game_dir_for_instance(&state.paths, &instance.id)?;
        let api_key = state.config.read().await.effective_curseforge_api_key();
        let mut index = load_content_index(&game_dir);

        reporter.set_stage("resolving", Some("Выбор совместимой версии…"));
        let root_version = select_version(
            state,
            &instance,
            source,
            content_type,
            project_id,
            version_id.as_deref(),
            &api_key,
            false,
        )
        .await?;
        let relative_dir = target_dir_for(content_type)?;
        let root_file_name = sanitize_download_filename(&root_version.file.filename)?;
        let root = ResolvedTarget {
            content_type,
            relative_dir: relative_dir.clone(),
            display_title: root_version.name.clone(),
            version: root_version.clone(),
            dest_file_name: root_file_name.clone(),
            is_dependency: false,
        };

        reporter.set_stage("resolving", Some("Разрешение обязательных зависимостей…"));
        let (dependencies, skipped) = resolve_required_dependencies(
            state,
            &instance,
            &game_dir,
            &index,
            &api_key,
            content_type,
            &root_version,
        )
        .await?;
        let mut all_targets = Vec::with_capacity(1 + dependencies.len());
        all_targets.push(root);
        all_targets.extend(dependencies);
        precheck_conflicts(&game_dir, &index, &all_targets)?;

        let staging_dir = staging_dir_for(&game_dir, &_task_id);
        let dependencies_installed: Vec<String> = all_targets
            .iter()
            .filter(|target| target.is_dependency)
            .map(|target| target.dest_file_name.clone())
            .collect();
        let installed = install_targets(
            state,
            &game_dir,
            &mut index,
            &all_targets,
            &reporter,
            &staging_dir,
        )
        .await?;
        state.data_changed(entities::MODS, Some(instance_id));
        Ok(CatalogInstallResult {
            project_id: root_version.project_id.clone(),
            version_id: root_version.id.clone(),
            version_number: root_version.version_number.clone(),
            file_name: root_file_name,
            installed_files: installed,
            dependencies_installed,
            skipped_dependencies: skipped,
        })
    }
    .await;
    match &result {
        Ok(report) => reporter.finish_ok(Some(&format!(
            "Установлено файлов: {}{}",
            report.installed_files.len(),
            if report.skipped_dependencies.is_empty() {
                String::new()
            } else {
                format!(", зависимостей уже установлено: {}", report.skipped_dependencies.len())
            }
        ))),
        Err(err) => {
            if err.code() == "TASK_CANCELLED" {
                reporter.finish_cancelled();
            } else {
                reporter.finish_error(&err.to_string());
            }
        }
    }
    state.finish_task(&_task_id);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::catalog::load_content_index;
    use std::fs;
    use crate::core::instances::CreateInstanceInput;
    use crate::test_support::TestEnv;

    fn local_version(url: &str, filename: &str, bytes: &[u8]) -> CatalogVersion {
        CatalogVersion {
            source: CatalogSource::Modrinth,
            project_id: "proj".into(),
            id: "ver".into(),
            name: "Test".into(),
            version_number: "1.0".into(),
            version_type: "release".into(),
            game_versions: vec!["1.21.1".into()],
            loaders: vec!["fabric".into()],
            date_published: None,
            downloads: 0,
            file: crate::catalog::CatalogVersionFile {
                url: url.to_string(),
                filename: filename.to_string(),
                sha1: Some(crate::minecraft::download::hex_encode(&sha1_bytes(bytes))),
                sha512: None,
                size: Some(bytes.len() as u64),
            },
            dependencies: vec![],
        }
    }

    fn sha1_bytes(bytes: &[u8]) -> [u8; 20] {
        use sha1::Digest;
        let mut hasher = sha1::Sha1::new();
        hasher.update(bytes);
        hasher.finalize().into()
    }

    #[test]
    fn validates_target_filename_and_stage_segment() {
        assert!(validate_target_filename("mod.jar").is_ok());
        assert!(validate_target_filename("../mod.jar").is_err());
        assert!(stage_segment("task-123").starts_with("task-123-"));
        assert!(!stage_segment("../../").is_empty());
    }

    #[tokio::test]
    async fn installs_targets_from_local_http_and_cleans_staging() {
        use axum::routing::get;
        use axum::Router;
        let payload = b"mod-bytes";
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let router = Router::new().route(
            "/mod.jar",
            get(move || async move { axum::response::Response::new(axum::body::Body::from(&payload[..])) }),
        );
        tokio::spawn(async move {
            let _ = axum::serve(listener, router).await;
        });
        let env = TestEnv::new();
        let created = instances::create_instance(
            &env.state,
            CreateInstanceInput {
                name: "Catalog Test".into(),
                minecraft_version: "1.21.1".into(),
                loader_kind: None,
                loader_version: None,
                task_id: None,
            },
        )
        .await
        .unwrap();
        let game_dir = game_dir_for_instance(&env.state.paths, &created.instance.id).unwrap();
        let version = local_version(&format!("http://{addr}/mod.jar"), "mod.jar", payload);
        let target = ResolvedTarget {
            content_type: ContentType::Mod,
            relative_dir: "mods".into(),
            version: version.clone(),
            dest_file_name: "mod.jar".into(),
            display_title: "Test Mod".into(),
            is_dependency: false,
        };
        let token = env
            .state
            .register_task("t-install".into(), "mod", "test")
            .unwrap();
        let reporter = Arc::new(TaskReporter::new(
            env.state.events.clone(),
            "t-install".into(),
            "mod",
            "test",
            token,
        ));
        let mut index = load_content_index(&game_dir);
        let staging = staging_dir_for(&game_dir, "t-install");
        let installed = install_targets(&env.state, &game_dir, &mut index, &[target.clone()], &reporter, &staging)
            .await
            .expect("install");
        assert_eq!(installed, vec!["mods/mod.jar".to_string()]);
        assert_eq!(fs::read(game_dir.join("mods/mod.jar")).unwrap(), payload);
        assert!(!staging.exists());
        let saved = load_content_index(&game_dir);
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].file_name, "mod.jar");
        assert_eq!(saved[0].project_id, "proj");
        env.state.finish_task("t-install");

        // Конфликт с неотслеживаемым файлом обнаруживается до скачивания.
        fs::remove_file(game_dir.join(".frostborn/content-index.json")).unwrap();
        let conflict = precheck_conflicts(&game_dir, &[], &[target]).unwrap_err();
        assert_eq!(conflict.code(), "MOD_CONFLICT");
    }
}
