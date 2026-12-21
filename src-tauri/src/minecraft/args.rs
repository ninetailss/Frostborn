use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::OnceLock;

use regex::Regex;

use crate::auth::accounts::LaunchAccount;
use crate::core::config::{JvmPreset, MemoryMode, MemorySettings, WindowSettings};
use crate::core::instances::QuickJoinSettings;
use crate::error::AppError;
use crate::java::parse_release_version;
use crate::minecraft::rules::{current_arch_bits, current_arch_name, mojang_os_name, rules_allow, RuleContext};
use crate::minecraft::version::{ArgumentEntry, ArgumentValue, VersionJson};

pub const G1GC_FLAGS: &[&str] = &[
    "-XX:+UseG1GC",
    "-XX:+ParallelRefProcEnabled",
    "-XX:MaxGCPauseMillis=200",
    "-XX:+UnlockExperimentalVMOptions",
    "-XX:+DisableExplicitGC",
    "-XX:+AlwaysPreTouch",
    "-XX:G1NewSizePercent=30",
    "-XX:G1MaxNewSizePercent=40",
    "-XX:G1HeapRegionSize=8M",
    "-XX:G1ReservePercent=20",
    "-XX:G1HeapWastePercent=5",
    "-XX:G1MixedGCCountTarget=4",
    "-XX:InitiatingHeapOccupancyPercent=15",
    "-XX:G1MixedGCLiveThresholdPercent=90",
    "-XX:G1RSetUpdatingPauseTimePercent=5",
    "-XX:SurvivorRatio=32",
    "-XX:+PerfDisableSharedMem",
    "-XX:MaxTenuringThreshold=1",
];

pub const ZGC_FLAGS: &[&str] = &[
    "-XX:+UseZGC",
    "-XX:+ZGenerational",
    "-XX:+AlwaysPreTouch",
    "-XX:+DisableExplicitGC",
];

#[derive(Debug, Clone)]
pub struct Platform {
    pub os_name: String,
    pub os_version: String,
    pub arch: String,
    pub arch_bits: String,
    pub path_separator: String,
}

impl Platform {
    pub fn current() -> Self {
        Self {
            os_name: mojang_os_name(),
            os_version: sysinfo::System::os_version().unwrap_or_default(),
            arch: current_arch_name(),
            arch_bits: current_arch_bits(),
            path_separator: if cfg!(windows) { ";" } else { ":" }.to_string(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct LaunchArgContext {
    pub game_dir: PathBuf,
    pub assets_root: PathBuf,
    pub libraries_dir: PathBuf,
    pub natives_dir: PathBuf,
    pub launcher_name: String,
    pub launcher_version: String,
    pub classpath: Vec<PathBuf>,
    pub account: LaunchAccount,
    pub version_name: String,
    pub assets_index_name: String,
    pub min_memory_mb: u32,
    pub max_memory_mb: u32,
    pub jvm_preset: JvmPreset,
    pub extra_jvm_args: Vec<String>,
    pub window: WindowSettings,
    pub quick_join: QuickJoinSettings,
    pub mc_version: String,
}

#[derive(Debug, Clone)]
pub struct LaunchPlan {
    pub jvm_args: Vec<String>,
    pub main_class: String,
    pub game_args: Vec<String>,
}

impl LaunchPlan {
    pub fn full_jvm_args(&self) -> Vec<String> {
        let mut args = self.jvm_args.clone();
        args.push(self.main_class.clone());
        args.extend(self.game_args.clone());
        args
    }
}

pub fn version_at_least(mc_version: &str, threshold: (u32, u32, u32)) -> bool {
    match parse_release_version(mc_version) {
        Some(version) => version >= threshold,
        // Снапшоты и нестандартные версии считаем современными.
        None => true,
    }
}

fn path_string(path: &std::path::Path) -> String {
    path.to_string_lossy().into_owned()
}

fn placeholder_regex() -> &'static Regex {
    static PLACEHOLDER_RE: OnceLock<Regex> = OnceLock::new();
    PLACEHOLDER_RE.get_or_init(|| Regex::new(r"\$\{([^}]+)\}").expect("корректный regex плейсхолдеров"))
}

/// Подставляет `${placeholder}` из карты. Неизвестный плейсхолдер — ошибка запуска,
/// а не тихая пустая строка (иначе профиль версии/лоадера молча ломает аргументы JVM).
fn substitute(input: &str, placeholders: &BTreeMap<String, String>) -> Result<String, AppError> {
    let mut missing: Option<String> = None;
    let replaced = placeholder_regex()
        .replace_all(input, |caps: &regex::Captures| match placeholders.get(&caps[1]) {
            Some(value) => value.clone(),
            None => {
                if missing.is_none() {
                    missing = Some(caps[1].to_string());
                }
                String::new()
            }
        })
        .into_owned();
    if let Some(name) = missing {
        return Err(AppError::coded_details(
            "GAME_LAUNCH_FAILED",
            format!("Профиль версии содержит неизвестный плейсхолдер ${{{name}}}."),
            input.to_string(),
        ));
    }
    Ok(replaced)
}

fn value_strings(value: &ArgumentValue) -> Vec<String> {
    match value {
        ArgumentValue::Plain(text) => vec![text.clone()],
        ArgumentValue::Many(items) => items.clone(),
    }
}

fn evaluate_arguments(
    entries: Option<&Vec<ArgumentEntry>>,
    rule_ctx: &RuleContext,
    placeholders: &BTreeMap<String, String>,
) -> Result<Vec<String>, AppError> {
    let mut args = Vec::new();
    let Some(entries) = entries else {
        return Ok(args);
    };
    for entry in entries {
        match entry {
            ArgumentEntry::Plain(text) => args.push(substitute(text, placeholders)?),
            ArgumentEntry::Conditional { rules, value } => {
                if rules_allow(Some(rules), rule_ctx) {
                    for raw in value_strings(value) {
                        args.push(substitute(&raw, placeholders)?);
                    }
                }
            }
        }
    }
    Ok(args)
}

/// Токенизация legacy `minecraftArguments` с поддержкой кавычек.
pub fn split_legacy_arguments(input: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    for ch in input.chars() {
        match quote {
            Some(q) => {
                if ch == q {
                    quote = None;
                } else {
                    current.push(ch);
                }
            }
            None => match ch {
                '"' | '\'' => quote = Some(ch),
                c if c.is_whitespace() => {
                    if !current.is_empty() {
                        args.push(std::mem::take(&mut current));
                    }
                }
                c => current.push(c),
            },
        }
    }
    if !current.is_empty() {
        args.push(current);
    }
    args
}

fn prefix_jvm_args(ctx: &LaunchArgContext, rule_ctx: &RuleContext) -> Vec<String> {
    let mut args = vec![
        format!("-Xms{}M", ctx.min_memory_mb.max(512).min(ctx.max_memory_mb.max(512))),
        format!("-Xmx{}M", ctx.max_memory_mb.max(512)),
    ];
    match ctx.jvm_preset {
        JvmPreset::Standard => {}
        JvmPreset::G1gc => args.extend(G1GC_FLAGS.iter().map(|flag| flag.to_string())),
        JvmPreset::Zgc => args.extend(ZGC_FLAGS.iter().map(|flag| flag.to_string())),
    }
    args.extend(ctx.extra_jvm_args.iter().cloned());
    if let Some(agent) = &ctx.account.authlib_agent {
        args.push(format!("-javaagent:{}=ely.by", path_string(agent)));
    }
    let _ = rule_ctx;
    args
}

fn append_quick_join_if_needed(
    game_args: &mut Vec<String>,
    ctx: &LaunchArgContext,
) {
    let Some(host) = ctx
        .quick_join
        .server
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    else {
        return;
    };
    if game_args.iter().any(|arg| arg == "--quickPlayMultiplayer") {
        return;
    }
    if version_at_least(&ctx.mc_version, (1, 20, 0)) {
        game_args.push("--quickPlayMultiplayer".to_string());
        game_args.push(format!("{host}:{}", ctx.quick_join.port));
    } else {
        game_args.push("--server".to_string());
        game_args.push(host.to_string());
        game_args.push("--port".to_string());
        game_args.push(ctx.quick_join.port.to_string());
    }
}

fn apply_window_fallback(
    game_args: &mut Vec<String>,
    ctx: &LaunchArgContext,
    allow_resolution: bool,
) {
    if allow_resolution {
        if !game_args.iter().any(|arg| arg == "--width") {
            game_args.push("--width".to_string());
            game_args.push(ctx.window.width.to_string());
            game_args.push("--height".to_string());
            game_args.push(ctx.window.height.to_string());
        }
    }
    if ctx.window.fullscreen && !game_args.iter().any(|arg| arg == "--fullscreen") {
        game_args.push("--fullscreen".to_string());
    }
}

/// Собирает JVM и game аргументы для modern (arguments) и legacy (minecraftArguments) форматов.
pub fn build_launch_plan(
    version: &VersionJson,
    ctx: &LaunchArgContext,
    platform: &Platform,
) -> Result<LaunchPlan, AppError> {
    let main_class = version.main_class.clone().ok_or_else(|| {
        AppError::coded("VERSION_NOT_FOUND", "В описании версии отсутствует mainClass.")
    })?;
    let assets_index_name = version
        .assets
        .clone()
        .or_else(|| version.asset_index.as_ref().map(|index| index.id.clone()))
        .unwrap_or_else(|| ctx.assets_index_name.clone());
    let classpath = ctx
        .classpath
        .iter()
        .map(|path| path_string(path))
        .collect::<Vec<_>>()
        .join(&platform.path_separator);
    let quick_join_value = ctx
        .quick_join
        .server
        .as_deref()
        .map(str::trim)
        .filter(|host| !host.is_empty())
        .map(|host| format!("{host}:{}", ctx.quick_join.port))
        .unwrap_or_default();

    let mut placeholders = BTreeMap::new();
    placeholders.insert("natives_directory".to_string(), path_string(&ctx.natives_dir));
    placeholders.insert("launcher_name".to_string(), ctx.launcher_name.clone());
    placeholders.insert("launcher_version".to_string(), ctx.launcher_version.clone());
    placeholders.insert("classpath".to_string(), classpath.clone());
    placeholders.insert("auth_player_name".to_string(), ctx.account.username.clone());
    placeholders.insert("version_name".to_string(), ctx.version_name.clone());
    placeholders.insert("game_directory".to_string(), path_string(&ctx.game_dir));
    placeholders.insert("assets_root".to_string(), path_string(&ctx.assets_root));
    placeholders.insert("assets_index_name".to_string(), assets_index_name);
    placeholders.insert("auth_uuid".to_string(), ctx.account.uuid_hex.clone());
    placeholders.insert("auth_access_token".to_string(), ctx.account.access_token.clone());
    placeholders.insert("user_type".to_string(), ctx.account.user_type.clone());
    placeholders.insert(
        "version_type".to_string(),
        version
            .version_type
            .clone()
            .unwrap_or_else(|| "release".to_string()),
    );
    placeholders.insert("user_properties".to_string(), "{}".to_string());
    placeholders.insert("resolution_width".to_string(), ctx.window.width.to_string());
    placeholders.insert("resolution_height".to_string(), ctx.window.height.to_string());
    placeholders.insert("quickPlayMultiplayer".to_string(), quick_join_value);
    placeholders.insert("library_directory".to_string(), path_string(&ctx.libraries_dir));
    placeholders.insert("classpath_separator".to_string(), platform.path_separator.clone());
    // Плейсхолдеры официальных профилей 1.20+: XUID аккаунта Microsoft и clientId лаунчера.
    placeholders.insert("auth_xuid".to_string(), ctx.account.xuid.clone());
    placeholders.insert("clientid".to_string(), String::new());
    // Quick Play-плейсхолдеры нужны только при включённых feature-флагах; в нашей конфигурации
    // они не активны, но карта должна знать эти имена.
    placeholders.insert("quickPlayPath".to_string(), String::new());
    placeholders.insert("quickPlaySingleplayer".to_string(), String::new());
    placeholders.insert("quickPlayRealms".to_string(), String::new());

    let mut features = BTreeMap::new();
    features.insert("has_custom_resolution".to_string(), true);
    features.insert(
        "is_quick_play_multiplayer".to_string(),
        ctx.quick_join
            .server
            .as_deref()
            .map(str::trim)
            .is_some_and(|host| !host.is_empty()),
    );
    features.insert("is_demo_user".to_string(), false);
    features.insert("is_quick_play_singleplayer".to_string(), false);
    features.insert("is_quick_play_realms".to_string(), false);
    let rule_ctx = RuleContext {
        os_name: platform.os_name.clone(),
        os_version: platform.os_version.clone(),
        arch: platform.arch.clone(),
        arch_bits: platform.arch_bits.clone(),
        features,
    };

    let prefix = prefix_jvm_args(ctx, &rule_ctx);

    if let Some(arguments) = &version.arguments {
        let mut jvm_args = prefix;
        let evaluated_jvm =
            evaluate_arguments(arguments.jvm.as_ref(), &rule_ctx, &placeholders)?;
        jvm_args.extend(evaluated_jvm);
        if !jvm_args.iter().any(|arg| arg == "-cp" || arg == "-classpath") {
            jvm_args.push("-cp".to_string());
            jvm_args.push(classpath.clone());
        }
        if !jvm_args.iter().any(|arg| arg.starts_with("-Djava.library.path=")) {
            jvm_args.push(format!("-Djava.library.path={}", path_string(&ctx.natives_dir)));
        }
        let mut game_args =
            evaluate_arguments(arguments.game.as_ref(), &rule_ctx, &placeholders)?;
        append_quick_join_if_needed(&mut game_args, ctx);
        apply_window_fallback(&mut game_args, ctx, true);
        Ok(LaunchPlan {
            jvm_args,
            main_class,
            game_args,
        })
    } else {
        let legacy = version.minecraft_arguments.clone().unwrap_or_default();
        let mut jvm_args = prefix;
        jvm_args.push(format!("-Djava.library.path={}", path_string(&ctx.natives_dir)));
        jvm_args.push(format!("-Dminecraft.launcher.brand={}", ctx.launcher_name));
        jvm_args.push(format!("-Dminecraft.launcher.version={}", ctx.launcher_version));
        jvm_args.push("-cp".to_string());
        jvm_args.push(classpath);
        let mut game_args: Vec<String> = split_legacy_arguments(&legacy)
            .into_iter()
            .map(|arg| substitute(&arg, &placeholders))
            .collect::<Result<Vec<_>, AppError>>()?;
        append_quick_join_if_needed(&mut game_args, ctx);
        // Legacy-версии (1.6+) тоже принимают --width/--height.
        apply_window_fallback(&mut game_args, ctx, true);
        Ok(LaunchPlan {
            jvm_args,
            main_class,
            game_args,
        })
    }
}

pub fn total_ram_mb() -> u64 {
    let Ok(mut system) = sysinfo::System::new() else {
        return 8192;
    };
    system.refresh_memory();
    let total = system.total_memory() / (1024 * 1024);
    if total == 0 {
        8192
    } else {
        total
    }
}

/// (Xms, Xmx) в МиБ с учётом режима auto/manual и доступной RAM (оставляем ~1 ГиБ ОС).
pub fn effective_memory(settings: &MemorySettings, total_ram_mb: u64) -> (u32, u32) {
    let total = total_ram_mb.max(512);
    let available = total.saturating_sub(1024).max(512);
    let requested = match settings.mode {
        MemoryMode::Auto => ((total / 2) / 256 * 256).clamp(1024, 8192),
        MemoryMode::Manual => settings.max_mb as u64,
    };
    let xmx = requested.min(available).max(512).min(u32::MAX as u64) as u32;
    let xms = (settings.min_mb as u64).min(xmx as u64).max(512).min(xmx as u64) as u32;
    (xms, xmx)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::instances::QuickJoinSettings;

    fn account(authlib: Option<PathBuf>) -> LaunchAccount {
        LaunchAccount {
            account_id: "acc".to_string(),
            username: "Steve".to_string(),
            uuid_hex: "5627dd98e6be3c21b8a8e92344183641".to_string(),
            access_token: "token123".to_string(),
            user_type: "legacy".to_string(),
            xuid: "12345".to_string(),
            authlib_agent: authlib,
        }
    }

    fn ctx(version: &str) -> LaunchArgContext {
        LaunchArgContext {
            game_dir: PathBuf::from("C:/game/.minecraft"),
            assets_root: PathBuf::from("C:/data/shared/minecraft/assets"),
            libraries_dir: PathBuf::from("C:/data/shared/minecraft/libraries"),
            natives_dir: PathBuf::from("C:/game/.minecraft/natives"),
            launcher_name: "Frostborn".to_string(),
            launcher_version: "0.1.0".to_string(),
            classpath: vec![PathBuf::from("C:/game/lib.jar"), PathBuf::from("C:/game/client.jar")],
            account: account(None),
            version_name: "1.21.1".to_string(),
            assets_index_name: "17".to_string(),
            min_memory_mb: 512,
            max_memory_mb: 4096,
            jvm_preset: JvmPreset::G1gc,
            extra_jvm_args: vec!["-Dfoo=bar".to_string()],
            window: WindowSettings {
                width: 1280,
                height: 720,
                fullscreen: false,
            },
            quick_join: QuickJoinSettings {
                server: Some("mc.example.org".to_string()),
                port: 25565,
            },
            mc_version: version.to_string(),
        }
    }

    fn platform_windows() -> Platform {
        Platform {
            os_name: "windows".to_string(),
            os_version: "10.0.22631".to_string(),
            arch: "x64".to_string(),
            arch_bits: "64".to_string(),
            path_separator: ";".to_string(),
        }
    }

    fn modern_version() -> VersionJson {
        serde_json::from_value(serde_json::json!({
            "id": "1.21.1",
            "type": "release",
            "mainClass": "net.minecraft.client.main.Main",
            "assets": "17",
            "arguments": {
                "jvm": [
                    "-Djava.library.path=${natives_directory}",
                    "-Dminecraft.launcher.brand=${launcher_name}",
                    "-Dminecraft.launcher.version=${launcher_version}",
                    "-cp",
                    "${classpath}"
                ],
                "game": [
                    "--username", "${auth_player_name}",
                    "--version", "${version_name}",
                    "--gameDir", "${game_directory}",
                    "--assetsDir", "${assets_root}",
                    "--assetIndex", "${assets_index_name}",
                    "--uuid", "${auth_uuid}",
                    "--accessToken", "${auth_access_token}",
                    "--userType", "${user_type}",
                    "--versionType", "${version_type}",
                    "--userProperties", "${user_properties}",
                    { "rules": [{ "action": "allow", "features": { "is_demo_user": true } }], "value": "--demo" },
                    { "rules": [{ "action": "allow", "features": { "has_custom_resolution": true } }], "value": ["--width", "${resolution_width}", "--height", "${resolution_height}"] },
                    { "rules": [{ "action": "allow", "features": { "is_quick_play_multiplayer": true } }], "value": ["--quickPlayMultiplayer", "${quickPlayMultiplayer}"] }
                ]
            }
        }))
        .expect("modern json")
    }

    fn legacy_version() -> VersionJson {
        serde_json::from_value(serde_json::json!({
            "id": "1.12.2",
            "type": "release",
            "mainClass": "net.minecraft.client.main.Main",
            "assets": "1.12",
            "minecraftArguments": "--username ${auth_player_name} --version ${version_name} --gameDir ${game_directory} --assetsDir ${assets_root} --assetIndex ${assets_index_name} --uuid ${auth_uuid} --accessToken ${auth_access_token} --userType ${user_type} --versionType ${version_type}"
        }))
        .expect("legacy json")
    }

    #[test]
    fn modern_arguments_substitute_all_placeholders() {
        let version = modern_version();
        let mut context = ctx("1.21.1");
        context.jvm_preset = JvmPreset::Standard;
        context.extra_jvm_args.clear();
        let plan = build_launch_plan(&version, &context, &platform_windows()).expect("plan");
        assert_eq!(plan.main_class, "net.minecraft.client.main.Main");
        let joined = plan.full_jvm_args().join(" ");
        assert!(joined.contains("-Xms512M"));
        assert!(joined.contains("-Xmx4096M"));
        assert!(joined.contains("-Djava.library.path=C:/game/.minecraft/natives"));
        assert!(joined.contains("-Dminecraft.launcher.brand=Frostborn"));
        assert!(joined.contains("-Dminecraft.launcher.version=0.1.0"));
        assert!(joined.contains("-cp C:/game/lib.jar;C:/game/client.jar"));
        assert!(joined.contains("--username Steve"));
        assert!(joined.contains("--uuid 5627dd98e6be3c21b8a8e92344183641"));
        assert!(joined.contains("--accessToken token123"));
        assert!(joined.contains("--versionType release"));
        assert!(joined.contains("--userProperties {}"));
        assert!(joined.contains("--width 1280 --height 720"));
        assert!(joined.contains("--quickPlayMultiplayer mc.example.org:25565"));
        assert!(joined.contains("--assetsDir C:/data/shared/minecraft/assets"));
        assert!(!joined.contains("--demo"));
        assert!(!joined.contains("${"));
    }

    #[test]
    fn legacy_quick_join_and_gc_flags() {
        let version = legacy_version();
        let context = ctx("1.12.2");
        let plan = build_launch_plan(&version, &context, &platform_windows()).expect("plan");
        assert!(plan.jvm_args.iter().any(|arg| arg == "-XX:+UseG1GC"));
        assert_eq!(
            plan.jvm_args.iter().filter(|arg| arg.as_str() == "-cp").count(),
            1
        );
        let joined = plan.game_args.join(" ");
        assert!(joined.contains("--gameDir C:/game/.minecraft"));
        assert!(joined.contains("--server mc.example.org --port 25565"));
        // Legacy-версии тоже получают разрешение окна.
        assert!(joined.contains("--width 1280 --height 720"));
        assert!(!joined.contains("${"));
    }

    #[test]
    fn rejects_unknown_placeholder_in_arguments() {
        let mut version = modern_version();
        if let Some(args) = version.arguments.as_mut() {
            if let Some(game) = args.game.as_mut() {
                game.push(ArgumentEntry::Plain("--mystery".to_string()));
                game.push(ArgumentEntry::Plain("${unknown_placeholder}".to_string()));
            }
        }
        let error = build_launch_plan(&version, &ctx("1.21.1"), &platform_windows())
            .expect_err("unknown placeholder must fail launch plan");
        assert_eq!(error.code(), "GAME_LAUNCH_FAILED");
        assert!(error.to_string().contains("${unknown_placeholder}"));
    }

    #[test]
    fn substitutes_xuid_and_clientid_from_modern_profiles() {
        let mut version = modern_version();
        if let Some(args) = version.arguments.as_mut() {
            if let Some(game) = args.game.as_mut() {
                game.push(ArgumentEntry::Plain("--clientId".to_string()));
                game.push(ArgumentEntry::Plain("${clientid}".to_string()));
                game.push(ArgumentEntry::Plain("--xuid".to_string()));
                game.push(ArgumentEntry::Plain("${auth_xuid}".to_string()));
            }
        }
        let plan = build_launch_plan(&version, &ctx("1.21.1"), &platform_windows()).expect("plan");
        let joined = plan.game_args.join(" ");
        assert!(joined.contains("--xuid 12345"));
        assert!(joined.contains("--clientId "));
        assert!(!joined.contains("${"));
    }

    #[test]
    fn quick_join_old_modern_uses_server_and_port() {
        let mut version = modern_version();
        if let Some(args) = version.arguments.as_mut() {
            if let Some(game) = args.game.as_mut() {
                game.pop(); // убираем quick play правило
            }
        }
        let context = ctx("1.19.4");
        let plan = build_launch_plan(&version, &context, &platform_windows()).expect("plan");
        let joined = plan.game_args.join(" ");
        assert!(joined.contains("--server mc.example.org --port 25565"));
        assert!(!joined.contains("--quickPlayMultiplayer"));
    }

    #[test]
    fn authlib_agent_and_zgc_flags_are_added() {
        let version = legacy_version();
        let mut context = ctx("1.12.2");
        context.jvm_preset = JvmPreset::Zgc;
        context.account = account(Some(PathBuf::from("C:/data/tools/authlib-injector.jar")));
        let plan = build_launch_plan(&version, &context, &platform_windows()).expect("plan");
        assert!(plan.jvm_args.iter().any(|arg| arg == "-XX:+UseZGC"));
        assert!(plan.jvm_args.iter().any(|arg| arg == "-XX:+ZGenerational"));
        let agent = plan
            .jvm_args
            .iter()
            .find(|arg| arg.starts_with("-javaagent:"))
            .expect("javaagent");
        assert_eq!(agent, "-javaagent:C:/data/tools/authlib-injector.jar=ely.by");
        let cp_index = plan.jvm_args.iter().position(|arg| arg == "-cp").expect("-cp");
        let agent_index = plan.jvm_args.iter().position(|arg| arg == agent).expect("agent");
        assert!(agent_index < cp_index);
    }

    #[test]
    fn memory_auto_and_manual_formulas() {
        let auto = MemorySettings {
            mode: MemoryMode::Auto,
            min_mb: 512,
            max_mb: 4096,
        };
        assert_eq!(effective_memory(&auto, 4096), (512, 2048));
        assert_eq!(effective_memory(&auto, 16384), (512, 8192));
        assert_eq!(effective_memory(&auto, 2048), (512, 1024));
        let manual = MemorySettings {
            mode: MemoryMode::Manual,
            min_mb: 512,
            max_mb: 8192,
        };
        assert_eq!(effective_memory(&manual, 8192), (512, 7168));
        assert_eq!(effective_memory(&manual, 32768), (512, 8192));
    }
}
