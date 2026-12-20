use md5::{Digest, Md5};
use serde::Serialize;
use uuid::Uuid;

use crate::error::AppError;

pub const MIN_NICKNAME_LEN: usize = 3;
pub const MAX_NICKNAME_LEN: usize = 16;

/// Проверяет и нормализует оффлайн-ник (3–16 символов `[A-Za-z0-9_]`).
pub fn normalize_nickname(raw: &str) -> Result<String, AppError> {
    let nick = raw.trim();
    let len = nick.chars().count();
    if !(MIN_NICKNAME_LEN..=MAX_NICKNAME_LEN).contains(&len) {
        return Err(AppError::invalid_input(format!(
            "Ник должен содержать от {MIN_NICKNAME_LEN} до {MAX_NICKNAME_LEN} символов."
        )));
    }
    if !nick.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(AppError::invalid_input(
            "Ник может содержать только латинские буквы, цифры и подчёркивание.",
        ));
    }
    Ok(nick.to_string())
}

/// Java-совместимый offline UUID: `UUID.nameUUIDFromBytes("OfflinePlayer:<nick>")`.
/// MD5 от UTF-8 байтов строки, version = 3, variant = RFC 4122.
pub fn offline_uuid(nick: &str) -> Uuid {
    let mut hasher = Md5::new();
    hasher.update(format!("OfflinePlayer:{nick}").as_bytes());
    let digest = hasher.finalize();
    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest);
    bytes[6] = (bytes[6] & 0x0f) | 0x30;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    Uuid::from_bytes(bytes)
}

/// UUID в формате 32 hex без дефисов — для аргумента `--uuid`/`${auth_uuid}`.
pub fn offline_uuid_hex(nick: &str) -> String {
    offline_uuid(nick).simple().to_string()
}

/// Предпросмотр оффлайн-аккаунта для UI (UUID считается только в Rust).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OfflinePreview {
    pub username: String,
    pub uuid: String,
    pub uuid_hex: String,
}

pub fn preview_offline_account(raw: &str) -> Result<OfflinePreview, AppError> {
    let username = normalize_nickname(raw)?;
    let uuid = offline_uuid(&username).to_string();
    let uuid_hex = offline_uuid_hex(&username);
    Ok(OfflinePreview {
        uuid,
        uuid_hex,
        username,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_java_offline_uuid_vectors() {
        // Эталонные значения получены тем же алгоритмом, что и Java UUID.nameUUIDFromBytes.
        assert_eq!(
            offline_uuid("Notch").to_string(),
            "b50ad385-829d-3141-a216-7e7d7539ba7f"
        );
        assert_eq!(
            offline_uuid("Steve").to_string(),
            "5627dd98-e6be-3c21-b8a8-e92344183641"
        );
        assert_eq!(
            offline_uuid("Alex").to_string(),
            "36532b5e-c442-3dbb-a24c-c7e55d0f979a"
        );
        assert_eq!(
            offline_uuid("Test_Player").to_string(),
            "a33ac9aa-13a8-3009-a068-bb1380a2d0b0"
        );
        assert_eq!(offline_uuid_hex("Steve"), "5627dd98e6be3c21b8a8e92344183641");
    }

    #[test]
    fn uuid_has_version_3_and_rfc4122_variant() {
        let uuid = offline_uuid("Frostborn");
        assert_eq!(uuid.get_version_num(), 3);
        assert_eq!(uuid.get_variant(), uuid::Variant::RFC4122);
    }

    #[test]
    fn nickname_validation_accepts_and_rejects() {
        assert_eq!(normalize_nickname("  Steve_01 ").expect("valid"), "Steve_01");
        assert!(normalize_nickname("ab").is_err());
        assert!(normalize_nickname("a".repeat(17).as_str()).is_err());
        assert!(normalize_nickname("bad nick").is_err());
        assert!(normalize_nickname("Стив").is_err());
        assert!(normalize_nickname("bad-name").is_err());
    }

    #[test]
    fn preview_returns_canonical_and_hex_uuid() {
        let preview = preview_offline_account(" Steve ").expect("preview");
        assert_eq!(preview.username, "Steve");
        assert_eq!(preview.uuid, "5627dd98-e6be-3c21-b8a8-e92344183641");
        assert_eq!(preview.uuid_hex, "5627dd98e6be3c21b8a8e92344183641");
        assert!(preview_offline_account("x").is_err());
    }
}
