use fs2::FileExt;
use std::{
    fs::{self, File},
    io,
    path::{Path, PathBuf},
};
use tempfile::{TempDir, TempPath};

pub(crate) struct Scratch {
    _lock: File,
    pub dir: TempDir,
}

impl Scratch {
    pub fn new() -> io::Result<Self> {
        let root = std::env::temp_dir();
        let prefix = "inkcap-share-";
        for entry in fs::read_dir(&root)?.flatten() {
            if entry.file_name().to_string_lossy().starts_with(prefix)
                && entry.file_type().is_ok_and(|ty| ty.is_dir())
            {
                if let Ok(lock) = File::options()
                    .write(true)
                    .open(entry.path().join(".session-lock"))
                {
                    if lock.try_lock_exclusive().is_ok() {
                        let _ = fs::remove_dir_all(entry.path());
                    }
                }
            }
        }
        let dir = tempfile::Builder::new().prefix(prefix).tempdir_in(root)?;
        // Publish the marker only once locked so concurrent sessions cannot reap it.
        let initializing = dir.path().join(".initializing");
        let lock = File::create_new(&initializing)?;
        lock.try_lock_exclusive()?;
        fs::rename(initializing, dir.path().join(".session-lock"))?;
        Ok(Self { _lock: lock, dir })
    }
}

pub fn save_dir(value: &str) -> Result<PathBuf, String> {
    let path = match value
        .strip_prefix("~/")
        .or_else(|| value.strip_prefix("~\\"))
    {
        Some(rest) => dirs::home_dir().ok_or("无法定位用户目录")?.join(rest),
        None => PathBuf::from(value),
    };
    if !path.is_absolute() {
        return Err("接收目录必须为绝对路径".into());
    }
    Ok(path)
}

fn with_suffix(name: &str, suffix: &str) -> String {
    let (stem, ext) = name
        .rfind('.')
        .filter(|i| name.len() - i <= 32 && *i > 0)
        .map_or((name, ""), |index| name.split_at(index));
    let mut len = stem.len().min(200 - ext.len() - suffix.len());
    while !stem.is_char_boundary(len) {
        len -= 1;
    }
    format!("{}{suffix}{ext}", stem[..len].trim_end_matches([' ', '.']))
}

pub fn clean_name(value: &str) -> String {
    let leaf = value.rsplit(['/', '\\']).next().unwrap_or_default();
    let clean: String = leaf
        .chars()
        .filter(|ch| {
            !ch.is_control()
                && !"<>:\"|?*".contains(*ch)
                && !matches!(*ch,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
        })
        .collect();
    let clean = clean.replace("..", "").trim_matches([' ', '.']).to_owned();
    if clean.is_empty() {
        return "file".into();
    }
    let base = clean
        .split('.')
        .next()
        .unwrap()
        .trim_end()
        .to_ascii_uppercase();
    if matches!(
        base.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ["COM", "LPT"].iter().any(|prefix| {
        base.strip_prefix(prefix)
            .is_some_and(|tail| tail.chars().count() == 1 && "0123456789¹²³".contains(tail))
    }) {
        return with_suffix(&format!("_{clean}"), "");
    }
    with_suffix(&clean, "")
}

pub fn create_part(dir: &Path) -> io::Result<(tokio::fs::File, TempPath)> {
    let file = tempfile::Builder::new()
        .prefix(".inkcap-")
        .suffix(".part")
        .tempfile_in(dir)?;
    let (file, path) = file.into_parts();
    Ok((tokio::fs::File::from_std(file), path))
}

pub fn publish(mut part: TempPath, name: &str) -> io::Result<PathBuf> {
    let dir = part.parent().unwrap().to_owned();
    for n in 0..1000 {
        let candidate = if n == 0 {
            name.to_owned()
        } else {
            with_suffix(name, &format!(" ({n})"))
        };
        let path = dir.join(candidate);
        match part.persist_noclobber(&path) {
            Ok(()) => return Ok(path),
            Err(error) if error.error.kind() == io::ErrorKind::AlreadyExists => part = error.path,
            Err(error) => return Err(error.error),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn safe_and_unique() {
        assert_eq!(clean_name("../../etc/passwd"), "passwd");
        assert_eq!(clean_name("..\\foo\\中\n文.txt"), "中文.txt");
        assert_eq!(clean_name("con.txt"), "_con.txt");
        assert_eq!(clean_name(".."), "file");
        let name = clean_name(&format!("{}.png", "猫".repeat(100)));
        assert!(name.len() <= 200 && name.ends_with(".png"));
        let dir = tempfile::tempdir().unwrap();
        for name in ["a.txt", "a (1).txt", "a (2).txt"] {
            let (file, path) = create_part(dir.path()).unwrap();
            drop(file);
            assert_eq!(publish(path, "a.txt").unwrap(), dir.path().join(name));
        }
        let (file, path) = create_part(dir.path()).unwrap();
        drop(file);
        drop(path);
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 3);
    }
}
