use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::paths::AppPaths;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JavaRuntime {
    pub executable: String,
    pub major: u32,
    pub version: String,
    pub arch: String,
    pub vendor: String,
    /// `local` (runtimes/), `system` (ОС) или `manual` (выбранный вручную путь).
    pub source: String,
}

#[derive(Debug, Deserialize)]
struct LocalRuntimeManifest {
    major: u32,
    version: String,
    arch: String,
    #[serde(default)]
    vendor: Option<String>,
    executable: String,
}

pub fn java_executable_name() -> &'static str {
    if cfg!(windows) {
        "java.exe"
    } else {
        "java"
    }
}

pub fn clean_path(path: &Path) -> String {
    let raw = path.to_string_lossy();
    raw.strip_prefix("\\\\?\\").unwrap_or(&raw).to_string()
}

pub fn parse_release_properties(text: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            map.insert(
                key.trim().to_string(),
                value.trim().trim_matches('"').to_string(),
            );
        }
    }
    map
}

/// Java 8: `1.8.0_412` → 8; современные: `21.0.5` → 21, `17` → 17.
pub fn major_from_version(version: &str) -> Option<u32> {
    let value = version.trim().trim_matches('"');
    if value.is_empty() {
        return None;
    }
    if let Some(rest) = value.strip_prefix("1.") {
        let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
        return digits.parse::<u32>().ok();
    }
    let digits: String = value.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse::<u32>().ok()
}

pub fn normalize_arch(raw: &str) -> String {
    match raw.trim().to_ascii_lowercase().as_str() {
        "amd64" | "x86_64" | "x64" | "x86-64" => "x64".to_string(),
        "aarch64" | "arm64" => "arm64".to_string(),
        "x86" | "i386" | "i686" => "x86".to_string(),
        other if other.is_empty() => std::env::consts::ARCH.to_string(),
        other => other.to_string(),
    }
}

fn hide_window(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
    command
}

fn run_java_version(executable: &Path) -> Option<(String, Option<String>)> {
    let output = hide_window(Command::new(executable).arg("-version"))
        .output()
        .ok()?;
    let text = format!(
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let mut version = None;
    let mut vendor = None;
    for line in text.lines() {
        if version.is_none() {
            if let Some(start) = line.find("version \"") {
                let rest = &line[start + "version \"".len()..];
                if let Some(end) = rest.find('"') {
                    version = Some(rest[..end].to_string());
                }
            }
        }
        if vendor.is_none() && line.contains("Runtime Environment") {
            let before = line.split("(build").next().unwrap_or(line).trim();
            if !before.is_empty() {
                vendor = Some(before.to_string());
            }
        }
    }
    version.map(|v| (v, vendor))
}

pub fn inspect_executable(executable: &Path, source: &str) -> Option<JavaRuntime> {
    if !executable.is_file() {
        return None;
    }
    let mut version: Option<String> = None;
    let mut vendor: Option<String> = None;
    let mut arch: Option<String> = None;

    let home = executable.parent()?.parent()?;
    let release_path = home.join("release");
    if let Ok(text) = fs::read_to_string(&release_path) {
        let props = parse_release_properties(&text);
        version = props.get("JAVA_VERSION").cloned();
        vendor = props
            .get("IMPLEMENTOR")
            .cloned()
            .or_else(|| props.get("JAVA_RUNTIME_NAME").cloned());
        arch = props.get("OS_ARCH").cloned().map(|value| normalize_arch(&value));
    }

    if version.is_none() {
        if let Some((parsed_version, parsed_vendor)) = run_java_version(executable) {
            version = Some(parsed_version);
            if vendor.is_none() {
                vendor = parsed_vendor;
            }
        }
    }

    let version = version?;
    let major = major_from_version(&version)?;
    Some(JavaRuntime {
        executable: clean_path(executable),
        major,
        version,
        arch: arch.unwrap_or_else(|| normalize_arch(std::env::consts::ARCH)),
        vendor: vendor.unwrap_or_else(|| "Unknown".to_string()),
        source: source.to_string(),
    })
}

fn push_if_file(candidates: &mut Vec<PathBuf>, path: PathBuf) {
    if path.is_file() {
        candidates.push(path);
    }
}

fn collect_vendor_subdirs(root: &Path, exe_name: &str, candidates: &mut Vec<PathBuf>) {
    let vendor_dirs = [
        "Java",
        "Eclipse Adoptium",
        "Eclipse Foundation",
        "Microsoft",
        "Zulu",
        "Amazon Corretto",
        "BellSoft",
        "Semeru",
        "IBM",
    ];
    for vendor in vendor_dirs {
        let vendor_path = root.join(vendor);
        let Ok(children) = fs::read_dir(&vendor_path) else {
            continue;
        };
        for child in children.flatten() {
            push_if_file(candidates, child.path().join("bin").join(exe_name));
        }
    }
}

fn system_candidates() -> Vec<PathBuf> {
    let exe_name = java_executable_name();
    let mut candidates = Vec::new();

    if let Some(java_home) = std::env::var_os("JAVA_HOME") {
        push_if_file(&mut candidates, PathBuf::from(java_home).join("bin").join(exe_name));
    }

    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            push_if_file(&mut candidates, dir.join(exe_name));
        }
    }

    if cfg!(windows) {
        for key in ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"] {
            if let Some(base) = std::env::var_os(key) {
                collect_vendor_subdirs(&PathBuf::from(base), exe_name, &mut candidates);
            }
        }
    } else if cfg!(target_os = "macos") {
        for base in [
            "/Library/Java/JavaVirtualMachines",
            "/System/Library/Java/JavaVirtualMachines",
        ] {
            if let Ok(entries) = fs::read_dir(base) {
                for entry in entries.flatten() {
                    push_if_file(
                        &mut candidates,
                        entry.path().join("Contents/Home/bin").join(exe_name),
                    );
                }
            }
        }
    } else {
        for base in ["/usr/lib/jvm", "/usr/java", "/opt/java"] {
            if let Ok(entries) = fs::read_dir(base) {
                for entry in entries.flatten() {
                    push_if_file(&mut candidates, entry.path().join("bin").join(exe_name));
                }
            }
        }
    }

    candidates
}

pub fn detect_local_runtimes(paths: &AppPaths) -> Vec<JavaRuntime> {
    let mut runtimes = Vec::new();
    let Ok(entries) = fs::read_dir(&paths.runtimes_dir) else {
        return runtimes;
    };
    for entry in entries.flatten() {
        if !entry.path().is_dir() {
            continue;
        }
        let manifest_path = entry.path().join("runtime.json");
        let Ok(text) = fs::read_to_string(&manifest_path) else {
            continue;
        };
        let Ok(manifest) = serde_json::from_str::<LocalRuntimeManifest>(&text) else {
            continue;
        };
        let executable = entry.path().join(&manifest.executable);
        if !executable.is_file() {
            continue;
        }
        runtimes.push(JavaRuntime {
            executable: clean_path(&executable),
            major: manifest.major,
            version: manifest.version,
            arch: normalize_arch(&manifest.arch),
            vendor: manifest.vendor.unwrap_or_else(|| "Eclipse Temurin".to_string()),
            source: "local".to_string(),
        });
    }
    runtimes
}

fn version_sort_key(version: &str) -> Vec<u32> {
    version
        .split(|c: char| !c.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .filter_map(|part| part.parse::<u32>().ok())
        .collect()
}

pub fn detect_all(paths: &AppPaths) -> Vec<JavaRuntime> {
    let mut runtimes = detect_local_runtimes(paths);
    let mut seen: HashSet<String> = runtimes
        .iter()
        .map(|runtime| runtime.executable.to_ascii_lowercase())
        .collect();
    for candidate in system_candidates() {
        let Some(runtime) = inspect_executable(&candidate, "system") else {
            continue;
        };
        let key = runtime.executable.to_ascii_lowercase();
        if seen.insert(key) {
            runtimes.push(runtime);
        }
    }
    runtimes.sort_by(|a, b| {
        b.major
            .cmp(&a.major)
            .then_with(|| (a.source == "local").cmp(&(b.source == "local")))
            .then_with(|| version_sort_key(&b.version).cmp(&version_sort_key(&a.version)))
            .then_with(|| a.executable.cmp(&b.executable))
    });
    runtimes
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::TestEnv;

    #[test]
    fn parses_java_versions() {
        assert_eq!(major_from_version("1.8.0_412"), Some(8));
        assert_eq!(major_from_version("17.0.9"), Some(17));
        assert_eq!(major_from_version("21"), Some(21));
        assert_eq!(major_from_version("25-ea"), Some(25));
        assert_eq!(major_from_version(""), None);
        assert_eq!(normalize_arch("AMD64"), "x64");
        assert_eq!(normalize_arch("aarch64"), "arm64");
        assert_eq!(normalize_arch("i386"), "x86");
    }

    #[test]
    fn parses_release_file() {
        let props = parse_release_properties(
            "JAVA_VERSION=\"21.0.5\"\nIMPLEMENTOR=\"Eclipse Adoptium\"\nOS_ARCH=\"x86_64\"\n# comment\n",
        );
        assert_eq!(props.get("JAVA_VERSION").map(String::as_str), Some("21.0.5"));
        assert_eq!(props.get("OS_ARCH").map(String::as_str), Some("x86_64"));
    }

    #[test]
    fn detects_local_runtime_from_runtime_manifest() {
        let env = TestEnv::new();
        let dir = env.state.paths.runtimes_dir.join("temurin-17-windows-x64");
        fs::create_dir_all(dir.join("bin")).expect("mkdir");
        fs::write(dir.join("bin").join(java_executable_name()), b"fake").expect("exe");
        fs::write(
            dir.join("runtime.json"),
            serde_json::json!({
                "major": 17, "version": "17.0.13", "arch": "x64",
                "executable": format!("bin/{}", java_executable_name())
            })
            .to_string(),
        )
        .expect("manifest");
        let runtimes = detect_local_runtimes(&env.state.paths);
        assert_eq!(runtimes.len(), 1);
        assert_eq!(runtimes[0].major, 17);
        assert_eq!(runtimes[0].source, "local");
        assert_eq!(runtimes[0].vendor, "Eclipse Temurin");
        assert!(runtimes[0].executable.ends_with(java_executable_name()));
    }
}
