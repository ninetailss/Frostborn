use std::collections::{BTreeMap, HashSet};
use std::fs::File;
use std::io;
use std::path::{Component, Path, PathBuf};

use futures_util::stream::{self, StreamExt};
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::core::instances::Instance;
use crate::core::progress::TaskReporter;
use crate::error::AppError;
use crate::minecraft::download::{download_jobs, job_is_valid, DownloadJob};
use crate::minecraft::loaders::parse_sha1_text;
use crate::minecraft::rules::{native_classifier_for, RuleContext};
use crate::minecraft::version::{
    game_dir_for_instance, resolve_for_instance, VersionJson, LIBRARIES_BASE_URL,
    RESOURCES_BASE_URL,
};
use crate::state::AppState;

pub const DOWNLOAD_CONCURRENCY: usize = 16;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IntegrityReport {
    pub checked: u64,
    pub ok: u64,
    pub missing: u64,
    pub corrupt: u64,
    pub repaired: u64,
    pub unrepaired: u64,
}

#[derive(Debug, Clone)]
pub struct NativeJob {
    pub job: DownloadJob,
    pub excludes: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct AssetIndexPlan {
    pub id: String,
    pub job: DownloadJob,
    pub path: PathBuf,
}

#[derive(Debug, Clone)]
pub struct FilePlan {
    pub client_job: DownloadJob,
    pub library_jobs: Vec<DownloadJob>,
    pub native_jobs: Vec<NativeJob>,
    pub asset_index: Option<AssetIndexPlan>,
    /// Относительные пути `libraries/...` для classpath (только обычные артефакты).
    pub classpath_library_paths: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct AssetIndex {
    #[serde(default)]
    objects: BTreeMap<String, AssetObject>,
    #[serde(rename = "virtual", default)]
    is_virtual: bool,
    #[serde(default)]
    map_to_resources: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct AssetObject {
    hash: String,
    #[serde(default)]
    size: u64,
}

/// Принимает только корректный SHA-1 (40 hex-символов), иначе `None`.
fn clean_sha1(value: Option<&str>) -> Option<String> {
    parse_sha1_text(value.unwrap_or(""))
}

fn archive_error(context: &str, err: impl std::fmt::Display) -> AppError {
    AppError::coded_details("ARCHIVE_ERROR", context, err.to_string())
}

fn ensure_safe_relative(path: &str) -> Result<PathBuf, AppError> {
    let mut out = PathBuf::new();
    for component in Path::new(path).components() {
        match component {
            Component::Normal(part) => out.push(part),
            _ => {
                return Err(AppError::coded_details(
                    "ARCHIVE_UNSAFE",
                    "Манифест содержит недопустимый относительный путь.",
                    path.to_string(),
                ))
            }
        }
    }
    if out.as_os_str().is_empty() {
        return Err(AppError::coded("ARCHIVE_UNSAFE", "Пустой путь в манифесте."));
    }
    Ok(out)
}

/// `group:artifact:version[:classifier][@ext]` → относительный путь в Maven-репозитории.
pub fn maven_relative_path(name: &str) -> Option<String> {
    maven_relative_path_with_classifier(name, None)
}

pub fn maven_relative_path_with_classifier(name: &str, classifier_override: Option<&str>) -> Option<String> {
    let (coords, extension) = match name.split_once('@') {
        Some((coords, ext)) if !ext.is_empty() => (coords, ext),
        _ => (name, "jar"),
    };
    let parts: Vec<&str> = coords.split(':').collect();
    if parts.len() < 3 || parts.iter().any(|part| part.is_empty()) {
        return None;
    }
    let group = parts[0];
    let artifact = parts[1];
    let version = parts[2];
    let classifier = classifier_override.or_else(|| parts.get(3).copied());
    let file_name = match classifier {
        Some(classifier) => format!("{artifact}-{version}-{classifier}.{extension}"),
        None => format!("{artifact}-{version}.{extension}"),
    };
    let group_path = group.replace('.', "/");
    Some(format!("{group_path}/{artifact}/{version}/{file_name}"))
}

fn library_path(library: &crate::minecraft::version::Library, classifier: Option<&str>) -> Option<String> {
    if let Some(classifier) = classifier {
        if let Some(downloads) = &library.downloads {
            if let Some(classifiers) = &downloads.classifiers {
                if let Some(artifact) = classifiers.get(classifier) {
                    if let Some(path) = &artifact.path {
                        if !path.trim().is_empty() {
                            return Some(path.clone());
                        }
                    }
                }
            }
        }
        return maven_relative_path_with_classifier(&library.name, Some(classifier));
    }
    if let Some(downloads) = &library.downloads {
        if let Some(artifact) = &downloads.artifact {
            if let Some(path) = &artifact.path {
                if !path.trim().is_empty() {
                    return Some(path.clone());
                }
            }
        }
    }
    maven_relative_path(&library.name)
}

fn library_url(library: &crate::minecraft::version::Library, path: &str, classifier: Option<&str>) -> String {
    let artifact_url = if let Some(classifier) = classifier {
        library
            .downloads
            .as_ref()
            .and_then(|downloads| downloads.classifiers.as_ref())
            .and_then(|classifiers| classifiers.get(classifier))
            .map(|artifact| artifact.url.clone())
    } else {
        library
            .downloads
            .as_ref()
            .and_then(|downloads| downloads.artifact.as_ref())
            .map(|artifact| artifact.url.clone())
    };
    if let Some(url) = artifact_url.filter(|url| !url.trim().is_empty()) {
        return url;
    }
    let base = library
        .url
        .clone()
        .filter(|url| !url.trim().is_empty())
        .unwrap_or_else(|| LIBRARIES_BASE_URL.to_string());
    format!("{}/{}", base.trim_end_matches('/'), path)
}

/// Строит план файлов client.jar, библиотек, нативов и индекса ассетов по version JSON.
/// Все файлы Minecraft живут в общем кэше `shared_dir` (`shared/minecraft`), поэтому
/// сборки одной версии переиспользуют их и не скачивают заново.
pub fn plan_files(
    version: &VersionJson,
    shared_dir: &Path,
    ctx: &RuleContext,
) -> Result<FilePlan, AppError> {
    let base_version_id = version.jar.clone().unwrap_or_else(|| version.id.clone());
    if base_version_id.trim().is_empty() || base_version_id.contains(['/', '\\']) {
        return Err(AppError::coded("VERSION_NOT_FOUND", "Некорректный идентификатор версии Minecraft."));
    }
    let client = version
        .downloads
        .as_ref()
        .and_then(|downloads| downloads.client.as_ref())
        .filter(|client| !client.url.trim().is_empty())
        .ok_or_else(|| {
            AppError::coded(
                "VERSION_NOT_FOUND",
                "В описании версии отсутствует client.jar (downloads.client).",
            )
        })?;
    let client_job = DownloadJob {
        url: client.url.clone(),
        destination: shared_dir
            .join("versions")
            .join(&base_version_id)
            .join(format!("{base_version_id}.jar")),
        sha1: client.sha1.clone(),
        sha256: None,
        sha512: None,
        size: client.size,
        label: Some(format!("client.jar ({base_version_id})")),
        api_key: None,
    };

    let libraries_dir = shared_dir.join("libraries");
    let mut library_jobs = Vec::new();
    let mut native_jobs = Vec::new();
    let mut classpath_library_paths = Vec::new();

    for library in &version.libraries {
        if !crate::minecraft::rules::rules_allow(library.rules.as_deref(), ctx) {
            continue;
        }
        let artifact_present = library
            .downloads
            .as_ref()
            .and_then(|downloads| downloads.artifact.as_ref())
            .is_some();
        if artifact_present || library.natives.is_none() {
            if let Some(rel_path) = library_path(library, None) {
                let safe_rel = ensure_safe_relative(&rel_path)?;
                let artifact = library
                    .downloads
                    .as_ref()
                    .and_then(|downloads| downloads.artifact.as_ref());
                let url = library_url(library, &rel_path, None);
                if !url.trim().is_empty() {
                    classpath_library_paths.push(rel_path.replace('\\', "/"));
                    library_jobs.push(DownloadJob {
                        url,
                        destination: libraries_dir.join(&safe_rel),
                        sha1: clean_sha1(artifact.and_then(|a| a.sha1.as_deref()))
                            .or_else(|| clean_sha1(library.sha1.as_deref())),
                        sha256: None,
                        sha512: None,
                        size: artifact.and_then(|a| a.size).or(library.size),
                        label: Some(library.name.clone()),
                        api_key: None,
                    });
                }
            }
        }
        if let Some(natives) = &library.natives {
            if let Some(classifier) = native_classifier_for(natives, ctx) {
                if let Some(rel_path) = library_path(library, Some(&classifier)) {
                    let safe_rel = ensure_safe_relative(&rel_path)?;
                    let artifact = library
                        .downloads
                        .as_ref()
                        .and_then(|downloads| downloads.classifiers.as_ref())
                        .and_then(|classifiers| classifiers.get(&classifier));
                    let url = library_url(library, &rel_path, Some(&classifier));
                    native_jobs.push(NativeJob {
                        job: DownloadJob {
                            url,
                            destination: libraries_dir.join(&safe_rel),
                            sha1: clean_sha1(artifact.and_then(|a| a.sha1.as_deref()))
                                .or_else(|| clean_sha1(library.sha1.as_deref())),
                            sha256: None,
                            sha512: None,
                            size: artifact.and_then(|a| a.size).or(library.size),
                            label: Some(format!("{} ({classifier})", library.name)),
                            api_key: None,
                        },
                        excludes: library
                            .extract
                            .as_ref()
                            .map(|extract| extract.exclude.clone())
                            .unwrap_or_default(),
                    });
                }
            }
        }
    }

    let asset_index = match &version.asset_index {
        Some(index) if !index.id.trim().is_empty() => {
            let safe_id = ensure_safe_relative(&index.id)?;
            let path = shared_dir.join("assets").join("indexes").join(format!(
                "{}.json",
                safe_id.to_string_lossy()
            ));
            if index.url.trim().is_empty() {
                None
            } else {
                Some(AssetIndexPlan {
                    id: index.id.clone(),
                    job: DownloadJob {
                        url: index.url.clone(),
                        destination: path.clone(),
                        sha1: index.sha1.clone(),
                        sha256: None,
                        sha512: None,
                        size: index.size,
                        label: Some(format!("asset index {}", index.id)),
                        api_key: None,
                    },
                    path,
                })
            }
        }
        _ => None,
    };

    Ok(FilePlan {
        client_job,
        library_jobs,
        native_jobs,
        asset_index,
        classpath_library_paths,
    })
}

fn load_asset_index(path: &Path) -> Result<AssetIndex, AppError> {
    let bytes = std::fs::read(path).map_err(|err| {
        AppError::coded_details(
            "VERSION_NOT_FOUND",
            "Не удалось прочитать индекс ассетов.",
            err.to_string(),
        )
    })?;
    serde_json::from_slice(&bytes).map_err(|err| {
        AppError::coded_details(
            "VERSION_NOT_FOUND",
            "Индекс ассетов повреждён.",
            err.to_string(),
        )
    })
}

fn asset_jobs(plan: &FilePlan, index: &AssetIndex) -> Result<Vec<DownloadJob>, AppError> {
    let Some(index_plan) = &plan.asset_index else {
        return Ok(Vec::new());
    };
    let objects_dir = index_plan
        .path
        .parent()
        .and_then(|dir| dir.parent())
        .map(|dir| dir.join("objects"))
        .ok_or_else(|| AppError::internal("Не удалось определить каталог объектов ассетов."))?;
    let mut jobs = Vec::with_capacity(index.objects.len());
    for object in index.objects.values() {
        let hash = object.hash.trim().to_ascii_lowercase();
        if hash.len() < 3 || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(AppError::coded_details(
                "ARCHIVE_UNSAFE",
                "Индекс ассетов содержит некорректный SHA-1.",
                object.hash.clone(),
            ));
        }
        let prefix = &hash[..2];
        jobs.push(DownloadJob {
            url: format!("{RESOURCES_BASE_URL}{prefix}/{hash}"),
            destination: objects_dir.join(prefix).join(&hash),
            sha1: Some(hash.clone()),
            sha256: None,
            sha512: None,
            size: Some(object.size),
            label: Some(format!("asset {hash}")),
            api_key: None,
        });
    }
    Ok(jobs)
}

async fn fetch_sha1_sidecars(http: &reqwest::Client, urls: Vec<String>) -> Vec<Option<String>> {
    stream::iter(urls.into_iter().map(|url| {
        let http = http.clone();
        async move {
            let response = http
                .get(format!("{url}.sha1"))
                .timeout(std::time::Duration::from_secs(15))
                .send()
                .await
                .ok()?;
            if !response.status().is_success() {
                return None;
            }
            let body = response.text().await.ok()?;
            parse_sha1_text(&body)
        }
    }))
    .buffered(8)
    .collect()
    .await
}

/// Для библиотек без `sha1`/`size` (например, Maven-зависимости Fabric) добирает SHA-1 из
/// `<url>.sha1`, чтобы существующие/скачанные файлы реально проверялись по хешу.
async fn fill_missing_hashes(http: &reqwest::Client, plan: &mut FilePlan) {
    let needs_hash = |job: &DownloadJob| {
        job.sha1.is_none() && job.sha256.is_none() && job.sha512.is_none() && job.size.is_none()
    };
    let lib_indices: Vec<usize> = plan
        .library_jobs
        .iter()
        .enumerate()
        .filter(|(_, job)| needs_hash(job))
        .map(|(index, _)| index)
        .collect();
    if !lib_indices.is_empty() {
        let urls: Vec<String> = lib_indices
            .iter()
            .map(|index| plan.library_jobs[*index].url.clone())
            .collect();
        let resolved = fetch_sha1_sidecars(http, urls).await;
        for (index, sha1) in lib_indices.into_iter().zip(resolved) {
            if let Some(sha1) = sha1 {
                plan.library_jobs[index].sha1 = Some(sha1);
            }
        }
    }
    let native_indices: Vec<usize> = plan
        .native_jobs
        .iter()
        .enumerate()
        .filter(|(_, native)| needs_hash(&native.job))
        .map(|(index, _)| index)
        .collect();
    if !native_indices.is_empty() {
        let urls: Vec<String> = native_indices
            .iter()
            .map(|index| plan.native_jobs[*index].job.url.clone())
            .collect();
        let resolved = fetch_sha1_sidecars(http, urls).await;
        for (index, sha1) in native_indices.into_iter().zip(resolved) {
            if let Some(sha1) = sha1 {
                plan.native_jobs[index].job.sha1 = Some(sha1);
            }
        }
    }
}

async fn mirror_assets_if_needed(
    plan: &FilePlan,
    index: &AssetIndex,
    game_dir: &Path,
    token: CancellationToken,
) -> Result<(), AppError> {
    if !index.is_virtual && !index.map_to_resources {
        return Ok(());
    }
    let Some(index_plan) = &plan.asset_index else {
        return Ok(());
    };
    let objects_dir = index_plan
        .path
        .parent()
        .and_then(|dir| dir.parent())
        .map(|dir| dir.join("objects"))
        .ok_or_else(|| AppError::internal("Не удалось определить каталог объектов ассетов."))?;
    let game_dir = game_dir.to_path_buf();
    let index_id = index_plan.id.clone();
    let is_virtual = index.is_virtual;
    let map_to_resources = index.map_to_resources;
    let entries: Vec<(PathBuf, PathBuf, PathBuf)> = index
        .objects
        .iter()
        .filter_map(|(name, object)| {
            let relative = ensure_safe_relative(name).ok()?;
            let hash = object.hash.trim().to_ascii_lowercase();
            if hash.len() < 3 {
                return None;
            }
            let source = objects_dir.join(&hash[..2]).join(&hash);
            let virtual_target = game_dir.join("assets").join("virtual").join(&index_id).join(&relative);
            let resources_target = game_dir.join("resources").join(&relative);
            Some((source, virtual_target, resources_target))
        })
        .collect();
    tokio::task::spawn_blocking(move || -> Result<(), AppError> {
        use std::fs;
        for (source, virtual_target, resources_target) in entries {
            if token.is_cancelled() {
                return Err(AppError::coded("TASK_CANCELLED", "Операция отменена."));
            }
            if !source.is_file() {
                continue;
            }
            if is_virtual {
                if let Some(parent) = virtual_target.parent() {
                    fs::create_dir_all(parent).map_err(|err| {
                        AppError::storage_io("Не удалось скопировать legacy-ассеты.", Some(err.to_string()))
                    })?;
                }
                fs::copy(&source, &virtual_target).map_err(|err| {
                    AppError::storage_io("Не удалось скопировать legacy-ассеты.", Some(err.to_string()))
                })?;
            }
            if map_to_resources {
                if let Some(parent) = resources_target.parent() {
                    fs::create_dir_all(parent).map_err(|err| {
                        AppError::storage_io("Не удалось скопировать legacy-ассеты.", Some(err.to_string()))
                    })?;
                }
                fs::copy(&source, &resources_target).map_err(|err| {
                    AppError::storage_io("Не удалось скопировать legacy-ассеты.", Some(err.to_string()))
                })?;
            }
        }
        Ok(())
    })
    .await
    .map_err(|err| AppError::internal(format!("Ошибка зеркалирования ассетов: {err}")))?
}

fn extract_natives_sync(
    jobs: Vec<NativeJob>,
    natives_dir: &Path,
    token: &CancellationToken,
) -> Result<u64, AppError> {
    use std::fs;
    use std::io::Write;
    if token.is_cancelled() {
        return Err(AppError::coded("TASK_CANCELLED", "Операция отменена."));
    }
    if natives_dir.exists() {
        fs::remove_dir_all(natives_dir)
            .map_err(|err| AppError::storage_io("Не удалось очистить каталог natives.", Some(err.to_string())))?;
    }
    fs::create_dir_all(natives_dir)
        .map_err(|err| AppError::storage_io("Не удалось создать каталог natives.", Some(err.to_string())))?;
    let mut extracted = 0u64;
    for native in jobs {
        if token.is_cancelled() {
            return Err(AppError::coded("TASK_CANCELLED", "Операция отменена."));
        }
        if !native.job.destination.is_file() {
            return Err(AppError::coded_details(
                "VERSION_NOT_FOUND",
                "Архив нативной библиотеки не найден.",
                native.job.destination.display().to_string(),
            ));
        }
        let file = File::open(&native.job.destination).map_err(|err| archive_error("Не удалось открыть jar нативов.", err))?;
        let mut archive = zip::ZipArchive::new(file).map_err(|err| archive_error("Повреждён jar нативов.", err))?;
        for index in 0..archive.len() {
            if token.is_cancelled() {
                return Err(AppError::coded("TASK_CANCELLED", "Операция отменена."));
            }
            let mut entry = archive.by_index(index).map_err(|err| archive_error("Не удалось прочитать запись jar нативов.", err))?;
            if entry.is_dir() {
                continue;
            }
            let Some(enclosed) = entry.enclosed_name() else {
                continue;
            };
            let name = enclosed.to_string_lossy().replace('\\', "/");
            if name.starts_with("META-INF/")
                || native.excludes.iter().any(|prefix| name.starts_with(prefix))
            {
                continue;
            }
            let lower = name.to_ascii_lowercase();
            if !(lower.ends_with(".dll") || lower.ends_with(".so") || lower.ends_with(".dylib")) {
                continue;
            }
            let target = natives_dir.join(&enclosed);
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|err| AppError::storage_io("Не удалось создать каталог для натива.", Some(err.to_string())))?;
            }
            let mut out = File::create(&target).map_err(|err| AppError::storage_io("Не удалось создать файл натива.", Some(err.to_string())))?;
            io::copy(&mut entry, &mut out).map_err(|err| archive_error("Не удалось распаковать натив.", err))?;
            out.flush().ok();
            extracted += 1;
        }
    }
    Ok(extracted)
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

fn static_jobs(plan: &FilePlan) -> Vec<DownloadJob> {
    let mut jobs = Vec::new();
    jobs.push(plan.client_job.clone());
    jobs.extend(plan.library_jobs.iter().cloned());
    jobs.extend(plan.native_jobs.iter().map(|native| native.job.clone()));
    jobs
}

/// Скачивает/докачивает все файлы Vanilla-профиля (client.jar, библиотеки, нативы, ассеты),
/// распаковывает нативы и зеркалирует legacy-ассеты.
pub async fn ensure_files(
    state: &AppState,
    instance: &Instance,
    reporter: &std::sync::Arc<TaskReporter>,
) -> Result<IntegrityReport, AppError> {
    let game_dir = game_dir_for_instance(&state.paths, &instance.id)?;
    let shared_dir = state.paths.shared_minecraft_dir();
    let resolved = resolve_for_instance(state, instance).await?;
    let ctx = RuleContext::current(BTreeMap::new());
    let mut plan = plan_files(&resolved.json, &shared_dir, &ctx)?;
    fill_missing_hashes(&state.http, &mut plan).await;

    let mut total_checked: u64 = 0;
    let mut repaired: u64 = 0;

    let jobs = static_jobs(&plan);
    total_checked += jobs.len() as u64;
    reporter.set_stage("downloading", Some("Загрузка client.jar и библиотек…"));
    repaired += download_jobs(&state.http, reporter, jobs, DOWNLOAD_CONCURRENCY)
        .await?
        .downloaded;

    let mut parsed_index: Option<AssetIndex> = None;
    if let Some(index_plan) = &plan.asset_index {
        reporter.set_stage("downloading", Some("Загрузка индекса ассетов…"));
        repaired += download_jobs(&state.http, reporter, vec![index_plan.job.clone()], 2)
            .await?
            .downloaded;
        total_checked += 1;
        let index = load_asset_index(&index_plan.path).map_err(|err| {
            AppError::coded_details(
                "DOWNLOAD_FAILED",
                "Скачанный индекс ассетов не читается.",
                err.to_string(),
            )
        })?;
        let jobs = asset_jobs(&plan, &index)?;
        total_checked += jobs.len() as u64;
        if !jobs.is_empty() {
            reporter.set_stage("downloading", Some("Загрузка ассетов…"));
            tracing::info!(assets = jobs.len(), "Загрузка ассетов Minecraft");
            repaired += download_jobs(&state.http, reporter, jobs, DOWNLOAD_CONCURRENCY)
                .await?
                .downloaded;
        }
        parsed_index = Some(index);
    }

    tracing::info!("Ассеты готовы, распаковка нативов");
    reporter.set_stage("extracting", Some("Распаковка нативов…"));
    let native_jobs = plan.native_jobs.clone();
    let natives_dir = game_dir.join("natives");
    let token = reporter.token().clone();
    tokio::task::spawn_blocking(move || extract_natives_sync(native_jobs, &natives_dir, &token))
        .await
        .map_err(|err| AppError::internal(format!("Ошибка распаковки нативов: {err}")))??;

    if let Some(index) = &parsed_index {
        mirror_assets_if_needed(&plan, index, &game_dir, reporter.token().clone()).await?;
    }
    tracing::info!("Файлы Minecraft готовы");

    Ok(IntegrityReport {
        checked: total_checked,
        ok: total_checked.saturating_sub(repaired),
        missing: 0,
        corrupt: 0,
        repaired,
        unrepaired: 0,
    })
}

/// Полная проверка файлов по SHA-1/размеру; при `repair = true` восстанавливает повреждённые.
pub async fn verify_files(
    state: &AppState,
    instance: &Instance,
    repair: bool,
    reporter: &std::sync::Arc<TaskReporter>,
) -> Result<IntegrityReport, AppError> {
    let game_dir = game_dir_for_instance(&state.paths, &instance.id)?;
    let shared_dir = state.paths.shared_minecraft_dir();
    let resolved = resolve_for_instance(state, instance).await?;
    let ctx = RuleContext::current(BTreeMap::new());
    let mut plan = plan_files(&resolved.json, &shared_dir, &ctx)?;
    fill_missing_hashes(&state.http, &mut plan).await;

    let mut repaired_pre: u64 = 0;
    let mut parsed_index: Option<AssetIndex> = None;
    let mut index_jobs: Vec<DownloadJob> = Vec::new();

    if let Some(index_plan) = &plan.asset_index {
        let state_of_index: Result<AssetIndex, ()> = match load_asset_index(&index_plan.path) {
            Ok(index) => {
                // Проверяем и сам файл индекса (хеш/размер), а не только парсинг JSON.
                if job_is_valid(&index_plan.job).await {
                    Ok(index)
                } else {
                    Err(())
                }
            }
            Err(_) => Err(()),
        };
        match state_of_index {
            Ok(index) => {
                index_jobs.push(index_plan.job.clone());
                index_jobs.extend(asset_jobs(&plan, &index)?);
                parsed_index = Some(index);
            }
            Err(()) => {
                if repair {
                    reporter.set_stage("downloading", Some("Восстановление индекса ассетов…"));
                    download_jobs(&state.http, reporter, vec![index_plan.job.clone()], 2).await?;
                    let index = load_asset_index(&index_plan.path).map_err(|err| {
                        AppError::coded_details(
                            "DOWNLOAD_FAILED",
                            "Не удалось восстановить индекс ассетов.",
                            err.to_string(),
                        )
                    })?;
                    repaired_pre += 1;
                    index_jobs.push(index_plan.job.clone());
                    index_jobs.extend(asset_jobs(&plan, &index)?);
                    parsed_index = Some(index);
                } else {
                    index_jobs.push(index_plan.job.clone());
                }
            }
        }
    }

    let mut jobs = static_jobs(&plan);
    jobs.extend(index_jobs);
    let jobs = dedupe_jobs(jobs);
    let total_checked = jobs.len() as u64;

    let checks: Vec<(DownloadJob, bool, bool)> = stream::iter(jobs.into_iter().map(|job| async move {
        let exists = tokio::fs::metadata(&job.destination).await.is_ok();
        let valid = job_is_valid(&job).await;
        (job, exists, valid)
    }))
    .buffer_unordered(DOWNLOAD_CONCURRENCY)
    .collect()
    .await;

    let mut ok = 0u64;
    let mut missing = 0u64;
    let mut corrupt = 0u64;
    let mut failed_jobs = Vec::new();
    for (job, exists, valid) in checks {
        if valid {
            ok += 1;
        } else {
            if exists {
                corrupt += 1;
            } else {
                missing += 1;
            }
            failed_jobs.push(job);
        }
    }

    let mut repaired = repaired_pre;
    let mut unrepaired = 0u64;
    if repair && !failed_jobs.is_empty() {
        reporter.set_stage("downloading", Some("Восстановление файлов…"));
        let failed_count = failed_jobs.len() as u64;
        download_jobs(&state.http, reporter, failed_jobs.clone(), DOWNLOAD_CONCURRENCY).await?;
        let recheck: Vec<bool> = stream::iter(failed_jobs.into_iter().map(|job| async move { job_is_valid(&job).await }))
            .buffer_unordered(DOWNLOAD_CONCURRENCY)
            .collect()
            .await;
        let still_bad = recheck.into_iter().filter(|valid| !valid).count() as u64;
        unrepaired = still_bad;
        repaired += failed_count.saturating_sub(still_bad);
        if still_bad > 0 {
            return Err(AppError::coded_details(
                "HASH_MISMATCH",
                "Часть файлов не удалось восстановить: хеши не совпали после повторной загрузки.",
                format!("Не восстановлено файлов: {still_bad}"),
            ));
        }
        let native_jobs = plan.native_jobs.clone();
        let natives_dir = game_dir.join("natives");
        let token = reporter.token().clone();
        tokio::task::spawn_blocking(move || extract_natives_sync(native_jobs, &natives_dir, &token))
            .await
            .map_err(|err| AppError::internal(format!("Ошибка распаковки нативов: {err}")))??;
        if let Some(index) = &parsed_index {
            mirror_assets_if_needed(&plan, index, &game_dir, reporter.token().clone()).await?;
        }
    }

    Ok(IntegrityReport {
        checked: total_checked,
        ok,
        missing,
        corrupt,
        repaired,
        unrepaired,
    })
}

/// Абсолютные пути classpath: библиотеки (в порядке манифеста) из общего кэша + client.jar.
pub fn classpath_for_plan(plan: &FilePlan, shared_dir: &Path) -> Vec<PathBuf> {
    let mut entries: Vec<PathBuf> = plan
        .classpath_library_paths
        .iter()
        .map(|rel| shared_dir.join("libraries").join(rel))
        .collect();
    entries.push(plan.client_job.destination.clone());
    entries
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use uuid::Uuid;

    #[test]
    fn builds_maven_paths() {
        assert_eq!(
            maven_relative_path("org.lwjgl:lwjgl:3.3.3:natives-windows").as_deref(),
            Some("org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-windows.jar")
        );
        assert_eq!(
            maven_relative_path("net.fabricmc:intermediary:1.21.1").as_deref(),
            Some("net/fabricmc/intermediary/1.21.1/intermediary-1.21.1.jar")
        );
        assert_eq!(
            maven_relative_path_with_classifier("com.example:lib:1.0", Some("natives-linux")).as_deref(),
            Some("com/example/lib/1.0/lib-1.0-natives-linux.jar")
        );
        assert_eq!(maven_relative_path("bad"), None);
    }

    #[test]
    fn plans_fabric_style_and_native_libraries() {
        let version: VersionJson = serde_json::from_value(serde_json::json!({
            "id": "fabric-1.21.1-0.16.5",
            "jar": "1.21.1",
            "mainClass": "net.fabricmc.loader.impl.launch.knot.KnotClient",
            "assetIndex": { "id": "17", "sha1": "abc", "size": 10, "url": "https://example/index.json" },
            "downloads": { "client": { "sha1": "def", "size": 20, "url": "https://example/client.jar" } },
            "libraries": [
                { "name": "net.fabricmc:intermediary:1.21.1", "url": "https://maven.fabricmc.net/" },
                { "name": "org.lwjgl:lwjgl:3.3.3", "downloads": { "artifact": { "path": "org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3.jar", "url": "https://libraries.example/lwjgl.jar" } } },
                { "name": "org.lwjgl:lwjgl:3.3.3", "natives": { "windows": "natives-windows-${arch}" }, "extract": { "exclude": ["META-INF/"] }, "downloads": { "classifiers": { "natives-windows-64": { "path": "org/lwjgl/lwjgl/3.3.3/lwjgl-3.3.3-natives-windows-64.jar", "url": "https://libraries.example/lwjgl-natives.jar" } } } }
            ]
        }))
        .expect("version json");
        let ctx = RuleContext {
            os_name: "windows".to_string(),
            os_version: "10.0".to_string(),
            arch: "x64".to_string(),
            arch_bits: "64".to_string(),
            features: BTreeMap::new(),
        };
        let shared_dir = PathBuf::from("C:/data/shared/minecraft");
        let plan = plan_files(&version, &shared_dir, &ctx).expect("plan");
        assert!(plan.client_job.destination.ends_with("versions/1.21.1/1.21.1.jar"));
        assert!(plan.client_job.destination.starts_with(&shared_dir));
        assert_eq!(plan.library_jobs.len(), 2);
        assert!(plan.library_jobs[0].url.starts_with("https://maven.fabricmc.net/net/fabricmc/intermediary/1.21.1/"));
        assert!(plan.library_jobs[0].destination.starts_with(shared_dir.join("libraries")));
        assert_eq!(plan.native_jobs.len(), 1);
        assert_eq!(plan.native_jobs[0].excludes, vec!["META-INF/".to_string()]);
        assert!(plan.native_jobs[0].job.destination.ends_with("lwjgl-3.3.3-natives-windows-64.jar"));
        assert_eq!(plan.classpath_library_paths.len(), 2);
        assert!(plan.asset_index.is_some());
        let index_path = plan.asset_index.as_ref().expect("index").path.clone();
        assert!(index_path.starts_with(shared_dir.join("assets")));

        // Вторая сборка той же версии использует те же файлы общего кэша.
        let plan2 = plan_files(&version, &shared_dir, &ctx).expect("plan2");
        assert_eq!(plan2.client_job.destination, plan.client_job.destination);
        assert_eq!(plan2.library_jobs[0].destination, plan.library_jobs[0].destination);
        assert_eq!(plan2.native_jobs[0].job.destination, plan.native_jobs[0].job.destination);
        assert_eq!(
            classpath_for_plan(&plan2, &shared_dir),
            classpath_for_plan(&plan, &shared_dir)
        );
    }

    #[test]
    fn extracts_only_native_extensions_and_applies_excludes() {
        let root = std::env::temp_dir().join(format!("frostborn-natives-{}", Uuid::new_v4()));
        std::fs::create_dir_all(&root).expect("mkdir");
        let jar = root.join("natives.jar");
        {
            let file = File::create(&jar).expect("jar");
            let mut writer = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default();
            writer.start_file("lwjgl.dll", options).expect("start");
            writer.write_all(b"dll").expect("write");
            writer.start_file("META-INF/MANIFEST.MF", options).expect("start");
            writer.write_all(b"manifest").expect("write");
            writer.start_file("excluded.so", options).expect("start");
            writer.write_all(b"so").expect("write");
            writer.start_file("readme.txt", options).expect("start");
            writer.write_all(b"txt").expect("write");
            writer.finish().expect("finish");
        }
        let natives_dir = root.join("natives");
        let jobs = vec![NativeJob {
            job: DownloadJob::new("http://example/natives.jar", jar),
            excludes: vec!["excluded".to_string(), "META-INF/".to_string()],
        }];
        let count = extract_natives_sync(jobs, &natives_dir, &CancellationToken::new()).expect("extract");
        assert_eq!(count, 1);
        assert!(natives_dir.join("lwjgl.dll").is_file());
        assert!(!natives_dir.join("excluded.so").exists());
        assert!(!natives_dir.join("readme.txt").exists());
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn parses_asset_index_and_plans_object_jobs() {
        let root = std::env::temp_dir().join(format!("frostborn-assets-{}", Uuid::new_v4()));
        let indexes = root.join("assets/indexes");
        std::fs::create_dir_all(&indexes).expect("mkdir");
        let index_path = indexes.join("17.json");
        std::fs::write(
            &index_path,
            serde_json::json!({
                "objects": {
                    "minecraft/lang/ru_ru.json": { "hash": "aaf4c61ddcc5e8a2dabede0f3b482cd9aea9434d", "size": 5 }
                }
            })
            .to_string(),
        )
        .expect("index");
        let index = load_asset_index(&index_path).expect("parse");
        let plan = FilePlan {
            client_job: DownloadJob::new("http://example/client.jar", root.join("client.jar")),
            library_jobs: Vec::new(),
            native_jobs: Vec::new(),
            asset_index: Some(AssetIndexPlan {
                id: "17".to_string(),
                job: DownloadJob::new("http://example/index.json", index_path.clone()),
                path: index_path.clone(),
            }),
            classpath_library_paths: Vec::new(),
        };
        let jobs = asset_jobs(&plan, &index).expect("jobs");
        assert_eq!(jobs.len(), 1);
        assert!(jobs[0].url.ends_with("/aa/aaf4c61ddcc5e8a2dabede0f3b482cd9aea9434d"));
        assert!(jobs[0].destination.ends_with("assets/objects/aa/aaf4c61ddcc5e8a2dabede0f3b482cd9aea9434d"));
        let _ = std::fs::remove_dir_all(root);
    }
}
