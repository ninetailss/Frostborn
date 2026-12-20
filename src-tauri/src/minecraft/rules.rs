use std::collections::BTreeMap;

use regex::Regex;

use crate::minecraft::version::Rule;

#[derive(Debug, Clone)]
pub struct RuleContext {
    pub os_name: String,
    pub os_version: String,
    pub arch: String,
    pub arch_bits: String,
    pub features: BTreeMap<String, bool>,
}

pub fn mojang_os_name() -> String {
    match std::env::consts::OS {
        "windows" => "windows".to_string(),
        "macos" => "osx".to_string(),
        "linux" => "linux".to_string(),
        other => other.to_string(),
    }
}

pub fn current_arch_name() -> String {
    match std::env::consts::ARCH {
        "x86_64" => "x64".to_string(),
        "aarch64" => "arm64".to_string(),
        "x86" => "x86".to_string(),
        other => other.to_string(),
    }
}

pub fn current_arch_bits() -> String {
    if cfg!(target_pointer_width = "64") {
        "64".to_string()
    } else {
        "32".to_string()
    }
}

impl RuleContext {
    pub fn current(features: BTreeMap<String, bool>) -> Self {
        let os_version = sysinfo::System::os_version().unwrap_or_default();
        Self {
            os_name: mojang_os_name(),
            os_version,
            arch: current_arch_name(),
            arch_bits: current_arch_bits(),
            features,
        }
    }

}

fn arch_matches(rule_arch: &str, actual: &str) -> bool {
    let rule = rule_arch.to_ascii_lowercase();
    let actual = actual.to_ascii_lowercase();
    match actual.as_str() {
        "x64" => matches!(rule.as_str(), "x86_64" | "amd64" | "x64" | "x86-64"),
        "arm64" => matches!(rule.as_str(), "aarch64" | "arm64"),
        "x86" => matches!(rule.as_str(), "x86" | "i386" | "i686"),
        _ => rule == actual,
    }
}

fn rule_matches(rule: &Rule, ctx: &RuleContext) -> bool {
    if let Some(os) = &rule.os {
        if let Some(name) = &os.name {
            if !name.eq_ignore_ascii_case(&ctx.os_name) {
                return false;
            }
        }
        if let Some(arch) = &os.arch {
            if !arch_matches(arch, &ctx.arch) {
                return false;
            }
        }
        if let Some(version_regex) = &os.version {
            match Regex::new(version_regex) {
                Ok(regex) => {
                    if !regex.is_match(&ctx.os_version) {
                        return false;
                    }
                }
                Err(_) => return false,
            }
        }
    }
    if let Some(features) = &rule.features {
        for (key, expected) in features {
            let actual = ctx.features.get(key).copied().unwrap_or(false);
            if actual != *expected {
                return false;
            }
        }
    }
    true
}

/// Вычисляет итог `rules`: пустой список — разрешено; последнее совпавшее правило задаёт action.
pub fn rules_allow(rules: Option<&[Rule]>, ctx: &RuleContext) -> bool {
    let Some(rules) = rules else {
        return true;
    };
    if rules.is_empty() {
        return true;
    }
    let mut allowed = false;
    for rule in rules {
        if rule_matches(rule, ctx) {
            let action = rule.action.to_ascii_lowercase();
            allowed = action != "disallow";
        }
    }
    allowed
}

/// Классификатор нативов из legacy-поля `natives` (`${arch}` → 64/32).
pub fn native_classifier_for(
    natives: &BTreeMap<String, String>,
    ctx: &RuleContext,
) -> Option<String> {
    let template = natives.get(&ctx.os_name)?;
    Some(template.replace("${arch}", &ctx.arch_bits))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::minecraft::version::OsRule;

    fn ctx(os: &str, arch: &str) -> RuleContext {
        RuleContext {
            os_name: os.to_string(),
            os_version: "10.0.22631".to_string(),
            arch: arch.to_string(),
            arch_bits: if arch == "x86" { "32" } else { "64" }.to_string(),
            features: BTreeMap::new(),
        }
    }

    #[test]
    fn os_and_arch_rules_allow_and_disallow() {
        let allow_windows = Rule {
            action: "allow".to_string(),
            os: Some(OsRule {
                name: Some("windows".to_string()),
                version: None,
                arch: None,
            }),
            features: None,
        };
        let disallow_x86 = Rule {
            action: "disallow".to_string(),
            os: Some(OsRule {
                name: Some("windows".to_string()),
                version: None,
                arch: Some("x86".to_string()),
            }),
            features: None,
        };
        let rules = vec![allow_windows.clone(), disallow_x86.clone()];
        assert!(rules_allow(Some(&rules), &ctx("windows", "x64")));
        assert!(!rules_allow(Some(&rules), &ctx("windows", "x86")));
        assert!(!rules_allow(Some(&[allow_windows]), &ctx("linux", "x64")));
        assert!(rules_allow(None, &ctx("linux", "x64")));
    }

    #[test]
    fn features_and_version_regex() {
        let rule = Rule {
            action: "allow".to_string(),
            os: Some(OsRule {
                name: None,
                version: Some("^10\\.".to_string()),
                arch: None,
            }),
            features: Some(BTreeMap::from([("has_custom_resolution".to_string(), true)])),
        };
        let mut c = ctx("windows", "x64");
        assert!(!rules_allow(Some(&[rule.clone()]), &c));
        c.features.insert("has_custom_resolution".to_string(), true);
        assert!(rules_allow(Some(&[rule]), &c));
    }

    #[test]
    fn selects_native_classifier_for_arch() {
        let natives = BTreeMap::from([
            ("windows".to_string(), "natives-windows-${arch}".to_string()),
            ("linux".to_string(), "natives-linux".to_string()),
        ]);
        assert_eq!(
            native_classifier_for(&natives, &ctx("windows", "x64")).as_deref(),
            Some("natives-windows-64")
        );
        assert_eq!(
            native_classifier_for(&natives, &ctx("windows", "x86")).as_deref(),
            Some("natives-windows-32")
        );
        assert_eq!(
            native_classifier_for(&natives, &ctx("osx", "arm64")),
            None
        );
    }
}
