//! Rapport chiffré du pipeline d'assets sur le projet de démo (phase 60) : taille de
//! `data.sepak` étape par étape, atlas d'exemple et texture BC7.
//!
//! ```text
//! cargo run -p se_build --example pipeline_report -- [dossier_de_sortie]
//! ```
//! Écrit dans le dossier : `report.json`, `atlas.png`, `bc7_source.png`, `bc7_decoded.png`.

use std::path::PathBuf;

use anyhow::{Context, Result};
use se_assetpipe::{PipelineOptions, TextureMode, optimize};
use se_build::{PakCompression, ProjectFile, write_pak_with};

fn main() -> Result<()> {
    let out = PathBuf::from(
        std::env::args()
            .nth(1)
            .unwrap_or_else(|| "pipeline_report".into()),
    );
    std::fs::create_dir_all(&out)?;
    let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let project = ProjectFile::load(&workspace.join("demo.seproj"))?;
    let assets = project.assets_dir(&workspace);
    let tmp = std::env::temp_dir().join(format!("se_pipeline_report_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp)?;

    let pak = |dir: &std::path::Path, c: PakCompression, name: &str| -> Result<u64> {
        Ok(write_pak_with(&project, dir, &tmp.join(name), c)?.pak_bytes)
    };
    let base = pak(&assets, PakCompression::Deflate, "base.sepak")?;
    let zstd_only = pak(&assets, PakCompression::Zstd, "zstd.sepak")?;
    let mut opts = PipelineOptions::for_scene(&project.start_scene);
    opts.minify_json = false;
    opts.atlas = false;
    opts.textures = TextureMode::Png;
    optimize(&assets, &tmp.join("strip"), &opts)?;
    let strip = pak(&tmp.join("strip"), PakCompression::Deflate, "strip.sepak")?;
    let strip_zstd = pak(&tmp.join("strip"), PakCompression::Zstd, "strip_zstd.sepak")?;
    let full = optimize(
        &assets,
        &tmp.join("full"),
        &PipelineOptions::for_scene(&project.start_scene),
    )?;
    let all = pak(&tmp.join("full"), PakCompression::Zstd, "full.sepak")?;

    // Atlas d'exemple : les petites images du dépôt.
    let mut images: Vec<String> = se_assetpipe::refs::list_files(&assets)?
        .into_iter()
        .filter(|f| f.ends_with(".png"))
        .collect();
    images.sort();
    let atlas = se_assetpipe::atlas::build_atlas_from_files(&assets, &images)?;
    std::fs::write(
        out.join("atlas.png"),
        se_assetpipe::atlas::atlas_png(&atlas)?,
    )?;

    // Texture « photo » 128×128 : dégradés + motifs, compressée en BC7 puis relue.
    let (w, h) = (128_u32, 128_u32);
    let mut rgba = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let fx = x as f32 / w as f32;
            let fy = y as f32 / h as f32;
            let ring = ((fx - 0.5).hypot(fy - 0.5) * 40.0).sin() * 0.5 + 0.5;
            rgba.extend_from_slice(&[
                (240.0 * fx + 15.0 * ring) as u8,
                (138.0 * ring + 60.0 * fy) as u8,
                (60.0 + 150.0 * fy * (1.0 - fx)) as u8,
                255,
            ]);
        }
    }
    let (ktx2, _) = se_assetpipe::textures::rgba_to_ktx2(
        (w, h),
        &rgba,
        se_assetpipe::TextureTarget::Pc,
        se_assetpipe::TextureUsage::Color,
        false,
    )?;
    let decoded = se_render::ImageData::from_ktx2_bytes(&ktx2, "demo.ktx2")?;
    let src_png = se_assetpipe::encode_png(w, h, &rgba)?;
    std::fs::write(out.join("bc7_source.png"), &src_png)?;
    std::fs::write(out.join("bc7_decoded.png"), decoded.to_png()?)?;
    let mse: f64 = rgba
        .iter()
        .zip(decoded.rgba())
        .map(|(a, b)| (f64::from(*a) - f64::from(*b)).powi(2))
        .sum::<f64>()
        / rgba.len() as f64;
    let psnr = 10.0 * (255.0_f64 * 255.0 / mse.max(1e-9)).log10();

    let report = serde_json::json!({
        "pak_base_deflate": base,
        "pak_zstd_only": zstd_only,
        "pak_strip_deflate": strip,
        "pak_strip_zstd": strip_zstd,
        "pak_full_pipeline": all,
        "files_before": full.files_before,
        "files_after": full.files_after,
        "removed": full.removed.len(),
        "steps": full.steps,
        "atlas_size": [atlas.width, atlas.height],
        "atlas_images": images,
        "bc7": { "png_bytes": src_png.len(), "ktx2_bytes": ktx2.len(), "vram_rgba": w * h * 4, "vram_bc7": w * h, "psnr_db": psnr },
    });
    std::fs::write(
        out.join("report.json"),
        serde_json::to_string_pretty(&report)?,
    )
    .context("écriture du rapport")?;
    println!("{}", serde_json::to_string_pretty(&report)?);
    let _ = std::fs::remove_dir_all(&tmp);
    Ok(())
}
