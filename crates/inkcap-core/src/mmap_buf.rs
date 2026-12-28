use std::ptr::NonNull;
use std::slice;

use crate::geometry::Rect;

/// Anonymous memory-mapped RGBA frame buffer.
///
/// On Unix, memory is obtained directly from the OS via `mmap(MAP_PRIVATE | MAP_ANON)`
/// and immediately returned on `Drop` via `munmap`. This avoids allocator retention
/// of large 4K/5K capture buffers after a screenshot finishes.
pub struct MmapFrameBuffer {
    ptr: NonNull<u8>,
    len: usize,
    is_mmap: bool,
    width: u32,
    height: u32,
    scale_factor: f64,
}

// Safety: MmapFrameBuffer owns its unique allocation exclusively.
unsafe impl Send for MmapFrameBuffer {}
unsafe impl Sync for MmapFrameBuffer {}

impl MmapFrameBuffer {
    /// Allocate a zeroed anonymous mmap buffer large enough for `width * height * 4` bytes.
    pub fn allocate(width: u32, height: u32, scale_factor: f64) -> Result<Self, String> {
        let len = (width as usize)
            .checked_mul(height as usize)
            .and_then(|px| px.checked_mul(4))
            .ok_or_else(|| "frame buffer size overflow".to_string())?;

        if len == 0 {
            return Err("frame buffer cannot have zero size".to_string());
        }

        #[cfg(unix)]
        unsafe {
            let addr = libc::mmap(
                std::ptr::null_mut(),
                len,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANON,
                -1,
                0,
            );
            if addr == libc::MAP_FAILED {
                return Err(format!(
                    "mmap({len}) failed: {}",
                    std::io::Error::last_os_error()
                ));
            }
            let ptr = NonNull::new(addr as *mut u8)
                .ok_or_else(|| "mmap returned null pointer".to_string())?;
            Ok(Self {
                ptr,
                len,
                is_mmap: true,
                width,
                height,
                scale_factor,
            })
        }

        #[cfg(windows)]
        unsafe {
            use windows::Win32::System::Memory::{
                VirtualAlloc, MEM_COMMIT, MEM_RESERVE, PAGE_READWRITE,
            };
            let addr = VirtualAlloc(None, len, MEM_COMMIT | MEM_RESERVE, PAGE_READWRITE);
            let ptr = NonNull::new(addr as *mut u8).ok_or_else(|| {
                format!(
                    "VirtualAlloc({len}) failed: {}",
                    std::io::Error::last_os_error()
                )
            })?;
            Ok(Self {
                ptr,
                len,
                is_mmap: true,
                width,
                height,
                scale_factor,
            })
        }

        #[cfg(all(not(unix), not(windows)))]
        {
            let mut v = vec![0u8; len].into_boxed_slice();
            let raw = v.as_mut_ptr();
            std::mem::forget(v);
            let ptr = NonNull::new(raw).ok_or_else(|| "allocation returned null".to_string())?;
            Ok(Self {
                ptr,
                len,
                is_mmap: false,
                width,
                height,
                scale_factor,
            })
        }
    }

    /// Copy RGBA bytes into a freshly allocated OS-backed frame buffer.
    pub fn from_rgba(
        width: u32,
        height: u32,
        scale_factor: f64,
        data: &[u8],
    ) -> Result<Self, String> {
        let buf = Self::allocate(width, height, scale_factor)?;
        if data.len() != buf.len {
            return Err(format!(
                "rgba length mismatch: expected {}, got {}",
                buf.len,
                data.len()
            ));
        }
        unsafe {
            std::ptr::copy_nonoverlapping(data.as_ptr(), buf.ptr.as_ptr(), buf.len);
        }
        Ok(buf)
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn scale_factor(&self) -> f64 {
        self.scale_factor
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn is_mmap_backed(&self) -> bool {
        self.is_mmap
    }

    pub fn as_slice(&self) -> &[u8] {
        unsafe { slice::from_raw_parts(self.ptr.as_ptr(), self.len) }
    }

    pub fn as_mut_slice(&mut self) -> &mut [u8] {
        unsafe { slice::from_raw_parts_mut(self.ptr.as_ptr(), self.len) }
    }

    /// Read a single RGBA pixel at physical coordinates `(px, py)`.
    pub fn pixel_at(&self, px: u32, py: u32) -> Option<[u8; 4]> {
        if px >= self.width || py >= self.height {
            return None;
        }
        let idx = ((py as usize) * (self.width as usize) + (px as usize)) * 4;
        let data = self.as_slice();
        Some([data[idx], data[idx + 1], data[idx + 2], data[idx + 3]])
    }
}

impl Drop for MmapFrameBuffer {
    fn drop(&mut self) {
        if self.len == 0 {
            return;
        }
        #[cfg(unix)]
        if self.is_mmap {
            unsafe {
                let _ = libc::munmap(self.ptr.as_ptr() as *mut libc::c_void, self.len);
            }
            return;
        }

        #[cfg(windows)]
        if self.is_mmap {
            unsafe {
                use windows::Win32::System::Memory::{VirtualFree, MEM_RELEASE};
                let _ = VirtualFree(self.ptr.as_ptr() as *mut std::ffi::c_void, 0, MEM_RELEASE);
            }
            return;
        }

        #[cfg(all(not(unix), not(windows)))]
        if !self.is_mmap {
            unsafe {
                let _ = Vec::from_raw_parts(self.ptr.as_ptr(), self.len, self.len);
            }
        }
    }
}

/// Captured snapshot of one physical display.
pub struct DisplayFrame {
    pub id: u32,
    pub name: String,
    pub logical_rect: Rect,
    pub physical_width: u32,
    pub physical_height: u32,
    pub scale_factor: f64,
    pub buffer: MmapFrameBuffer,
}

impl DisplayFrame {
    pub fn pixel_at_logical(&self, lx: f64, ly: f64) -> Option<[u8; 4]> {
        let px = ((lx * self.scale_factor).round()).max(0.0) as u32;
        let py = ((ly * self.scale_factor).round()).max(0.0) as u32;
        self.buffer.pixel_at(px, py)
    }

    /// Crop a logical rectangle into a tightly packed RGBA buffer in physical resolution.
    pub fn crop_logical_rgba(&self, logical: Rect) -> (Vec<u8>, u32, u32) {
        let norm = logical.normalized();
        let x0 = ((norm.x * self.scale_factor).round().max(0.0) as u32).min(self.physical_width);
        let y0 = ((norm.y * self.scale_factor).round().max(0.0) as u32).min(self.physical_height);
        let x1 = (((norm.x + norm.w) * self.scale_factor).round().max(0.0) as u32)
            .min(self.physical_width);
        let y1 = (((norm.y + norm.h) * self.scale_factor).round().max(0.0) as u32)
            .min(self.physical_height);

        let cw = x1.saturating_sub(x0).max(1);
        let ch = y1.saturating_sub(y0).max(1);
        let mut out = vec![0u8; (cw as usize) * (ch as usize) * 4];
        let src = self.buffer.as_slice();
        let src_stride = (self.physical_width as usize) * 4;
        let dst_stride = (cw as usize) * 4;

        for row in 0..ch as usize {
            let sy = (y0 as usize + row).min(self.physical_height.saturating_sub(1) as usize);
            let s_start = sy * src_stride + (x0 as usize) * 4;
            let copy_bytes = dst_stride.min(src_stride.saturating_sub((x0 as usize) * 4));
            let d_start = row * dst_stride;
            out[d_start..d_start + copy_bytes].copy_from_slice(&src[s_start..s_start + copy_bytes]);
        }
        (out, cw, ch)
    }
}
