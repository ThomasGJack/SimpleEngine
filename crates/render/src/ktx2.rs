//! Textures compressées pour le GPU : formats, encodeur / décodeur BC7 et conteneur KTX2.
//!
//! - **Formats** ([`TextureFormat`]) : un par famille de machines et par usage (couleur,
//!   normales, HDR) ; voir [`crate::blocks`] pour ASTC, ETC2, BC5 et BC6H (phase 134).
//! - **BC7** (phase 60) : blocs de 4×4 pixels, 16 octets par bloc. L'encodeur maison
//!   n'utilise que le mode 6 (une seule partition, RGBA 7 bits + bit P, indices 4 bits). Le
//!   décodeur CPU (repli quand le GPU ne lit pas le format) lit le mode 6 et refuse
//!   clairement les autres.
//! - **KTX2** : conteneur Khronos standard, 2D, un ou plusieurs niveaux de mip, avec
//!   supercompression zstd en option (schéma 2 de la norme).
//!
//! Les dimensions doivent être des multiples de 4 (exigence des API graphiques).

use crate::RenderError;
use crate::blocks::{astc, bc, etc2};

/// Identifiant de fichier KTX2 (12 octets).
pub const KTX2_IDENTIFIER: [u8; 12] = [
    0xAB, 0x4B, 0x54, 0x58, 0x20, 0x32, 0x30, 0xBB, 0x0D, 0x0A, 0x1A, 0x0A,
];
/// Schéma de supercompression KTX2 : aucun.
const SUPERCOMPRESSION_NONE: u32 = 0;
/// Schéma de supercompression KTX2 : zstd.
const SUPERCOMPRESSION_ZSTD: u32 = 2;
/// Niveau zstd utilisé à l'écriture (bon compromis taille / vitesse).
const ZSTD_LEVEL: i32 = 19;

/// Format des pixels d'une texture KTX2.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TextureFormat {
    /// RGBA 8 bits sRGB, non compressé.
    Rgba8Srgb,
    /// BC7 sRGB : couleur sur PC, 1 octet par pixel.
    Bc7Srgb,
    /// BC5 : normales sur PC (deux canaux, le troisième se recalcule), 1 octet par pixel.
    Bc5Unorm,
    /// BC6H non signé : couleurs HDR sur PC, 1 octet par pixel.
    Bc6hUfloat,
    /// ASTC 4×4 sRGB : couleur sur mobile récent, 1 octet par pixel.
    Astc4x4Srgb,
    /// ASTC 4×4 linéaire : normales sur mobile récent (deux canaux), 1 octet par pixel.
    Astc4x4Unorm,
    /// ETC2 RVB sRGB : couleur opaque sur tout Android, un demi-octet par pixel.
    Etc2RgbSrgb,
    /// ETC2 RVB + alpha EAC sRGB : couleur avec transparence, 1 octet par pixel.
    Etc2RgbaSrgb,
    /// EAC à deux canaux de 11 bits : normales sur tout Android, 1 octet par pixel.
    EacRgUnorm,
    /// RVB à exposant partagé : couleurs HDR lues par tous les GPU, 4 octets par pixel.
    Rgb9e5Ufloat,
}

impl TextureFormat {
    /// Tous les formats lus et écrits.
    pub const ALL: [Self; 10] = [
        Self::Rgba8Srgb,
        Self::Bc7Srgb,
        Self::Bc5Unorm,
        Self::Bc6hUfloat,
        Self::Astc4x4Srgb,
        Self::Astc4x4Unorm,
        Self::Etc2RgbSrgb,
        Self::Etc2RgbaSrgb,
        Self::EacRgUnorm,
        Self::Rgb9e5Ufloat,
    ];

    /// Numéro `VkFormat` écrit dans le fichier.
    #[must_use]
    pub const fn vk(self) -> u32 {
        match self {
            Self::Rgba8Srgb => 43,
            Self::Rgb9e5Ufloat => 123,
            Self::Bc5Unorm => 141,
            Self::Bc6hUfloat => 143,
            Self::Bc7Srgb => 146,
            Self::Etc2RgbSrgb => 148,
            Self::Etc2RgbaSrgb => 152,
            Self::EacRgUnorm => 155,
            Self::Astc4x4Unorm => 157,
            Self::Astc4x4Srgb => 158,
        }
    }

    /// Nom lisible (rapports, erreurs).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Rgba8Srgb => "RGBA8 sRGB",
            Self::Bc7Srgb => "BC7 sRGB",
            Self::Bc5Unorm => "BC5",
            Self::Bc6hUfloat => "BC6H",
            Self::Astc4x4Srgb => "ASTC 4×4 sRGB",
            Self::Astc4x4Unorm => "ASTC 4×4",
            Self::Etc2RgbSrgb => "ETC2 sRGB",
            Self::Etc2RgbaSrgb => "ETC2 + alpha sRGB",
            Self::EacRgUnorm => "EAC RG",
            Self::Rgb9e5Ufloat => "RGB9E5",
        }
    }

    /// Octets d'un bloc de 4×4 pixels, ou d'un pixel pour un format non compressé.
    #[must_use]
    pub const fn unit_bytes(self) -> u32 {
        match self {
            Self::Rgba8Srgb | Self::Rgb9e5Ufloat => 4,
            Self::Etc2RgbSrgb => 8,
            _ => 16,
        }
    }

    /// `true` si l'image est découpée en blocs de 4×4 pixels.
    #[must_use]
    pub const fn is_block(self) -> bool {
        !matches!(self, Self::Rgba8Srgb | Self::Rgb9e5Ufloat)
    }

    /// `true` pour une couleur en lumière réelle (sans limite à 1).
    #[must_use]
    pub const fn is_hdr(self) -> bool {
        matches!(self, Self::Bc6hUfloat | Self::Rgb9e5Ufloat)
    }

    /// `true` pour des données linéaires sur 8 bits (normales).
    #[must_use]
    pub const fn is_normal(self) -> bool {
        matches!(self, Self::Bc5Unorm | Self::Astc4x4Unorm | Self::EacRgUnorm)
    }

    /// Octets d'une image `width` × `height` dans ce format.
    #[must_use]
    pub const fn image_bytes(self, width: u32, height: u32) -> u64 {
        let (row, rows) = self.rows(width, height);
        row as u64 * rows as u64
    }

    /// Octets par rangée et nombre de rangées (de blocs ou de pixels).
    #[must_use]
    pub const fn rows(self, width: u32, height: u32) -> (u32, u32) {
        if self.is_block() {
            (
                width.div_ceil(4).saturating_mul(self.unit_bytes()),
                height.div_ceil(4),
            )
        } else {
            (width.saturating_mul(self.unit_bytes()), height)
        }
    }

    /// Format `wgpu` correspondant.
    #[must_use]
    pub const fn wgpu(self) -> wgpu::TextureFormat {
        use wgpu::{AstcBlock, AstcChannel, TextureFormat as W};
        match self {
            Self::Rgba8Srgb => W::Rgba8UnormSrgb,
            Self::Bc7Srgb => W::Bc7RgbaUnormSrgb,
            Self::Bc5Unorm => W::Bc5RgUnorm,
            Self::Bc6hUfloat => W::Bc6hRgbUfloat,
            Self::Astc4x4Srgb => W::Astc {
                block: AstcBlock::B4x4,
                channel: AstcChannel::UnormSrgb,
            },
            Self::Astc4x4Unorm => W::Astc {
                block: AstcBlock::B4x4,
                channel: AstcChannel::Unorm,
            },
            Self::Etc2RgbSrgb => W::Etc2Rgb8UnormSrgb,
            Self::Etc2RgbaSrgb => W::Etc2Rgba8UnormSrgb,
            Self::EacRgUnorm => W::EacRg11Unorm,
            Self::Rgb9e5Ufloat => W::Rgb9e5Ufloat,
        }
    }

    /// `true` si le GPU lit ce format directement.
    #[must_use]
    pub fn supported(self, features: wgpu::Features) -> bool {
        features.contains(self.wgpu().required_features())
    }
}

/// Texture lue dans un fichier KTX2 (données déjà décompressées de zstd).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ktx2Texture {
    /// Largeur en pixels.
    pub width: u32,
    /// Hauteur en pixels.
    pub height: u32,
    /// Format des données.
    pub format: TextureFormat,
    /// Données par niveau : l'image entière, puis de moitié en moitié. Jamais vide.
    pub levels: Vec<Vec<u8>>,
}

impl Ktx2Texture {
    /// Taille en pixels du niveau `level`.
    #[must_use]
    pub fn level_size(&self, level: usize) -> (u32, u32) {
        let half = |v: u32| {
            u32::try_from(level)
                .ok()
                .and_then(|l| v.checked_shr(l))
                .unwrap_or(0)
                .max(1)
        };
        (half(self.width), half(self.height))
    }
}

fn invalid(origin: &str, reason: impl Into<String>) -> RenderError {
    RenderError::DecodeImage {
        origin: origin.to_owned(),
        message: reason.into(),
    }
}

// ---------------------------------------------------------------------------------------
// BC7 mode 6
// ---------------------------------------------------------------------------------------

/// Poids d'interpolation BC7 pour des indices sur 4 bits.
const WEIGHTS4: [u32; 16] = [0, 4, 9, 13, 17, 21, 26, 30, 34, 38, 43, 47, 51, 55, 60, 64];

fn interpolate(e0: u32, e1: u32, w: u32) -> u32 {
    ((64 - w) * e0 + w * e1 + 32) >> 6
}

/// Palette de 16 couleurs d'un bloc mode 6 à partir de ses extrémités (8 bits).
fn palette6(e0: [u32; 4], e1: [u32; 4]) -> [[u32; 4]; 16] {
    let mut out = [[0; 4]; 16];
    for (i, color) in out.iter_mut().enumerate() {
        for c in 0..4 {
            color[c] = interpolate(e0[c], e1[c], WEIGHTS4[i]);
        }
    }
    out
}

fn dist2(a: [u32; 4], b: [f32; 4]) -> f32 {
    (0..4)
        .map(|c| {
            #[allow(clippy::cast_precision_loss)]
            let d = a[c] as f32 - b[c];
            d * d
        })
        .sum()
}

/// Quantifie une extrémité (flottants 0–255) en 7 bits + bit P partagé ; renvoie la valeur
/// 8 bits reconstruite par canal, les 7 bits et le bit P.
fn quantize_endpoint(v: [f32; 4]) -> ([u32; 4], [u32; 4], u32) {
    let mut best = ([0; 4], [0; 4], 0, f32::MAX);
    for p in 0..2_u32 {
        let mut q7 = [0_u32; 4];
        let mut full = [0_u32; 4];
        let mut err = 0.0;
        for c in 0..4 {
            #[allow(clippy::cast_precision_loss)]
            let raw = ((v[c] - p as f32) / 2.0).round().clamp(0.0, 127.0);
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let q = raw as u32;
            q7[c] = q;
            full[c] = (q << 1) | p;
            #[allow(clippy::cast_precision_loss)]
            let d = full[c] as f32 - v[c];
            err += d * d;
        }
        if err < best.3 {
            best = (full, q7, p, err);
        }
    }
    (best.0, best.1, best.2)
}

/// Axe principal (itération de puissance sur la covariance) d'un nuage de couleurs.
pub(crate) fn principal_axis(pixels: &[[f32; 4]; 16], mean: [f32; 4]) -> [f32; 4] {
    let mut cov = [[0.0_f32; 4]; 4];
    for p in pixels {
        let d = [
            p[0] - mean[0],
            p[1] - mean[1],
            p[2] - mean[2],
            p[3] - mean[3],
        ];
        for i in 0..4 {
            for j in 0..4 {
                cov[i][j] += d[i] * d[j];
            }
        }
    }
    let mut axis = [1.0_f32, 1.0, 1.0, 0.5];
    for _ in 0..8 {
        let mut next = [0.0_f32; 4];
        for i in 0..4 {
            next[i] = (0..4).map(|j| cov[i][j] * axis[j]).sum();
        }
        let len = next.iter().map(|x| x * x).sum::<f32>().sqrt();
        if len < 1e-6 {
            return axis;
        }
        axis = next.map(|x| x / len);
    }
    axis
}

struct BitWriter {
    lo: u64,
    hi: u64,
    pos: u32,
}

impl BitWriter {
    fn put(&mut self, value: u32, bits: u32) {
        for b in 0..bits {
            let bit = u64::from((value >> b) & 1);
            let at = self.pos + b;
            if at < 64 {
                self.lo |= bit << at;
            } else {
                self.hi |= bit << (at - 64);
            }
        }
        self.pos += bits;
    }

    fn bytes(&self) -> [u8; 16] {
        let mut out = [0_u8; 16];
        out[..8].copy_from_slice(&self.lo.to_le_bytes());
        out[8..].copy_from_slice(&self.hi.to_le_bytes());
        out
    }
}

/// Indices les plus proches dans la palette et erreur totale.
fn assign_indices(pixels: &[[f32; 4]; 16], pal: &[[u32; 4]; 16]) -> ([u32; 16], f32) {
    let mut idx = [0_u32; 16];
    let mut total = 0.0;
    for (i, p) in pixels.iter().enumerate() {
        let mut best = (0_u32, f32::MAX);
        for (k, c) in pal.iter().enumerate() {
            let d = dist2(*c, *p);
            if d < best.1 {
                #[allow(clippy::cast_possible_truncation)]
                let k = k as u32;
                best = (k, d);
            }
        }
        idx[i] = best.0;
        total += best.1;
    }
    (idx, total)
}

/// Meilleur candidat du mode 6 : extrémités complètes, quantifiées, bit P (×2), indices, erreur.
type Mode6Candidate = (
    [u32; 4],
    [u32; 4],
    u32,
    [u32; 4],
    [u32; 4],
    u32,
    [u32; 16],
    f32,
);

/// Encode un bloc de 16 pixels RGBA (ligne par ligne) en un bloc BC7 mode 6.
#[must_use]
pub fn encode_bc7_block(block: &[[u8; 4]; 16]) -> [u8; 16] {
    let pixels: [[f32; 4]; 16] = block.map(|p| p.map(f32::from));
    let mut mean = [0.0_f32; 4];
    for p in &pixels {
        for c in 0..4 {
            mean[c] += p[c] / 16.0;
        }
    }
    let axis = principal_axis(&pixels, mean);
    let (mut tmin, mut tmax) = (f32::MAX, f32::MIN);
    for p in &pixels {
        let t: f32 = (0..4).map(|c| (p[c] - mean[c]) * axis[c]).sum();
        tmin = tmin.min(t);
        tmax = tmax.max(t);
    }
    let point = |t: f32| [0, 1, 2, 3].map(|c| (mean[c] + axis[c] * t).clamp(0.0, 255.0));
    let mut lo = point(tmin);
    let mut hi = point(tmax);

    let mut best: Option<Mode6Candidate> = None;
    // Quelques passes de moindres carrés sur les extrémités.
    for _ in 0..3 {
        let (f0, q0, p0) = quantize_endpoint(lo);
        let (f1, q1, p1) = quantize_endpoint(hi);
        let pal = palette6(f0, f1);
        let (idx, err) = assign_indices(&pixels, &pal);
        if best.as_ref().is_none_or(|b| err < b.7) {
            best = Some((f0, q0, p0, f1, q1, p1, idx, err));
        }
        // Moindres carrés : pixel ≈ (1-w)·lo + w·hi.
        let (mut aa, mut ab, mut bb) = (0.0_f32, 0.0_f32, 0.0_f32);
        let mut ax = [0.0_f32; 4];
        let mut bx = [0.0_f32; 4];
        for (i, p) in pixels.iter().enumerate() {
            #[allow(clippy::cast_precision_loss)]
            let w = WEIGHTS4[idx[i] as usize] as f32 / 64.0;
            let a = 1.0 - w;
            aa += a * a;
            ab += a * w;
            bb += w * w;
            for c in 0..4 {
                ax[c] += a * p[c];
                bx[c] += w * p[c];
            }
        }
        let det = aa * bb - ab * ab;
        if det.abs() < 1e-6 {
            break;
        }
        for c in 0..4 {
            lo[c] = ((ax[c] * bb - bx[c] * ab) / det).clamp(0.0, 255.0);
            hi[c] = ((bx[c] * aa - ax[c] * ab) / det).clamp(0.0, 255.0);
        }
    }
    let Some((_, mut q0, mut p0, _, mut q1, mut p1, mut idx, _)) = best else {
        return [0; 16];
    };
    // Le premier indice (ancre) n'a que 3 bits : son bit de poids fort doit valoir 0.
    if idx[0] >= 8 {
        std::mem::swap(&mut q0, &mut q1);
        std::mem::swap(&mut p0, &mut p1);
        for i in &mut idx {
            *i = 15 - *i;
        }
    }
    let mut w = BitWriter {
        lo: 0,
        hi: 0,
        pos: 0,
    };
    w.put(1 << 6, 7); // mode 6
    for c in 0..4 {
        w.put(q0[c], 7);
        w.put(q1[c], 7);
    }
    w.put(p0, 1);
    w.put(p1, 1);
    w.put(idx[0], 3);
    for &i in &idx[1..] {
        w.put(i, 4);
    }
    w.bytes()
}

struct BitReader {
    value: u128,
    pos: u32,
}

impl BitReader {
    fn take(&mut self, bits: u32) -> u32 {
        #[allow(clippy::cast_possible_truncation)]
        let v = ((self.value >> self.pos) & ((1_u128 << bits) - 1)) as u32;
        self.pos += bits;
        v
    }
}

/// Décode un bloc BC7 (mode 6 seulement) en 16 pixels RGBA.
///
/// # Errors
/// Message lisible si le bloc utilise un autre mode.
pub fn decode_bc7_block(bytes: &[u8; 16]) -> Result<[[u8; 4]; 16], String> {
    let value = u128::from_le_bytes(*bytes);
    let mode = value.trailing_zeros();
    if mode != 6 {
        return Err(format!(
            "bloc BC7 en mode {mode} : le décodeur CPU de SimpleEngine ne lit que le mode 6 \
             (celui de son encodeur) ; recompresser la texture avec compress_textures"
        ));
    }
    let mut r = BitReader { value, pos: 7 };
    let mut q = [[0_u32; 2]; 4];
    for channel in &mut q {
        channel[0] = r.take(7);
        channel[1] = r.take(7);
    }
    let p0 = r.take(1);
    let p1 = r.take(1);
    let e0 = [0, 1, 2, 3].map(|c| (q[c][0] << 1) | p0);
    let e1 = [0, 1, 2, 3].map(|c| (q[c][1] << 1) | p1);
    let pal = palette6(e0, e1);
    let mut out = [[0_u8; 4]; 16];
    for (i, px) in out.iter_mut().enumerate() {
        let index = r.take(if i == 0 { 3 } else { 4 });
        #[allow(clippy::cast_possible_truncation)]
        let color = pal[index as usize].map(|v| v.min(255) as u8);
        *px = color;
    }
    Ok(out)
}

fn check_block_dims(width: u32, height: u32, origin: &str) -> Result<(), RenderError> {
    if width == 0 || height == 0 || !width.is_multiple_of(4) || !height.is_multiple_of(4) {
        return Err(invalid(
            origin,
            format!(
                "la compression par blocs exige des dimensions multiples de 4 ; image {width}×{height} \
                 (laisser cette texture en PNG ou la redimensionner)"
            ),
        ));
    }
    Ok(())
}

/// Applique `encode` à chaque bloc de 4×4 pixels, une rangée de blocs par tâche.
fn encode_blocks<P: Copy + Default + Sync, const N: usize>(
    width: u32,
    height: u32,
    pixels: &[P],
    encode: impl Fn(&[P; 16]) -> [u8; N] + Sync,
) -> Vec<u8> {
    let (w, h) = (width as usize, height as usize);
    let mut out = vec![0_u8; w / 4 * (h / 4) * N];
    crate::blocks::par_rows(&mut out, w / 4 * N, |row, bytes| {
        for (bx, block_out) in bytes.as_chunks_mut::<N>().0.iter_mut().enumerate() {
            let mut block = [P::default(); 16];
            for (i, p) in block.iter_mut().enumerate() {
                let at = (row * 4 + i / 4) * w + bx * 4 + i % 4;
                *p = pixels.get(at).copied().unwrap_or_default();
            }
            *block_out = encode(&block);
        }
    });
    out
}

/// Inverse de [`encode_blocks`] : pixels de l'image entière.
fn decode_blocks<P: Copy + Default, const N: usize>(
    (width, height): (u32, u32),
    data: &[u8],
    origin: &str,
    decode: impl Fn(&[u8; N]) -> Result<[P; 16], String>,
) -> Result<Vec<P>, RenderError> {
    let (w, h) = (width as usize, height as usize);
    let mut out = vec![P::default(); w * h];
    let per_row = w.div_ceil(4);
    for (n, block) in data.as_chunks::<N>().0.iter().enumerate() {
        let pixels = decode(block).map_err(|e| invalid(origin, e))?;
        let (bx, by) = ((n % per_row) * 4, (n / per_row) * 4);
        for (i, p) in pixels.into_iter().enumerate() {
            let (x, y) = (bx + i % 4, by + i / 4);
            if x < w && y < h {
                out[y * w + x] = p;
            }
        }
    }
    Ok(out)
}

fn check_len(origin: &str, actual: usize, expected: u64) -> Result<(), RenderError> {
    if actual as u64 == expected {
        return Ok(());
    }
    Err(invalid(
        origin,
        format!("{actual} octets reçus, {expected} attendus"),
    ))
}

/// Encode une image RGBA (`width * height * 4` octets, sRGB pour une couleur) dans un
/// format à 8 bits par canal.
///
/// # Errors
/// Dimensions non multiples de 4, taille de tampon incohérente, format HDR (voir
/// [`encode_hdr`]).
pub fn encode_image(
    format: TextureFormat,
    width: u32,
    height: u32,
    rgba: &[u8],
) -> Result<Vec<u8>, RenderError> {
    let origin = format!("encodage {}", format.name());
    check_len(
        &origin,
        rgba.len(),
        u64::from(width) * u64::from(height) * 4,
    )?;
    if format.is_block() {
        check_block_dims(width, height, &origin)?;
    }
    let (pixels, _) = rgba.as_chunks::<4>();
    Ok(match format {
        TextureFormat::Rgba8Srgb => rgba.to_vec(),
        TextureFormat::Bc7Srgb => encode_blocks(width, height, pixels, encode_bc7_block),
        TextureFormat::Bc5Unorm => encode_blocks(width, height, pixels, bc::encode_bc5_block),
        TextureFormat::Astc4x4Srgb => encode_blocks(width, height, pixels, astc::encode_astc_block),
        TextureFormat::Astc4x4Unorm => {
            encode_blocks(width, height, pixels, astc::encode_astc_normal_block)
        }
        TextureFormat::Etc2RgbSrgb => {
            encode_blocks(width, height, pixels, etc2::encode_etc2_rgb_block)
        }
        TextureFormat::Etc2RgbaSrgb => {
            encode_blocks(width, height, pixels, etc2::encode_etc2_rgba_block)
        }
        TextureFormat::EacRgUnorm => {
            encode_blocks(width, height, pixels, etc2::encode_eac_rg_block)
        }
        TextureFormat::Bc6hUfloat | TextureFormat::Rgb9e5Ufloat => {
            return Err(invalid(
                &origin,
                "format HDR : il demande des couleurs flottantes, pas des pixels 8 bits",
            ));
        }
    })
}

/// Troisième composante d'une normale unitaire, codée sur 8 bits.
fn normal_z([r, g]: [u8; 2]) -> [u8; 4] {
    let (x, y) = (f32::from(r) / 127.5 - 1.0, f32::from(g) / 127.5 - 1.0);
    let z = (1.0 - x * x - y * y).max(0.0).sqrt();
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let b = ((z + 1.0) * 127.5).round() as u8;
    [r, g, b, 255]
}

/// Vérifie qu'une image se décode, avec les mêmes erreurs que [`decode_image`] et
/// [`decode_hdr`]. Le BC7 et le BC5 d'un PC se vérifient sans rien déplier.
pub(crate) fn check_image(
    format: TextureFormat,
    width: u32,
    height: u32,
    data: &[u8],
) -> Result<(), RenderError> {
    let origin = format!("décodage {}", format.name());
    match format {
        TextureFormat::Bc7Srgb | TextureFormat::Bc5Unorm => {
            check_block_dims(width, height, &origin)?;
            check_len(&origin, data.len(), format.image_bytes(width, height))?;
            if format == TextureFormat::Bc7Srgb {
                let other = |b: &&[u8; 16]| b[0] & 0x7f != 0x40;
                if let Some(Err(e)) =
                    (data.as_chunks::<16>().0.iter().find(other)).map(decode_bc7_block)
                {
                    return Err(invalid(&origin, &e));
                }
            }
            Ok(())
        }
        _ if format.is_hdr() => decode_hdr(format, width, height, data).map(drop),
        _ => decode_image(format, width, height, data).map(drop),
    }
}

/// Décode une image en pixels RGBA 8 bits (repli CPU). Les normales à deux canaux
/// retrouvent leur troisième composante.
///
/// # Errors
/// Taille incohérente, bloc d'une forme non prise en charge, format HDR (voir
/// [`decode_hdr`]).
pub fn decode_image(
    format: TextureFormat,
    width: u32,
    height: u32,
    data: &[u8],
) -> Result<Vec<u8>, RenderError> {
    let origin = format!("décodage {}", format.name());
    let size = (width, height);
    check_len(&origin, data.len(), format.image_bytes(width, height))?;
    let normals = |b: [[u8; 2]; 16]| Ok(b.map(normal_z));
    let pixels = match format {
        TextureFormat::Rgba8Srgb => return Ok(data.to_vec()),
        TextureFormat::Bc7Srgb => decode_blocks(size, data, &origin, decode_bc7_block),
        TextureFormat::Bc5Unorm => {
            decode_blocks(size, data, &origin, |b| normals(bc::decode_bc5_block(b)))
        }
        TextureFormat::Astc4x4Srgb => decode_blocks(size, data, &origin, astc::decode_astc_block),
        TextureFormat::Astc4x4Unorm => decode_blocks(size, data, &origin, |b| {
            astc::decode_astc_block(b).map(|p| p.map(|[r, g, _, _]| normal_z([r, g])))
        }),
        TextureFormat::Etc2RgbSrgb => {
            decode_blocks(size, data, &origin, etc2::decode_etc2_rgb_block)
        }
        TextureFormat::Etc2RgbaSrgb => {
            decode_blocks(size, data, &origin, etc2::decode_etc2_rgba_block)
        }
        TextureFormat::EacRgUnorm => decode_blocks(size, data, &origin, |b| {
            normals(etc2::decode_eac_rg_block(b))
        }),
        TextureFormat::Bc6hUfloat | TextureFormat::Rgb9e5Ufloat => Err(invalid(
            &origin,
            "texture HDR : elle ne se lit pas comme une image 8 bits",
        )),
    }?;
    Ok(pixels.into_flattened())
}

/// Flottant positif → demi-flottant (bits), borné au plus grand fini.
#[must_use]
pub fn to_half(v: f32) -> u16 {
    if v.is_nan() || v <= 0.0 {
        return 0;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let half = if v < 6.103_515_6e-5 {
        // Dénormalisé : pas de 2^-24.
        (v * 16_777_216.0).round() as u32
    } else {
        // Exposant ramené de 127 à 15, mantisse arrondie de 23 à 10 bits.
        (v.to_bits().saturating_sub(112 << 23) + 0x1000) >> 13
    };
    #[allow(clippy::cast_possible_truncation)]
    let half = half.min(bc::HALF_MAX) as u16;
    half
}

/// Demi-flottant positif (bits) → flottant.
#[must_use]
pub fn from_half(half: u16) -> f32 {
    let half = u32::from(half & 0x7FFF);
    if half < 0x400 {
        #[allow(clippy::cast_precision_loss)]
        return half as f32 / 16_777_216.0;
    }
    f32::from_bits((half << 13) + (112 << 23))
}

/// Couleur linéaire → RVB à exposant partagé (9 bits par canal, 5 bits d'exposant).
fn to_rgb9e5(color: [f32; 3]) -> u32 {
    let c = color.map(|v| {
        if v.is_nan() {
            0.0
        } else {
            v.clamp(0.0, 65_408.0)
        }
    });
    let max = c[0].max(c[1]).max(c[2]);
    if max < 1e-9 {
        return 0;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    {
        let mut exponent = (max.log2().floor() as i32).max(-16) + 16;
        let scale = |e: i32| 2.0_f32.powi(24 - e);
        if (max * scale(exponent)).round() >= 512.0 {
            exponent += 1;
        }
        let q = c.map(|v| ((v * scale(exponent)).round() as u32).min(511));
        q[0] | (q[1] << 9) | (q[2] << 18) | ((exponent as u32) << 27)
    }
}

fn from_rgb9e5(v: u32) -> [f32; 3] {
    #[allow(clippy::cast_possible_wrap)]
    let scale = 2.0_f32.powi((v >> 27) as i32 - 24);
    #[allow(clippy::cast_precision_loss)]
    [0, 9, 18].map(|at| ((v >> at) & 511) as f32 * scale)
}

/// Encode une image de couleurs linéaires HDR en BC6H ou RGB9E5.
///
/// # Errors
/// Dimensions non multiples de 4 (BC6H), taille incohérente, format non HDR.
pub fn encode_hdr(
    format: TextureFormat,
    width: u32,
    height: u32,
    pixels: &[[f32; 3]],
) -> Result<Vec<u8>, RenderError> {
    let origin = format!("encodage {}", format.name());
    check_len(&origin, pixels.len(), u64::from(width) * u64::from(height))?;
    match format {
        TextureFormat::Bc6hUfloat => {
            check_block_dims(width, height, &origin)?;
            let half: Vec<[u16; 3]> = pixels.iter().map(|p| p.map(to_half)).collect();
            Ok(encode_blocks(width, height, &half, bc::encode_bc6h_block))
        }
        TextureFormat::Rgb9e5Ufloat => Ok(pixels
            .iter()
            .flat_map(|p| to_rgb9e5(*p).to_le_bytes())
            .collect()),
        _ => Err(invalid(&origin, "ce format ne stocke pas de couleurs HDR")),
    }
}

/// Décode une texture HDR en couleurs linéaires (repli CPU).
///
/// # Errors
/// Taille incohérente, bloc d'une forme non prise en charge, format non HDR.
pub fn decode_hdr(
    format: TextureFormat,
    width: u32,
    height: u32,
    data: &[u8],
) -> Result<Vec<[f32; 3]>, RenderError> {
    let origin = format!("décodage {}", format.name());
    check_len(&origin, data.len(), format.image_bytes(width, height))?;
    match format {
        TextureFormat::Bc6hUfloat => decode_blocks((width, height), data, &origin, |b| {
            bc::decode_bc6h_block(b).map(|px| px.map(|p| p.map(from_half)))
        }),
        TextureFormat::Rgb9e5Ufloat => Ok(data
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| from_rgb9e5(u32::from_le_bytes(*b)))
            .collect()),
        _ => Err(invalid(&origin, "ce format ne stocke pas de couleurs HDR")),
    }
}

// ---------------------------------------------------------------------------------------
// Conteneur KTX2
// ---------------------------------------------------------------------------------------

/// Un échantillon du descripteur : décalage en bits, longueur − 1, canal, bornes.
type DfdSample = (u16, u8, u8, u32, u32);

/// Descripteur de format de données (DFD) minimal pour le format donné.
fn dfd(format: TextureFormat, supercompressed: bool) -> Vec<u8> {
    const ALL: u32 = u32::MAX;
    const FLOAT: u8 = 0x80;
    const EXPONENT: u8 = 0x20;
    let one = 1.0_f32.to_bits();
    // Modèle de couleur, puis échantillons.
    let (model, samples): (u8, Vec<DfdSample>) = match format {
        TextureFormat::Rgba8Srgb => (
            1,
            vec![
                (0, 7, 0, 0, 255),
                (8, 7, 1, 0, 255),
                (16, 7, 2, 0, 255),
                (24, 7, 15, 0, 255),
            ],
        ),
        TextureFormat::Rgb9e5Ufloat => (
            1,
            [0_u8, 1, 2]
                .into_iter()
                .flat_map(|c| {
                    [
                        (u16::from(c) * 9, 8, c, 0, 8448),
                        (27, 4, c | EXPONENT, 15, 31),
                    ]
                })
                .collect(),
        ),
        TextureFormat::Bc5Unorm => (132, vec![(0, 63, 0, 0, ALL), (64, 63, 1, 0, ALL)]),
        TextureFormat::Bc6hUfloat => (133, vec![(0, 127, FLOAT, 0, one)]),
        TextureFormat::Bc7Srgb => (134, vec![(0, 127, 0, 0, ALL)]),
        TextureFormat::Etc2RgbSrgb => (161, vec![(0, 63, 2, 0, ALL)]),
        TextureFormat::Etc2RgbaSrgb => (161, vec![(0, 63, 15, 0, ALL), (64, 63, 2, 0, ALL)]),
        TextureFormat::EacRgUnorm => (161, vec![(0, 63, 0, 0, ALL), (64, 63, 1, 0, ALL)]),
        TextureFormat::Astc4x4Srgb | TextureFormat::Astc4x4Unorm => {
            (162, vec![(0, 127, 0, 0, ALL)])
        }
    };
    let block_size = 24 + 16 * samples.len();
    let mut block = Vec::with_capacity(block_size);
    block.extend_from_slice(&0_u32.to_le_bytes()); // vendorId + descriptorType
    block.extend_from_slice(&2_u16.to_le_bytes()); // versionNumber
    #[allow(clippy::cast_possible_truncation)]
    block.extend_from_slice(&(block_size as u16).to_le_bytes());
    block.push(model);
    block.push(1); // primaires BT.709
    // Transfert : linéaire (1) pour les normales et le HDR, sRGB (2) pour les couleurs.
    block.push(if format.is_normal() || format.is_hdr() {
        1
    } else {
        2
    });
    block.push(0); // alpha non prémultiplié
    block.extend_from_slice(&if format.is_block() {
        [3, 3, 0, 0]
    } else {
        [0; 4]
    });
    let mut planes = [0_u8; 8];
    if !supercompressed {
        #[allow(clippy::cast_possible_truncation)]
        let bytes = format.unit_bytes() as u8;
        planes[0] = bytes;
    }
    block.extend_from_slice(&planes);
    for (offset, len, channel, lower, upper) in samples {
        block.extend_from_slice(&offset.to_le_bytes());
        block.push(len);
        block.push(channel);
        block.extend_from_slice(&[0, 0, 0, 0]); // samplePosition
        block.extend_from_slice(&lower.to_le_bytes());
        block.extend_from_slice(&upper.to_le_bytes());
    }
    let mut out = Vec::with_capacity(block.len() + 4);
    #[allow(clippy::cast_possible_truncation)]
    out.extend_from_slice(&((block.len() + 4) as u32).to_le_bytes());
    out.extend_from_slice(&block);
    out
}

/// Écrit un fichier KTX2 (2D). `zstd = true` active la supercompression.
///
/// # Errors
/// Aucun niveau, taille de données incohérente ou échec de zstd.
pub fn write_ktx2(texture: &Ktx2Texture, zstd: bool) -> Result<Vec<u8>, RenderError> {
    const ORIGIN: &str = "écriture KTX2";
    if texture.format.is_block() {
        check_block_dims(texture.width, texture.height, ORIGIN)?;
    }
    if texture.levels.is_empty() || texture.levels.len() > MAX_LEVELS {
        return Err(invalid(
            ORIGIN,
            format!(
                "{} niveaux ; attendu : 1 à {MAX_LEVELS}",
                texture.levels.len()
            ),
        ));
    }
    let mut packed = Vec::with_capacity(texture.levels.len());
    for (i, level) in texture.levels.iter().enumerate() {
        let (w, h) = texture.level_size(i);
        check_len(
            &format!("{ORIGIN}, niveau {i}"),
            level.len(),
            texture.format.image_bytes(w, h),
        )?;
        packed.push(if zstd {
            zstd::bulk::compress(level, ZSTD_LEVEL)
                .map_err(|e| invalid(ORIGIN, format!("zstd : {e}")))?
        } else {
            level.clone()
        });
    }
    let dfd = dfd(texture.format, zstd);
    // En-tête (48) + index (32) + un niveau (24 octets chacun).
    let dfd_offset = LEVEL_INDEX + 24 * packed.len();
    // Les niveaux sont rangés du plus petit au plus grand.
    let align = if zstd { 1 } else { 16 };
    let mut end = dfd_offset + dfd.len();
    let mut offsets = vec![0_usize; packed.len()];
    for (offset, level) in offsets.iter_mut().zip(&packed).rev() {
        *offset = end.next_multiple_of(align);
        end = *offset + level.len();
    }
    let mut out = Vec::with_capacity(end);
    out.extend_from_slice(&KTX2_IDENTIFIER);
    #[allow(clippy::cast_possible_truncation)]
    let u32s = [
        texture.format.vk(),
        // typeSize : 4 pour les entiers de 32 bits, 1 sinon.
        if texture.format == TextureFormat::Rgb9e5Ufloat {
            4
        } else {
            1
        },
        texture.width,
        texture.height,
        0, // pixelDepth
        0, // layerCount
        1, // faceCount
        packed.len() as u32,
        if zstd {
            SUPERCOMPRESSION_ZSTD
        } else {
            SUPERCOMPRESSION_NONE
        },
        dfd_offset as u32,
        dfd.len() as u32,
        0,
        0,
    ];
    for v in u32s {
        out.extend_from_slice(&v.to_le_bytes());
    }
    for v in [0_u64, 0] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    for ((offset, level), raw) in offsets.iter().zip(&packed).zip(&texture.levels) {
        for v in [*offset as u64, level.len() as u64, raw.len() as u64] {
            out.extend_from_slice(&v.to_le_bytes());
        }
    }
    out.extend_from_slice(&dfd);
    for (offset, level) in offsets.iter().zip(&packed).rev() {
        out.resize(*offset, 0);
        out.extend_from_slice(level);
    }
    Ok(out)
}

/// Position de l'index des niveaux dans le fichier.
const LEVEL_INDEX: usize = 12 + 9 * 4 + 4 * 4 + 2 * 8;
/// Niveaux au plus (côté de 32 768 pixels).
const MAX_LEVELS: usize = 16;
/// Plus grand côté accepté à la lecture : aucun GPU ne lit plus grand.
const MAX_SIDE: u32 = 32_768;

fn read_u32(bytes: &[u8], at: usize) -> Option<u32> {
    let s = bytes.get(at..at + 4)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn read_u64(bytes: &[u8], at: usize) -> Option<u64> {
    let s = bytes.get(at..at + 8)?;
    let mut a = [0_u8; 8];
    a.copy_from_slice(s);
    Some(u64::from_le_bytes(a))
}

/// Lit un fichier KTX2 (tous ses niveaux). `origin` sert aux messages d'erreur.
///
/// # Errors
/// Fichier tronqué, identifiant absent, format ou supercompression non pris en charge.
pub fn read_ktx2(bytes: &[u8], origin: &str) -> Result<Ktx2Texture, RenderError> {
    if bytes.get(..12) != Some(&KTX2_IDENTIFIER[..]) {
        return Err(invalid(
            origin,
            "identifiant KTX2 absent (fichier non KTX2)",
        ));
    }
    let truncated = || invalid(origin, "fichier KTX2 tronqué");
    let field = |i: usize| read_u32(bytes, 12 + i * 4).ok_or_else(truncated);
    let vk = field(0)?;
    let (width, height) = (field(2)?, field(3)?);
    let (depth, faces) = (field(4)?, field(6)?);
    let (level_count, scheme) = (field(7)?.max(1) as usize, field(8)?);
    let Some(format) = TextureFormat::ALL.into_iter().find(|f| f.vk() == vk) else {
        let known: Vec<String> = TextureFormat::ALL
            .iter()
            .map(|f| format!("{} ({})", f.vk(), f.name()))
            .collect();
        return Err(invalid(
            origin,
            format!(
                "format Vulkan {vk} non pris en charge ; formats acceptés : {}",
                known.join(", ")
            ),
        ));
    };
    if depth > 1 || faces != 1 {
        return Err(invalid(
            origin,
            "seules les textures 2D (sans cubemap ni volume) sont prises en charge",
        ));
    }
    if width == 0 || height == 0 || width > MAX_SIDE || height > MAX_SIDE {
        return Err(invalid(
            origin,
            format!("dimensions {width}×{height} ; attendu : 1 à {MAX_SIDE} par côté"),
        ));
    }
    if format.is_block() {
        check_block_dims(width, height, origin)?;
    }
    if level_count > MAX_LEVELS {
        return Err(invalid(
            origin,
            format!("{level_count} niveaux ; {MAX_LEVELS} au plus"),
        ));
    }
    let mut texture = Ktx2Texture {
        width,
        height,
        format,
        levels: Vec::with_capacity(level_count),
    };
    for i in 0..level_count {
        let at = LEVEL_INDEX + 24 * i;
        let place = |n: usize| {
            read_u64(bytes, at + 8 * n)
                .and_then(|v| usize::try_from(v).ok())
                .ok_or_else(truncated)
        };
        let start = place(0)?;
        let end = start.checked_add(place(1)?).ok_or_else(truncated)?;
        let level = bytes.get(start..end).ok_or_else(truncated)?;
        let (w, h) = texture.level_size(i);
        let expected = format.image_bytes(w, h);
        // La taille vient des dimensions, pas du fichier : une entête abîmée ne fait
        // jamais réserver plus que l'image.
        let cap = usize::try_from(expected).map_err(|_| truncated())?;
        let data = match scheme {
            SUPERCOMPRESSION_NONE => level.to_vec(),
            SUPERCOMPRESSION_ZSTD => zstd::bulk::decompress(level, cap)
                .map_err(|e| invalid(origin, format!("niveau {i}, zstd : {e}")))?,
            other => {
                return Err(invalid(
                    origin,
                    format!(
                        "supercompression {other} non prise en charge ; acceptées : 0 (aucune), 2 (zstd)"
                    ),
                ));
            }
        };
        check_len(&format!("{origin}, niveau {i}"), data.len(), expected)?;
        texture.levels.push(data);
    }
    Ok(texture)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn gradient(w: u32, h: u32) -> Vec<u8> {
        let mut out = Vec::new();
        for y in 0..h {
            for x in 0..w {
                #[allow(clippy::cast_possible_truncation)]
                out.extend_from_slice(&[
                    (x * 255 / (w - 1)) as u8,
                    (y * 255 / (h - 1)) as u8,
                    ((x + y) * 127 / (w + h - 2)) as u8,
                    255,
                ]);
            }
        }
        out
    }

    fn psnr(a: &[u8], b: &[u8]) -> f64 {
        let mse: f64 = a
            .iter()
            .zip(b)
            .map(|(x, y)| {
                let d = f64::from(*x) - f64::from(*y);
                d * d
            })
            .sum::<f64>()
            / a.len() as f64;
        if mse == 0.0 {
            return 99.0;
        }
        10.0 * (255.0 * 255.0 / mse).log10()
    }

    #[test]
    fn bc7_round_trip_quality() {
        let rgba = gradient(64, 32);
        let blocks = encode_image(TextureFormat::Bc7Srgb, 64, 32, &rgba).unwrap();
        assert_eq!(blocks.len(), 64 * 32);
        let back = decode_image(TextureFormat::Bc7Srgb, 64, 32, &blocks).unwrap();
        let q = psnr(&rgba, &back);
        assert!(q > 38.0, "PSNR {q:.1} dB trop bas");
    }

    #[test]
    fn bc7_flat_and_transparent_blocks_exact() {
        let mut block = [[200, 10, 30, 255]; 16];
        let back = decode_bc7_block(&encode_bc7_block(&block)).unwrap();
        for p in back {
            for c in 0..4 {
                assert!(p[c].abs_diff(block[0][c]) <= 1, "{p:?}");
            }
        }
        block = [[0, 0, 0, 0]; 16];
        block[5] = [255, 255, 255, 255];
        let back = decode_bc7_block(&encode_bc7_block(&block)).unwrap();
        assert_eq!(back[0][3], 0);
        assert_eq!(back[5], [255, 255, 255, 255]);
    }

    #[test]
    fn ktx2_round_trip_zstd_and_plain() {
        let rgba = gradient(16, 8);
        let blocks = encode_image(TextureFormat::Bc7Srgb, 16, 8, &rgba).unwrap();
        for zstd in [false, true] {
            let tex = Ktx2Texture {
                width: 16,
                height: 8,
                format: TextureFormat::Bc7Srgb,
                levels: vec![
                    blocks.clone(),
                    encode_image(TextureFormat::Bc7Srgb, 8, 4, &gradient(8, 4)).unwrap(),
                ],
            };
            let bytes = write_ktx2(&tex, zstd).unwrap();
            assert_eq!(read_ktx2(&bytes, "t").unwrap(), tex);
        }
    }

    #[test]
    fn readable_errors() {
        let e = encode_image(TextureFormat::Bc7Srgb, 6, 4, &[0; 96])
            .unwrap_err()
            .to_string();
        assert!(e.contains("multiples de 4"), "{e}");
        let e = read_ktx2(b"PNG", "x.ktx2").unwrap_err().to_string();
        assert!(e.contains("KTX2"), "{e}");
        let mut block = [0_u8; 16];
        block[0] = 1; // mode 0
        assert!(decode_bc7_block(&block).unwrap_err().contains("mode 0"));
    }
}
