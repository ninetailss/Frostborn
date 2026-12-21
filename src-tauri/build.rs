use std::fs;
use std::path::Path;

const CURSEFORGE_KEY_ENV: &str = "FROSTBORN_CURSEFORGE_API_KEY";
const CURSEFORGE_KEY_ENV_FALLBACK: &str = "CURSEFORGE_API_KEY";

/// Читает значение переменной из `.env` (KEY=VALUE, кавычки и комментарии поддерживаются).
fn read_dotenv_value(path: &Path, key: &str) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        if name.trim() != key {
            continue;
        }
        let value = value.trim();
        let value = value
            .strip_prefix('"')
            .and_then(|inner| inner.strip_suffix('"'))
            .or_else(|| value.strip_prefix('\'').and_then(|inner| inner.strip_suffix('\'')))
            .unwrap_or(value);
        return Some(value.trim().to_string());
    }
    None
}

fn main() {
    // Ключ CurseForge никогда не хранится в исходниках: он попадает в сборку из
    // переменной окружения (GitHub Actions Secret) или из локального `.env` (в .gitignore).
    println!("cargo:rerun-if-env-changed={CURSEFORGE_KEY_ENV}");
    println!("cargo:rerun-if-env-changed={CURSEFORGE_KEY_ENV_FALLBACK}");
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
    let dotenv_path = Path::new(&manifest_dir).join("..").join(".env");
    println!("cargo:rerun-if-changed={}", dotenv_path.display());

    let key = std::env::var(CURSEFORGE_KEY_ENV)
        .ok()
        .filter(|value| !value.trim().is_empty())
        .or_else(|| {
            std::env::var(CURSEFORGE_KEY_ENV_FALLBACK)
                .ok()
                .filter(|value| !value.trim().is_empty())
        })
        .or_else(|| read_dotenv_value(&dotenv_path, CURSEFORGE_KEY_ENV))
        .or_else(|| read_dotenv_value(&dotenv_path, CURSEFORGE_KEY_ENV_FALLBACK))
        .unwrap_or_default();
    let key = key.trim();
    if !key.is_empty() && (key.len() > 256 || !key.chars().all(|c| c.is_ascii_graphic())) {
        panic!("{CURSEFORGE_KEY_ENV} содержит недопустимые символы (ожидается ключ без пробелов)");
    }
    // Пустое значение тоже передаём, чтобы ключ не «залипал» из предыдущей сборки.
    println!("cargo:rustc-env={CURSEFORGE_KEY_ENV}={key}");

    tauri_build::build()
}
