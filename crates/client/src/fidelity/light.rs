//! Écart de la lumière temps réel à l'image de référence (tracé de chemins), et son coût, sur
//! les scènes de `assets/scenes/lumiere` : caméra immobile, puis en mouvement.
//!
//! Sert à l'exemple `banc_ecart_lumiere` et au tableau de fidélité, avec les mêmes calculs.

use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use glam::{Quat, Vec3};
use se_core::Engine;
use se_ecs::{RenderQuality, RenderSettings};
use se_render::{
    Camera3d, CompareSettings, Frame3d, ImageData, OffscreenRenderer, PathTraceSettings,
    PostSettings, RenderError, compare_images, reference_key,
};
use serde_json::Value;

use crate::view3d::{SceneModels, with_offscreen_frame};

/// Scènes du banc.
pub const SCENES: [&str; 12] = [
    "piece_noire",
    "piece_fermee",
    "piece_fenetre",
    "miroir",
    "metal_rugueux",
    "verre",
    "exterieur_soleil",
    "salle_lampes",
    "rue_mouillee_nuit",
    "marche_de_nuit",
    "piscine",
    "verres_soleil",
];
/// Images d'un trajet, et images avant de juger une caméra immobile.
const PATH_FRAMES: u32 = 32;
/// Vitesse de côté (m/s) et rotation (rad/s) de la caméra : un joueur qui marche en regardant
/// autour de lui.
const WALK: f32 = 1.5;
const TURN: f32 = 0.5;
/// Passes qui calculent la lumière (début de leur nom dans le profil).
const LIGHT_PASSES: [&str; 6] = [
    "Lueur",
    "ombres",
    "sondes GI",
    "sonde de reflets",
    "éclairage",
    "post : éclairage écran",
];

/// Réglages d'un essai.
#[derive(Debug, Clone)]
pub struct LightTrial {
    /// Taille de l'image.
    pub size: (u32, u32),
    /// Préréglage du rendu temps réel.
    pub quality: RenderQuality,
    /// Échantillons par pixel de l'image de référence.
    pub samples: u32,
    /// Rebonds de l'image de référence.
    pub bounces: u32,
    /// Images chronométrées ; 0 : caméra immobile seulement, sans temps.
    pub frames: u32,
    /// Images avant de juger une caméra immobile.
    pub settle: u32,
    /// Réglages du rendu à changer, pour mesurer une technique en la coupant.
    pub set: Option<Value>,
    /// Dossier où garder les images de référence d'un essai à l'autre.
    pub references: Option<PathBuf>,
    /// Essais commencés comme dans un jeu, sans image isolée de la scène.
    pub game: bool,
    /// Puissance des lampes dans le rendu temps réel seul : autre chose que 1 simule un défaut.
    pub lamps: f32,
    /// Mesure le programme taillé pour la scène (phase 173), compilé avant les images. Coupé, le
    /// programme général donne la même image, plus lentement.
    pub fitted: bool,
    /// Précalcule d'abord la lumière du décor fixe, à cette finesse.
    pub bake: Option<se_ecs::LightBakeQuality>,
    /// Écrit chaque étape sur la sortie d'erreur.
    pub verbose: bool,
}

impl Default for LightTrial {
    fn default() -> Self {
        Self {
            size: (1920, 1080),
            quality: RenderQuality::Ultra,
            samples: 1024,
            bounces: PathTraceSettings::default().bounces,
            frames: 60,
            settle: PATH_FRAMES,
            set: None,
            references: None,
            game: false,
            lamps: 1.0,
            fitted: false,
            bake: None,
            verbose: false,
        }
    }
}

/// Fichier d'une scène donnée par son nom, ou par son chemin s'il finit par `.sescene`.
#[must_use]
pub fn scene_file(assets: &Path, scene: &str) -> PathBuf {
    if scene.ends_with(".sescene") {
        PathBuf::from(scene)
    } else {
        assets.join(format!("scenes/lumiere/{scene}.sescene"))
    }
}

/// Nom d'une scène dans le tableau et dans les images.
#[must_use]
pub fn scene_name(scene: &str) -> String {
    Path::new(scene)
        .file_stem()
        .map_or_else(|| scene.to_owned(), |s| s.to_string_lossy().into_owned())
}

/// Remplace dans `base` les champs présents dans `patch`.
fn merge(base: &mut Value, patch: &Value) {
    match (base, patch) {
        (Value::Object(base), Value::Object(patch)) => {
            for (k, v) in patch {
                merge(base.entry(k.clone()).or_insert(Value::Null), v);
            }
        }
        (base, patch) => *base = patch.clone(),
    }
}

/// Caméra du trajet, `left` secondes avant l'arrivée (la caméra de la scène).
fn on_path(end: &Camera3d, left: f32) -> Camera3d {
    let forward = (end.target - end.position).normalize_or(Vec3::NEG_Z);
    let side = forward.cross(Vec3::Y).normalize_or(Vec3::X);
    let position = end.position - side * WALK * left;
    let look = Quat::from_rotation_y(TURN * left) * (end.target - end.position);
    Camera3d {
        position,
        target: position + look,
        ..*end
    }
}

/// Résultat d'un essai.
#[derive(Debug, Clone)]
pub struct LightMeasure {
    /// Écart FLIP moyen, caméra immobile.
    pub still: f32,
    /// Écart à l'arrivée d'un trajet.
    pub moving: f32,
    /// Écart entre deux trajets aux tirages différents.
    pub grain: f32,
    /// Temps médian de chaque passe GPU (ms).
    pub passes: BTreeMap<String, f32>,
    /// Temps GPU médian d'une image (ms).
    pub total: f32,
    /// Image de référence.
    pub truth: ImageData,
    /// Image temps réel, caméra immobile.
    pub still_image: ImageData,
    /// Image temps réel à l'arrivée du trajet.
    pub moving_image: ImageData,
}

impl LightMeasure {
    /// Temps des passes qui calculent la lumière (ms).
    #[must_use]
    pub fn light(&self) -> f32 {
        self.passes
            .iter()
            .filter(|(name, _)| LIGHT_PASSES.iter().any(|p| name.starts_with(p)))
            .map(|(_, ms)| ms)
            .sum()
    }
}

fn median(values: &mut [f32]) -> f32 {
    values.sort_by(f32::total_cmp);
    values.get(values.len() / 2).copied().unwrap_or(0.0)
}

fn file_error(path: &Path, e: &std::io::Error) -> RenderError {
    RenderError::Reference(format!("{} : {e}", path.display()))
}

/// Image de référence et son exposition, relues de `trial.references` si elles y sont déjà.
fn reference(
    r: &mut OffscreenRenderer,
    frame: &Frame3d<'_>,
    trial: &LightTrial,
    (name, scene): (&str, u64),
) -> Result<(ImageData, f32), RenderError> {
    let settings = PathTraceSettings {
        samples: trial.samples,
        bounces: trial.bounces,
    };
    // Scène, préréglage ou path tracer changés : l'image gardée ne sert plus.
    let key = scene ^ reference_key(&frame.post, settings);
    let file = trial.references.as_ref().map(|dir| {
        let (w, h) = trial.size;
        dir.join(format!(
            "{name}_{w}x{h}_{}_{}_{:?}_{key:016x}.png",
            trial.samples, trial.bounces, trial.quality
        ))
    });
    if let Some(path) = &file
        && let Ok(text) = std::fs::read_to_string(path.with_extension("ev"))
        && let Ok(ev) = text.trim().parse()
    {
        return Ok((ImageData::from_png_file(path)?, ev));
    }
    let out = r.render_reference(frame, settings)?;
    if let Some(path) = &file {
        std::fs::write(path, out.image.to_png()?).map_err(|e| file_error(path, &e))?;
        let ev = path.with_extension("ev");
        std::fs::write(&ev, out.exposure_ev.to_string()).map_err(|e| file_error(&ev, &e))?;
    }
    Ok((out.image, out.exposure_ev))
}

/// Première image d'un essai : de la scène elle-même, ou d'ailleurs comme dans un jeu.
fn begin(r: &mut OffscreenRenderer, f: &mut Frame3d<'_>, game: bool) -> Result<(), RenderError> {
    let camera = f.camera;
    if game {
        f.camera.target = f.camera.position * 2.0 - f.camera.target;
    }
    f.continuous = false;
    r.draw_3d(f)?;
    f.continuous = true;
    f.camera = camera;
    Ok(())
}

/// Image vue par une caméra arrêtée depuis `wait` images. `game` : on regardait ailleurs avant,
/// comme dans un jeu.
///
/// # Errors
/// GPU perdu ou réglages refusés.
pub fn stand(
    r: &mut OffscreenRenderer,
    frame: &Frame3d<'_>,
    wait: u32,
    game: bool,
) -> Result<ImageData, RenderError> {
    let mut f = frame.clone();
    begin(r, &mut f, game)?;
    for _ in 2..wait {
        r.draw_3d(&f)?;
        r.gpu().wait_idle()?;
    }
    r.render_3d(&f)
}

/// Parcourt le trajet et rend l'image d'arrivée. `wait` : images passées au départ, qui
/// décalent la suite des tirages.
fn walk(
    r: &mut OffscreenRenderer,
    frame: &Frame3d<'_>,
    wait: u32,
    game: bool,
) -> Result<ImageData, RenderError> {
    let mut f = frame.clone();
    f.camera = on_path(&frame.camera, PATH_FRAMES as f32 * f.dt);
    begin(r, &mut f, game)?;
    for _ in 0..wait {
        r.draw_3d(&f)?;
        r.gpu().wait_idle()?;
    }
    for i in (1..PATH_FRAMES).rev() {
        f.camera = on_path(&frame.camera, i as f32 * f.dt);
        r.draw_3d(&f)?;
        r.gpu().wait_idle()?;
    }
    f.camera = frame.camera;
    r.render_3d(&f)
}

fn measure(
    r: &mut OffscreenRenderer,
    scene: &Frame3d<'_>,
    trial: &LightTrial,
    (name, content): (&str, u64),
) -> Result<LightMeasure, RenderError> {
    let compare = CompareSettings::default();
    r.renderer_3d()?.fit_light_now = trial.fitted;
    let mut frame = scene.clone();
    frame.dt = 1.0 / 60.0;
    let start = std::time::Instant::now();
    let step = |what: &str| {
        if trial.verbose {
            eprintln!("  {name} : {what} ({:.1} s)", start.elapsed().as_secs_f32());
        }
    };
    let (truth, exposure) = reference(r, &frame, trial, (name, content))?;
    step("référence");
    frame.post.exposure.auto = false;
    frame.post.exposure.compensation = exposure;
    let mut lamps = frame.point_lights.to_vec();
    for lamp in &mut lamps {
        lamp.intensity *= trial.lamps;
    }
    frame.point_lights = &lamps;
    let still = stand(r, &frame, trial.settle, trial.game)?;
    // Comme en jeu, le joueur est déjà là depuis un moment quand il se met à marcher.
    let before = if trial.game { trial.settle } else { 0 };
    // Sans image chronométrée : la caméra immobile seule, pour essayer vite un réglage.
    let (first, second, warm_up) = if trial.frames == 0 {
        (still.clone(), still.clone(), 0)
    } else {
        (
            walk(r, &frame, before, trial.game)?,
            walk(r, &frame, before + 5, trial.game)?,
            8,
        )
    };
    step("caméra immobile et deux trajets");
    let moving = compare_images(&truth, &first, compare)?.mean;
    let grain = compare_images(&first, &second, compare)?.mean;

    let mut times: BTreeMap<String, Vec<f32>> = BTreeMap::new();
    let mut totals = Vec::new();
    let mut f = frame.clone();
    f.continuous = true;
    for i in 0..trial.frames + warm_up {
        // Aller et retour devant la scène.
        let t = i as f32 * f.dt;
        f.camera = on_path(&frame.camera, (t * 2.0).sin() * 0.25);
        r.draw_3d(&f)?;
        r.gpu().wait_idle()?;
        let (gpu, three) = r.gpu_and_3d()?;
        let profile = three.collect_profile(gpu);
        if i < warm_up {
            continue;
        }
        totals.push(profile.gpu_ms);
        for p in &profile.passes {
            times.entry(p.name.clone()).or_default().push(p.ms);
        }
    }
    step("temps par passe");
    Ok(LightMeasure {
        still: compare_images(&truth, &still, compare)?.mean,
        moving,
        grain,
        passes: times
            .into_iter()
            .map(|(name, mut v)| (name, median(&mut v)))
            .collect(),
        total: median(&mut totals),
        truth,
        still_image: still,
        moving_image: first,
    })
}

/// Précalcule la lumière du décor de `engine` dans un fichier provisoire, et l'y branche.
fn bake(
    renderer: &mut OffscreenRenderer,
    engine: &mut Engine,
    models: &mut SceneModels,
    quality: se_ecs::LightBakeQuality,
    verbose: bool,
) -> Result<()> {
    let dir = std::env::temp_dir().join(format!("se-lumiere-{}", std::process::id()));
    let file = dir.join("decor.selight").to_string_lossy().into_owned();
    let mut baker = crate::light_bake::LightBaker::default();
    loop {
        engine.world.insert_resource(se_ecs::LightBake {
            order: Some(se_ecs::LightBakeOrder {
                file: file.clone(),
                quality,
                max_megabytes: 16.0,
                seconds: 5.0,
                ..se_ecs::LightBakeOrder::default()
            }),
            answer: None,
        });
        baker.answer(renderer, engine, models);
        let state = (engine.world.remove_resource::<se_ecs::LightBake>())
            .and_then(|b| b.answer)
            .context("calcul de la lumière sans réponse")?
            .map_err(anyhow::Error::msg)?;
        if verbose {
            eprintln!("  lumière du décor : {:.0} %", state.done * 100.0);
        }
        if state.finished {
            println!(
                "    lumière précalculée : {:.1} s, {} points, {:.2} Mo, {} objets",
                state.seconds, state.points, state.megabytes, state.still
            );
            break;
        }
    }
    let light = se_ecs::BakedLighting {
        file,
        enabled: true,
    };
    engine.world.spawn((se_ecs::Name::new("lumière"), light));
    Ok(())
}

/// Mesure la scène `scene` de `assets`.
///
/// # Errors
/// Scène ou modèle introuvable, erreur GPU, réglage inconnu dans `set`.
pub fn measure_scene(
    renderer: &mut OffscreenRenderer,
    assets: &Path,
    scene: &str,
    trial: &LightTrial,
) -> Result<LightMeasure> {
    let mut engine = Engine::new(20.0)?;
    let file = scene_file(assets, scene);
    engine
        .load_scene(&file)
        .with_context(|| format!("scène « {} »", file.display()))?;
    let mut hasher = DefaultHasher::new();
    std::fs::read(&file)
        .with_context(|| format!("scène « {} »", file.display()))?
        .hash(&mut hasher);
    let content = hasher.finish();
    let world = &mut engine.world;
    for mut s in world.query::<&mut RenderSettings>().iter_mut(world) {
        s.quality = Some(trial.quality);
    }
    // Un moteur 3D neuf par scène : aucun reste de la précédente.
    let mut models = SceneModels::new(assets.to_path_buf());
    if let Some(quality) = trial.bake {
        bake(renderer, &mut engine, &mut models, quality, trial.verbose)?;
    }
    with_offscreen_frame(
        renderer,
        trial.size,
        &mut engine,
        &mut models,
        |r, frame| {
            let mut frame = frame.clone();
            if let Some(patch) = &trial.set {
                let wrong = |e: serde_json::Error| {
                    RenderError::Reference(format!("réglage du rendu inconnu ({e})"))
                };
                let mut all = serde_json::to_value(&frame.post).map_err(wrong)?;
                merge(&mut all, patch);
                frame.post = serde_json::from_value::<PostSettings>(all).map_err(wrong)?;
            }
            measure(r, &frame, trial, (&scene_name(scene), content))
        },
    )
}
