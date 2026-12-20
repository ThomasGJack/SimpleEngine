//! Textures compressées pour le GPU (phase 60) : encodeur / décodeur BC7 et conteneur KTX2.
//!
//! - **BC7** : blocs de 4×4 pixels, 16 octets par bloc (1 octet par pixel au lieu de 4 en
//!   RGBA). L'encodeur maison n'utilise que le **mode 6** (un seul sous-ensemble, RGBA 7 bits
//!   plus bit P, indices sur 4 bits) : rapide, bonne qualité sur les dégradés et les photos. Le
//!   décodeur CPU (repli quand le GPU n'a pas `TEXTURE_COMPRESSION_BC`) lit le mode 6 et
//!   refuse les autres modes avec une erreur lisible.
//! - **KTX2** : conteneur Khronos standard (un seul niveau de mip, 2D), avec supercompression
//!   zstd optionnelle (schéma 2). Les textures RGBA 8 bits non compressées (`R8G8B8A8_SRGB`)
//!   sont aussi acceptées.
//!
//! Les dimensions doivent être des multiples de 4 pour BC7 (exigence des API graphiques).

use crate::RenderError;

/// Identifiant de fichier KTX2 (12 octets).
pub const KTX2_IDENTIFIER: [u8; 12] = [
    0xAB, 0x4B, 0x54, 0x58, 0x20, 0x32, 0x30, 0xBB, 0x0D, 0x0A, 0x1A, 0x0A,
];
/// `VK_FORMAT_R8G8B8A8_SRGB`.
pub const VK_FORMAT_RGBA8_SRGB: u32 = 43;
/// `VK_FORMAT_BC7_SRGB_BLOCK`.
pub const VK_FORMAT_BC7_SRGB: u32 = 146;
/// Schéma de supercompression KTX2 : aucun.
const SUPERCOMPRESSION_NONE: u32 = 0;
/// Schéma de supercompression KTX2 : zstd.
const SUPERCOMPRESSION_ZSTD: u32 = 2;
/// Niveau zstd utilisé à l'écriture (bon compromis taille / vitesse).
const ZSTD_LEVEL: i32 = 19;

/// Format des pixels d'une texture KTX2.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextureFormat {
    /// RGBA 8 bits sRGB, non compressé.
    Rgba8Srgb,
    /// BC7 sRGB (blocs 4×4 de 16 octets).
    Bc7Srgb,
}

impl TextureFormat {
    fn vk(self) -> u32 {
        match self {
            Self::Rgba8Srgb => VK_FORMAT_RGBA8_SRGB,
            Self::Bc7Srgb => VK_FORMAT_BC7_SRGB,
        }
    }

    /// Nom lisible (rapports, erreurs).
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Rgba8Srgb => "RGBA8 sRGB",
            Self::Bc7Srgb => "BC7 sRGB",
        }
    }
}

/// Texture lue dans un fichier KTX2 (données du niveau 0, déjà décompressées de zstd).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ktx2Texture {
    /// Largeur en pixels.
    pub width: u32,
    /// Hauteur en pixels.
    pub height: u32,
    /// Format des données.
    pub format: TextureFormat,
    /// Données du niveau 0 (blocs BC7 ou pixels RGBA).
    pub data: Vec<u8>,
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
fn principal_axis(pixels: &[[f32; 4]; 16], mean: [f32; 4]) -> [f32; 4] {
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
                "BC7 exige des dimensions multiples de 4 ; image {width}×{height} \
                 (laisser cette texture en PNG ou la redimensionner)"
            ),
        ));
    }
    Ok(())
}

/// Encode une image RGBA (`width * height * 4` octets) en blocs BC7.
///
/// # Errors
/// Dimensions non multiples de 4 ou taille de tampon incohérente.
pub fn encode_bc7(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, RenderError> {
    check_block_dims(width, height, "encodage BC7")?;
    let (w, h) = (width as usize, height as usize);
    if rgba.len() != w * h * 4 {
        return Err(invalid(
            "encodage BC7",
            format!("{} octets reçus, {} attendus", rgba.len(), w * h * 4),
        ));
    }
    let mut out = Vec::with_capacity(w * h);
    for by in (0..h).step_by(4) {
        for bx in (0..w).step_by(4) {
            let mut block = [[0_u8; 4]; 16];
            for y in 0..4 {
                for x in 0..4 {
                    let i = ((by + y) * w + bx + x) * 4;
                    block[y * 4 + x] = [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]];
                }
            }
            out.extend_from_slice(&encode_bc7_block(&block));
        }
    }
    Ok(out)
}

/// Décode des blocs BC7 (mode 6) en pixels RGBA.
///
/// # Errors
/// Dimensions invalides, taille de données incohérente, mode BC7 non pris en charge.
pub fn decode_bc7(width: u32, height: u32, blocks: &[u8]) -> Result<Vec<u8>, RenderError> {
    check_block_dims(width, height, "décodage BC7")?;
    let (w, h) = (width as usize, height as usize);
    let expected = w * h;
    if blocks.len() != expected {
        return Err(invalid(
            "décodage BC7",
            format!("{} octets de blocs, {expected} attendus", blocks.len()),
        ));
    }
    let mut out = vec![0_u8; w * h * 4];
    let per_row = w / 4;
    for (n, chunk) in blocks.as_chunks::<16>().0.iter().enumerate() {
        let mut bytes = [0_u8; 16];
        bytes.copy_from_slice(chunk);
        let pixels = decode_bc7_block(&bytes).map_err(|e| invalid("décodage BC7", e))?;
        let (bx, by) = ((n % per_row) * 4, (n / per_row) * 4);
        for y in 0..4 {
            for x in 0..4 {
                let i = ((by + y) * w + bx + x) * 4;
                out[i..i + 4].copy_from_slice(&pixels[y * 4 + x]);
            }
        }
    }
    Ok(out)
}

// ---------------------------------------------------------------------------------------
// Conteneur KTX2
// ---------------------------------------------------------------------------------------

/// Descripteur de format de données (DFD) minimal pour le format donné.
fn dfd(format: TextureFormat, supercompressed: bool) -> Vec<u8> {
    let mut block = Vec::new();
    let samples: Vec<(u16, u8, u8)> = match format {
        // (décalage en bits, longueur - 1, canal)
        TextureFormat::Rgba8Srgb => vec![(0, 7, 0), (8, 7, 1), (16, 7, 2), (24, 7, 15)],
        TextureFormat::Bc7Srgb => vec![(0, 127, 0)],
    };
    let block_size = 24 + 16 * samples.len();
    block.extend_from_slice(&0_u32.to_le_bytes()); // vendorId + descriptorType
    block.extend_from_slice(&2_u16.to_le_bytes()); // versionNumber
    #[allow(clippy::cast_possible_truncation)]
    block.extend_from_slice(&(block_size as u16).to_le_bytes());
    let (model, dims, bytes_plane) = match format {
        TextureFormat::Rgba8Srgb => (1_u8, [0_u8, 0, 0, 0], 4_u8), // KHR_DF_MODEL_RGBSDA
        TextureFormat::Bc7Srgb => (128 + 8, [3, 3, 0, 0], 16),     // KHR_DF_MODEL_BC7
    };
    block.push(model);
    block.push(1); // primaires BT.709
    block.push(2); // transfert sRGB
    block.push(0); // alpha non prémultiplié
    block.extend_from_slice(&dims);
    let mut planes = [0_u8; 8];
    if !supercompressed {
        planes[0] = bytes_plane;
    }
    block.extend_from_slice(&planes);
    for (offset, len, channel) in samples {
        block.extend_from_slice(&offset.to_le_bytes());
        block.push(len);
        block.push(channel);
        block.extend_from_slice(&[0, 0, 0, 0]); // samplePosition
        block.extend_from_slice(&0_u32.to_le_bytes()); // sampleLower
        let upper: u32 = if len == 7 { 255 } else { u32::MAX };
        block.extend_from_slice(&upper.to_le_bytes());
    }
    let mut out = Vec::with_capacity(block.len() + 4);
    #[allow(clippy::cast_possible_truncation)]
    out.extend_from_slice(&((block.len() + 4) as u32).to_le_bytes());
    out.extend_from_slice(&block);
    out
}

/// Écrit un fichier KTX2 (un niveau, 2D). `zstd = true` active la supercompression.
///
/// # Errors
/// Taille de données incohérente ou échec de zstd.
pub fn write_ktx2(texture: &Ktx2Texture, zstd: bool) -> Result<Vec<u8>, RenderError> {
    let expected = match texture.format {
        TextureFormat::Rgba8Srgb => texture.width as usize * texture.height as usize * 4,
        TextureFormat::Bc7Srgb => {
            check_block_dims(texture.width, texture.height, "écriture KTX2")?;
            texture.width as usize * texture.height as usize
        }
    };
    if texture.data.len() != expected {
        return Err(invalid(
            "écriture KTX2",
            format!(
                "{} octets de données, {expected} attendus",
                texture.data.len()
            ),
        ));
    }
    let level = if zstd {
        zstd::bulk::compress(&texture.data, ZSTD_LEVEL)
            .map_err(|e| invalid("écriture KTX2", format!("zstd : {e}")))?
    } else {
        texture.data.clone()
    };
    let dfd = dfd(texture.format, zstd);
    // En-tête (48) + index (32) + un niveau (24).
    let header_len = 12 + 9 * 4 + 4 * 4 + 2 * 8 + 3 * 8;
    let dfd_offset = header_len;
    let mut level_offset = dfd_offset + dfd.len();
    if !zstd {
        level_offset = level_offset.div_ceil(16) * 16;
    }
    let mut out = Vec::with_capacity(level_offset + level.len());
    out.extend_from_slice(&KTX2_IDENTIFIER);
    let u32s = [
        texture.format.vk(),
        1, // typeSize
        texture.width,
        texture.height,
        0, // pixelDepth
        0, // layerCount
        1, // faceCount
        1, // levelCount
        if zstd {
            SUPERCOMPRESSION_ZSTD
        } else {
            SUPERCOMPRESSION_NONE
        },
    ];
    for v in u32s {
        out.extend_from_slice(&v.to_le_bytes());
    }
    #[allow(clippy::cast_possible_truncation)]
    for v in [dfd_offset as u32, dfd.len() as u32, 0, 0] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    for v in [0_u64, 0] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    for v in [level_offset as u64, level.len() as u64, expected as u64] {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out.extend_from_slice(&dfd);
    out.resize(level_offset, 0);
    out.extend_from_slice(&level);
    Ok(out)
}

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

/// Lit un fichier KTX2 (niveau 0). `origin` sert aux messages d'erreur.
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
    let width = field(2)?;
    let height = field(3)?;
    let depth = field(4)?;
    let faces = field(6)?;
    let scheme = field(8)?;
    let format = match vk {
        VK_FORMAT_RGBA8_SRGB => TextureFormat::Rgba8Srgb,
        VK_FORMAT_BC7_SRGB => TextureFormat::Bc7Srgb,
        other => {
            return Err(invalid(
                origin,
                format!(
                    "format Vulkan {other} non pris en charge ; formats acceptés : \
                     {VK_FORMAT_BC7_SRGB} (BC7 sRGB), {VK_FORMAT_RGBA8_SRGB} (RGBA8 sRGB)"
                ),
            ));
        }
    };
    if depth > 1 || faces != 1 {
        return Err(invalid(
            origin,
            "seules les textures 2D (sans cubemap ni volume) sont prises en charge",
        ));
    }
    let level_at = 12 + 9 * 4 + 4 * 4 + 2 * 8;
    let offset = read_u64(bytes, level_at).ok_or_else(truncated)?;
    let length = read_u64(bytes, level_at + 8).ok_or_else(truncated)?;
    let raw_len = read_u64(bytes, level_at + 16).ok_or_else(truncated)?;
    let start = usize::try_from(offset).map_err(|_| truncated())?;
    let end = start
        .checked_add(usize::try_from(length).map_err(|_| truncated())?)
        .ok_or_else(truncated)?;
    let level = bytes.get(start..end).ok_or_else(truncated)?;
    let data = match scheme {
        SUPERCOMPRESSION_NONE => level.to_vec(),
        SUPERCOMPRESSION_ZSTD => {
            let cap = usize::try_from(raw_len).map_err(|_| truncated())?;
            zstd::bulk::decompress(level, cap)
                .map_err(|e| invalid(origin, format!("zstd : {e}")))?
        }
        other => {
            return Err(invalid(
                origin,
                format!(
                    "supercompression {other} non prise en charge ; acceptées : 0 (aucune), 2 (zstd)"
                ),
            ));
        }
    };
    let expected = match format {
        TextureFormat::Rgba8Srgb => width as usize * height as usize * 4,
        TextureFormat::Bc7Srgb => {
            check_block_dims(width, height, origin)?;
            width as usize * height as usize
        }
    };
    if data.len() != expected {
        return Err(invalid(
            origin,
            format!("niveau 0 : {} octets, {expected} attendus", data.len()),
        ));
    }
    Ok(Ktx2Texture {
        width,
        height,
        format,
        data,
    })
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
        let blocks = encode_bc7(64, 32, &rgba).unwrap();
        assert_eq!(blocks.len(), 64 * 32);
        let back = decode_bc7(64, 32, &blocks).unwrap();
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
        let blocks = encode_bc7(16, 8, &rgba).unwrap();
        for zstd in [false, true] {
            let tex = Ktx2Texture {
                width: 16,
                height: 8,
                format: TextureFormat::Bc7Srgb,
                data: blocks.clone(),
            };
            let bytes = write_ktx2(&tex, zstd).unwrap();
            assert_eq!(read_ktx2(&bytes, "t").unwrap(), tex);
        }
    }

    #[test]
    fn readable_errors() {
        let e = encode_bc7(6, 4, &[0; 96]).unwrap_err().to_string();
        assert!(e.contains("multiples de 4"), "{e}");
        let e = read_ktx2(b"PNG", "x.ktx2").unwrap_err().to_string();
        assert!(e.contains("KTX2"), "{e}");
        let mut block = [0_u8; 16];
        block[0] = 1; // mode 0
        assert!(decode_bc7_block(&block).unwrap_err().contains("mode 0"));
    }
}
