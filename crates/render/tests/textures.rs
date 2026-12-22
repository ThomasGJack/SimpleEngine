//! Validation phase 134 : nos encodeurs de textures, contrôlés par un décodeur indépendant
//! (`texture2ddecoder`), et la qualité mesurée sur une vraie image.
#![allow(clippy::unwrap_used)]

use se_render::ImageData;
use se_render::ktx2::{
    Ktx2Texture, TextureFormat, decode_hdr, decode_image, encode_hdr, encode_image, read_ktx2,
    write_ktx2,
};

const SIDE: u32 = 128;

/// Bruit reproductible.
fn noise(seed: &mut u32) -> u8 {
    *seed ^= *seed << 13;
    *seed ^= *seed >> 17;
    *seed ^= *seed << 5;
    (*seed >> 9) as u8
}

/// Dégradés, contours francs, bruit et transparence : un cas par bande.
fn mixed(alpha: bool) -> Vec<u8> {
    let mut seed = 77;
    let mut out = Vec::new();
    for y in 0..SIDE {
        for x in 0..SIDE {
            let (u, v) = ((x * 2) as u8, (y * 2) as u8);
            let mut p = match y / 32 {
                0 => [u, v, 255 - u, 255],
                1 if (x / 5 + y / 7) % 2 == 0 => [200, 40, 30, 255],
                1 => [20, 30, 90, 255],
                2 => [noise(&mut seed), noise(&mut seed), noise(&mut seed), 255],
                _ => {
                    let n = noise(&mut seed) / 8;
                    [90 + n, 110 + n, 60 + n, 255]
                }
            };
            if alpha {
                p[3] = u;
            }
            out.extend_from_slice(&p);
        }
    }
    out
}

/// Normales d'une surface bosselée.
fn normals() -> Vec<u8> {
    let mut out = Vec::new();
    for y in 0..SIDE {
        for x in 0..SIDE {
            let (a, b) = (x as f32 * 0.17, y as f32 * 0.11);
            let (nx, ny) = (0.6 * a.cos(), 0.6 * b.sin());
            let nz = (1.0 - nx * nx - ny * ny).sqrt();
            for v in [nx, ny, nz] {
                out.push(((v + 1.0) * 127.5).round() as u8);
            }
            out.push(255);
        }
    }
    out
}

fn psnr(a: &[u8], b: &[u8]) -> f64 {
    let mse = a
        .iter()
        .zip(b)
        .map(|(x, y)| (f64::from(*x) - f64::from(*y)).powi(2))
        .sum::<f64>()
        / a.len() as f64;
    10.0 * (255.0 * 255.0 / mse.max(1e-9)).log10()
}

/// Référence des deux canaux EAC. La fonction `decode_eacrg` de la bibliothèque lit les
/// indices dans l'ordre inverse de la norme Khronos ; chaque canal passe donc par son
/// décodeur d'alpha, qui a la même disposition de bits et une échelle 8 fois plus grossière.
fn eac_reference(data: &[u8], w: usize, h: usize) -> Vec<u8> {
    let channel = |at: usize| {
        let blocks: Vec<u8> = data
            .chunks(16)
            .flat_map(|b| [&b[at..at + 8], &[0; 8]].concat())
            .collect();
        let mut out = vec![0_u32; w * h];
        texture2ddecoder::decode_etc2_rgba8(&blocks, w, h, &mut out).unwrap();
        out.into_iter().map(|p| (p >> 24) as u8)
    };
    channel(0)
        .zip(channel(8))
        .flat_map(|(r, g)| [r, g, 0, 0])
        .collect()
}

/// Décodage par la bibliothèque indépendante, en RGBA.
fn reference(format: TextureFormat, data: &[u8], w: u32, h: u32) -> Vec<u8> {
    let (w, h) = (w as usize, h as usize);
    let mut out = vec![0_u32; w * h];
    match format {
        TextureFormat::Bc7Srgb => texture2ddecoder::decode_bc7(data, w, h, &mut out),
        TextureFormat::Bc5Unorm => texture2ddecoder::decode_bc5(data, w, h, &mut out),
        TextureFormat::Bc6hUfloat => texture2ddecoder::decode_bc6_unsigned(data, w, h, &mut out),
        TextureFormat::Astc4x4Srgb | TextureFormat::Astc4x4Unorm => {
            texture2ddecoder::decode_astc_4_4(data, w, h, &mut out)
        }
        TextureFormat::Etc2RgbSrgb => texture2ddecoder::decode_etc2_rgb(data, w, h, &mut out),
        TextureFormat::Etc2RgbaSrgb => texture2ddecoder::decode_etc2_rgba8(data, w, h, &mut out),
        TextureFormat::EacRgUnorm => return eac_reference(data, w, h),
        TextureFormat::Rgba8Srgb | TextureFormat::Rgb9e5Ufloat => Ok(()),
    }
    .unwrap();
    // Sortie en BGRA.
    out.iter()
        .flat_map(|p| {
            let [b, g, r, a] = p.to_le_bytes();
            [r, g, b, a]
        })
        .collect()
}

#[test]
fn an_independent_decoder_reads_our_blocks() {
    for (format, source, min_db) in [
        (TextureFormat::Bc7Srgb, mixed(false), 18.0),
        (TextureFormat::Bc7Srgb, mixed(true), 18.0),
        (TextureFormat::Astc4x4Srgb, mixed(false), 18.0),
        (TextureFormat::Astc4x4Srgb, mixed(true), 18.0),
        (TextureFormat::Etc2RgbSrgb, mixed(false), 17.0),
        (TextureFormat::Etc2RgbaSrgb, mixed(true), 17.0),
        (TextureFormat::Astc4x4Unorm, normals(), 42.0),
        (TextureFormat::Bc5Unorm, normals(), 44.0),
        (TextureFormat::EacRgUnorm, normals(), 44.0),
    ] {
        let data = encode_image(format, SIDE, SIDE, &source).unwrap();
        assert_eq!(data.len() as u64, format.image_bytes(SIDE, SIDE));
        let ours = decode_image(format, SIDE, SIDE, &data).unwrap();
        let theirs = reference(format, &data, SIDE, SIDE);
        let two_channels = format.is_normal();
        for (i, (a, b)) in ours.iter().zip(&theirs).enumerate() {
            if two_channels && i % 4 >= 2 {
                continue;
            }
            assert!(
                a.abs_diff(*b)
                    <= if format == TextureFormat::EacRgUnorm {
                        2
                    } else {
                        1
                    },
                "{} : octet {i}, {a} chez nous, {b} pour le décodeur de référence",
                format.name()
            );
        }
        let db = psnr(&source, &ours);
        eprintln!("{} : {db:.1} dB", format.name());
        assert!(db > min_db, "{} : {db:.1} dB", format.name());
    }
}

/// Qualité et poids sur une vraie image du dépôt, et chaîne de mips complète.
#[test]
fn a_real_picture_keeps_its_quality() {
    let image = ImageData::from_png_file(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../assets/branding/png/reseaux/github_apercu_social_1280x640.png"
    ))
    .unwrap();
    let (w, h, rgba) = (image.width(), image.height(), image.rgba());
    for (format, min_db) in [
        (TextureFormat::Bc7Srgb, 40.0),
        (TextureFormat::Astc4x4Srgb, 38.0),
        (TextureFormat::Etc2RgbSrgb, 34.0),
        (TextureFormat::Etc2RgbaSrgb, 34.0),
    ] {
        let start = std::time::Instant::now();
        let data = encode_image(format, w, h, rgba).unwrap();
        let spent = start.elapsed();
        let back = decode_image(format, w, h, &data).unwrap();
        let db = psnr(rgba, &back);
        eprintln!("{} : {db:.1} dB en {spent:.1?}", format.name());
        assert!(db > min_db, "{} : {db:.1} dB", format.name());
    }
}

/// Un ciel HDR, du sol sombre au soleil : l'erreur reste petite à chaque luminosité.
#[test]
fn hdr_pictures_keep_their_range() {
    let sky: Vec<[f32; 3]> = (0..SIDE * SIDE)
        .map(|i| {
            let (x, y) = (
                (i % SIDE) as f32 / SIDE as f32,
                (i / SIDE) as f32 / SIDE as f32,
            );
            let sun = 5_000.0 * (-((x - 0.5).powi(2) + (y - 0.3).powi(2)) * 60.0).exp();
            [
                0.02 + y + sun,
                0.03 + 0.8 * y + 0.9 * sun,
                0.05 + 0.5 * y + 0.7 * sun,
            ]
        })
        .collect();
    for format in [TextureFormat::Bc6hUfloat, TextureFormat::Rgb9e5Ufloat] {
        let data = encode_hdr(format, SIDE, SIDE, &sky).unwrap();
        let back = decode_hdr(format, SIDE, SIDE, &data).unwrap();
        let error = sky
            .iter()
            .zip(&back)
            .flat_map(|(a, b)| a.iter().zip(b).map(|(a, b)| ((a - b) / a).abs()))
            .sum::<f32>()
            / (3 * sky.len()) as f32;
        eprintln!(
            "{} : {:.2} % d'erreur moyenne",
            format.name(),
            error * 100.0
        );
        assert!(error < 0.03, "{} : {error}", format.name());
    }
    // Le décodeur indépendant rend du 8 bits borné à 1. Il lit de travers une extrémité qui
    // vaut exactement 512 (il la prend pour le maximum) : ces blocs sont sautés.
    let data = encode_hdr(TextureFormat::Bc6hUfloat, SIDE, SIDE, &sky).unwrap();
    let ours = decode_hdr(TextureFormat::Bc6hUfloat, SIDE, SIDE, &data).unwrap();
    let theirs = reference(TextureFormat::Bc6hUfloat, &data, SIDE, SIDE);
    let (blocks, _) = data.as_chunks::<16>();
    let mut compared = 0;
    for (i, (a, b)) in ours.iter().zip(theirs.chunks(4)).enumerate() {
        let side = SIDE as usize;
        let block = u128::from_le_bytes(blocks[i / side / 4 * (side / 4) + i % side / 4]);
        if (0..6).any(|k| (block >> (5 + 10 * k)) & 1023 == 512) {
            continue;
        }
        compared += 1;
        for c in 0..3 {
            let want = a[c].clamp(0.0, 1.0) * 255.0;
            assert!(
                (want - f32::from(b[c])).abs() <= 1.5,
                "pixel {i} : {a:?} contre {b:?}"
            );
        }
    }
    assert!(compared > ours.len() * 9 / 10, "{compared} pixels comparés");
}

/// Un fichier abîmé donne une erreur ou une image, jamais une panique.
#[test]
fn damaged_files_never_panic() {
    let rgba = mixed(true);
    let levels = vec![encode_image(TextureFormat::Astc4x4Srgb, SIDE, SIDE, &rgba).unwrap()];
    let file = write_ktx2(
        &Ktx2Texture {
            width: SIDE,
            height: SIDE,
            format: TextureFormat::Astc4x4Srgb,
            levels,
        },
        false,
    )
    .unwrap();
    for cut in (0..file.len().min(400)).step_by(3) {
        let _ = read_ktx2(&file[..cut], "coupé");
        let mut bad = file.clone();
        for value in [0, 0x7F, 0xFF] {
            bad[cut] = value;
            let _ = ImageData::from_ktx2_bytes(&bad, "abîmé");
        }
    }
    let mut seed = 5;
    for format in TextureFormat::ALL {
        let junk: Vec<u8> = (0..format.image_bytes(64, 64))
            .map(|_| noise(&mut seed))
            .collect();
        if format.is_hdr() {
            let _ = decode_hdr(format, 64, 64, &junk);
        } else {
            let _ = decode_image(format, 64, 64, &junk);
        }
    }
}
