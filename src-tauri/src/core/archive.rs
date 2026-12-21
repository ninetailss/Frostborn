use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};

use crate::error::AppError;

const MAX_ARCHIVE_ENTRIES: usize = 100_000;
const MAX_ARCHIVE_TOTAL_BYTES: u64 = 8 * 1024 * 1024 * 1024;

fn copy_limited<R: io::Read, W: io::Write>(
    reader: &mut R,
    out: &mut W,
    total: &mut u64,
    context: &str,
) -> Result<(), AppError> {
    let remaining = MAX_ARCHIVE_TOTAL_BYTES.saturating_sub(*total);
    let mut limited = reader.take(remaining + 1);
    let written = io::copy(&mut limited, out).map_err(|e| archive_io(context, e))?;
    *total = total.saturating_add(written);
    if *total > MAX_ARCHIVE_TOTAL_BYTES {
        return Err(AppError::coded(
            "ARCHIVE_ERROR",
            "Архив превысил допустимый распакованный размер.",
        ));
    }
    Ok(())
}

fn archive_io(context: &str, err: impl std::fmt::Display) -> AppError {
    AppError::coded_details("ARCHIVE_ERROR", context, err.to_string())
}

fn unsafe_archive(path: &Path) -> AppError {
    AppError::coded_details(
        "ARCHIVE_UNSAFE",
        "Архив содержит недопустимый путь или ссылку.",
        path.display().to_string(),
    )
}

fn safe_relative(path: &Path) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => out.push(part),
            _ => return None,
        }
    }
    if out.as_os_str().is_empty() {
        None
    } else {
        Some(out)
    }
}

/// Безопасная распаковка ZIP: запрещены path traversal, абсолютные пути и symlink-записи.
pub fn extract_zip_to(zip_path: &Path, dest: &Path) -> Result<(), AppError> {
    fs::create_dir_all(dest).map_err(|e| archive_io("Не удалось создать каталог распаковки.", e))?;
    let file = File::open(zip_path).map_err(|e| archive_io("Не удалось открыть ZIP-архив.", e))?;
    let mut archive = zip::ZipArchive::new(file)
        .map_err(|e| archive_io("Некорректный ZIP-архив.", e))?;
    if archive.len() > MAX_ARCHIVE_ENTRIES {
        return Err(AppError::coded(
            "ARCHIVE_ERROR",
            "ZIP-архив содержит слишком много файлов.",
        ));
    }
    let mut total_bytes: u64 = 0;
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|e| archive_io("Не удалось прочитать запись ZIP-архива.", e))?;
        let Some(enclosed) = entry.enclosed_name() else {
            let raw = entry.name().map(|name| name.to_string()).unwrap_or_default();
            return Err(unsafe_archive(Path::new(&raw)));
        };
        let relative = match safe_relative(&enclosed) {
            Some(path) => path,
            None => {
                let raw = entry.name().map(|name| name.to_string()).unwrap_or_default();
                return Err(unsafe_archive(Path::new(&raw)));
            }
        };
        if let Some(mode) = entry.unix_mode() {
            if (mode & 0o170000) == 0o120000 {
                // Symlink-записи пропускаем: они не нужны для рантаймов и модов.
                continue;
            }
        }
        let target = dest.join(&relative);
        if entry.is_dir() {
            fs::create_dir_all(&target).map_err(|e| archive_io("Не удалось создать каталог.", e))?;
        } else {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|e| archive_io("Не удалось создать каталог.", e))?;
            }
            let mut out = File::create(&target).map_err(|e| archive_io("Не удалось создать файл.", e))?;
            copy_limited(&mut entry, &mut out, &mut total_bytes, "Не удалось распаковать файл.")?;
        }
    }
    Ok(())
}

/// Безопасная распаковка .tar.gz: только обычные файлы и каталоги, пути строго относительные.
pub fn extract_tar_gz_to(tar_path: &Path, dest: &Path) -> Result<(), AppError> {
    fs::create_dir_all(dest).map_err(|e| archive_io("Не удалось создать каталог распаковки.", e))?;
    let file = File::open(tar_path).map_err(|e| archive_io("Не удалось открыть tar.gz.", e))?;
    let decoder = flate2::read::GzDecoder::new(file);
    let mut archive = tar::Archive::new(decoder);
    let entries = archive
        .entries()
        .map_err(|e| archive_io("Некорректный tar.gz архив.", e))?;
    let mut total_bytes: u64 = 0;
    let mut entry_count: usize = 0;
    for entry in entries {
        entry_count += 1;
        if entry_count > MAX_ARCHIVE_ENTRIES {
            return Err(AppError::coded(
                "ARCHIVE_ERROR",
                "tar.gz архив содержит слишком много файлов.",
            ));
        }
        let mut entry = entry.map_err(|e| archive_io("Не удалось прочитать запись tar.gz.", e))?;
        let entry_type = entry.header().entry_type();
        if entry_type.is_symlink() || entry_type.is_hard_link() {
            continue;
        }
        let raw_path = entry
            .path()
            .map_err(|e| archive_io("Некорректный путь в tar.gz.", e))?
            .into_owned();
        let relative = safe_relative(&raw_path).ok_or_else(|| unsafe_archive(&raw_path))?;
        let target = dest.join(&relative);
        if entry_type.is_dir() {
            fs::create_dir_all(&target).map_err(|e| archive_io("Не удалось создать каталог.", e))?;
        } else if entry_type.is_file() {
            if let Some(parent) = target.parent() {
                fs::create_dir_all(parent).map_err(|e| archive_io("Не удалось создать каталог.", e))?;
            }
            let mut out = File::create(&target).map_err(|e| archive_io("Не удалось создать файл.", e))?;
            copy_limited(&mut entry, &mut out, &mut total_bytes, "Не удалось распаковать файл.")?;
        }
    }
    Ok(())
}

/// Проверяет, что имя файла — один безопасный компонент пути (без разделителей и `..`).
/// Используется менеджером файлов и модпаками на Этапе 6.
#[allow(dead_code)]
pub fn is_safe_file_name(name: &str) -> bool {
    if name.trim().is_empty() || name == "." || name == ".." || name.contains('\\') {
        return false;
    }
    let path = Path::new(name);
    let mut components = path.components();
    matches!(components.next(), Some(Component::Normal(_))) && components.next().is_none() && !name.contains('/')
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use uuid::Uuid;

    #[test]
    fn extracts_normal_zip() {
        let root = std::env::temp_dir().join(format!("frostborn-zip-{}", Uuid::new_v4()));
        fs::create_dir_all(&root).expect("mkdir");
        let zip_path = root.join("ok.zip");
        {
            let file = File::create(&zip_path).expect("zip file");
            let mut writer = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default();
            writer.start_file("jre/bin/java.exe", options).expect("start");
            writer.write_all(b"binary").expect("write");
            writer.finish().expect("finish");
        }
        let dest = root.join("out");
        extract_zip_to(&zip_path, &dest).expect("extract");
        assert_eq!(fs::read(dest.join("jre/bin/java.exe")).expect("read"), b"binary");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn rejects_zip_slip_entry() {
        let root = std::env::temp_dir().join(format!("frostborn-zip-{}", Uuid::new_v4()));
        fs::create_dir_all(&root).expect("mkdir");
        let zip_path = root.join("bad.zip");
        {
            let file = File::create(&zip_path).expect("zip file");
            let mut writer = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default();
            writer.start_file("../escape.txt", options).expect("start");
            writer.write_all(b"evil").expect("write");
            writer.finish().expect("finish");
        }
        let dest = root.join("out");
        let error = extract_zip_to(&zip_path, &dest).expect_err("must reject");
        assert_eq!(error.code(), "ARCHIVE_UNSAFE");
        assert!(!root.join("escape.txt").exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn validates_safe_file_names() {
        assert!(is_safe_file_name("mod.jar"));
        assert!(!is_safe_file_name("../mod.jar"));
        assert!(!is_safe_file_name("a/b.jar"));
        assert!(!is_safe_file_name("a\\b.jar"));
        assert!(!is_safe_file_name(".."));
        assert!(!is_safe_file_name(""));
    }
}
