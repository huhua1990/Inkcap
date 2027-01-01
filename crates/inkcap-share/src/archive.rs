//! Stored ZIP entries keep CPU and memory bounded for already compressed media.
use super::*;
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, Read, Write},
};
use zip::{write::SimpleFileOptions, ZipWriter};

const MAX_ENTRIES: usize = 10_000;
const MAX_NAME_BYTES: usize = 2 * 1024 * 1024;

fn options() -> SimpleFileOptions {
    SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored)
}

fn copy_checked(
    mut input: File,
    output: &mut impl Write,
    bytes: u64,
    modified: SystemTime,
    cancelled: &CancellationToken,
) -> io::Result<()> {
    let mut buf = [0; 65536];
    let mut remaining = bytes;
    while remaining != 0 {
        if cancelled.is_cancelled() {
            return Err(io::Error::other("会话已结束"));
        }
        let len = remaining.min(buf.len() as u64) as usize;
        input.read_exact(&mut buf[..len])?;
        output.write_all(&buf[..len])?;
        remaining -= len as u64;
    }
    let meta = input.metadata()?;
    if meta.len() != bytes || meta.modified()? != modified {
        return Err(io::Error::other("准备时文件已改变"));
    }
    Ok(())
}

// Never walk a link or Windows junction outside the selected tree.
fn linked(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    meta.is_symlink()
}

pub(crate) fn open_source(item: &Item) -> io::Result<File> {
    let Source::File(path, modified) = &item.source else {
        return Err(io::Error::other("仅支持文件"));
    };
    if linked(&path.symlink_metadata()?) || !path.is_file() {
        return Err(io::Error::other("文件已移动"));
    }
    let file = File::open(path)?;
    let meta = file.metadata()?;
    if meta.len() != item.byte_size || meta.modified()? != *modified {
        return Err(io::Error::other("文件已改变"));
    }
    Ok(file)
}

pub(crate) fn write_selection(
    writer: impl Write,
    items: &[Arc<Item>],
    cancelled: &CancellationToken,
) -> io::Result<()> {
    let mut zip = ZipWriter::new_stream(writer);
    let mut names = HashSet::new();
    for item in items {
        let file = open_source(item)?;
        let name = fs_util::clean_name(&item.name);
        let mut unique = name.clone();
        let mut seq = 1;
        while !names.insert(unique.to_lowercase()) {
            unique = format!("{seq}-{name}");
            seq += 1;
        }
        zip.start_file(unique, options())?;
        let modified = file.metadata()?.modified()?;
        copy_checked(file, &mut zip, item.byte_size, modified, cancelled)?;
    }
    zip.finish()?.into_inner().flush()
}

struct FolderWriter<'a> {
    zip: ZipWriter<&'a mut File>,
    cancelled: &'a CancellationToken,
    remaining: u64,
    entries: usize,
    names: usize,
}

impl FolderWriter<'_> {
    fn append(&mut self, path: &Path, name: String, depth: usize) -> io::Result<()> {
        if self.cancelled.is_cancelled() {
            return Err(io::Error::other("会话已结束"));
        }
        let meta = path.symlink_metadata()?;
        if linked(&meta) || !(meta.is_file() || meta.is_dir()) {
            return Err(io::Error::other("文件夹包含链接或特殊文件，无法打包"));
        }
        self.entries += 1;
        self.names += name.len();
        if depth > 64 || self.entries > MAX_ENTRIES || self.names > MAX_NAME_BYTES {
            return Err(io::Error::other("文件夹层级过深或条目过多"));
        }
        if meta.is_dir() {
            self.zip.add_directory(format!("{name}/"), options())?;
            for entry in fs::read_dir(path)? {
                let entry = entry?;
                let leaf = fs_util::clean_name(&entry.file_name().to_string_lossy());
                self.append(&entry.path(), format!("{name}/{leaf}"), depth + 1)?;
            }
        } else {
            self.remaining = self
                .remaining
                .checked_sub(meta.len())
                .ok_or_else(|| io::Error::other("文件夹超过传输上限"))?;
            self.zip.start_file(name, options())?;
            copy_checked(
                File::open(path)?,
                &mut self.zip,
                meta.len(),
                meta.modified()?,
                self.cancelled,
            )?;
        }
        Ok(())
    }
}

// A draft and a queued transfer share the same deletion guard, even after
// the editor, clipboard entry or original export disappears.
pub struct Prepared(Item);

impl std::fmt::Debug for Prepared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Prepared").field(&self.0.kind).finish()
    }
}

impl Prepared {
    pub fn text(value: String) -> Result<Self, String> {
        if value.trim().is_empty() {
            return Err("文字为空".into());
        }
        if value.len() as u64 > MIB {
            return Err("文本超过 1 MiB".into());
        }
        Ok(Self(Item::text(value, "outbound")))
    }

    pub fn summary(&self) -> String {
        let item = &self.0;
        let label = match &item.source {
            Source::Text(value) => {
                let preview: String = value.chars().take(48).collect();
                let end = if preview.len() < value.len() {
                    "…"
                } else {
                    ""
                };
                format!("文字「{preview}{end}」")
            }
            Source::File(..) => item.name.clone(),
        };
        format!("{label} · {} 字节", item.byte_size)
    }

    fn checked(&self) -> Result<Item, String> {
        if let Source::File(..) = self.0.source {
            open_source(&self.0).map_err(|e| format!("待发送文件已不可用：{e}"))?;
        }
        Ok(self.0.clone())
    }
}

impl Session {
    pub fn confirm_direct(
        &self,
        draft: &Prepared,
        target: &str,
        name: &str,
        address: &str,
    ) -> Result<String, String> {
        let peer = self
            .shared()
            .discovery
            .peers()
            .into_iter()
            .find(|p| p.id == target && p.name == name && p.addr.to_string() == address)
            .ok_or("目标已离线或设备信息已变更，请重新选择")?;
        self.queue_direct(peer, draft.checked()?)
    }

    pub fn confirm_public(&self, draft: &Prepared, pin: &str, url: &str) -> Result<(), String> {
        self.publish(draft.checked()?, Some((pin, url)))
    }

    pub fn prepare_file(&self, path: PathBuf) -> Result<Prepared, String> {
        let shared = self.shared();
        let meta = path.metadata().map_err(|e| format!("文件不可用：{e}"))?;
        if !meta.is_file() || meta.len() > shared.limit() {
            return Err("请选择大小限制内的普通文件".into());
        }
        let suffix = path
            .extension()
            .map(|ext| format!(".{}", ext.to_string_lossy()))
            .unwrap_or_default();
        let mut output = tempfile::Builder::new()
            .suffix(&suffix)
            .tempfile_in(&shared.temp)
            .map_err(|e| e.to_string())?;
        let source = File::open(&path).map_err(|e| e.to_string())?;
        let modified = meta.modified().map_err(|e| e.to_string())?;
        copy_checked(source, &mut output, meta.len(), modified, &shared.shutdown)
            .map_err(|e| format!("准备文件失败：{e}"))?;
        let mut draft = self.prepare_temp(output.into_temp_path())?;
        draft.0.name = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        Ok(draft)
    }

    pub fn prepare_temp(&self, path: tempfile::TempPath) -> Result<Prepared, String> {
        let metadata = path.metadata().map_err(|e| e.to_string())?;
        let size = metadata.len();
        if size > self.shared().limit() {
            return Err("超过单文件传输上限".into());
        }
        let modified = metadata.modified().map_err(|e| e.to_string())?;
        let mut item = Item::file(
            path.to_path_buf(),
            image_type(&path).is_some(),
            size,
            modified,
            "outbound",
        );
        item.temporary = Some(Arc::new(path));
        Ok(Prepared(item))
    }

    pub fn add_folder(&self, path: PathBuf) -> Result<(), String> {
        self.add(self.prepare_folder(path)?.0)
    }

    pub fn prepare_folder(&self, path: PathBuf) -> Result<Prepared, String> {
        let name = path.file_name().ok_or("请选择文件夹")?.to_string_lossy();
        let name = fs_util::clean_name(&name);
        let shared = self.shared();
        let metadata = path.symlink_metadata().map_err(|e| e.to_string())?;
        if !metadata.is_dir() || linked(&metadata) {
            return Err("请选择普通文件夹".into());
        }
        let root = path.canonicalize().map_err(|e| e.to_string())?;
        if shared.temp.starts_with(&root) {
            return Err("请勿选择包含会话临时目录的文件夹".into());
        }
        let mut output = tempfile::Builder::new()
            .suffix(".zip")
            .tempfile_in(&shared.temp)
            .map_err(|e| e.to_string())?;
        {
            let mut folder = FolderWriter {
                zip: ZipWriter::new(output.as_file_mut()),
                cancelled: &shared.shutdown,
                remaining: shared.limit(),
                entries: 0,
                names: 0,
            };
            folder
                .append(&root, name.clone(), 0)
                .map_err(|e| format!("打包失败：{e}"))?;
            folder.zip.finish().map_err(|e| e.to_string())?;
        }
        // Windows finalizes the last write timestamp when the handle closes.
        let mut draft = self.prepare_temp(output.into_temp_path())?;
        draft.0.name = format!("{name}.zip");
        Ok(draft)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[tokio::test]
    async fn folder_preserves_tree_and_releases_its_snapshot() {
        let session = Session::start_loopback(LanShareConfig::default(), |_| {}).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("演示");
        fs::create_dir_all(root.join("空目录")).unwrap();
        fs::write(root.join("中文.txt"), b"hello").unwrap();
        session.add_folder(root.clone()).unwrap();
        let state = session.snapshot();
        let id = state["items"][0]["id"].as_str().unwrap();
        assert_eq!(state["items"][0]["name"], "演示.zip");
        let path = session.path(id).unwrap();
        {
            let mut zip = zip::ZipArchive::new(File::open(&path).unwrap()).unwrap();
            assert!(zip.by_name("演示/空目录/").unwrap().is_dir());
            let text = std::io::read_to_string(zip.by_name("演示/中文.txt").unwrap()).unwrap();
            assert_eq!(text, "hello");
        }
        session.remove(&[id.into()]).unwrap();
        assert!(!path.exists());
        assert!(root.join("中文.txt").exists());
    }

    #[tokio::test]
    async fn selection_stream_handles_duplicate_names_and_changed_sources() {
        let session = Session::start_loopback(LanShareConfig::default(), |_| {}).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("测试.txt");
        fs::write(&path, b"abc").unwrap();
        for _ in 0..2 {
            session.add_file(path.clone()).unwrap();
        }
        let items: Vec<_> = session
            .shared()
            .state
            .lock()
            .unwrap()
            .items
            .iter()
            .cloned()
            .collect();
        let mut bytes = Vec::new();
        let cancel = CancellationToken::new();
        write_selection(&mut bytes, &items, &cancel).unwrap();
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        assert_eq!(zip.len(), 2);
        for name in ["测试.txt", "1-测试.txt"] {
            assert_eq!(
                std::io::read_to_string(zip.by_name(name).unwrap()).unwrap(),
                "abc"
            );
        }
        fs::write(path, b"changed").unwrap();
        assert!(write_selection(io::sink(), &items, &cancel).is_err());
    }
}
