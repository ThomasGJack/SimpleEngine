//! Scènes du dépôt dessinées et comparées aux images gardées dans `tests/images/` : un
//! changement du rendu qui se voit apparaît, et la carte des écarts montre où.
//!
//! Sert au test `images_reference` et au tableau de fidélité, avec les mêmes calculs.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use se_core::Engine;
use se_ecs::{RenderQuality, RenderSettings};
use se_mcp::ScreenshotRequest;
use se_render::{CompareSettings, ImageData, TextureFilter, compare_images};

use crate::capture::Capturer;

/// Écart perceptuel moyen accepté (0 : identiques, 1 : écart maximal).
pub const MAX_MEAN: f32 = 0.02;
/// Part des pixels dont l'écart se voit sans chercher.
pub const MAX_VISIBLE: f32 = 0.02;

/// Nom de l'image et scène.
pub const SCENES: [(&str, &str); 8] = [
    ("sprites_2d", "scenes/demo.sescene"),
    ("donjon_2d", "scenes/donjon_2d.sescene"),
    ("village", "scenes/village3d.sescene"),
    ("foret", "scenes/foret.sescene"),
    ("rue_nuit", "scenes/lumiere/rue_mouillee_nuit.sescene"),
    ("soleil", "scenes/lumiere/exterieur_soleil.sescene"),
    ("metal", "scenes/lumiere/metal_rugueux.sescene"),
    ("verre", "scenes/lumiere/verre.sescene"),
];

/// Dossier des images gardées.
#[must_use]
pub fn folder() -> PathBuf {
    let root = se_starter::engine_root().unwrap_or_default();
    root.join("crates/client/tests/images")
}

/// Dessine la scène `scene` de `assets`, au format des images gardées. Rend aussi le temps GPU
/// d'une image (ms), si la carte le mesure.
///
/// # Errors
/// Scène introuvable ou carte graphique absente.
pub fn draw(assets: &Path, name: &str, scene: &str) -> Result<(ImageData, Option<f64>)> {
    let mut engine = Engine::new(20.0)?;
    engine
        .load_scene(assets.join(scene))
        .with_context(|| format!("scène « {scene} »"))?;
    // Sans réglages, une scène prend la qualité conseillée pour la carte : basse en rendu
    // logiciel, haute sur une RTX. Les images gardées sont en qualité basse.
    let world = &mut engine.world;
    if world
        .query::<&RenderSettings>()
        .iter(world)
        .next()
        .is_none()
    {
        world.spawn(RenderSettings {
            quality: Some(RenderQuality::Low),
            ..RenderSettings::default()
        });
    }
    let mut capturer = Capturer::new(assets.to_path_buf(), TextureFilter::Linear);
    let request = ScreenshotRequest {
        width: 320,
        height: 180,
        center: None,
        // De près : au cadrage par défaut d'un jeu 2D (10 m de haut), les sprites sont minuscules.
        view_height: (name == "sprites_2d").then_some(1.61),
        eye: None,
        look_at: None,
    };
    let png = capturer
        .capture(&mut engine, &request)
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok((
        ImageData::from_png_bytes(&png, name)?,
        capturer.gpu_frame_ms(),
    ))
}

/// Écart d'une image à celle qui est gardée.
#[derive(Debug, Clone)]
pub struct ImageGap {
    /// Écart perceptuel moyen.
    pub mean: f32,
    /// Part des pixels visiblement différents.
    pub visible: f32,
    /// Endroit le plus faux, en pixels.
    pub place: Option<(u32, u32)>,
    /// Carte des écarts.
    pub heatmap: ImageData,
}

/// Compare `image` à l'image gardée.
///
/// # Errors
/// Tailles différentes.
pub fn compare(kept: &ImageData, image: &ImageData) -> Result<ImageGap> {
    let c = compare_images(kept, image, CompareSettings::default())?;
    Ok(ImageGap {
        mean: c.mean,
        visible: c.visible,
        place: c.regions.first().map(|r| (r.x, r.y)),
        heatmap: c.heatmap,
    })
}
