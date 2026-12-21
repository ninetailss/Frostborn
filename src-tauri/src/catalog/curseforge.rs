use std::collections::HashMap;
use std::time::Duration;

use serde_json::Value;

use crate::catalog::{
    CatalogDependency, CatalogProjectDetails, CatalogProjectSummary, CatalogSource,
    CatalogSourceStatus, CatalogVersion, CatalogVersionFile, ContentType,
};
use crate::core::instances::LoaderKind;
use crate::error::AppError;

pub const CF_API: &str = "https://api.curseforge.com/v1";
pub const CF_GAME_MINECRAFT: u32 = 432;
pub const CF_CLASS_MODS: u32 = 6;
pub const CF_CLASS_MODPACKS: u32 = 4471;
pub const CF_CLASS_RESOURCEPACKS: u32 = 12;
pub const CF_CLASS_SHADERS: u32 = 6552;

pub fn class_id_for(content_type: ContentType) -> u32 {
    match content_type {
        ContentType::Mod => CF_CLASS_MODS,
        ContentType::Modpack => CF_CLASS_MODPACKS,
        ContentType::Resourcepack => CF_CLASS_RESOURCEPACKS,
        ContentType::Shader => CF_CLASS_SHADERS,
    }
}

pub fn content_type_for_class(class_id: u32, fallback: ContentType) -> ContentType {
    match class_id {
        CF_CLASS_MODS => ContentType::Mod,
        CF_CLASS_MODPACKS => ContentType::Modpack,
        CF_CLASS_RESOURCEPACKS => ContentType::Resourcepack,
        CF_CLASS_SHADERS => ContentType::Shader,
        _ => fallback,
    }
}

pub fn mod_loader_type(kind: LoaderKind) -> Option<u32> {
    match kind {
        LoaderKind::Forge => Some(1),
        LoaderKind::Fabric => Some(4),
        LoaderKind::Quilt => Some(5),
        LoaderKind::Neoforge => Some(6),
        LoaderKind::Vanilla => None,
    }
}

pub fn parse_loader_name(raw: &str) -> LoaderKind {
    let lower = raw.trim().to_ascii_lowercase();
    if lower.contains("neoforge") || lower == "neo" {
        LoaderKind::Neoforge
    } else if lower.contains("quilt") {
        LoaderKind::Quilt
    } else if lower.contains("fabric") {
        LoaderKind::Fabric
    } else if lower.contains("forge") {
        LoaderKind::Forge
    } else {
        LoaderKind::Vanilla
    }
}

fn key_missing_error() -> AppError {
    AppError::coded(
        "CURSEFORGE_KEY_MISSING",
        "Не задан CurseForge API key. Укажите ключ в «Общих настройках» — без него каталог работает через Modrinth.",
    )
}

fn map_http_error(status: reqwest::StatusCode) -> AppError {
    let code = status.as_u16();
    if code == 401 || code == 403 {
        AppError::coded_details(
            "CURSEFORGE_KEY_INVALID",
            "CurseForge API отклонил ключ доступа. Проверьте API key в «Общих настройках».",
            format!("HTTP {code}"),
        )
    } else {
        AppError::coded_details(
            "NETWORK_ERROR",
            format!("CurseForge API вернул ошибку {code}."),
            format!("HTTP {code}"),
        )
    }
}

async fn request_json(
    http: &reqwest::Client,
    api_key: &str,
    url: &str,
    context: &str,
) -> Result<Value, AppError> {
    if api_key.trim().is_empty() {
        return Err(key_missing_error());
    }
    let response = http
        .get(url)
        .header("x-api-key", api_key.trim())
        .header("Accept", "application/json")
        .timeout(Duration::from_secs(25))
        .send()
        .await
        .map_err(|err| {
            AppError::coded_details(
                "NETWORK_ERROR",
                format!("CurseForge: не удалось выполнить запрос ({context})."),
                err.to_string(),
            )
        })?;
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(map_http_error(status));
    }
    serde_json::from_str(&body).map_err(|err| {
        AppError::coded_details(
            "CATALOG_INVALID_RESPONSE",
            format!("CurseForge вернул некорректный JSON ({context})."),
            err.to_string(),
        )
    })
}

/// Мягкая проверка доступности CurseForge: пустой или невалидный ключ отключает источник, сеть не ломает UI.
/// Проверяется именно поиск — без него каталог CurseForge не сможет показать проекты.
pub async fn check_status(http: &reqwest::Client, api_key: &str) -> CatalogSourceStatus {
    if api_key.trim().is_empty() {
        return CatalogSourceStatus {
            source: CatalogSource::Curseforge,
            enabled: false,
            reason: Some("CURSEFORGE_KEY_MISSING".to_string()),
            message: Some(
                "CurseForge отключён: API key не задан. Каталог работает через Modrinth.".to_string(),
            ),
        };
    }
    let response = http
        .get(format!(
            "{CF_API}/mods/search?gameId={CF_GAME_MINECRAFT}&index=0&pageSize=1"
        ))
        .header("x-api-key", api_key.trim())
        .header("Accept", "application/json")
        .timeout(Duration::from_secs(8))
        .send()
        .await;
    match response {
        Ok(res) if res.status().as_u16() == 401 || res.status().as_u16() == 403 => CatalogSourceStatus {
            source: CatalogSource::Curseforge,
            enabled: false,
            reason: Some("CURSEFORGE_KEY_INVALID".to_string()),
            message: Some(
                "CurseForge API отклонил ключ для поиска (HTTP 403). Проверьте API key в «Общих настройках» — новый ключ должен быть активирован для поиска."
                    .to_string(),
            ),
        },
        _ => CatalogSourceStatus {
            source: CatalogSource::Curseforge,
            enabled: true,
            reason: None,
            message: None,
        },
    }
}

fn logo_url(value: &Value) -> Option<String> {
    value
        .get("logo")
        .and_then(|logo| {
            logo.get("thumbnailUrl")
                .or_else(|| logo.get("url"))
                .and_then(|url| url.as_str())
        })
        .filter(|url| url.starts_with("https://"))
        .map(str::to_string)
}

fn authors_first(value: &Value) -> Option<String> {
    value
        .get("authors")
        .and_then(|a| a.as_array())
        .and_then(|arr| arr.first())
        .and_then(|author| author.get("name"))
        .and_then(|name| name.as_str())
        .map(str::to_string)
}

fn categories_names(value: &Value) -> Vec<String> {
    value
        .get("categories")
        .and_then(|c| c.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| item.get("name").and_then(|n| n.as_str()).map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

pub fn parse_search_response(
    value: &Value,
    fallback_type: ContentType,
) -> Result<(Vec<CatalogProjectSummary>, u64), AppError> {
    let data = value
        .get("data")
        .and_then(|v| v.as_array())
        .ok_or_else(|| AppError::coded("CATALOG_INVALID_RESPONSE", "CurseForge: в ответе поиска нет data."))?;
    let mut items = Vec::new();
    for item in data {
        let Some(id) = item.get("id").and_then(|v| v.as_u64()) else {
            continue;
        };
        let class_id = item.get("classId").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
        items.push(CatalogProjectSummary {
            source: CatalogSource::Curseforge,
            id: id.to_string(),
            slug: item.get("slug").and_then(|v| v.as_str()).map(str::to_string),
            title: item
                .get("name")
                .and_then(|v| v.as_str())
                .unwrap_or("Без названия")
                .to_string(),
            description: item
                .get("summary")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string(),
            author: authors_first(item),
            icon_url: logo_url(item),
            downloads: item.get("downloadCount").and_then(|v| v.as_u64()).unwrap_or(0),
            follows: item.get("thumbsUpCount").and_then(|v| v.as_u64()).unwrap_or(0),
            categories: categories_names(item),
            project_type: content_type_for_class(class_id, fallback_type),
            date_updated: item.get("dateModified").and_then(|v| v.as_str()).map(str::to_string),
        });
    }
    let total = value
        .get("pagination")
        .and_then(|p| p.get("totalCount"))
        .and_then(|v| v.as_u64())
        .unwrap_or(items.len() as u64);
    Ok((items, total))
}

pub fn parse_project(value: &Value, fallback_type: ContentType) -> Result<CatalogProjectDetails, AppError> {
    let data = value.get("data").unwrap_or(value);
    let id = data
        .get("id")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| AppError::coded("CATALOG_INVALID_RESPONSE", "CurseForge: проект без id."))?;
    let class_id = data.get("classId").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
    let summary = CatalogProjectSummary {
        source: CatalogSource::Curseforge,
        id: id.to_string(),
        slug: data.get("slug").and_then(|v| v.as_str()).map(str::to_string),
        title: data
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("Без названия")
            .to_string(),
        description: data
            .get("summary")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string(),
        author: authors_first(data),
        icon_url: logo_url(data),
        downloads: data.get("downloadCount").and_then(|v| v.as_u64()).unwrap_or(0),
        follows: data.get("thumbsUpCount").and_then(|v| v.as_u64()).unwrap_or(0),
        categories: categories_names(data),
        project_type: content_type_for_class(class_id, fallback_type),
        date_updated: data.get("dateModified").and_then(|v| v.as_str()).map(str::to_string),
    };
    let source_url = data
        .get("links")
        .and_then(|l| l.get("websiteUrl"))
        .and_then(|v| v.as_str())
        .map(str::to_string);
    Ok(CatalogProjectDetails {
        summary,
        body: data.get("description").and_then(|v| v.as_str()).map(str::to_string),
        source_url,
    })
}

pub fn cf_fallback_download_url(file_id: u64, file_name: &str) -> String {
    format!(
        "https://edge.forgecdn.net/files/{}/{}/{}",
        file_id / 1000,
        file_id % 1000,
        file_name
    )
}

fn relation_type_name(relation: u64) -> &'static str {
    match relation {
        3 => "required",
        2 => "optional",
        5 => "incompatible",
        1 | 6 => "embedded",
        _ => "optional",
    }
}

fn parse_hex(value: &Value) -> Option<String> {
    let text = value.as_str()?.trim().to_ascii_lowercase();
    if text.len() == 40 && text.chars().all(|c| c.is_ascii_hexdigit()) {
        Some(text)
    } else {
        None
    }
}

/// Разбирает объект файла CurseForge в единый `CatalogVersion`.
pub fn parse_file(value: &Value, fallback_mod_id: Option<u64>) -> Result<CatalogVersion, AppError> {
    let id = value
        .get("id")
        .and_then(|v| v.as_u64())
        .ok_or_else(|| AppError::coded("CATALOG_INVALID_RESPONSE", "CurseForge: файл без id."))?;
    let mod_id = value
        .get("modId")
        .and_then(|v| v.as_u64())
        .or(fallback_mod_id)
        .unwrap_or(0);
    let file_name = value
        .get("fileName")
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .unwrap_or_else(|| format!("file-{id}.jar"));
    // Только https: plaintext-загрузка исполняемого контента недопустима.
    let download_url = value
        .get("downloadUrl")
        .and_then(|v| v.as_str())
        .filter(|url| url.starts_with("https://"))
        .map(str::to_string)
        .unwrap_or_else(|| cf_fallback_download_url(id, &file_name));
    let mut game_versions = Vec::new();
    let mut mc_versions = Vec::new();
    let mut loaders = Vec::new();
    if let Some(arr) = value.get("gameVersions").and_then(|v| v.as_array()) {
        for item in arr {
            let Some(text) = item.as_str() else {
                continue;
            };
            game_versions.push(text.to_string());
            if text.chars().next().is_some_and(|c| c.is_ascii_digit()) && text.contains('.') {
                mc_versions.push(text.to_string());
            }
            let lower = text.to_ascii_lowercase();
            if matches!(lower.as_str(), "forge" | "fabric" | "quilt" | "neoforge") {
                loaders.push(lower);
            }
        }
    }
    let mut sha1 = None;
    if let Some(hashes) = value.get("hashes").and_then(|v| v.as_array()) {
        for hash in hashes {
            let algo = hash.get("algo").and_then(|v| v.as_u64()).unwrap_or(0);
            if algo == 1 {
                sha1 = hash.get("value").and_then(parse_hex);
                if sha1.is_some() {
                    break;
                }
            }
        }
    }
    // Fail-closed: файл CurseForge без SHA-1 не устанавливаем.
    let sha1 = sha1.ok_or_else(|| {
        AppError::coded(
            "CATALOG_INVALID_RESPONSE",
            "CurseForge: файл не содержит SHA-1. Установка остановлена для безопасности.",
        )
    })?;
    let mut dependencies = Vec::new();
    if let Some(arr) = value.get("dependencies").and_then(|v| v.as_array()) {
        for dep in arr {
            let Some(mod_id) = dep.get("modId").and_then(|v| v.as_u64()) else {
                continue;
            };
            let relation = dep.get("relationType").and_then(|v| v.as_u64()).unwrap_or(2);
            dependencies.push(CatalogDependency {
                project_id: Some(mod_id.to_string()),
                version_id: dep.get("fileId").and_then(|v| v.as_u64()).map(|id| id.to_string()),
                dependency_type: relation_type_name(relation).to_string(),
            });
        }
    }
    let release_type = value.get("releaseType").and_then(|v| v.as_u64()).unwrap_or(1);
    let version_type = match release_type {
        1 => "release",
        2 => "beta",
        _ => "alpha",
    };
    let display_name = value
        .get("displayName")
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .unwrap_or_else(|| file_name.clone());
    Ok(CatalogVersion {
        source: CatalogSource::Curseforge,
        project_id: mod_id.to_string(),
        id: id.to_string(),
        name: display_name.clone(),
        version_number: display_name,
        version_type: version_type.to_string(),
        game_versions: mc_versions,
        loaders,
        date_published: value.get("fileDate").and_then(|v| v.as_str()).map(str::to_string),
        downloads: value.get("downloadCount").and_then(|v| v.as_u64()).unwrap_or(0),
        file: CatalogVersionFile {
            url: download_url,
            filename: file_name,
            sha1: Some(sha1),
            sha512: None,
            size: value.get("fileLength").and_then(|v| v.as_u64()),
        },
        dependencies,
    })
}

pub fn cf_version_is_compatible(version: &CatalogVersion, mc_version: Option<&str>, loader: Option<LoaderKind>) -> bool {
    if let Some(mc) = mc_version {
        if !version.game_versions.is_empty() && !version.game_versions.iter().any(|item| item == mc) {
            return false;
        }
        if version.game_versions.is_empty() {
            // Если CF не перечислил версии игры, считаем файл несовместимым для безопасности.
            return false;
        }
    }
    match loader {
        Some(LoaderKind::Vanilla) | None => {}
        Some(kind) => {
            let expected = match kind {
                LoaderKind::Fabric => "fabric",
                LoaderKind::Quilt => "quilt",
                LoaderKind::Forge => "forge",
                LoaderKind::Neoforge => "neoforge",
                LoaderKind::Vanilla => unreachable!(),
            };
            if !version.loaders.is_empty() && !version.loaders.iter().any(|item| item == expected) {
                return false;
            }
        }
    }
    true
}

pub fn sort_versions_preferred(versions: &mut [CatalogVersion]) {
    let rank = |kind: &str| match kind {
        "release" => 0u8,
        "beta" => 1,
        _ => 2,
    };
    versions.sort_by(|a, b| {
        rank(&a.version_type)
            .cmp(&rank(&b.version_type))
            .then_with(|| b.date_published.cmp(&a.date_published))
            .then_with(|| b.id.cmp(&a.id))
    });
}

pub async fn search_projects(
    http: &reqwest::Client,
    api_key: &str,
    content_type: ContentType,
    query: &str,
    mc_version: Option<&str>,
    loader: Option<LoaderKind>,
    offset: u32,
    limit: u32,
) -> Result<(Vec<CatalogProjectSummary>, u64), AppError> {
    if api_key.trim().is_empty() {
        return Err(key_missing_error());
    }
    let mut url = url::Url::parse(&format!("{CF_API}/mods/search"))
        .map_err(|err| AppError::internal(format!("Некорректный URL CurseForge: {err}")))?;
    {
        let mut pairs = url.query_pairs_mut();
        pairs.append_pair("gameId", &CF_GAME_MINECRAFT.to_string());
        pairs.append_pair("classId", &class_id_for(content_type).to_string());
        pairs.append_pair("index", &offset.to_string());
        pairs.append_pair("pageSize", &limit.clamp(1, 50).to_string());
        pairs.append_pair("sortField", "2");
        pairs.append_pair("sortOrder", "desc");
        if !query.trim().is_empty() {
            pairs.append_pair("searchFilter", query.trim());
        }
        if let Some(version) = mc_version {
            pairs.append_pair("gameVersion", version);
        }
        if matches!(content_type, ContentType::Mod | ContentType::Modpack) {
            if let Some(loader_type) = loader.and_then(mod_loader_type) {
                pairs.append_pair("modLoaderType", &loader_type.to_string());
            }
        }
    }
    let value = request_json(http, api_key, url.as_str(), "поиск проектов").await?;
    parse_search_response(&value, content_type)
}

/// Идентификаторы CurseForge — числовые; строка из IPC не должна попадать в URL как есть.
fn parse_numeric_id(raw: &str, label: &str) -> Result<u64, AppError> {
    raw.trim().parse::<u64>().map_err(|_| {
        AppError::invalid_input(format!("Некорректный идентификатор {label} CurseForge."))
    })
}

pub async fn get_project(
    http: &reqwest::Client,
    api_key: &str,
    project_id: &str,
    fallback_type: ContentType,
) -> Result<CatalogProjectDetails, AppError> {
    let project_id = parse_numeric_id(project_id, "проекта")?;
    let value = request_json(
        http,
        api_key,
        &format!("{CF_API}/mods/{project_id}"),
        "получение проекта",
    )
    .await?;
    parse_project(&value, fallback_type)
}

pub fn parse_files_response(value: &Value, fallback_mod_id: Option<u64>) -> Result<Vec<CatalogVersion>, AppError> {
    let data = value
        .get("data")
        .and_then(|v| v.as_array())
        .ok_or_else(|| AppError::coded("CATALOG_INVALID_RESPONSE", "CurseForge: в ответе файлов нет data."))?;
    let mut versions = Vec::new();
    for item in data {
        let fallback = item.get("modId").and_then(|v| v.as_u64()).or(fallback_mod_id);
        if let Ok(version) = parse_file(item, fallback) {
            versions.push(version);
        }
    }
    Ok(versions)
}

pub async fn list_files(
    http: &reqwest::Client,
    api_key: &str,
    mod_id: &str,
    mc_version: Option<&str>,
    loader: Option<LoaderKind>,
) -> Result<Vec<CatalogVersion>, AppError> {
    if api_key.trim().is_empty() {
        return Err(key_missing_error());
    }
    let mod_id = parse_numeric_id(mod_id, "мода")?;
    let mut url = url::Url::parse(&format!("{CF_API}/mods/{mod_id}/files"))
        .map_err(|err| AppError::internal(format!("Некорректный URL CurseForge: {err}")))?;
    {
        let mut pairs = url.query_pairs_mut();
        pairs.append_pair("pageSize", "50");
        if let Some(version) = mc_version {
            pairs.append_pair("gameVersion", version);
        }
        if let Some(loader_type) = loader.and_then(mod_loader_type) {
            pairs.append_pair("modLoaderType", &loader_type.to_string());
        }
    }
    let value = request_json(http, api_key, url.as_str(), "список файлов проекта").await?;
    let mut versions = parse_files_response(&value, Some(mod_id))?;
    versions.retain(|version| cf_version_is_compatible(version, mc_version, loader));
    sort_versions_preferred(&mut versions);
    Ok(versions)
}

pub async fn get_file(
    http: &reqwest::Client,
    api_key: &str,
    mod_id: &str,
    file_id: &str,
) -> Result<CatalogVersion, AppError> {
    let mod_id = parse_numeric_id(mod_id, "мода")?;
    let file_id = parse_numeric_id(file_id, "файла")?;
    let value = request_json(
        http,
        api_key,
        &format!("{CF_API}/mods/{mod_id}/files/{file_id}"),
        "получение файла",
    )
    .await?;
    let data = value.get("data").unwrap_or(&value);
    parse_file(data, Some(mod_id))
}

/// Утилита для тестов и отладки: соответствие «id → файл» по фикстуре.
#[allow(dead_code)]
pub fn index_files_by_id(files: &[CatalogVersion]) -> HashMap<String, CatalogVersion> {
    files.iter().cloned().map(|file| (file.id.clone(), file)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_search_and_project_fixtures() {
        let search = serde_json::json!({
            "data": [{
                "id": 238222,
                "name": "Just Enough Items",
                "slug": "jei",
                "summary": "View Items and Recipes",
                "classId": 6,
                "downloadCount": 5000,
                "thumbsUpCount": 100,
                "dateModified": "2024-05-01T00:00:00Z",
                "logo": {"thumbnailUrl": "https://media.forgecdn.net/logo.png"},
                "authors": [{"name": "mezz"}],
                "categories": [{"name": "Map and Information"}]
            }],
            "pagination": {"totalCount": 1}
        });
        let (items, total) = parse_search_response(&search, ContentType::Mod).expect("search");
        assert_eq!(total, 1);
        assert_eq!(items[0].id, "238222");
        assert_eq!(items[0].project_type, ContentType::Mod);
        assert_eq!(items[0].author.as_deref(), Some("mezz"));
        assert_eq!(items[0].icon_url.as_deref(), Some("https://media.forgecdn.net/logo.png"));

        let project = parse_project(
            &serde_json::json!({"data": {
                "id": 238222, "name": "JEI", "summary": "s", "classId": 6,
                "description": "<p>Long</p>", "downloadCount": 10,
                "links": {"websiteUrl": "https://www.curseforge.com/minecraft/mc-mods/jei"}
            }}),
            ContentType::Mod,
        )
        .expect("project");
        assert_eq!(project.summary.title, "JEI");
        assert_eq!(project.source_url.as_deref(), Some("https://www.curseforge.com/minecraft/mc-mods/jei"));
    }

    #[test]
    fn parses_file_fixture_with_fallback_url_and_dependencies() {
        let version = parse_file(
            &serde_json::json!({
                "id": 1234567,
                "modId": 238222,
                "displayName": "JEI 1.20.1",
                "fileName": "jei-1.20.1.jar",
                "releaseType": 1,
                "fileDate": "2024-01-01T00:00:00Z",
                "fileLength": 1024,
                "downloadCount": 500,
                "downloadUrl": null,
                "gameVersions": ["1.20.1", "Forge"],
                "hashes": [{"value": "ABCDEF0123456789ABCDEF0123456789ABCDEF01", "algo": 1}],
                "dependencies": [
                    {"modId": 111, "relationType": 3, "fileId": 222},
                    {"modId": 333, "relationType": 2}
                ]
            }),
            None,
        )
        .expect("file");
        assert_eq!(
            version.file.url,
            "https://edge.forgecdn.net/files/1234/567/jei-1.20.1.jar"
        );
        assert_eq!(version.project_id, "238222");
        assert_eq!(version.game_versions, vec!["1.20.1"]);
        assert_eq!(version.loaders, vec!["forge"]);
        assert_eq!(version.file.sha1.as_deref(), Some("abcdef0123456789abcdef0123456789abcdef01"));
        assert_eq!(version.dependencies[0].dependency_type, "required");
        assert_eq!(version.dependencies[0].version_id.as_deref(), Some("222"));
        assert_eq!(version.dependencies[1].dependency_type, "optional");
        assert!(cf_version_is_compatible(&version, Some("1.20.1"), Some(LoaderKind::Forge)));
        assert!(!cf_version_is_compatible(&version, Some("1.20.1"), Some(LoaderKind::Fabric)));
        assert!(!cf_version_is_compatible(&version, Some("1.19.2"), Some(LoaderKind::Forge)));
    }

    #[test]
    fn maps_classes_and_loaders() {
        assert_eq!(class_id_for(ContentType::Mod), 6);
        assert_eq!(class_id_for(ContentType::Modpack), 4471);
        assert_eq!(class_id_for(ContentType::Resourcepack), 12);
        assert_eq!(class_id_for(ContentType::Shader), 6552);
        assert_eq!(mod_loader_type(LoaderKind::Fabric), Some(4));
        assert_eq!(mod_loader_type(LoaderKind::Neoforge), Some(6));
        assert_eq!(mod_loader_type(LoaderKind::Vanilla), None);
        assert_eq!(parse_loader_name("NeoForge"), LoaderKind::Neoforge);
        assert_eq!(parse_loader_name("fabric"), LoaderKind::Fabric);
        assert_eq!(parse_loader_name("Forge"), LoaderKind::Forge);
        assert_eq!(parse_loader_name("unknown"), LoaderKind::Vanilla);
    }
}
