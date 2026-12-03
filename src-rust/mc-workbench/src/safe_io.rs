//! Hardened std-only IO helpers for the imported MacroCoder IDE workbench asset.
//!
//! This asset tree is kept separate from the primary terminal crate, so these
//! helpers intentionally avoid depending on the newer terminal/security crates.

use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;

pub const MAX_TEXT_PREVIEW_BYTES: usize = 512 * 1024;
pub const MAX_SESSION_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_SMALL_STATE_BYTES: usize = 64 * 1024;

pub fn validate_child_program(program: &str) -> io::Result<()> {
    let trimmed = program.trim();
    if trimmed.is_empty()
        || trimmed.len() > 128
        || trimmed.as_bytes().contains(&0)
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "unsafe child program name rejected",
        ));
    }
    Ok(())
}


pub fn validate_child_program_path(program: &Path) -> io::Result<()> {
    if program.as_os_str().as_encoded_bytes().contains(&0) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "nul byte in child program path"));
    }
    let text = program.to_string_lossy();
    if text.len() > 512 || text.contains("..") {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "unsafe child program path rejected"));
    }
    if program.components().count() == 1 {
        return validate_child_program(&text);
    }
    reject_symlink_components(program)?;
    let meta = fs::symlink_metadata(program)?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "child program path is not a regular file"));
    }
    Ok(())
}

pub fn validate_shell_command(command: &str, max_len: usize) -> io::Result<()> {
    if command.trim().is_empty() || command.len() > max_len || command.as_bytes().contains(&0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "unsafe shell command rejected",
        ));
    }
    if command.chars().any(|c| c.is_control() && c != '\t') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "control characters are not allowed in shell commands",
        ));
    }
    Ok(())
}

pub fn reject_symlink_components(path: &Path) -> io::Result<()> {
    let mut cursor = PathBuf::new();
    for component in path.components() {
        cursor.push(component.as_os_str());
        if cursor.exists() {
            let meta = fs::symlink_metadata(&cursor)?;
            if meta.file_type().is_symlink() {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "symlink path component rejected",
                ));
            }
        }
    }
    Ok(())
}

pub fn read_text_bounded(path: &Path, max_bytes: usize) -> io::Result<String> {
    reject_symlink_components(path)?;
    let before = fs::symlink_metadata(path)?;
    if before.file_type().is_symlink() || !before.is_file() {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "not a regular file"));
    }
    if before.len() > max_bytes as u64 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "file exceeds read limit"));
    }
    let file = OpenOptions::new().read(true).open(path)?;
    let after = file.metadata()?;
    if !after.is_file() || after.len() > max_bytes as u64 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "file changed during read"));
    }
    let mut buf = Vec::with_capacity(after.len().min(max_bytes as u64) as usize);
    let mut limited = file.take(max_bytes as u64 + 1);
    limited.read_to_end(&mut buf)?;
    if buf.len() > max_bytes {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "file exceeds streaming read limit"));
    }
    String::from_utf8(buf)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "file is not valid UTF-8"))
}

pub fn write_text_atomic_bounded(path: &Path, contents: &str, max_bytes: usize) -> io::Result<()> {
    if contents.len() > max_bytes {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "write exceeds size limit"));
    }
    let parent = path.parent().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "write target has no parent")
    })?;
    reject_symlink_components(parent)?;
    fs::create_dir_all(parent)?;
    reject_symlink_components(parent)?;
    let canonical_parent = parent.canonicalize()?;
    if fs::symlink_metadata(parent)?.file_type().is_symlink() {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "unsafe write parent rejected"));
    }
    let file_name = path.file_name().ok_or_else(|| {
        io::Error::new(io::ErrorKind::InvalidInput, "write target has no filename")
    })?;
    let final_path = canonical_parent.join(file_name);
    if final_path.exists() {
        let meta = fs::symlink_metadata(&final_path)?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err(io::Error::new(io::ErrorKind::PermissionDenied, "unsafe write target rejected"));
        }
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let tmp = canonical_parent.join(format!(
        ".{}.{}.{}.tmp",
        file_name.to_string_lossy(),
        std::process::id(),
        stamp
    ));
    reject_symlink_components(&tmp)?;
    if tmp.exists() {
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, "temporary write path already exists"));
    }
    let mut opts = OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    opts.mode(0o600);
    let write_result = (|| -> io::Result<()> {
        let mut file = opts.open(&tmp)?;
        file.write_all(contents.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&tmp, &final_path)?;
        if let Ok(parent_file) = OpenOptions::new().read(true).open(&canonical_parent) {
            if let Err(err) = parent_file.sync_all() {
                if !matches!(err.kind(), io::ErrorKind::Unsupported | io::ErrorKind::PermissionDenied) {
                    return Err(err);
                }
            }
        }
        Ok(())
    })();
    if let Err(err) = write_result {
        cleanup_regular_temp(&tmp)?;
        return Err(err);
    }
    Ok(())
}

fn cleanup_regular_temp(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_file() && !meta.file_type().is_symlink() => fs::remove_file(path),
        Ok(_) => Err(io::Error::new(io::ErrorKind::PermissionDenied, "refused to remove unsafe temp path")),
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}
