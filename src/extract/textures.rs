use anyhow::{Context, Result};
use image::{
    ExtendedColorType, GrayImage, ImageEncoder, codecs::jpeg::JpegEncoder, codecs::png::PngEncoder,
    imageops::thumbnail,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Seek, Write},
};
use wt_unpack::{
    camo::{self, UvTriangle},
    texlib::{Rgba, TextureLibrary},
    vehicle::Alpha,
};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

#[derive(Default)]
pub(super) struct MaterialTextures<'a> {
    pub color: Option<&'a str>,
    pub camouflage: Option<&'a str>,
    pub normal: Option<&'a str>,
    pub occlusion: Option<&'a str>,
    pub glass: bool,
    pub packed_occlusion: bool,
}

impl MaterialTextures<'_> {
    pub fn color_name(&self) -> Option<String> {
        let color = self.color?;
        Some(match self.camouflage {
            Some(camo) => format!("{color}_{camo}.jpg"),
            None => format!("{color}.jpg"),
        })
    }
}

#[derive(Default)]
pub(super) struct MaterialMaps {
    pub color: Option<String>,
    pub specular: Option<String>,
    pub normal: Option<String>,
    pub occlusion: Option<String>,
    pub opacity: Option<String>,
}

pub(super) struct TextureArchive<'a, W: Write + Seek> {
    archive: &'a mut ZipWriter<W>,
    library: &'a TextureLibrary,
    pub written: BTreeSet<String>,
    pub unavailable: BTreeSet<String>,
}

impl<'a, W: Write + Seek> TextureArchive<'a, W> {
    pub fn new(archive: &'a mut ZipWriter<W>, library: &'a TextureLibrary) -> Self {
        Self {
            archive,
            library,
            written: BTreeSet::new(),
            unavailable: BTreeSet::new(),
        }
    }

    fn decode(&mut self, name: &str) -> Option<Rgba> {
        if self.unavailable.contains(name) {
            return None;
        }
        match self.library.decode(name, u32::MAX) {
            Ok(Some(image)) => Some(image),
            other => {
                if let Err(error) = other {
                    eprintln!("Cannot decode game texture {name}: {error:#}");
                }
                self.unavailable.insert(name.to_owned());
                None
            }
        }
    }

    fn start_image(&mut self, file: &str) -> Result<()> {
        self.archive.start_file(
            format!("textures/{file}"),
            SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
        )?;
        Ok(())
    }

    fn jpg(
        &mut self,
        file: &str,
        pixels: &[u8],
        width: u32,
        height: u32,
        channels: ExtendedColorType,
    ) -> Result<()> {
        if self.written.contains(file) {
            return Ok(());
        }
        self.start_image(file)?;
        JpegEncoder::new_with_quality(&mut *self.archive, 95)
            .encode(pixels, width, height, channels)
            .with_context(|| format!("Encoding {file}"))?;
        self.written.insert(file.to_owned());
        Ok(())
    }

    fn opacity(&mut self, file: &str, image: &Rgba) -> Result<()> {
        let pixels = channel(image, 3);
        self.start_image(file)?;
        PngEncoder::new(&mut *self.archive)
            .write_image(&pixels, image.width, image.height, ExtendedColorType::L8)
            .with_context(|| format!("Encoding {file}"))?;
        self.written.insert(file.to_owned());
        Ok(())
    }

    pub fn maps(
        &mut self,
        material: &MaterialTextures<'_>,
        alpha: Alpha,
        uv: &BTreeMap<String, Vec<UvTriangle>>,
    ) -> Result<MaterialMaps> {
        let mut maps = MaterialMaps::default();
        if let (Some(name), Some(mut file)) = (material.color, material.color_name()) {
            let opacity = (alpha != Alpha::Opaque).then(|| format!("{name}_a.png"));
            let needs_opacity = opacity.as_ref().filter(|f| !self.written.contains(*f));
            if (!self.written.contains(&file) || needs_opacity.is_some())
                && let Some(mut image) = self.decode(name)
            {
                if let Some(opacity) = needs_opacity {
                    self.opacity(opacity, &image)?;
                }
                if !self.written.contains(&file) {
                    if let Some(camo_name) = material.camouflage {
                        if let Some(overlay) = self.decode(camo_name) {
                            let triangles = uv.get(&file).map(Vec::as_slice).unwrap_or_default();
                            camo::bake(
                                &mut image.rgba,
                                image.width as usize,
                                image.height as usize,
                                Some(&camo::Image {
                                    width: overlay.width as usize,
                                    height: overlay.height as usize,
                                    rgba: &overlay.rgba,
                                }),
                                None,
                                triangles,
                                false,
                            )
                            .with_context(|| format!("Baking default camouflage for {name}"))?;
                        } else {
                            file = format!("{name}.jpg");
                        }
                    }
                    let rgb: Vec<_> = image
                        .rgba
                        .chunks_exact(4)
                        .flat_map(|p| [p[0], p[1], p[2]])
                        .collect();
                    self.jpg(
                        &file,
                        &rgb,
                        image.width,
                        image.height,
                        ExtendedColorType::Rgb8,
                    )?;
                }
            }
            maps.color = self.written.contains(&file).then_some(file);
            maps.opacity = opacity.filter(|f| self.written.contains(f));
        }

        if let Some(name) = material.normal {
            let specular = format!("{name}_s.jpg");
            let normal = if material.packed_occlusion {
                format!("{name}_n.jpg")
            } else {
                format!("{name}.jpg")
            };
            let packed_ao = material.packed_occlusion.then(|| format!("{name}_ao.jpg"));
            let needs_ao = packed_ao.as_ref().filter(|f| !self.written.contains(*f));
            if (!self.written.contains(&normal)
                || !self.written.contains(&specular)
                || needs_ao.is_some())
                && let Some(image) = self.decode(name)
            {
                if !self.written.contains(&normal) {
                    let normals: Vec<_> = image.rgba.chunks_exact(4).flat_map(normal_rgb).collect();
                    self.jpg(
                        &normal,
                        &normals,
                        image.width,
                        image.height,
                        ExtendedColorType::Rgb8,
                    )?;
                }
                if !self.written.contains(&specular) {
                    // The sample caps the specular image at 1024 px while keeping the full normal map.
                    let gray = GrayImage::from_raw(image.width, image.height, channel(&image, 2))
                        .context("Invalid specular image dimensions")?;
                    let scale = image
                        .width
                        .max(image.height)
                        .div_ceil(1024)
                        .next_power_of_two();
                    let gray = if scale > 1 {
                        thumbnail(
                            &gray,
                            (image.width / scale).max(1),
                            (image.height / scale).max(1),
                        )
                    } else {
                        gray
                    };
                    self.jpg(
                        &specular,
                        gray.as_raw(),
                        gray.width(),
                        gray.height(),
                        ExtendedColorType::L8,
                    )?;
                }
                if let Some(file) = needs_ao {
                    self.jpg(
                        file,
                        &channel(&image, 0),
                        image.width,
                        image.height,
                        ExtendedColorType::L8,
                    )?;
                }
            }
            maps.normal = self.written.contains(&normal).then_some(normal);
            maps.specular = self.written.contains(&specular).then_some(specular);
            maps.occlusion = packed_ao.filter(|f| self.written.contains(f));
        }
        if let Some(name) = material.occlusion {
            let file = format!("{name}.jpg");
            if !self.written.contains(&file)
                && let Some(image) = self.decode(name)
            {
                self.jpg(
                    &file,
                    &channel(&image, 0),
                    image.width,
                    image.height,
                    ExtendedColorType::L8,
                )?;
            }
            if self.written.contains(&file) {
                maps.occlusion = Some(file);
            }
        }
        Ok(maps)
    }
}

fn channel(image: &Rgba, channel: usize) -> Vec<u8> {
    image
        .rgba
        .chunks_exact(4)
        .map(|pixel| pixel[channel])
        .collect()
}

fn normal_rgb(pixel: &[u8]) -> [u8; 3] {
    // A and G store X and Y. Keep the game's DirectX orientation, as in the sample.
    let x = f32::from(pixel[3]) / 127.5 - 1.0;
    let y = f32::from(pixel[1]) / 127.5 - 1.0;
    let z = (1.0 - x * x - y * y).max(0.0).sqrt();
    [pixel[3], pixel[1], ((z * 0.5 + 0.5) * 255.0).round() as u8]
}
