use std::path::{Path, PathBuf};

const MAX_BYTES: usize = 32 * 1024 * 1024;
const MAX_PIXELS: u32 = 16_000_000;
const MAX_EDGE: u32 = 16_384;

// Full images and thumbnails share the same native decoders across WebView and HTTP jobs.
static DECODER: std::sync::Mutex<()> = std::sync::Mutex::new(());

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
    return win::decode(path, false);
    #[cfg(not(any(windows, target_os = "macos")))]
    None
}

fn valid_file(path: &Path) -> bool {
    path.metadata()
        .is_ok_and(|m| m.is_file() && m.len() > 0 && m.len() <= MAX_BYTES as u64)
}

#[cfg(any(windows, test))]
fn thumbnail_size(width: u32, height: u32) -> Option<(u32, u32)> {
    let edge = width.max(height);
    if width == 0 || height == 0 || edge > MAX_EDGE || width * height > 64_000_000 {
        return None;
    }
    if edge <= 240 {
        return Some((width, height));
    }
    let scale = |size: u32| ((size * 240 + edge / 2) / edge).max(1);
    Some((scale(width), scale(height)))
}

#[cfg(windows)]
pub fn thumbnail(path: &Path) -> Option<Vec<u8>> {
    if !valid_file(path) {
        return None;
    }
    let _guard = DECODER.lock().ok()?;
    let (rgba, width, height) = win::decode(path, true)?;
    let small = image::RgbaImage::from_raw(width, height, rgba)?;
    let rgb = image::DynamicImage::ImageRgba8(small).into_rgb8();
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 78)
        .encode_image(&rgb)
        .ok()?;
    Some(jpeg)
}

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::{c_char, c_void, CStr, CString, OsStr};
    use std::os::unix::ffi::OsStrExt;
    use std::path::{Path, PathBuf};

    extern "C" {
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
        fn inkcap_share_thumbnail(
            path: *const c_char,
            ctx: *mut c_void,
            output: extern "C" fn(*mut c_void, *const u8, usize),
        );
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

    pub fn thumbnail(path: &Path) -> Option<Vec<u8>> {
        if !super::valid_file(path) {
            return None;
        }
        extern "C" fn output(ctx: *mut c_void, data: *const u8, len: usize) {
            // Copy the encoded thumbnail before the native autorelease pool drains.
            unsafe {
                (*ctx.cast::<Vec<u8>>()).extend_from_slice(std::slice::from_raw_parts(data, len));
            }
        }
        let path = CString::new(path.as_os_str().as_bytes()).ok()?;
        let _guard = super::DECODER.lock().ok()?;
        let mut bytes = Vec::<u8>::new();
        unsafe {
            inkcap_share_thumbnail(path.as_ptr(), std::ptr::from_mut(&mut bytes).cast(), output)
        };
        (!bytes.is_empty()).then_some(bytes)
    }
}

#[cfg(target_os = "macos")]
use mac::select_paths;
#[cfg(target_os = "macos")]
pub use mac::thumbnail;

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

    pub fn decode(path: &Path, thumbnail: bool) -> Option<(Vec<u8>, u32, u32)> {
        let run = || {
            unsafe { RoInitialize(RO_INIT_MULTITHREADED) }?;
            let _apartment = Apartment;
            Ok::<_, windows::core::Error>(read_photo(path, thumbnail))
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

    fn read_photo(path: &Path, thumbnail: bool) -> Option<(Vec<u8>, u32, u32)> {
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
        let oriented = (
            decoder.OrientedPixelWidth().ok()?,
            decoder.OrientedPixelHeight().ok()?,
        );
        let transform = BitmapTransform::new().ok()?;
        // WinRT scales before applying EXIF rotation. Request only the scaled buffer.
        let (width, height) = if thumbnail {
            let (w, h) = super::thumbnail_size(raw.0, raw.1)?;
            transform.SetScaledWidth(w).ok()?;
            transform.SetScaledHeight(h).ok()?;
            super::thumbnail_size(oriented.0, oriented.1)?
        } else {
            super::rgba_len(raw.0, raw.1)?;
            oriented
        };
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
    fn image_budgets_and_thumbnail_scaling() {
        assert_eq!(rgba_len(4000, 4000), Some(64_000_000));
        assert_eq!(rgba_len(4001, 4000), None);
        assert_eq!(rgba_len(16385, 1), None);
        assert_eq!(rgba_len(0, 1), None);
        assert_eq!(thumbnail_size(8000, 8000), Some((240, 240)));
        assert_eq!(thumbnail_size(8001, 8000), None);
        assert_eq!(thumbnail_size(1, 16384), Some((1, 240)));
        assert_eq!(thumbnail_size(1200, 800), Some((240, 160)));
        assert_eq!(thumbnail_size(123, 45), Some((123, 45)));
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
        let jpeg = thumbnail(&path);
        std::fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_len(MAX_BYTES as u64 + 1)
            .unwrap();
        let oversized = decode_photo(&path);
        std::fs::remove_file(path).unwrap();
        assert_eq!(photo, Some((vec![255, 0, 0, 128], 1, 1)));
        assert!(jpeg.unwrap().starts_with(&[0xff, 0xd8]));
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
