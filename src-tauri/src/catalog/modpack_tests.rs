use super::*;
use crate::test_support::TestEnv;
use std::io::Write;
use uuid::Uuid;

fn write_zip(path: &Path, entries: &[(&str, &[u8])]) {
    let file = File::create(path).expect("create zip");
    let mut writer = zip::ZipWriter::new(file);
    let options = zip::write::SimpleFileOptions::default();
    for (name, data) in entries {
        writer.start_file(*name, options).expect("start file");
        writer.write_all(data).expect("write");
    }
    writer.finish().expect("finish zip");
}

fn temp_root(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("frostborn-modpack-{name}-{}", Uuid::new_v4()));
    fs::create_dir_all(&root).expect("mkdir");
    root
}

fn sha1_hex(bytes: &[u8]) -> String {
    use sha1::Digest;
    let mut hasher = sha1::Sha1::new();
    hasher.update(bytes);
    let digest: [u8; 20] = hasher.finalize().into();
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn parses_mrpack_plan_and_overrides_priority() {
    let root = temp_root("mrpack");
    let path = root.join("pack.mrpack");
    let payload = b"mod-bytes";
    let index = serde_json::json!({
        "formatVersion": 1,
        "game": "minecraft",
        "name": "Fancy Pack",
        "versionId": "1.2.3",
        "dependencies": {"minecraft": "1.21.1", "fabric-loader": "0.16.5"},
        "files": [
            {
                "path": "mods/a.jar",
                "hashes": {"sha1": sha1_hex(payload)},
                "downloads": ["https://cdn.example/a.jar"],
                "fileSize": payload.len(),
                "env": {"client": "required"}
            },
            {
                "path": "mods/server-only.jar",
                "hashes": {"sha1": sha1_hex(b"server")},
                "downloads": ["https://cdn.example/server.jar"],
                "env": {"client": "unsupported"}
            }
        ]
    });
    write_zip(
        &path,
        &[
            ("modrinth.index.json", index.to_string().as_bytes()),
            ("overrides/config/a.toml", b"old"),
            ("client-overrides/config/a.toml", b"new"),
            ("overrides/config/b.toml", b"b"),
            ("server-overrides/ignored.txt", b"ignored"),
        ],
    );
    let plan = build_pack_plan(&path).expect("plan");
    assert_eq!(plan.format, ModpackFormat::Mrpack);
    assert_eq!(plan.name, "Fancy Pack");
    assert_eq!(plan.version_id.as_deref(), Some("1.2.3"));
    assert_eq!(plan.mc_version, "1.21.1");
    assert_eq!(plan.loader_kind, LoaderKind::Fabric);
    assert_eq!(plan.loader_version.as_deref(), Some("0.16.5"));
    assert_eq!(plan.files.len(), 1);
    assert_eq!(plan.files[0].dest_rel, PathBuf::from("mods/a.jar"));
    assert_eq!(plan.files[0].sha1.as_deref(), Some(sha1_hex(payload).as_str()));
    assert_eq!(plan.files[0].size, Some(payload.len() as u64));

    let game = root.join("game");
    fs::create_dir_all(&game).unwrap();
    let extracted = extract_overrides_sync(&path, &game, &plan.overrides, &tokio_util::sync::CancellationToken::new()).expect("extract");
    assert_eq!(extracted, 2);
    assert_eq!(fs::read(game.join("config/a.toml")).unwrap(), b"new");
    assert_eq!(fs::read(game.join("config/b.toml")).unwrap(), b"b");
    assert!(!game.join("ignored.txt").exists());
    assert!(!game.join("server-overrides/ignored.txt").exists());
    let _ = fs::remove_dir_all(root);
}

#[test]
fn rejects_hostile_mrpack_archives() {
    let root = temp_root("hostile");
    let bad_path = root.join("bad.mrpack");
    let index = serde_json::json!({
        "formatVersion": 1,
        "game": "minecraft",
        "dependencies": {"minecraft": "1.21.1"},
        "files": [{
            "path": "../evil.jar",
            "hashes": {"sha1": sha1_hex(b"evil")},
            "downloads": ["https://cdn.example/evil.jar"]
        }]
    });
    write_zip(&bad_path, &[("modrinth.index.json", index.to_string().as_bytes())]);
    assert_eq!(build_pack_plan(&bad_path).unwrap_err().code(), "MODPACK_INVALID");

    let service_path = root.join("service.mrpack");
    let index = serde_json::json!({
        "formatVersion": 1,
        "dependencies": {"minecraft": "1.21.1"},
        "files": [{
            "path": "versions/1.21.1/1.21.1.jar",
            "hashes": {"sha1": sha1_hex(b"evil")},
            "downloads": ["https://cdn.example/evil.jar"]
        }]
    });
    write_zip(&service_path, &[("modrinth.index.json", index.to_string().as_bytes())]);
    assert_eq!(build_pack_plan(&service_path).unwrap_err().code(), "MODPACK_INVALID");

    let symlink_path = root.join("symlink.mrpack");
    let index = serde_json::json!({
        "formatVersion": 1,
        "dependencies": {"minecraft": "1.21.1"},
        "files": []
    });
    {
        let file = File::create(&symlink_path).unwrap();
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        writer.start_file("modrinth.index.json", options).unwrap();
        writer.write_all(index.to_string().as_bytes()).unwrap();
        writer
            .add_symlink("overrides/link", "/etc/passwd", options)
            .unwrap();
        writer.finish().unwrap();
    }
    assert_eq!(build_pack_plan(&symlink_path).unwrap_err().code(), "MODPACK_INVALID");

    let no_manifest = root.join("plain.zip");
    write_zip(&no_manifest, &[("readme.txt", b"hi")]);
    assert_eq!(build_pack_plan(&no_manifest).unwrap_err().code(), "MODPACK_INVALID");
    let _ = fs::remove_dir_all(root);
}

#[test]
fn parses_curseforge_manifest_plan() {
    let root = temp_root("cfmanifest");
    let path = root.join("cf.zip");
    let manifest = serde_json::json!({
        "manifestType": "minecraftModpack",
        "name": "CF Pack",
        "version": "2.0",
        "minecraft": {"version": "1.20.1", "modLoaders": [{"id": "forge-47.2.0", "primary": true}]},
        "files": [
            {"projectID": 111, "fileID": 222, "required": true},
            {"projectID": 333, "fileID": 444, "required": false}
        ],
        "overrides": "overrides"
    });
    write_zip(
        &path,
        &[
            ("manifest.json", manifest.to_string().as_bytes()),
            ("overrides/options.txt", b"lang:ru_ru"),
        ],
    );
    let plan = build_pack_plan(&path).expect("plan");
    assert_eq!(plan.format, ModpackFormat::Curseforge);
    assert_eq!(plan.name, "CF Pack");
    assert_eq!(plan.version_id.as_deref(), Some("2.0"));
    assert_eq!(plan.mc_version, "1.20.1");
    assert_eq!(plan.loader_kind, LoaderKind::Forge);
    assert_eq!(plan.loader_version.as_deref(), Some("47.2.0"));
    assert_eq!(plan.cf_required_files, vec![(111, 222)]);
    assert_eq!(plan.overrides.len(), 1);
    let game = root.join("game");
    fs::create_dir_all(&game).unwrap();
    extract_overrides_sync(&path, &game, &plan.overrides, &tokio_util::sync::CancellationToken::new()).expect("extract");
    assert_eq!(fs::read(game.join("options.txt")).unwrap(), b"lang:ru_ru");
    let _ = fs::remove_dir_all(root);
}

#[tokio::test]
async fn imports_mrpack_from_local_http_and_rolls_back_on_hash_error() {
    use axum::routing::get;
    use axum::Router;
    let payload = b"mod-bytes";
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = Router::new().route(
        "/a.jar",
        get(move || async move {
            axum::response::Response::new(axum::body::Body::from(&payload[..]))
        }),
    );
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    let env = TestEnv::new();
    let root = temp_root("e2e");
    let good = root.join("good.mrpack");
    let index = serde_json::json!({
        "formatVersion": 1,
        "game": "minecraft",
        "name": "Test Pack: Friendly",
        "dependencies": {"minecraft": "1.21.1"},
        "files": [{
            "path": "mods/a.jar",
            "hashes": {"sha1": sha1_hex(payload)},
            "downloads": [format!("http://{addr}/a.jar")],
            "fileSize": payload.len()
        }]
    });
    write_zip(
        &good,
        &[
            ("modrinth.index.json", index.to_string().as_bytes()),
            ("overrides/config/settings.toml", b"hello"),
        ],
    );
    let detail = catalog_import_modpack(&env.state, good.to_string_lossy().as_ref(), None, None)
        .await
        .expect("import mrpack");
    assert_eq!(detail.instance.name, "Test Pack Friendly");
    assert_eq!(detail.instance.source.kind, SourceKind::Modpack);
    let game_dir = game_dir_for_instance(&env.state.paths, &detail.instance.id).unwrap();
    assert_eq!(fs::read(game_dir.join("mods/a.jar")).unwrap(), payload);
    assert_eq!(fs::read(game_dir.join("config/settings.toml")).unwrap(), b"hello");
    let staging_root = game_dir.join(".frostborn/staging");
    assert!(!staging_root.exists() || fs::read_dir(&staging_root).unwrap().next().is_none());
    let storage = crate::core::storage::read_json::<Instance>(
        &env.state.paths.instance_dir(&detail.instance.id).unwrap().join("instance.json"),
    )
    .unwrap();
    assert_eq!(storage.source.kind, SourceKind::Modpack);
    assert!(storage.source.details.unwrap()["filesDownloaded"].as_u64() == Some(1));

    // РќРµРІРµСЂРЅС‹Р№ SHA-1 в†’ РѕС€РёР±РєР° Рё РїРѕР»РЅС‹Р№ rollback СЃРѕР·РґР°РЅРЅРѕР№ СЃР±РѕСЂРєРё.
    let bad = root.join("bad.mrpack");
    let index_bad = serde_json::json!({
        "formatVersion": 1,
        "dependencies": {"minecraft": "1.21.1"},
        "files": [{
            "path": "mods/a.jar",
            "hashes": {"sha1": "0".repeat(40)},
            "downloads": [format!("http://{addr}/a.jar")]
        }]
    });
    write_zip(&bad, &[("modrinth.index.json", index_bad.to_string().as_bytes())]);
    let before = instances::list_instances(&env.state).await.unwrap().instances.len();
    let err = catalog_import_modpack(&env.state, bad.to_string_lossy().as_ref(), None, None)
        .await
        .expect_err("hash mismatch");
    assert_eq!(err.code(), "HASH_MISMATCH");
    let after = instances::list_instances(&env.state).await.unwrap().instances.len();
    assert_eq!(after, before);

    // CurseForge .zip Р±РµР· РєР»СЋС‡Р°: РјСЏРіРєР°СЏ РѕС€РёР±РєР° Рё СЃР±РѕСЂРєР° РЅРµ СЃРѕР·РґР°С‘С‚СЃСЏ.
    // В тестовой сборке ключ может быть вшит из .env — отключаем встроенный ключ явно.
    env.state.config.write().await.curseforge_use_builtin_key = false;
    let cf = root.join("cf.zip");
    let manifest = serde_json::json!({
        "manifestType": "minecraftModpack",
        "name": "CF Pack",
        "minecraft": {"version": "1.20.1", "modLoaders": [{"id": "fabric-0.15.0", "primary": true}]},
        "files": [{"projectID": 1, "fileID": 2, "required": true}],
        "overrides": "overrides"
    });
    write_zip(&cf, &[("manifest.json", manifest.to_string().as_bytes())]);
    let cf_err = catalog_import_modpack(&env.state, cf.to_string_lossy().as_ref(), None, None)
        .await
        .expect_err("cf missing key");
    assert_eq!(cf_err.code(), "CURSEFORGE_KEY_MISSING");
    assert_eq!(instances::list_instances(&env.state).await.unwrap().instances.len(), after);
    let _ = fs::remove_dir_all(root);
}

#[tokio::test]
async fn downloads_catalog_modpack_version_verifies_hash_and_cleans_temp() {
    use axum::routing::get;
    use axum::Router;
    let root = temp_root("catalog");
    let pack_path = root.join("source.mrpack");
    let index = serde_json::json!({
        "formatVersion": 1,
        "game": "minecraft",
        "name": "Catalog Pack",
        "dependencies": {"minecraft": "1.21.1"},
        "files": []
    });
    write_zip(
        &pack_path,
        &[
            ("modrinth.index.json", index.to_string().as_bytes()),
            ("overrides/config/options.txt", b"lang:ru_ru"),
        ],
    );
    let archive = fs::read(&pack_path).unwrap();
    let archive_for_route = archive.clone();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let router = Router::new().route(
        "/pack.mrpack",
        get(move || {
            let data = archive_for_route.clone();
            async move {
                axum::response::Response::new(axum::body::Body::from(data))
            }
        }),
    );
    tokio::spawn(async move {
        let _ = axum::serve(listener, router).await;
    });

    let env = TestEnv::new();
    let version = CatalogVersion {
        source: CatalogSource::Modrinth,
        project_id: "catalog-pack".into(),
        id: "ver-1".into(),
        name: "Catalog Pack 1.0".into(),
        version_number: "1.0".into(),
        version_type: "release".into(),
        game_versions: vec!["1.21.1".into()],
        loaders: vec!["fabric".into()],
        date_published: None,
        downloads: 10,
        file: crate::catalog::CatalogVersionFile {
            url: format!("http://{addr}/pack.mrpack"),
            filename: "catalog-pack.mrpack".into(),
            sha1: Some(sha1_hex(&archive)),
            sha512: None,
            size: Some(archive.len() as u64),
        },
        dependencies: Vec::new(),
    };
    let (task_id, reporter) = begin_task(&env.state, None, "modpack", "test").unwrap();
    let detail = install_modpack_version(&env.state, &version, None, &reporter)
        .await
        .expect("install from catalog version");
    env.state.finish_task(&task_id);
    assert_eq!(detail.instance.name, "Catalog Pack");
    assert_eq!(detail.instance.source.kind, SourceKind::Modpack);
    let game_dir = game_dir_for_instance(&env.state.paths, &detail.instance.id).unwrap();
    assert_eq!(fs::read(game_dir.join("config/options.txt")).unwrap(), b"lang:ru_ru");
    let cache_dir = env.state.paths.cache_dir.join("modpacks");
    let leftovers: Vec<_> = fs::read_dir(&cache_dir)
        .map(|entries| entries.flatten().collect())
        .unwrap_or_default();
    assert!(leftovers.is_empty(), "temporary modpack archive must be removed");

    // РќРµРІРµСЂРЅС‹Р№ SHA-1: РѕС€РёР±РєР°, РЅРѕРІР°СЏ СЃР±РѕСЂРєР° РЅРµ СЃРѕР·РґР°С‘С‚СЃСЏ, РІСЂРµРјРµРЅРЅС‹Р№ Р°СЂС…РёРІ СѓРґР°Р»С‘РЅ.
    let mut bad = version.clone();
    bad.file.sha1 = Some("0".repeat(40));
    let before = instances::list_instances(&env.state).await.unwrap().instances.len();
    let (task_id, reporter) = begin_task(&env.state, None, "modpack", "test-bad").unwrap();
    let err = install_modpack_version(&env.state, &bad, None, &reporter)
        .await
        .expect_err("hash mismatch");
    env.state.finish_task(&task_id);
    assert_eq!(err.code(), "HASH_MISMATCH");
    let after = instances::list_instances(&env.state).await.unwrap().instances.len();
    assert_eq!(after, before);
    let leftovers: Vec<_> = fs::read_dir(&cache_dir)
        .map(|entries| entries.flatten().collect())
        .unwrap_or_default();
    assert!(leftovers.is_empty(), "failed download must be removed");
    let _ = fs::remove_dir_all(root);
}
