//! Images CPU (décodage PNG) et textures GPU.

use std::path::Path;

use crate::{RenderError, TextureFilter};

/// Identifiant d'une texture chargée dans un [`crate::SpriteRenderer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TextureId(pub u32);

/// Image RGBA 8 bits en mémoire (sRGB), ligne du haut en premier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageData {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
    /// Blocs BC7 d'origine (texture KTX2) : envoyés tels quels si le GPU sait les lire.
    bc7: Option<Vec<u8>>,
}

impl ImageData {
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
            rgba,
            bc7: None,
        })
    }

    /// Lit une texture KTX2 (BC7 ou RGBA8, supercompression zstd possible). Les pixels sont
    /// décodés sur le CPU (repli universel) et les blocs BC7 gardés pour un envoi compressé
    /// au GPU quand il prend en charge `TEXTURE_COMPRESSION_BC`.
    ///
    /// # Errors
    /// [`RenderError::DecodeImage`] si le fichier n'est pas un KTX2 pris en charge.
    pub fn from_ktx2_bytes(bytes: &[u8], origin: &str) -> Result<Self, RenderError> {
        let tex = crate::ktx2::read_ktx2(bytes, origin)?;
        match tex.format {
            crate::ktx2::TextureFormat::Rgba8Srgb => {
                Self::from_rgba(tex.width, tex.height, tex.data)
            }
            crate::ktx2::TextureFormat::Bc7Srgb => {
                let rgba = crate::ktx2::decode_bc7(tex.width, tex.height, &tex.data)?;
                let mut image = Self::from_rgba(tex.width, tex.height, rgba)?;
                image.bc7 = Some(tex.data);
                Ok(image)
            }
        }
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
        Self::from_png_file(path)
    }

    /// Blocs BC7 conservés (image lue depuis un KTX2 BC7), sinon `None`.
    #[must_use]
    pub fn bc7_blocks(&self) -> Option<&[u8]> {
        self.bc7.as_deref()
    }

    /// Décode un PNG en mémoire. `origin` sert uniquement aux messages d'erreur.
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
        let decoded = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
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
        // BC7 envoyé compressé si le GPU le lit (4× moins de mémoire vidéo), sinon RGBA.
        let bc7 = image.bc7.as_deref().filter(|_| {
            device
                .features()
                .contains(wgpu::Features::TEXTURE_COMPRESSION_BC)
        });
        let (format, data, bytes_per_row, rows) = match bc7 {
            Some(blocks) => (
                wgpu::TextureFormat::Bc7RgbaUnormSrgb,
                blocks,
                image.width / 4 * 16,
                image.height / 4,
            ),
            None => (
                wgpu::TextureFormat::Rgba8UnormSrgb,
                image.rgba.as_slice(),
                4 * image.width,
                image.height,
            ),
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("se_render.sprite_texture"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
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
            data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bytes_per_row),
                rows_per_image: Some(rows),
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
