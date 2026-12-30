use std::path::{Path, PathBuf};

#[cfg(windows)]
#[path = "windows/share_confirm.rs"]
mod share_confirm;

const MAX_BYTES: usize = 32 * 1024 * 1024;
const MAX_PIXELS: u32 = 16_000_000;
const MAX_EDGE: u32 = 16_384;

// Limit concurrent full-resolution decodes.
static DECODER: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub struct Incoming<'a> {
    pub sender: &'a str,
    pub ip: std::net::IpAddr,
    pub name: &'a str,
    pub size: u64,
    pub text: bool,
    pub deadline: std::time::Instant,
}

impl Incoming<'_> {
    fn device(&self) -> &str {
        let device = self.sender.trim_end_matches('.');
        device
            .get(..device.len().saturating_sub(6))
            .filter(|prefix| {
                !prefix.is_empty() && device[prefix.len()..].eq_ignore_ascii_case(".local")
            })
            .unwrap_or(device)
    }

    fn size_label(&self) -> String {
        for (unit, bytes) in [("GB", 1 << 30), ("MB", 1 << 20), ("KB", 1024)] {
            if self.size >= bytes {
                return format!("{:.2} {unit}", self.size as f64 / bytes as f64);
            }
        }
        format!("{} 字节", self.size)
    }

    #[cfg(any(windows, test))]
    fn kind(&self) -> &'static str {
        if self.text {
            return "文字";
        }
        let extension = self
            .name
            .rsplit_once('.')
            .map(|(_, ext)| ext)
            .unwrap_or_default();
        match extension.to_ascii_lowercase().as_str() {
            "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif" | "heic" | "heif" | "avif" | "tiff" => {
                "图片"
            }
            "zip" | "rar" | "7z" | "tar" | "gz" | "xz" | "bz2" => "压缩包",
            _ => "文件",
        }
    }

    fn summary(&self) -> String {
        format!(
            "{}（{}）请求发送\n{} · {}",
            self.device(),
            self.ip,
            self.name,
            self.size_label()
        )
    }
}

#[cfg(any(windows, test))]
fn fit_filename(value: &str, mut fits: impl FnMut(&str) -> bool) -> String {
    if fits(value) {
        return value.to_owned();
    }
    let chars: Vec<_> = value.chars().collect();
    let extension = value
        .rsplit_once('.')
        .map_or(0, |(_, ext)| ext.chars().count() + 1);
    let mut low = 0;
    let mut high = chars.len();
    let mut best = String::from("…");
    while low < high {
        let keep = (low + high) / 2;
        let suffix = (keep / 3).max(extension).min(keep);
        let mut candidate: String = chars[..keep - suffix].iter().collect();
        candidate.push('…');
        candidate.extend(&chars[chars.len() - suffix..]);
        if fits(&candidate) {
            best = candidate;
            low = keep + 1;
        } else {
            high = keep;
        }
    }
    best
}

/// Call on the main UI thread. The deadline includes time spent waiting for UI dispatch.
pub fn confirm_incoming(request: &Incoming<'_>, _owner: Option<*mut std::ffi::c_void>) -> bool {
    static ACTIVE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let Ok(_guard) = ACTIVE.try_lock() else {
        return false;
    };
    let timeout = request
        .deadline
        .saturating_duration_since(std::time::Instant::now());
    if timeout.is_zero() {
        return false;
    }
    #[cfg(target_os = "macos")]
    let accepted = mac::confirm(&request.summary(), timeout);
    #[cfg(windows)]
    let accepted = share_confirm::confirm(request, _owner);
    #[cfg(not(any(windows, target_os = "macos")))]
    let accepted = false;
    accepted && std::time::Instant::now() < request.deadline
}

pub fn paste() -> crate::PasteboardSnapshot {
    crate::pasteboard_snapshot(crate::PasteboardLimits {
        png_bytes: MAX_BYTES,
        raw_bytes: MAX_PIXELS as usize * 4 + 1024 * 1024,
        pixels: MAX_PIXELS as usize,
        edge: MAX_EDGE,
    })
}

fn rgba_len(width: u32, height: u32) -> Option<usize> {
    if width == 0 || height == 0 || width > MAX_EDGE || height > MAX_EDGE {
        return None;
    }
    let pixels = width * height;
    (pixels <= MAX_PIXELS).then_some(pixels as usize * 4)
}

/// Decode the first photo at its displayed orientation into straight-alpha sRGB RGBA.
pub fn decode_photo(path: &Path) -> Option<(Vec<u8>, u32, u32)> {
    if !valid_file(path) {
        return None;
    }
    let _guard = DECODER.lock().ok()?;
    #[cfg(target_os = "macos")]
    return mac::decode(path);
    #[cfg(windows)]
    return win::decode(path);
    #[cfg(not(any(windows, target_os = "macos")))]
    None
}

fn valid_file(path: &Path) -> bool {
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.len() > 0 && m.len() <= MAX_BYTES as u64)
}

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::{c_char, c_void, CStr, CString, OsStr};
    use std::os::unix::ffi::OsStrExt;
    use std::path::{Path, PathBuf};

    extern "C" {
        fn inkcap_confirm_incoming(summary: *const c_char, seconds: f64) -> bool;
        fn inkcap_decode_photo(
            path: *const c_char,
            max_bytes: usize,
            ctx: *mut c_void,
            allocate: extern "C" fn(*mut c_void, u32, u32) -> *mut u8,
        ) -> bool;
        fn inkcap_pick_share_files(
            folders: bool,
            ctx: *mut c_void,
            add: extern "C" fn(*mut c_void, *const c_char),
        );
    }

    pub fn confirm(summary: &str, timeout: std::time::Duration) -> bool {
        CString::new(summary).is_ok_and(|text| unsafe {
            inkcap_confirm_incoming(text.as_ptr(), timeout.as_secs_f64())
        })
    }

    pub fn decode(path: &Path) -> Option<(Vec<u8>, u32, u32)> {
        type Photo = (Vec<u8>, u32, u32);
        extern "C" fn allocate(ctx: *mut c_void, width: u32, height: u32) -> *mut u8 {
            let Some(len) = super::rgba_len(width, height) else {
                return std::ptr::null_mut();
            };
            // ImageIO draws synchronously into this allocation before returning.
            let photo = unsafe { &mut *ctx.cast::<Photo>() };
            *photo = (vec![0; len], width, height);
            photo.0.as_mut_ptr()
        }
        let path = CString::new(path.as_os_str().as_bytes()).ok()?;
        let mut photo: Photo = (Vec::new(), 0, 0);
        let ok = unsafe {
            inkcap_decode_photo(
                path.as_ptr(),
                super::MAX_BYTES,
                std::ptr::from_mut(&mut photo).cast(),
                allocate,
            )
        };
        ok.then_some(photo)
    }

    pub fn select_paths(folders: bool) -> Vec<PathBuf> {
        extern "C" fn add(ctx: *mut c_void, path: *const c_char) {
            // NSOpenPanel invokes this synchronously while paths and the URL are live.
            unsafe {
                let bytes = CStr::from_ptr(path).to_bytes();
                (*ctx.cast::<Vec<PathBuf>>()).push(PathBuf::from(OsStr::from_bytes(bytes)));
            }
        }
        let mut paths = Vec::<PathBuf>::new();
        unsafe { inkcap_pick_share_files(folders, std::ptr::from_mut(&mut paths).cast(), add) };
        paths
    }
}

#[cfg(target_os = "macos")]
use mac::select_paths;
pub fn pick_files() -> Vec<PathBuf> {
    select_paths(false)
}

pub fn pick_folders() -> Vec<PathBuf> {
    select_paths(true)
}

#[cfg(windows)]
fn select_paths(folders: bool) -> Vec<PathBuf> {
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
        COINIT_APARTMENTTHREADED,
    };
    use windows::Win32::UI::Shell::{
        FileOpenDialog, IFileOpenDialog, FOS_ALLOWMULTISELECT, FOS_FORCEFILESYSTEM,
        FOS_PICKFOLDERS, SIGDN_FILESYSPATH,
    };
    unsafe {
        let initialized = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let result = (|| -> windows::core::Result<Vec<PathBuf>> {
            let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_ALL)?;
            let mut options = dialog.GetOptions()? | FOS_ALLOWMULTISELECT | FOS_FORCEFILESYSTEM;
            if folders {
                options |= FOS_PICKFOLDERS;
            }
            dialog.SetOptions(options)?;
            dialog.Show(None)?;
            let items = dialog.GetResults()?;
            let mut paths = Vec::new();
            for index in 0..items.GetCount()? {
                let name = items.GetItemAt(index)?.GetDisplayName(SIGDN_FILESYSPATH)?;
                let path = name.to_string();
                CoTaskMemFree(Some(name.0.cast()));
                if let Ok(path) = path {
                    paths.push(PathBuf::from(path));
                }
            }
            Ok(paths)
        })();
        if initialized {
            CoUninitialize();
        }
        result.unwrap_or_default()
    }
}

#[cfg(windows)]
mod win {
    use std::path::Path;
    use windows::core::HSTRING;
    use windows::Graphics::Imaging::{
        BitmapAlphaMode, BitmapDecoder, BitmapPixelFormat, BitmapTransform, ColorManagementMode,
        ExifOrientationMode,
    };
    use windows::Storage::{FileAccessMode, Streams::FileRandomAccessStream};
    use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
    use windows::Win32::System::WinRT::{RoInitialize, RoUninitialize, RO_INIT_MULTITHREADED};

    struct Apartment;

    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { RoUninitialize() };
        }
    }

    pub fn decode(path: &Path) -> Option<(Vec<u8>, u32, u32)> {
        let run = || {
            unsafe { RoInitialize(RO_INIT_MULTITHREADED) }?;
            let _apartment = Apartment;
            Ok::<_, windows::core::Error>(read_photo(path))
        };
        match run() {
            Ok(photo) => photo,
            Err(error) if error.code() == RPC_E_CHANGED_MODE => {
                // WinRT async operations must be joined outside the UI apartment.
                std::thread::scope(|scope| scope.spawn(run).join().ok()?.ok()?)
            }
            Err(_) => None,
        }
    }

    fn read_photo(path: &Path) -> Option<(Vec<u8>, u32, u32)> {
        let path = std::path::absolute(path).ok()?;
        let stream = FileRandomAccessStream::OpenAsync(
            &HSTRING::from(path.as_os_str()),
            FileAccessMode::Read,
        )
        .ok()?
        .join()
        .ok()?;
        if stream.Size().ok()? > super::MAX_BYTES as u64 {
            return None;
        }
        let decoder = BitmapDecoder::CreateAsync(&stream).ok()?.join().ok()?;
        let raw = (decoder.PixelWidth().ok()?, decoder.PixelHeight().ok()?);
        let (width, height) = (
            decoder.OrientedPixelWidth().ok()?,
            decoder.OrientedPixelHeight().ok()?,
        );
        super::rgba_len(raw.0, raw.1)?;
        let transform = BitmapTransform::new().ok()?;
        let len = super::rgba_len(width, height)?;
        let provider = decoder
            .GetPixelDataTransformedAsync(
                BitmapPixelFormat::Rgba8,
                BitmapAlphaMode::Straight,
                &transform,
                ExifOrientationMode::RespectExifOrientation,
                ColorManagementMode::ColorManageToSRgb,
            )
            .ok()?
            .join()
            .ok()?;
        drop(decoder);
        let pixels = provider.DetachPixelData().ok()?;
        (pixels.len() == len).then(|| (pixels.to_vec(), width, height))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn incoming_details_and_long_names() {
        let mut request = Incoming {
            sender: "我的电脑.LOCAL.",
            ip: "192.168.1.25".parse().unwrap(),
            name: "文字",
            size: 33,
            text: true,
            deadline: std::time::Instant::now(),
        };
        assert_eq!(request.device(), "我的电脑");
        assert_eq!(request.size_label(), "33 字节");
        assert_eq!(request.kind(), "文字");
        assert!(!confirm_incoming(&request, None));
        request.text = false;
        request.name = "截图📷一二三四五六七八.PNG";
        request.size = 1536;
        assert_eq!(request.size_label(), "1.50 KB");
        assert_eq!(request.kind(), "图片");
        let short = fit_filename(request.name, |s| s.chars().count() <= 9);
        assert_eq!(short, "截图📷一….PNG");
        assert_eq!(fit_filename("a&b.zip", |_| true), "a&b.zip");
        request.name = "项目.zip";
        assert_eq!(request.kind(), "压缩包");
        request.name = "图片.png.exe";
        assert_eq!(request.kind(), "文件");
    }

    #[test]
    fn image_budgets() {
        assert_eq!(rgba_len(4000, 4000), Some(64_000_000));
        assert_eq!(rgba_len(4001, 4000), None);
        assert_eq!(rgba_len(16385, 1), None);
        assert_eq!(rgba_len(0, 1), None);
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn straight_alpha_and_file_limit() {
        // A half-transparent red pixel.
        let png = [
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1,
            8, 6, 0, 0, 0, 31, 21, 196, 137, 0, 0, 0, 13, 73, 68, 65, 84, 120, 156, 99, 248, 207,
            192, 208, 0, 0, 4, 129, 1, 128, 44, 85, 206, 176, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66,
            96, 130,
        ];
        let path = std::env::temp_dir().join(format!("inkcap-alpha-{}.png", std::process::id()));
        std::fs::write(&path, png).unwrap();
        let photo = decode_photo(&path);
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(MAX_BYTES as u64 + 1)
            .unwrap();
        let oversized = decode_photo(&path);
        std::fs::remove_file(path).unwrap();
        assert_eq!(photo, Some((vec![255, 0, 0, 128], 1, 1)));
        assert!(oversized.is_none());
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn rotates_photo_using_orientation_tag() {
        // A single RGB TIFF strip, red then blue, rotated 90 degrees clockwise.
        let mut tiff = b"II*\0\x08\0\0\0\x0b\0".to_vec();
        for (tag, kind, count, value) in [
            (256u16, 4u16, 1u32, 2u32),
            (257, 4, 1, 1),
            (258, 3, 3, 146),
            (259, 3, 1, 1),
            (262, 3, 1, 2),
            (273, 4, 1, 152),
            (274, 3, 1, 6),
            (277, 3, 1, 3),
            (278, 4, 1, 1),
            (279, 4, 1, 6),
            (284, 3, 1, 1),
        ] {
            tiff.extend(tag.to_le_bytes());
            tiff.extend(kind.to_le_bytes());
            tiff.extend(count.to_le_bytes());
            tiff.extend(value.to_le_bytes());
        }
        tiff.extend([0, 0, 0, 0, 8, 0, 8, 0, 8, 0, 255, 0, 0, 0, 0, 255]);
        let path = std::env::temp_dir().join(format!("inkcap-rotate-{}.tiff", std::process::id()));
        std::fs::write(&path, tiff).unwrap();
        let photo = decode_photo(&path);
        std::fs::remove_file(path).unwrap();
        assert_eq!(photo, Some((vec![255, 0, 0, 255, 0, 0, 255, 255], 1, 2)));
    }
}
