use std::collections::HashMap;
use std::time::Duration;

use serde_json::Value;

use crate::catalog::{
    loader_slug, CatalogDependency, CatalogProjectDetails, CatalogProjectSummary, CatalogSource,
    CatalogVersion, CatalogVersionFile, ContentType,
};
use crate::core::instances::LoaderKind;
use crate::error::AppError;

pub const MODRINTH_API: &str = "https://api.modrinth.com/v2";

fn api_client_error(context: &str, err: reqwest::Error) -> AppError {
    AppError::coded_details("NETWORK_ERROR", format!("Modrinth: {context}."), err.to_string())
}

async fn get_json(url: &str, http: &reqwest::Client, context: &str) -> Result<Value, AppError> {
    let response = http
        .get(url)
        .timeout(Duration::from_secs(25))
        .send()
        .await
        .map_err(|err| api_client_error(context, err))?;
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(AppError::coded_details(
            "NETWORK_ERROR",
            format!("Modrinth вернул ошибку {} при запросе: {context}.", status.as_u16()),
            format!("HTTP {}", status.as_u16()),
        ));
    }
    serde_json::from_str(&body).map_err(|err| {
        AppError::coded_details(
            "CATALOG_INVALID_RESPONSE",
            format!("Modrinth вернул некорректный JSON: {context}."),
            err.to_string(),
        )
    })
}

pub fn parse_content_type(raw: &str, fallback: ContentType) -> ContentType {
    match raw {
        "mod" => ContentType::Mod,
        "modpack" => ContentType::Modpack,
        "resourcepack" => ContentType::Resourcepack,
        "shader" => ContentType::Shader,
        _ => fallback,
    }
}

pub fn parse_search_response(value: &Value, fallback_type: ContentType) -> Result<(Vec<CatalogProjectSummary>, u64), AppError> {
    let hits = value
        .get("hits")
        .and_then(|v| v.as_array())
        .ok_or_else(|| AppError::coded("CATALOG_INVALID_RESPONSE", "Modrinth: в ответе поиска нет hits."))?;
    let mut items = Vec::new();
    for hit in hits {
        let Some(id) = hit.get("project_id").and_then(|v| v.as_str()) else {
            continue;
        };
        let title = hit
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("Без названия")
            .to_string();
        let description = hit
            .get("description")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string();
        let mut categories = Vec::new();
        if let Some(arr) = hit.get("categories").and_then(|v| v.as_array()) {
            for item in arr {
                if let Some(text) = item.as_str() {
                    categories.push(text.to_string());
                }
            }
        }
        let project_type = parse_content_type(
            hit.get("project_type").and_then(|v| v.as_str()).unwrap_or(""),
            fallback_type,
        );
        items.push(CatalogProjectSummary {
            source: CatalogSource::Modrinth,
            id: id.to_string(),
            slug: hit.get("slug").and_then(|v| v.as_str()).map(str::to_string),
            title,
            description,
            author: hit.get("author").and_then(|v| v.as_str()).map(str::to_string),
            icon_url: hit.get("icon_url").and_then(|v| v.as_str()).map(str::to_string),
            downloads: hit.get("downloads").and_then(|v| v.as_u64()).unwrap_or(0),
            follows: hit.get("follows").and_then(|v| v.as_u64()).unwrap_or(0),
            categories,
            project_type,
            date_updated: hit.get("date_modified").and_then(|v| v.as_str()).map(str::to_string),
        });
    }
    let total = value.get("total_hits").and_then(|v| v.as_u64()).unwrap_or(items.len() as u64);
    Ok((items, total))
}

pub fn parse_project(value: &Value) -> Result<CatalogProjectDetails, AppError> {
    let id = value
        .get("id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| AppError::coded("CATALOG_INVALID_RESPONSE", "Modrinth: проект без id."))?;
    let mut categories = Vec::new();
    if let Some(arr) = value.get("categories").and_then(|v| v.as_array()) {
        for item in arr {
            if let Some(text) = item.as_str() {
                categories.push(text.to_string());
            }
        }
    }
    let summary = CatalogProjectSummary {
        source: CatalogSource::Modrinth,
        id: id.to_string(),
        slug: value.get("slug").and_then(|v| v.as_str()).map(str::to_string),
        title: value
            .get("title")
            .and_then(|v| v.as_str())
            .unwrap_or("Без названия")
            .to_string(),
        description: value
            .get("description")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string(),
        author: value.get("author").and_then(|v| v.as_str()).map(str::to_string),
        icon_url: value.get("icon_url").and_then(|v| v.as_str()).map(str::to_string),
        downloads: value.get("downloads").and_then(|v| v.as_u64()).unwrap_or(0),
        follows: value.get("followers").and_then(|v| v.as_u64()).unwrap_or(0),
        categories,
        project_type: parse_content_type(
            value.get("project_type").and_then(|v| v.as_str()).unwrap_or("mod"),
            ContentType::Mod,
        ),
        date_updated: value
            .get("updated")
            .or_else(|| value.get("date_modified"))
            .and_then(|v| v.as_str())
            .map(str::to_string),
    };
    Ok(CatalogProjectDetails {
        summary,
        body: value.get("body").and_then(|v| v.as_str()).map(str::to_string),
        source_url: value.get("source_url").and_then(|v| v.as_str()).map(str::to_string),
    })
}

pub fn parse_version(value: &Value) -> Result<CatalogVersion, AppError> {
    let id = value
        .get("id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| AppError::coded("CATALOG_INVALID_RESPONSE", "Modrinth: версия без id."))?;
    let project_id = value
        .get("project_id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| AppError::coded("CATALOG_INVALID_RESPONSE", "Modrinth: версия без project_id."))?;
    let files = value
        .get("files")
        .and_then(|v| v.as_array())
        .filter(|arr| !arr.is_empty())
        .ok_or_else(|| AppError::coded("CATALOG_INVALID_RESPONSE", "Modrinth: версия без файлов."))?;
    let file_value = files
        .iter()
        .find(|file| file.get("primary").and_then(|v| v.as_bool()).unwrap_or(false))
        .or_else(|| files.first())
        .ok_or_else(|| AppError::coded("CATALOG_INVALID_RESPONSE", "Modrinth: версия без файлов."))?;
    let url = file_value
        .get("url")
        .and_then(|v| v.as_str())
        .ok_or_else(|| AppError::coded("CATALOG_INVALID_RESPONSE", "Modrinth: файл без URL."))?
        .to_string();
    let filename = file_value
        .get("filename")
        .and_then(|v| v.as_str())
        .unwrap_or("download.bin")
        .to_string();
    let hashes = file_value.get("hashes");
    let sha1 = hashes
        .and_then(|h| h.get("sha1"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_ascii_lowercase());
    let sha512 = hashes
        .and_then(|h| h.get("sha512"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_ascii_lowercase());
    let mut dependencies = Vec::new();
    if let Some(arr) = value.get("dependencies").and_then(|v| v.as_array()) {
        for dep in arr {
            let dependency_type = dep
                .get("dependency_type")
                .and_then(|v| v.as_str())
                .unwrap_or("optional")
                .to_string();
            dependencies.push(CatalogDependency {
                project_id: dep.get("project_id").and_then(|v| v.as_str()).map(str::to_string),
                version_id: dep.get("version_id").and_then(|v| v.as_str()).map(str::to_string),
                dependency_type,
            });
        }
    }
    let version_number = value
        .get("version_number")
        .and_then(|v| v.as_str())
        .unwrap_or(id)
        .to_string();
    let name = value
        .get("name")
        .and_then(|v| v.as_str())
        .map(str::to_string)
        .unwrap_or_else(|| version_number.clone());
    Ok(CatalogVersion {
        source: CatalogSource::Modrinth,
        project_id: project_id.to_string(),
        id: id.to_string(),
        name,
        version_number,
        version_type: value
            .get("version_type")
            .and_then(|v| v.as_str())
            .unwrap_or("release")
            .to_string(),
        game_versions: string_array(value.get("game_versions")),
        loaders: string_array(value.get("loaders")),
        date_published: value
            .get("date_published")
            .and_then(|v| v.as_str())
            .map(str::to_string),
        downloads: value.get("downloads").and_then(|v| v.as_u64()).unwrap_or(0),
        file: CatalogVersionFile {
            url,
            filename,
            sha1,
            sha512,
            size: file_value.get("size").and_then(|v| v.as_u64()),
        },
        dependencies,
    })
}

fn string_array(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

pub async fn search_projects(
    http: &reqwest::Client,
    content_type: ContentType,
    query: &str,
    mc_version: Option<&str>,
    loader: Option<LoaderKind>,
    offset: u32,
    limit: u32,
) -> Result<(Vec<CatalogProjectSummary>, u64), AppError> {
    let mut facet_groups: Vec<Vec<String>> = vec![vec![format!("project_type:{}", content_type.as_str())]];
    if let Some(version) = mc_version {
        facet_groups.push(vec![format!("versions:{version}")]);
    }
    if matches!(content_type, ContentType::Mod | ContentType::Modpack) {
        if let Some(slug) = loader.and_then(loader_slug) {
            facet_groups.push(vec![format!("categories:{slug}")]);
        }
    }
    let facets = serde_json::to_string(&facet_groups).unwrap_or_else(|_| "[]".to_string());
    let mut url = url::Url::parse(&format!("{MODRINTH_API}/search"))
        .map_err(|err| AppError::internal(format!("Некорректный URL Modrinth: {err}")))?;
    {
        let mut pairs = url.query_pairs_mut();
        pairs.append_pair("query", query);
        pairs.append_pair("facets", &facets);
        pairs.append_pair("offset", &offset.to_string());
        pairs.append_pair("limit", &limit.clamp(1, 50).to_string());
        pairs.append_pair("index", if query.trim().is_empty() { "downloads" } else { "relevance" });
    }
    let value = get_json(url.as_str(), http, "поиск проектов").await?;
    parse_search_response(&value, content_type)
}

pub async fn get_project(http: &reqwest::Client, project_id: &str) -> Result<CatalogProjectDetails, AppError> {
    let url = format!("{MODRINTH_API}/project/{}", urlencoding(project_id));
    let value = get_json(&url, http, "получение проекта").await?;
    parse_project(&value)
}

fn urlencoding(value: &str) -> String {
    url::form_urlencoded::byte_serialize(value.as_bytes()).collect()
}

pub fn version_is_compatible(version: &CatalogVersion, mc_version: Option<&str>, loader: Option<LoaderKind>) -> bool {
    if let Some(mc) = mc_version {
        if !version.game_versions.is_empty() && !version.game_versions.iter().any(|item| item == mc) {
            return false;
        }
    }
    if let Some(slug) = loader.and_then(loader_slug) {
        if !version.loaders.is_empty() && !version.loaders.iter().any(|item| item.eq_ignore_ascii_case(slug)) {
            return false;
        }
    }
    true
}

/// Предпочитает release, затем beta/alpha; внутри канала — более новые по дате публикации.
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

pub async fn list_versions(
    http: &reqwest::Client,
    project_id: &str,
    mc_version: Option<&str>,
    loader: Option<LoaderKind>,
) -> Result<Vec<CatalogVersion>, AppError> {
    let url = format!("{MODRINTH_API}/project/{}/version", urlencoding(project_id));
    let value = get_json(&url, http, "список версий проекта").await?;
    let array = value
        .as_array()
        .ok_or_else(|| AppError::coded("CATALOG_INVALID_RESPONSE", "Modrinth: список версий не является массивом."))?;
    let mut versions = Vec::new();
    for item in array {
        if let Ok(version) = parse_version(item) {
            if version_is_compatible(&version, mc_version, loader) {
                versions.push(version);
            }
        }
    }
    sort_versions_preferred(&mut versions);
    Ok(versions)
}

pub async fn get_version(http: &reqwest::Client, version_id: &str) -> Result<CatalogVersion, AppError> {
    let url = format!("{MODRINTH_API}/version/{}", urlencoding(version_id));
    let value = get_json(&url, http, "получение версии").await?;
    parse_version(&value)
}

fn parse_hash_map(value: &Value) -> Result<HashMap<String, CatalogVersion>, AppError> {
    let object = value
        .as_object()
        .ok_or_else(|| AppError::coded("CATALOG_INVALID_RESPONSE", "Modrinth: ожидался объект соответствия хешей."))?;
    let mut map = HashMap::new();
    for (hash, version_value) in object {
        if let Ok(version) = parse_version(version_value) {
            map.insert(hash.trim().to_ascii_lowercase(), version);
        }
    }
    Ok(map)
}

pub async fn version_files_current(
    http: &reqwest::Client,
    hashes: &[String],
) -> Result<HashMap<String, CatalogVersion>, AppError> {
    if hashes.is_empty() {
        return Ok(HashMap::new());
    }
    let response = http
        .post(format!("{MODRINTH_API}/version_files"))
        .timeout(Duration::from_secs(25))
        .json(&serde_json::json!({ "hashes": hashes, "algorithm": "sha1" }))
        .send()
        .await
        .map_err(|err| api_client_error("определение версий по хешам", err))?;
    let status = response.status();
    let body = response.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(AppError::coded_details(
            "NETWORK_ERROR",
            "Modrinth Version Hashes API вернул ошибку при определении версий.",
            format!("HTTP {}", status.as_u16()),
        ));
    }
    let value: Value = serde_json::from_str(&body).map_err(|err| {
        AppError::coded_details("CATALOG_INVALID_RESPONSE", "Некорректный ответ Version Hashes API.", err.to_string())
    })?;
    parse_hash_map(&value)
}

pub async fn version_files_update(
    http: &reqwest::Client,
    hashes: &[String],
    loaders: &[String],
    game_versions: &[String],
) -> Result<HashMap<String, CatalogVersion>, AppError> {
    if hashes.is_empty() {
        return Ok(HashMap::new());
    }
    let mut body = serde_json::json!({
        "hashes": hashes,
        "algorithm": "sha1",
    });
    if !loaders.is_empty() {
        body["loaders"] = serde_json::json!(loaders);
    }
    if !game_versions.is_empty() {
        body["game_versions"] = serde_json::json!(game_versions);
    }
    let response = http
        .post(format!("{MODRINTH_API}/version_files/update"))
        .timeout(Duration::from_secs(25))
        .json(&body)
        .send()
        .await
        .map_err(|err| api_client_error("поиск обновлений по хешам", err))?;
    let status = response.status();
    let text = response.text().await.unwrap_or_default();
    if !status.is_success() {
        return Err(AppError::coded_details(
            "NETWORK_ERROR",
            "Modrinth Version Hashes API вернул ошибку при поиске обновлений.",
            format!("HTTP {}", status.as_u16()),
        ));
    }
    let value: Value = serde_json::from_str(&text).map_err(|err| {
        AppError::coded_details("CATALOG_INVALID_RESPONSE", "Некорректный ответ Version Hashes API.", err.to_string())
    })?;
    parse_hash_map(&value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_search_and_project_fixtures() {
        let search = serde_json::json!({
            "hits": [{
                "project_id": "AANobbMI",
                "slug": "sodium",
                "title": "Sodium",
                "description": "Rendering engine",
                "author": "jellysquid3",
                "icon_url": "https://cdn.modrinth.com/data/AANobbMI/icon.png",
                "downloads": 1000,
                "follows": 50,
                "categories": ["fabric", "optimization"],
                "project_type": "mod",
                "date_modified": "2024-01-01T00:00:00Z"
            }],
            "total_hits": 1
        });
        let (items, total) = parse_search_response(&search, ContentType::Mod).expect("search");
        assert_eq!(total, 1);
        assert_eq!(items[0].id, "AANobbMI");
        assert_eq!(items[0].project_type, ContentType::Mod);
        assert_eq!(items[0].downloads, 1000);

        let project = parse_project(&serde_json::json!({
            "id": "AANobbMI",
            "slug": "sodium",
            "title": "Sodium",
            "description": "Rendering engine",
            "body": "Long description",
            "project_type": "mod",
            "downloads": 1000,
            "followers": 50,
            "categories": ["fabric"],
            "updated": "2024-01-01T00:00:00Z",
            "source_url": "https://github.com/CaffeineMC/sodium"
        }))
        .expect("project");
        assert_eq!(project.summary.title, "Sodium");
        assert_eq!(project.body.as_deref(), Some("Long description"));
        assert_eq!(project.summary.follows, 50);
    }

    #[test]
    fn parses_version_fixture_with_dependencies() {
        let version = parse_version(&serde_json::json!({
            "id": "ver-1",
            "project_id": "proj-1",
            "name": "Sodium 0.5.11",
            "version_number": "mc1.21.1-0.5.11",
            "version_type": "release",
            "game_versions": ["1.21.1", "1.21"],
            "loaders": ["fabric"],
            "date_published": "2024-06-01T00:00:00Z",
            "downloads": 250,
            "files": [
                {"url": "https://cdn.modrinth.com/a.jar", "filename": "a.jar", "primary": false, "size": 10, "hashes": {"sha1": "AA", "sha512": "BB"}},
                {"url": "https://cdn.modrinth.com/sodium.jar", "filename": "sodium.jar", "primary": true, "size": 20, "hashes": {"sha1": "CC", "sha512": "DD"}}
            ],
            "dependencies": [
                {"project_id": "p2", "version_id": null, "dependency_type": "required"},
                {"project_id": null, "version_id": "v3", "dependency_type": "optional"}
            ]
        }))
        .expect("version");
        assert_eq!(version.file.filename, "sodium.jar");
        assert_eq!(version.file.sha1.as_deref(), Some("cc"));
        assert_eq!(version.dependencies.len(), 2);
        assert_eq!(version.dependencies[0].dependency_type, "required");
        assert!(version_is_compatible(&version, Some("1.21.1"), Some(LoaderKind::Fabric)));
        assert!(!version_is_compatible(&version, Some("1.20.1"), Some(LoaderKind::Fabric)));
        assert!(!version_is_compatible(&version, Some("1.21.1"), Some(LoaderKind::Forge)));
    }

    #[test]
    fn sorts_release_versions_before_beta() {
        let mut versions = vec![
            CatalogVersion {
                source: CatalogSource::Modrinth,
                project_id: "p".into(),
                id: "beta".into(),
                name: "beta".into(),
                version_number: "2.0".into(),
                version_type: "beta".into(),
                game_versions: vec![],
                loaders: vec![],
                date_published: Some("2025-01-01T00:00:00Z".into()),
                downloads: 0,
                file: CatalogVersionFile { url: "https://x".into(), filename: "b.jar".into(), sha1: None, sha512: None, size: None },
                dependencies: vec![],
            },
            CatalogVersion {
                source: CatalogSource::Modrinth,
                project_id: "p".into(),
                id: "release".into(),
                name: "release".into(),
                version_number: "1.0".into(),
                version_type: "release".into(),
                game_versions: vec![],
                loaders: vec![],
                date_published: Some("2024-01-01T00:00:00Z".into()),
                downloads: 0,
                file: CatalogVersionFile { url: "https://x".into(), filename: "r.jar".into(), sha1: None, sha512: None, size: None },
                dependencies: vec![],
            },
        ];
        sort_versions_preferred(&mut versions);
        assert_eq!(versions[0].id, "release");
    }
}
