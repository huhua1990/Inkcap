use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use image::{imageops, ImageBuffer, Rgba};
use inkcap_core::{AppConfig, Rect, SceneGraph};
use inkcap_render::{encode_image_with_options, export_editor_rgba, TextRenderer};
use tokio_util::sync::CancellationToken;

use crate::Screenshot;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Png,
    Jpeg(usize),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Crop {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct Settings {
    pub crop: Crop,
    pub size: (u32, u32),
    pub format: Format,
}

#[derive(Clone, Debug)]
pub struct Encoded {
    pub bytes: Arc<Vec<u8>>,
    pub ext: &'static str,
}

#[derive(Clone, Debug)]
pub struct Editable {
    pub source: Screenshot,
    pub scene: SceneGraph,
}

#[derive(Clone, Debug)]
pub struct Product {
    pub editable: Option<Arc<Editable>>,
    pub image: Screenshot,
    pub file: Encoded,
    pub format: Option<Format>,
    pub defaults: Option<(inkcap_core::SaveFormat, bool)>,
}

impl Product {
    pub fn fits(&self) -> bool {
        match self.format {
            Some(Format::Jpeg(limit)) => self.file.bytes.len() <= limit,
            _ => true,
        }
    }

    pub fn save(&self, config: &AppConfig, seq: u32) -> Result<PathBuf, String> {
        if !self.fits() {
            return Err("成品仍超过目标大小".into());
        }
        let dir = config.expanded_save_dir();
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let name = config.render_filename(self.image.width, self.image.height, self.file.ext, seq);
        persist_copy(&dir.join(name), &self.file).map_err(|e| e.to_string())
    }
}

fn persist_copy(path: &Path, file: &Encoded) -> std::io::Result<PathBuf> {
    let mut temp = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    temp.write_all(&file.bytes)?;
    temp.as_file().sync_all()?;
    let stem = path.file_stem().unwrap().to_string_lossy();
    for index in 0..=u32::MAX {
        let candidate = if index == 0 {
            path.to_owned()
        } else {
            path.with_file_name(format!("{stem}-{index}.{}", file.ext))
        };
        match temp.persist_noclobber(&candidate) {
            Ok(_) => return Ok(candidate),
            Err(e) if e.error.kind() == std::io::ErrorKind::AlreadyExists => temp = e.file,
            Err(e) => return Err(e.error),
        }
    }
    Err(std::io::Error::other("无法分配文件名"))
}

fn checkpoint(token: &CancellationToken) -> Result<(), String> {
    if token.is_cancelled() {
        return Err("已取消".into());
    }
    Ok(())
}

fn validate(source: &Screenshot) -> Result<(), String> {
    let pixels = u64::from(source.width) * u64::from(source.height);
    if pixels == 0
        || pixels.checked_mul(4) != Some(source.rgba.len() as u64)
        || !source.scale.is_finite()
        || source.scale <= 0.0
    {
        return Err("无效图片".into());
    }
    Ok(())
}

fn composite(source: &Screenshot, scene: &SceneGraph) -> Arc<Vec<u8>> {
    if scene.is_empty() {
        return source.rgba.clone();
    }
    Arc::new(export_editor_rgba(
        &source.rgba,
        source.width,
        source.height,
        source.scale,
        scene,
        &TextRenderer::load_system(),
    ))
}

pub fn rotate(
    source: &Screenshot,
    scene: &SceneGraph,
    clockwise: bool,
) -> Result<Editable, String> {
    validate(source)?;
    let Screenshot {
        width,
        height,
        scale,
        ..
    } = *source;
    let pixels = ImageBuffer::<Rgba<u8>, _>::from_raw(width, height, source.rgba.as_slice())
        .ok_or("无效图片")?;
    let rotated = if clockwise {
        imageops::rotate90(&pixels)
    } else {
        imageops::rotate270(&pixels)
    };
    let bounds = Rect::new(0., 0., width as f64 / scale, height as f64 / scale);
    Ok(Editable {
        source: Screenshot::new(rotated.into_raw(), height, width, scale),
        scene: scene.transformed_uncropped(bounds, 1., if clockwise { 1 } else { -1 }),
    })
}

pub fn prepare(
    source: Screenshot,
    scene: SceneGraph,
    settings: Option<Settings>,
    config: &AppConfig,
    token: &CancellationToken,
) -> Result<Product, String> {
    checkpoint(token)?;
    validate(&source)?;
    let Screenshot {
        width,
        height,
        scale,
        ..
    } = source;
    let Some(settings) = settings else {
        let pixels = composite(&source, &scene);
        checkpoint(token)?;
        let (bytes, ext, w, h) = encode_image_with_options(
            &pixels,
            width,
            height,
            scale,
            config.general.save_format,
            config.general.downscale_retina_1x,
        )
        .map_err(|e| e.to_string())?;
        let image = if (w, h) == (width, height) && ext == "png" {
            Screenshot::new(pixels, width, height, scale)
        } else {
            decode(
                &bytes,
                if (w, h) == (width, height) {
                    scale
                } else {
                    1.0
                },
            )?
        };
        checkpoint(token)?;
        return Ok(Product {
            editable: None,
            image,
            file: Encoded {
                bytes: Arc::new(bytes),
                ext,
            },
            format: None,
            defaults: Some((
                config.general.save_format,
                config.general.downscale_retina_1x,
            )),
        });
    };
    let Crop { x, y, w, h } = settings.crop;
    let (ow, oh) = settings.size;
    if w == 0
        || h == 0
        || w > width
        || h > height
        || x > width - w
        || y > height - h
        || ow == 0
        || oh == 0
        || ow > 65535
        || oh > 65535
        || u64::from(ow) * u64::from(oh) > 40_000_000
    {
        return Err("尺寸无效或超过 4000 万像素".into());
    }
    // Resolve privacy in source pixels before a resize filter samples neighbours.
    let (source, scene) = if scene
        .items()
        .iter()
        .any(inkcap_core::Annotation::is_privacy)
    {
        inkcap_render::exporter::flatten_privacy(&source, &scene)
    } else {
        (source, scene)
    };
    checkpoint(token)?;
    let base = if (width, height) == (w, h) && (w, h) == (ow, oh) {
        source.rgba
    } else {
        let pixels = ImageBuffer::<Rgba<u8>, _>::from_raw(width, height, source.rgba.as_slice())
            .ok_or("无效图片")?;
        let crop = imageops::crop_imm(&pixels, x, y, w, h);
        let result = if (w, h) == (ow, oh) {
            use image::GenericImage;
            let mut output = image::RgbaImage::new(w, h);
            output.copy_from(&*crop, 0, 0).map_err(|e| e.to_string())?;
            output
        } else {
            imageops::resize(&*crop, ow, oh, imageops::FilterType::Triangle)
        };
        Arc::new(result.into_raw())
    };
    checkpoint(token)?;
    let bounds = Rect::new(
        x as f64 / scale,
        y as f64 / scale,
        w as f64 / scale,
        h as f64 / scale,
    );
    // The longer edge is less sensitive to rounding the proportional size.
    let ratio = if w >= h {
        ow as f64 / w as f64
    } else {
        oh as f64 / h as f64
    };
    let transformed = if (w, h) == (width, height) {
        scene.transformed_uncropped(bounds, scale * ratio, 0)
    } else {
        scene.transformed(bounds, scale * ratio, 0)
    };
    drop(scene);
    let editable = Arc::new(Editable {
        source: Screenshot::new(base, ow, oh, 1.),
        scene: transformed,
    });
    let pixels = composite(&editable.source, &editable.scene);
    checkpoint(token)?;
    let (bytes, ext, image) = match settings.format {
        Format::Png => {
            let mut bytes = Vec::new();
            use image::ImageEncoder;
            image::codecs::png::PngEncoder::new(&mut bytes)
                .write_image(&pixels, ow, oh, image::ExtendedColorType::Rgba8)
                .map_err(|e| e.to_string())?;
            (bytes, "png", Screenshot::new(pixels, ow, oh, 1.0))
        }
        Format::Jpeg(limit) => {
            let mut result = image::RgbaImage::from_raw(ow, oh, Arc::unwrap_or_clone(pixels))
                .ok_or("无效图片")?;
            for pixel in result.pixels_mut() {
                let alpha = u16::from(pixel[3]);
                for channel in &mut pixel.0[..3] {
                    *channel =
                        ((u16::from(*channel) * alpha + 255 * (255 - alpha) + 127) / 255) as u8;
                }
                pixel[3] = 255;
            }
            // Try the floor first. Keep the best actual fit across at most seven encodes.
            let mut best = Vec::new();
            let (mut low, mut high) = (45, 95);
            let mut quality = low;
            while low <= high {
                checkpoint(token)?;
                let mut bytes = Vec::new();
                image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, quality)
                    .encode_image(&result)
                    .map_err(|e| e.to_string())?;
                if bytes.len() <= limit {
                    best = bytes;
                    low = quality + 1;
                } else if quality == 45 {
                    best = bytes;
                    break;
                } else {
                    high = quality - 1;
                }
                quality = (low + high) / 2;
            }
            drop(result);
            checkpoint(token)?;
            let image = decode(&best, 1.0)?;
            (best, "jpg", image)
        }
    };
    checkpoint(token)?;
    Ok(Product {
        editable: Some(editable),
        image,
        file: Encoded {
            bytes: Arc::new(bytes),
            ext,
        },
        format: Some(settings.format),
        defaults: None,
    })
}

fn decode(bytes: &[u8], scale: f64) -> Result<Screenshot, String> {
    let image = image::load_from_memory(bytes)
        .map_err(|e| e.to_string())?
        .into_rgba8();
    let (w, h) = image.dimensions();
    Ok(Screenshot::new(image.into_raw(), w, h, scale))
}

#[cfg(test)]
mod tests {
    use super::*;
    use inkcap_core::{Annotation, Rect, StrokeSize};

    fn run(source: Screenshot, scene: SceneGraph, settings: Settings) -> Product {
        let mut config = AppConfig::default();
        config.general.downscale_retina_1x = true;
        config.general.save_format = inkcap_core::SaveFormat::Auto;
        prepare(
            source,
            scene,
            Some(settings),
            &config,
            &CancellationToken::new(),
        )
        .unwrap()
    }

    #[test]
    fn retina_crop_keeps_editable_objects_and_previews_the_encoded_scene() {
        let mut scene = SceneGraph::new();
        scene.push(Annotation::Rect {
            rect: Rect::new(30., 20., 20., 10.),
            color: [220, 30, 20, 255],
            size: StrokeSize::Medium,
            radius: 0.,
        });
        let image = Screenshot::new([10, 20, 30, 255].repeat(160 * 90), 160, 90, 2.);
        let crop = Crop {
            x: 54,
            y: 34,
            w: 52,
            h: 32,
        };
        let settings = Settings {
            crop,
            size: (26, 16),
            format: Format::Png,
        };
        let original = run(image.clone(), SceneGraph::new(), settings);
        let product = run(image.clone(), scene.clone(), settings);
        assert_ne!(original.file.bytes, product.file.bytes);
        let editable = product.editable.as_ref().unwrap();
        assert_eq!(editable.source.rgba, original.image.rgba);
        assert!(!editable.scene.can_undo());
        let Annotation::Rect { rect, .. } = editable.scene.items()[0] else {
            panic!()
        };
        assert_eq!(rect, Rect::new(3., 3., 20., 10.));
        assert_eq!(
            composite(&editable.source, &editable.scene),
            product.image.rgba
        );
        assert_eq!(
            decode(&product.file.bytes, 1.).unwrap().rgba,
            product.image.rgba
        );
        assert_eq!(image.rgba[0], 10);
    }

    #[test]
    fn rotations_move_pixels_and_logical_objects_together() {
        let rgba = (0..24).flat_map(|i| [i, 0, 0, 255]).collect::<Vec<_>>();
        let source = Screenshot::new(rgba, 6, 4, 2.);
        let mut scene = SceneGraph::new();
        scene.push(Annotation::Ellipse {
            rect: Rect::new(0., 0., 2., 1.),
            color: [255; 4],
            size: StrokeSize::Medium,
        });
        for (clockwise, first, expected) in [
            (true, 18, Rect::new(1., 0., 1., 2.)),
            (false, 5, Rect::new(0., 1., 1., 2.)),
        ] {
            let rotated = rotate(&source, &scene, clockwise).unwrap();
            assert_eq!((rotated.source.width, rotated.source.height), (4, 6));
            assert_eq!(rotated.source.rgba[0], first);
            assert_eq!(rotated.source.scale, 2.);
            assert!(!rotated.scene.can_undo());
            let Annotation::Ellipse { rect, .. } = rotated.scene.items()[0] else {
                panic!()
            };
            assert_eq!(rect, expected);
            let restored = rotate(&rotated.source, &rotated.scene, !clockwise).unwrap();
            assert_eq!(restored.source.rgba, source.rgba);
            assert_eq!(restored.scene.items(), scene.items());
        }
        assert!(rotate(&Screenshot::new(vec![], 6, 4, 2.), &scene, true).is_err());
    }

    #[test]
    fn masked_pixels_cannot_bleed_into_resized_neighbours() {
        let mut scene = SceneGraph::new();
        scene.push(Annotation::Solid {
            rect: Rect::new(2., 0., 4., 4.),
        });
        let settings = Settings {
            crop: Crop {
                x: 1,
                y: 0,
                w: 6,
                h: 4,
            },
            size: (3, 2),
            format: Format::Png,
        };
        let render = |red| {
            let mut pixels = [0, 0, 0, 255].repeat(8 * 4);
            for row in pixels.chunks_exact_mut(8 * 4) {
                for pixel in row[8..24].chunks_exact_mut(4) {
                    pixel[0] = red;
                }
            }
            run(Screenshot::new(pixels, 8, 4, 1.), scene.clone(), settings)
        };
        let masked = render(255);
        let baseline = render(0);
        assert_eq!(masked.file.bytes, baseline.file.bytes);
        let editable = masked.editable.unwrap();
        assert!(editable.scene.is_empty());
        assert_eq!(editable.source.rgba, baseline.image.rgba);
    }

    #[test]
    fn jpeg_checks_bytes_without_implicit_resize_and_previews_exact_file() {
        let mut seed = 7u32;
        let mut pixels = vec![255; 800 * 600 * 4];
        for p in pixels.chunks_exact_mut(4) {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            p[..3].copy_from_slice(&seed.to_le_bytes()[1..]);
        }
        let image = Screenshot::new(pixels, 800, 600, 2.);
        let mut settings = Settings {
            crop: Crop {
                x: 0,
                y: 0,
                w: 800,
                h: 600,
            },
            size: (800, 600),
            format: Format::Jpeg(500_000),
        };
        let product = run(image.clone(), SceneGraph::new(), settings);
        assert!(product.fits());
        assert!(product.file.bytes.len() <= 500_000);
        assert_eq!(product.file.ext, "jpg");
        assert_eq!(
            decode(&product.file.bytes, 1.).unwrap().rgba,
            product.image.rgba
        );
        settings.format = Format::Jpeg(1000);
        let over = run(image, SceneGraph::new(), settings);
        assert!(!over.fits());
        assert!(over.save(&AppConfig::default(), 1).is_err());
        assert!(over.file.bytes.len() > 1000);
        assert_eq!((over.image.width, over.image.height), (800, 600));
    }

    #[test]
    fn annotation_can_exceed_a_previously_met_limit() {
        let image = Screenshot::new(vec![255; 128 * 128 * 4], 128, 128, 1.);
        let settings = Settings {
            crop: Crop {
                x: 0,
                y: 0,
                w: 128,
                h: 128,
            },
            size: (128, 128),
            format: Format::Jpeg(2000),
        };
        let mut scene = SceneGraph::new();
        let original = run(image, scene.clone(), settings);
        assert!(original.fits());
        for offset in (0..60).step_by(5) {
            let p = offset as f64;
            scene.push(Annotation::Rect {
                rect: Rect::new(p, p, 128. - 2. * p, 128. - 2. * p),
                color: [0, 0, 0, 255],
                size: StrokeSize::Small,
                radius: 0.,
            });
        }
        let edited = run(original.image, scene, settings);
        assert!(!edited.fits());
        assert_eq!(edited.image.width, 128);
    }

    #[test]
    fn jpeg_uses_white_and_png_preserves_alpha() {
        let image = Screenshot::new([0, 0, 0, 0].repeat(16 * 8), 16, 8, 1.);
        let mut settings = Settings {
            crop: Crop {
                x: 0,
                y: 0,
                w: 16,
                h: 8,
            },
            size: (16, 8),
            format: Format::Png,
        };
        let png = run(image.clone(), SceneGraph::new(), settings);
        assert_eq!(png.image.rgba, image.rgba);
        settings.format = Format::Jpeg(500_000);
        let jpg = run(image, SceneGraph::new(), settings);
        assert!(jpg.image.rgba.iter().all(|&c| c >= 254));
    }

    #[test]
    fn cancelled_invalid_and_failed_exports_leave_no_partial_copy() {
        let image = Screenshot::new(vec![0; 4], 1, 1, 1.);
        let mut settings = Settings {
            crop: Crop {
                x: 0,
                y: 0,
                w: 1,
                h: 1,
            },
            size: (1, 1),
            format: Format::Png,
        };
        let token = CancellationToken::new();
        token.cancel();
        let config = AppConfig::default();
        assert!(prepare(
            image.clone(),
            SceneGraph::new(),
            Some(settings),
            &config,
            &token
        )
        .is_err());
        let product = run(image.clone(), SceneGraph::new(), settings);
        settings.crop.x = u32::MAX;
        assert!(prepare(
            image,
            SceneGraph::new(),
            Some(settings),
            &config,
            &CancellationToken::new()
        )
        .is_err());
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("copy.png");
        std::fs::write(&path, b"existing").unwrap();
        let next = persist_copy(&path, &product.file).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"existing");
        assert_eq!(std::fs::read(next).unwrap(), *product.file.bytes);
        let too_long = dir.path().join("x".repeat(512));
        assert!(persist_copy(&too_long, &product.file).is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
    }
}
