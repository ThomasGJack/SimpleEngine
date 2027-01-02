//! Images CPU (décodage PNG) et textures GPU.

use std::path::Path;
use std::sync::{Arc, Weak};

use crate::ktx2::TextureFormat as Format;
use crate::{RenderError, TextureFilter};

/// Familles de formats compressés demandées au GPU quand il les a : BC (PC), ASTC et ETC2
/// (mobile).
pub(crate) const COMPRESSED_FORMATS: wgpu::Features = wgpu::Features::TEXTURE_COMPRESSION_BC
    .union(wgpu::Features::TEXTURE_COMPRESSION_ETC2)
    .union(wgpu::Features::TEXTURE_COMPRESSION_ASTC);

/// Identifiant d'une texture chargée dans un [`crate::SpriteRenderer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TextureId(pub u32);

/// Image RGBA 8 bits en mémoire (sRGB), ligne du haut en premier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageData {
    width: u32,
    height: u32,
    /// Partagés entre les copies : les modèles qui portent la même matière ne la gardent qu'une
    /// fois en mémoire (phase 172).
    rgba: Arc<Vec<u8>>,
    /// Données compressées d'origine (texture KTX2) : envoyées telles quelles si le GPU
    /// sait les lire.
    compressed: Option<Arc<Compressed>>,
}

/// Données compressées d'une image, par niveau (l'image entière, puis de moitié en moitié).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Compressed {
    format: Format,
    levels: Vec<Vec<u8>>,
}

/// Ce qu'une image envoie au GPU.
pub struct Upload<'a> {
    /// Format de la texture à créer.
    pub format: wgpu::TextureFormat,
    /// Données, rangée par rangée.
    pub data: &'a [u8],
    /// Octets par rangée (de pixels ou de blocs).
    pub bytes_per_row: u32,
    /// Nombre de rangées.
    pub rows: u32,
}

/// Identité d'une image : deux copies du même [`ImageData`] ont la même.
#[derive(Debug, Clone)]
pub(crate) struct ImageKey(Weak<Vec<u8>>);

impl PartialEq for ImageKey {
    fn eq(&self, other: &Self) -> bool {
        self.0.ptr_eq(&other.0)
    }
}

impl Eq for ImageKey {}

impl std::hash::Hash for ImageKey {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.0.as_ptr().hash(state);
    }
}

/// Rôle d'une image dans une matière.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum MapRole {
    /// Couleur ou émission (sRGB).
    Color,
    /// Relief.
    Normal,
    /// Occlusion, rugosité, métal : valeurs brutes.
    Data,
}

/// Texture d'une carte de matière, tous niveaux à la suite.
pub(crate) struct MapUpload {
    pub format: wgpu::TextureFormat,
    pub levels: u32,
    pub data: Vec<u8>,
}

impl ImageData {
    /// Identité de l'image. Tant que la clé existe, aucune autre image ne prend la même.
    pub(crate) fn key(&self) -> ImageKey {
        ImageKey(Arc::downgrade(&self.rgba))
    }

    /// Octets en mémoire vive, données compressées comprises.
    pub(crate) fn ram_bytes(&self) -> u64 {
        let compressed = (self.compressed.iter()).flat_map(|c| &c.levels);
        (self.rgba.len() + compressed.map(Vec::len).sum::<usize>()) as u64
    }

    /// Construit une image à partir de pixels RGBA bruts.
    ///
    /// # Errors
    /// [`RenderError::InvalidImageSize`] si un côté vaut 0,
    /// [`RenderError::InvalidImageData`] si `rgba.len() != width * height * 4`.
    pub fn from_rgba(width: u32, height: u32, rgba: Vec<u8>) -> Result<Self, RenderError> {
        if width == 0 || height == 0 {
            return Err(RenderError::InvalidImageSize {
                width,
                height,
                max: u32::MAX,
            });
        }
        let expected = width as usize * height as usize * 4;
        if rgba.len() != expected {
            return Err(RenderError::InvalidImageData {
                width,
                height,
                expected,
                actual: rgba.len(),
            });
        }
        Ok(Self {
            width,
            height,
            rgba: Arc::new(rgba),
            compressed: None,
        })
    }

    /// Lit une texture KTX2 (voir [`Format`] ; supercompression zstd possible). Les pixels
    /// sont décodés sur le CPU (repli universel) et les données compressées gardées pour
    /// être envoyées telles quelles à un GPU qui lit ce format.
    ///
    /// # Errors
    /// [`RenderError::DecodeImage`] si le fichier n'est pas un KTX2 pris en charge.
    pub fn from_ktx2_bytes(bytes: &[u8], origin: &str) -> Result<Self, RenderError> {
        Self::from_ktx2(crate::ktx2::read_ktx2(bytes, origin)?)
    }

    fn from_ktx2(tex: crate::ktx2::Ktx2Texture) -> Result<Self, RenderError> {
        let level = tex.levels.first().map_or(&[][..], Vec::as_slice);
        let rgba = if tex.format.is_hdr() {
            crate::ktx2::decode_hdr(tex.format, tex.width, tex.height, level)?
                .into_iter()
                .flat_map(|[r, g, b]| {
                    [
                        linear_to_srgb8(r),
                        linear_to_srgb8(g),
                        linear_to_srgb8(b),
                        255,
                    ]
                })
                .collect()
        } else {
            crate::ktx2::decode_image(tex.format, tex.width, tex.height, level)?
        };
        let mut image = Self::from_rgba(tex.width, tex.height, rgba)?;
        if tex.format != Format::Rgba8Srgb {
            image.compressed = Some(Arc::new(Compressed {
                format: tex.format,
                levels: tex.levels,
            }));
        }
        Ok(image)
    }

    /// Lit une image selon son extension : `.ktx2` (voir [`Self::from_ktx2_bytes`]) ou PNG.
    ///
    /// # Errors
    /// Fichier illisible ou format invalide.
    pub fn from_file(path: impl AsRef<Path>) -> Result<Self, RenderError> {
        let path = path.as_ref();
        if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("ktx2"))
        {
            let bytes = std::fs::read(path).map_err(|source| RenderError::ReadImage {
                path: path.to_path_buf(),
                source,
            })?;
            return Self::from_ktx2_bytes(&bytes, &path.display().to_string());
        }
        if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("hdr"))
        {
            let bytes = std::fs::read(path).map_err(|source| RenderError::ReadImage {
                path: path.to_path_buf(),
                source,
            })?;
            return Self::from_hdr_bytes(&bytes, &path.display().to_string());
        }
        Self::from_png_file(path)
    }

    /// Lit une image Radiance `.hdr` : des couleurs en lumière réelle, qui dépassent 1 là où
    /// ça brille (ciel, lampe, enseigne). Elles sont envoyées telles quelles au GPU ; les
    /// pixels sur 8 bits de [`Self::rgba`] sont bornés à 1.
    ///
    /// # Errors
    /// [`RenderError::DecodeImage`] si le fichier n'est pas un `.hdr` lisible.
    pub fn from_hdr_bytes(bytes: &[u8], origin: &str) -> Result<Self, RenderError> {
        let (width, height, pixels) = decode_hdr_file(bytes, origin)?;
        let format = Format::Rgb9e5Ufloat;
        let level = crate::ktx2::encode_hdr(format, width, height, &pixels)?;
        Self::from_ktx2(crate::ktx2::Ktx2Texture {
            width,
            height,
            format,
            levels: vec![level],
        })
    }

    /// Format compressé conservé (image lue depuis un KTX2), sinon `None`.
    #[must_use]
    pub fn compressed_format(&self) -> Option<Format> {
        self.compressed.as_ref().map(|c| c.format)
    }

    /// Images de moitié en moitié déjà compressées dans le fichier, ou `None` s'il n'y en
    /// a pas (elles se calculent alors depuis les pixels).
    #[must_use]
    pub fn compressed_mips(&self) -> Option<Vec<Self>> {
        let c = self.compressed.as_ref().filter(|c| c.levels.len() > 1)?;
        let mut mips = Vec::with_capacity(c.levels.len() - 1);
        for (i, level) in (1_u32..).zip(c.levels.iter().skip(1)) {
            let half = |v: u32| (v >> i).max(1);
            let (width, height) = (half(self.width), half(self.height));
            // Une texture GPU compressée a des côtés multiples de 4.
            if !width.is_multiple_of(4) || !height.is_multiple_of(4) {
                break;
            }
            mips.push(
                Self::from_ktx2(crate::ktx2::Ktx2Texture {
                    width,
                    height,
                    format: c.format,
                    levels: vec![level.clone()],
                })
                .ok()?,
            );
        }
        Some(mips)
    }

    /// Données à envoyer à un GPU qui a ces `features` : compressées s'il lit leur format,
    /// sinon les pixels RGBA. `normal` : normal map (valeurs linéaires) au lieu d'une
    /// couleur.
    #[must_use]
    pub fn upload(&self, features: wgpu::Features, normal: bool) -> Upload<'_> {
        if let Some((format, level)) = self.compressed_level(features, normal, 0) {
            let (bytes_per_row, rows) = format.rows(self.width, self.height);
            return Upload {
                format: format.wgpu(),
                data: level,
                bytes_per_row,
                rows,
            };
        }
        Upload {
            format: if normal {
                wgpu::TextureFormat::Rgba8Unorm
            } else {
                wgpu::TextureFormat::Rgba8UnormSrgb
            },
            data: &self.rgba,
            bytes_per_row: 4 * self.width,
            rows: self.height,
        }
    }

    /// Niveau `level` des données compressées, si ce GPU les lit.
    fn compressed_level(
        &self,
        features: wgpu::Features,
        normal: bool,
        level: usize,
    ) -> Option<(Format, &Vec<u8>)> {
        self.compressed
            .as_ref()
            .filter(|c| c.format.is_normal() == normal && c.format.supported(features))
            .and_then(|c| Some((c.format, c.levels.get(level)?)))
    }

    /// Texture à envoyer pour une carte de matière, avec ses images de moitié en moitié (sans
    /// elles, le relief et les reflets scintillent au loin). `smaller` : ces images quand le
    /// fichier ne les a pas.
    pub(crate) fn upload_map(
        &self,
        features: wgpu::Features,
        role: MapRole,
        smaller: &[Self],
    ) -> MapUpload {
        let normal = role == MapRole::Normal;
        let linear = |f: wgpu::TextureFormat| {
            if role == MapRole::Data {
                f.remove_srgb_suffix()
            } else {
                f
            }
        };
        if let Some(c) = self
            .compressed
            .as_ref()
            .filter(|_| self.compressed_level(features, normal, 0).is_some())
        {
            let mut levels: Vec<&[u8]> = c.levels.iter().map(Vec::as_slice).collect();
            if levels.len() == 1 {
                // Image déjà réduite par le streaming : les suivantes sont à part.
                let next = smaller.iter().map_while(|s| s.compressed.as_ref());
                levels.extend(
                    next.filter(|n| n.format == c.format)
                        .filter_map(|n| n.levels.first())
                        .map(Vec::as_slice),
                );
            }
            return MapUpload {
                format: linear(c.format.wgpu()),
                levels: levels.len() as u32,
                data: levels.concat(),
            };
        }
        let mut data = self.rgba.to_vec();
        let mut last: std::borrow::Cow<'_, Self> = std::borrow::Cow::Borrowed(self);
        let mut levels = 1;
        while last.width > 1 || last.height > 1 {
            let (w, h) = ((last.width / 2).max(1), (last.height / 2).max(1));
            last = match smaller.get(levels as usize - 1) {
                Some(ready) if (ready.width, ready.height) == (w, h) => {
                    std::borrow::Cow::Borrowed(ready)
                }
                _ => std::borrow::Cow::Owned(last.halved()),
            };
            data.extend_from_slice(&last.rgba);
            levels += 1;
        }
        MapUpload {
            format: linear(self.upload(wgpu::Features::empty(), normal).format),
            levels,
            data,
        }
    }

    /// Moyenne de 2×2 pixels, côtés impairs arrondis au-dessous (taille des images réduites
    /// d'une texture du GPU).
    fn halved(&self) -> Self {
        let (width, height) = ((self.width / 2).max(1), (self.height / 2).max(1));
        let at = |x: u32, y: u32| {
            4 * (y.min(self.height - 1) as usize * self.width as usize
                + x.min(self.width - 1) as usize)
        };
        let mut rgba = Vec::with_capacity(4 * width as usize * height as usize);
        for y in 0..height {
            for x in 0..width {
                let corners =
                    [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(a, b)| at(2 * x + a, 2 * y + b));
                for k in 0..4 {
                    let sum: u32 = corners.iter().map(|c| u32::from(self.rgba[c + k])).sum();
                    rgba.push(((sum + 2) / 4) as u8);
                }
            }
        }
        Self {
            width,
            height,
            rgba: Arc::new(rgba),
            compressed: None,
        }
    }

    /// Décode un PNG (ou un JPEG, courant dans les `.glb`) en mémoire. `origin` sert uniquement aux messages d'erreur.
    ///
    /// Passe par le cache des assets préparés s'il est actif (phase 101, voir
    /// [`crate::set_prepared_cache_dir`]) : même résultat, plus rapide au second chargement.
    ///
    /// # Errors
    /// [`RenderError::DecodeImage`] si les octets ne sont pas un PNG valide.
    pub fn from_png_bytes(bytes: &[u8], origin: &str) -> Result<Self, RenderError> {
        crate::prepared::decode_png_prepared(bytes, origin)
    }

    /// Décode un PNG sans passer par le cache.
    pub(crate) fn decode_png(bytes: &[u8], origin: &str) -> Result<Self, RenderError> {
        let format = if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
            image::ImageFormat::Jpeg
        } else {
            image::ImageFormat::Png
        };
        let decoded = image::load_from_memory_with_format(bytes, format)
            .map_err(|e| RenderError::DecodeImage {
                origin: origin.to_owned(),
                message: e.to_string(),
            })?
            .into_rgba8();
        let (width, height) = decoded.dimensions();
        Self::from_rgba(width, height, decoded.into_raw())
    }

    /// Lit et décode un fichier PNG.
    ///
    /// # Errors
    /// [`RenderError::ReadImage`] si le fichier est illisible, [`RenderError::DecodeImage`] sinon.
    pub fn from_png_file(path: impl AsRef<Path>) -> Result<Self, RenderError> {
        let path = path.as_ref();
        let bytes = std::fs::read(path).map_err(|source| RenderError::ReadImage {
            path: path.to_path_buf(),
            source,
        })?;
        Self::from_png_bytes(&bytes, &path.display().to_string())
    }

    /// Encode l'image en PNG (captures d'écran, outils MCP).
    ///
    /// # Errors
    /// [`RenderError::EncodeImage`] si l'encodeur échoue.
    pub fn to_png(&self) -> Result<Vec<u8>, RenderError> {
        let mut out = std::io::Cursor::new(Vec::new());
        image::write_buffer_with_format(
            &mut out,
            &self.rgba,
            self.width,
            self.height,
            image::ColorType::Rgba8,
            image::ImageFormat::Png,
        )
        .map_err(|e| RenderError::EncodeImage(e.to_string()))?;
        Ok(out.into_inner())
    }

    /// Largeur en pixels.
    #[must_use]
    pub fn width(&self) -> u32 {
        self.width
    }

    /// Hauteur en pixels.
    #[must_use]
    pub fn height(&self) -> u32 {
        self.height
    }

    /// Pixels RGBA, `width * height * 4` octets.
    #[must_use]
    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    /// Couleur RGBA du pixel (x, y), origine en haut à gauche. `None` hors de l'image.
    #[must_use]
    pub fn pixel(&self, x: u32, y: u32) -> Option<[u8; 4]> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let i = (y as usize * self.width as usize + x as usize) * 4;
        let p = self.rgba.get(i..i + 4)?;
        Some([p[0], p[1], p[2], p[3]])
    }
}

/// Texture GPU + un groupe de liaison par mode de filtrage.
pub(crate) struct GpuTexture {
    pub(crate) width: u32,
    pub(crate) height: u32,
    /// Indexé par [`TextureFilter::index`].
    pub(crate) bind_groups: [wgpu::BindGroup; 2],
    _texture: wgpu::Texture,
}

impl GpuTexture {
    pub(crate) fn upload(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        samplers: &[wgpu::Sampler; 2],
        image: &ImageData,
    ) -> Result<Self, RenderError> {
        let max = device.limits().max_texture_dimension_2d;
        if image.width > max || image.height > max {
            return Err(RenderError::InvalidImageSize {
                width: image.width,
                height: image.height,
                max,
            });
        }
        let size = wgpu::Extent3d {
            width: image.width,
            height: image.height,
            depth_or_array_layers: 1,
        };
        // Compressé si le GPU lit ce format (4 à 8 fois moins de mémoire vidéo), sinon RGBA.
        let upload = image.upload(device.features(), false);
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("se_render.sprite_texture"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: upload.format,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            upload.data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(upload.bytes_per_row),
                rows_per_image: Some(upload.rows),
            },
            size,
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let make_group = |filter: TextureFilter| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("se_render.sprite_texture_group"),
                layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&samplers[filter.index()]),
                    },
                ],
            })
        };
        Ok(Self {
            width: image.width,
            height: image.height,
            bind_groups: [
                make_group(TextureFilter::Nearest),
                make_group(TextureFilter::Linear),
            ],
            _texture: texture,
        })
    }
}

/// Largeur, hauteur et couleurs linéaires d'une image Radiance `.hdr`.
///
/// # Errors
/// [`RenderError::DecodeImage`] si le fichier est illisible.
pub fn decode_hdr_file(
    bytes: &[u8],
    origin: &str,
) -> Result<(u32, u32, Vec<[f32; 3]>), RenderError> {
    let image =
        image::load_from_memory_with_format(bytes, image::ImageFormat::Hdr).map_err(|e| {
            RenderError::DecodeImage {
                origin: origin.to_owned(),
                message: format!("image .hdr illisible : {e}"),
            }
        })?;
    let image = image.into_rgb32f();
    let (width, height) = image.dimensions();
    Ok((width, height, image.pixels().map(|p| p.0).collect()))
}

/// Couleur linéaire → sRGB sur 8 bits, bornée à 1.
fn linear_to_srgb8(c: f32) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let s = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let encoder = image::codecs::png::PngEncoder::new(&mut out);
        image::ImageEncoder::write_image(
            encoder,
            rgba,
            width,
            height,
            image::ExtendedColorType::Rgba8,
        )
        .unwrap();
        out
    }

    #[test]
    fn decodes_png_pixels() {
        let rgba = [255, 0, 0, 255, 0, 255, 0, 128];
        let image = ImageData::from_png_bytes(&encode_png(2, 1, &rgba), "test").unwrap();
        assert_eq!((image.width(), image.height()), (2, 1));
        assert_eq!(image.pixel(0, 0), Some([255, 0, 0, 255]));
        assert_eq!(image.pixel(1, 0), Some([0, 255, 0, 128]));
        assert_eq!(image.pixel(2, 0), None);
    }

    #[test]
    fn invalid_png_names_its_origin() {
        let err = ImageData::from_png_bytes(b"pas un png", "joueur.png").unwrap_err();
        assert!(err.to_string().contains("joueur.png"), "{err}");
    }

    #[test]
    fn missing_file_names_the_path() {
        let err = ImageData::from_png_file("introuvable/sprite.png").unwrap_err();
        assert!(err.to_string().contains("introuvable/sprite.png"), "{err}");
    }

    #[test]
    fn rgba_size_is_checked() {
        assert!(ImageData::from_rgba(2, 2, vec![0; 16]).is_ok());
        let err = ImageData::from_rgba(2, 2, vec![0; 15]).unwrap_err();
        assert!(err.to_string().contains("attendu : 16"), "{err}");
        assert!(ImageData::from_rgba(0, 2, Vec::new()).is_err());
    }
}
