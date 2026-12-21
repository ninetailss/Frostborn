use std::fs;
use std::io::{self, Write};
use std::path::Path;

use serde::de::DeserializeOwned;
use serde::Serialize;
use uuid::Uuid;

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("ошибка файловой системы: {0}")]
    Io(#[from] io::Error),
    #[error("ошибка формата JSON: {0}")]
    Json(#[from] serde_json::Error),
}

/// Символическая ссылка или reparse point (включая junction/точки монтирования Windows).
/// `Metadata::file_type().is_symlink()` на Windows не покрывает junction, поэтому проверяем атрибут.
pub fn is_symlink_or_reparse(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return true;
        }
    }
    meta.file_type().is_symlink()
}

pub fn read_json<T: DeserializeOwned>(path: &Path) -> Result<T, StorageError> {
    let bytes = fs::read(path)?;
    let value = serde_json::from_slice(&bytes)?;
    Ok(value)
}

pub fn write_json<T: Serialize>(path: &Path, value: &T, private: bool) -> Result<(), StorageError> {
    let mut bytes = serde_json::to_vec_pretty(value)?;
    bytes.push(b'\n');
    write_atomic(path, &bytes, private)?;
    Ok(())
}

/// Атомарная запись: временный файл в том же каталоге, затем rename.
/// При `private = true` на Unix выставляются права 0600 (для файлов с секретами).
pub fn write_atomic(path: &Path, bytes: &[u8], private: bool) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Некорректное имя файла"))?;
    let tmp = path.with_file_name(format!(".{file_name}.tmp-{}", Uuid::new_v4().simple()));

    let result = (|| -> io::Result<()> {
        {
            // Пишем и принудительно сбрасываем данные на диск до rename: после сбоя питания
            // на месте итогового файла не окажется пустой/частично записанный JSON.
            let mut file = fs::File::create(&tmp)?;
            file.write_all(bytes)?;
            file.sync_all()?;
        }
        #[cfg(unix)]
        if private {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&tmp, fs::Permissions::from_mode(0o600))?;
        }
        #[cfg(not(unix))]
        let _ = private;
        fs::rename(&tmp, path)
    })();

    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn writes_and_reads_json_atomically() {
        let root: PathBuf = std::env::temp_dir().join(format!("frostborn-storage-{}", Uuid::new_v4()));
        let path = root.join("nested").join("data.json");
        write_json(&path, &serde_json::json!({ "ok": true }), false).expect("write");
        let value: serde_json::Value = read_json(&path).expect("read");
        assert_eq!(value["ok"], true);
        let leftovers: Vec<_> = fs::read_dir(path.parent().expect("parent"))
            .expect("read dir")
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().contains(".tmp-"))
            .collect();
        assert!(leftovers.is_empty(), "temporary files must be cleaned up");
        let _ = fs::remove_dir_all(root);
    }
}
