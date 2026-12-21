mod auth;
mod catalog;
mod core;
mod diagnostics;
mod error;
mod events;
mod java;
mod minecraft;
mod paths;
mod p2p;
mod state;

#[cfg(test)]
mod test_support;

use std::sync::Arc;

use tauri::Manager;

use crate::events::TauriEventSink;
use crate::state::AppState;

/// Файловый лог `<DATA_DIR>/logs/frostborn.log` (секреты и токены не логируются).
fn init_logging(logs_dir: &std::path::Path) {
    use std::fs::OpenOptions;
    let _ = std::fs::create_dir_all(logs_dir);
    let Ok(file) = OpenOptions::new()
        .create(true)
        .append(true)
        .open(logs_dir.join("frostborn.log"))
    else {
        return;
    };
    let _ = tracing_subscriber::fmt()
        .with_writer(std::sync::Mutex::new(file))
        .with_ansi(false)
        .with_target(false)
        .with_max_level(tracing::Level::INFO)
        .try_init();
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_shell::init())
        .setup(|app| {
            let paths = crate::paths::AppPaths::resolve()?;
            init_logging(&paths.logs_dir);
            tracing::info!(version = env!("CARGO_PKG_VERSION"), "Frostborn запущен");
            let state = AppState::new(paths, Arc::new(TauriEventSink::new(app.handle().clone())))?;
            app.manage(state);
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            core::commands::get_app_info,
            core::commands::get_config,
            core::commands::update_config,
            core::commands::list_instances,
            core::commands::get_instance,
            core::commands::create_instance,
            core::commands::update_instance,
            core::commands::delete_instance,
            core::commands::cancel_task,
            core::commands::preview_import,
            core::commands::import_instance,
            core::commands::get_habits,
            core::commands::capture_habits,
            core::commands::clear_habits,
            core::commands::apply_habits,
            core::commands::list_worlds,
            core::commands::list_world_backups,
            core::commands::create_world_backup,
            core::commands::restore_world_backup,
            core::commands::delete_world_backup,
            auth::commands::list_accounts,
            auth::commands::preview_offline_uuid,
            auth::commands::add_offline_account,
            auth::commands::set_active_account,
            auth::commands::remove_account,
            auth::commands::begin_microsoft_login,
            auth::commands::poll_microsoft_login,
            auth::commands::cancel_microsoft_login,
            auth::commands::begin_elyby_login,
            auth::commands::complete_elyby_login,
            auth::commands::cancel_elyby_login,
            auth::commands::refresh_account,
            java::commands::detect_java_runtimes,
            java::commands::get_java_requirement,
            java::commands::install_java_runtime,
            java::commands::ensure_java,
            minecraft::commands::list_minecraft_versions,
            minecraft::commands::list_loader_versions,
            minecraft::commands::install_loader,
            minecraft::commands::ensure_instance_files,
            minecraft::commands::verify_instance_files,
            minecraft::commands::launch_instance,
            minecraft::commands::stop_instance,
            diagnostics::commands::get_console_history,
            diagnostics::commands::analyze_last_crash,
            catalog::commands::catalog_sources_status,
            catalog::commands::catalog_search,
            catalog::commands::catalog_get_project,
            catalog::commands::catalog_list_versions,
            catalog::commands::catalog_get_icon,
            catalog::commands::catalog_install,
            catalog::commands::catalog_import_modpack,
            catalog::commands::catalog_install_modpack,
            catalog::commands::catalog_list_installed,
            catalog::commands::catalog_set_file_enabled,
            catalog::commands::catalog_delete_file,
            catalog::commands::catalog_check_mod_updates,
            catalog::commands::catalog_apply_mod_updates,
            p2p::commands::p2p_start_host,
            p2p::commands::p2p_stop_host,
            p2p::commands::p2p_get_status,
            p2p::commands::p2p_preview_join,
            p2p::commands::p2p_join,
        ])
        .build(tauri::generate_context!())
        .expect("не удалось собрать приложение Frostborn");

    app.run(|app_handle, event| {
        if let tauri::RunEvent::Exit = event {
            if let Some(state) = app_handle.try_state::<AppState>() {
                state.shutdown();
            }
        }
    });
}

#[cfg(test)]
mod shell_scope_tests {
    use regex::Regex;

    fn open_scope_regex() -> Regex {
        let config: serde_json::Value =
            serde_json::from_str(include_str!("../tauri.conf.json")).expect("tauri.conf.json");
        let pattern = config["plugins"]["shell"]["open"]
            .as_str()
            .expect("plugins.shell.open должен быть regex-строкой")
            .to_string();
        Regex::new(&pattern).expect("regex plugins.shell.open компилируется")
    }

    #[test]
    fn shell_open_scope_regex_is_anchored_and_restricted() {
        let regex = open_scope_regex();
        for allowed in [
            "https://modrinth.com",
            "https://modrinth.com/mod/sodium",
            "https://www.curseforge.com/minecraft",
            "https://github.com/cloudflare/cloudflared/releases/latest",
            "https://login.microsoftonline.com/consumers/oauth2/v2.0/devicecode",
            "https://ely.by/",
            "https://www.cloudflare.com/",
            "C:\\Users\\Player\\.frostborn\\instances\\pack",
            "D:/Games/Frostborn",
            "/home/user/.local/share/frostborn",
        ] {
            assert!(regex.is_match(allowed), "должно разрешаться: {allowed}");
        }
        for denied in [
            "https://evil.example/x",
            "https://evil.example/",
            "https://github.com.evil.example/",
            "https://modrinth.com.evil.example/mod",
            "https://microsoft.com@evil.example/",
            "http://modrinth.com/",
            "file:///C:/Windows/System32/calc.exe",
            "javascript:alert(1)",
            "mailto:user@example.com",
            "cmd.exe",
            "relative/path",
            "https://modrinth.com/mod/ok\nhttps://evil.example",
        ] {
            assert!(!regex.is_match(denied), "должно отклоняться: {denied}");
        }
    }
}
