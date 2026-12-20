use super::*;
use crate::p2p::host::{start_local_server, P2pLoaderInfo, P2pProfile, P2pManifest, MANAGED_DIRS};
use crate::test_support::TestEnv;

fn sha1_hex(bytes: &[u8]) -> String {
    use sha1::Digest;
    let mut hasher = sha1::Sha1::new();
    hasher.update(bytes);
    let digest: [u8; 20] = hasher.finalize().into();
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

fn manifest_with(files: Vec<P2pFileEntry>, mc: &str) -> P2pManifest {
    P2pManifest {
        schema_version: 1,
        created_at: now_rfc3339(),
        profile: P2pProfile {
            name: "Sync Pack".into(),
            minecraft_version: mc.into(),
            loader: P2pLoaderInfo {
                kind: LoaderKind::Vanilla,
                version: None,
            },
            suggested_java_major: 21,
        },
        directories: MANAGED_DIRS.iter().map(|dir| dir.to_string()).collect(),
        files,
    }
}

#[test]
fn computes_diff_with_missing_changed_extra_and_symlink() {
    let manifest = manifest_with(
        vec![
            P2pFileEntry { path: "mods/same.jar".into(), size: 3, sha1: "a".repeat(40) },
            P2pFileEntry { path: "mods/changed.jar".into(), size: 4, sha1: "b".repeat(40) },
            P2pFileEntry { path: "config/missing.toml".into(), size: 5, sha1: "c".repeat(40) },
        ],
        "1.21.1",
    );
    let mut local = HashMap::new();
    local.insert("mods/same.jar".into(), LocalEntry::File { size: 3, sha1: "a".repeat(40) });
    local.insert("mods/changed.jar".into(), LocalEntry::File { size: 5, sha1: "d".repeat(40) });
    local.insert("mods/extra.jar.disabled".into(), LocalEntry::File { size: 1, sha1: "e".repeat(40) });
    local.insert("config/link".into(), LocalEntry::Symlink);
    let diff = compute_diff(&manifest, &local);
    assert_eq!(diff.skipped, 1);
    assert_eq!(diff.missing.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), vec!["config/missing.toml"]);
    assert_eq!(diff.changed.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), vec!["mods/changed.jar"]);
    assert_eq!(diff.extra, vec!["config/link".to_string(), "mods/extra.jar.disabled".to_string()]);
}

async fn create_vanilla_instance(env: &TestEnv, name: &str, mc: &str) -> String {
    instances::create_instance(
        &env.state,
        CreateInstanceInput {
            name: name.into(),
            minecraft_version: mc.into(),
            loader_kind: None,
            loader_version: None,
            task_id: None,
        },
    )
    .await
    .expect("instance")
    .instance
    .id
}

#[tokio::test]
async fn joins_new_instance_and_syncs_existing_with_backup_and_rollback() {
    let env = TestEnv::new();
    let host_root = std::env::temp_dir().join(format!("frostborn-host-{}", Uuid::new_v4()));
    let host_game = host_root.join(".minecraft");
    fs::create_dir_all(host_game.join("mods")).unwrap();
    fs::create_dir_all(host_game.join("config")).unwrap();
    let mod_bytes = b"mod-data-v1";
    let cfg_bytes = b"cfg=1\n";
    fs::write(host_game.join("mods/a.jar"), mod_bytes).unwrap();
    fs::write(host_game.join("config/app.toml"), cfg_bytes).unwrap();

    let manifest = manifest_with(
        vec![
            P2pFileEntry { path: "mods/a.jar".into(), size: mod_bytes.len() as u64, sha1: sha1_hex(mod_bytes) },
            P2pFileEntry { path: "config/app.toml".into(), size: cfg_bytes.len() as u64, sha1: sha1_hex(cfg_bytes) },
        ],
        "1.21.1",
    );
    let mut file_map = HashMap::new();
    file_map.insert("mods/a.jar".to_string(), host_game.join("mods/a.jar"));
    file_map.insert("config/app.toml".to_string(), host_game.join("config/app.toml"));
    let token = "abcdef0123456789abcdef0123456789".to_string();
    let server = start_local_server(&manifest, token.clone(), file_map).await.expect("server");
    let code = code::encode_share_code(&format!("http://127.0.0.1:{}/s/{token}/", server.port)).expect("code");

    // Preview без целевой сборки → новая сборка, все файлы к загрузке.
    let preview = p2p_preview_join(&env.state, code.clone(), None).await.expect("preview");
    assert!(preview.will_create_new);
    assert_eq!(preview.files_total, 2);
    assert_eq!(preview.download_files, 2);
    assert_eq!(preview.download_bytes, (mod_bytes.len() + cfg_bytes.len()) as u64);
    assert_eq!(preview.extra.len(), 0);

    // Join без цели создаёт новую сборку и скачивает файлы.
    let created = p2p_join(&env.state, code.clone(), None, None).await.expect("join new");
    assert!(created.created_new);
    assert_eq!(created.downloaded, 2);
    assert_eq!(created.instance_name, "Sync Pack");
    let target_game = game_dir_for_instance(&env.state.paths, &created.instance_id).unwrap();
    assert_eq!(fs::read(target_game.join("mods/a.jar")).unwrap(), mod_bytes);
    assert_eq!(fs::read(target_game.join("config/app.toml")).unwrap(), cfg_bytes);
    let stored: Instance = storage::read_json(
        &env.state.paths.instance_dir(&created.instance_id).unwrap().join("instance.json"),
    )
    .unwrap();
    assert_eq!(stored.source.kind, SourceKind::P2p);
    let staging_parent = target_game.join(".frostborn");
    if staging_parent.exists() {
        for entry in fs::read_dir(&staging_parent).unwrap().flatten() {
            assert!(!entry.file_name().to_string_lossy().starts_with("p2p-staging-"));
        }
    }

    // Подготовим мир для проверки авто-бэкапа before_sync.
    fs::create_dir_all(target_game.join("saves/World")).unwrap();
    fs::write(target_game.join("saves/World/level.dat"), b"world-data").unwrap();
    server.stop().await;

    // Второй манифест: mods/a.jar остаётся, config/app.toml лишний, config/new.toml новый.
    let new_cfg = b"new=2\n";
    fs::create_dir_all(host_game.join("config")).unwrap();
    fs::write(host_game.join("config/new.toml"), new_cfg).unwrap();
    let manifest2 = manifest_with(
        vec![
            P2pFileEntry { path: "mods/a.jar".into(), size: mod_bytes.len() as u64, sha1: sha1_hex(mod_bytes) },
            P2pFileEntry { path: "config/new.toml".into(), size: new_cfg.len() as u64, sha1: sha1_hex(new_cfg) },
        ],
        "1.21.1",
    );
    let mut file_map2 = HashMap::new();
    file_map2.insert("mods/a.jar".to_string(), host_game.join("mods/a.jar"));
    file_map2.insert("config/new.toml".to_string(), host_game.join("config/new.toml"));
    let token2 = "1234567890abcdef1234567890abcdef".to_string();
    let server2 = start_local_server(&manifest2, token2.clone(), file_map2).await.expect("server2");
    let code2 = code::encode_share_code(&format!("http://127.0.0.1:{}/s/{token2}/", server2.port)).expect("code2");

    let preview2 = p2p_preview_join(&env.state, code2.clone(), Some(created.instance_id.clone()))
        .await
        .expect("preview existing");
    assert!(!preview2.will_create_new);
    assert_eq!(preview2.skipped_files, 1);
    assert_eq!(preview2.missing.len(), 1);
    assert_eq!(preview2.extra, vec!["config/app.toml".to_string()]);

    let joined2 = p2p_join(&env.state, code2.clone(), Some(created.instance_id.clone()), None)
        .await
        .expect("join existing");
    assert!(!joined2.created_new);
    assert_eq!(joined2.downloaded, 1);
    assert_eq!(joined2.removed, 1);
    assert_eq!(joined2.skipped, 1);
    assert_eq!(fs::read(target_game.join("config/new.toml")).unwrap(), new_cfg);
    assert!(!target_game.join("config/app.toml").exists());
    let backups_dir = env.state.paths.backups_dir_for(&created.instance_id).unwrap();
    let backup_json_count = fs::read_dir(&backups_dir)
        .map(|entries| entries.flatten().filter(|e| e.path().extension().and_then(|x| x.to_str()) == Some("json")).count())
        .unwrap_or(0);
    assert!(backup_json_count >= 1, "before_sync backup not created");
    server2.stop().await;

    // Несовместимая цель → INVALID_INPUT.
    let other_id = create_vanilla_instance(&env, "Old Pack", "1.20.1").await;
    let server3 = start_local_server(&manifest2, token2.clone(), {
        let mut map = HashMap::new();
        map.insert("mods/a.jar".to_string(), host_game.join("mods/a.jar"));
        map.insert("config/new.toml".to_string(), host_game.join("config/new.toml"));
        map
    })
    .await
    .expect("server3");
    let code3 = code::encode_share_code(&format!("http://127.0.0.1:{}/s/{token2}/", server3.port)).expect("code3");
    let incompatible = p2p_join(&env.state, code3.clone(), Some(other_id), None)
        .await
        .expect_err("incompatible");
    assert_eq!(incompatible.code(), "INVALID_INPUT");

    // Ошибка хеша: целевые файлы не меняются, staging очищается.
    let bad_bytes = b"corrupted-content";
    let bad_path = host_game.join("mods/bad.jar");
    fs::write(&bad_path, bad_bytes).unwrap();
    let manifest_bad = manifest_with(
        vec![
            P2pFileEntry { path: "mods/a.jar".into(), size: mod_bytes.len() as u64, sha1: sha1_hex(mod_bytes) },
            P2pFileEntry { path: "mods/bad.jar".into(), size: bad_bytes.len() as u64, sha1: "0".repeat(40) },
        ],
        "1.21.1",
    );
    let mut file_map_bad = HashMap::new();
    file_map_bad.insert("mods/a.jar".to_string(), host_game.join("mods/a.jar"));
    file_map_bad.insert("mods/bad.jar".to_string(), bad_path);
    let token_bad = "fedcba9876543210fedcba9876543210".to_string();
    let server_bad = start_local_server(&manifest_bad, token_bad.clone(), file_map_bad)
        .await
        .expect("server bad");
    let code_bad = code::encode_share_code(&format!("http://127.0.0.1:{}/s/{token_bad}/", server_bad.port))
        .expect("code bad");
    let before_files: Vec<String> = fs::read_dir(target_game.join("config"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    let err = p2p_join(&env.state, code_bad, Some(created.instance_id.clone()), None)
        .await
        .expect_err("hash mismatch");
    assert_eq!(err.code(), "P2P_SYNC_FAILED");
    assert!(!target_game.join("mods/bad.jar").exists());
    let after_files: Vec<String> = fs::read_dir(target_game.join("config"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(before_files, after_files);
    if staging_parent.exists() {
        for entry in fs::read_dir(&staging_parent).unwrap().flatten() {
            assert!(!entry.file_name().to_string_lossy().starts_with("p2p-staging-"));
        }
    }
    server3.stop().await;
    server_bad.stop().await;
    let _ = fs::remove_dir_all(host_root);
}
