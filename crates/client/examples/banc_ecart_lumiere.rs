//! Phase 151 — banc de la lumière : temps GPU par passe et écart à l'image de référence, caméra
//! immobile puis en mouvement.
//!
//! ```text
//! cargo run --release -p client --example banc_ecart_lumiere -- [--scenes miroir,verre]
//!     [--size 1920x1080] [--quality ultra] [--samples 1024] [--bounces 8] [--frames 60] [--settle 32]
//!     [--set '{"ray_tracing":{"path_bounces":4}}'] [--png dossier] [--json fichier]
//!     [--references dossier] [--start capture|game]
//! ```
//!
//! Pour chaque scène de `assets/scenes/lumiere`, ou chaque fichier `.sescene` donné par son chemin :
//!
//! - **immobile** : écart après 32 images continues (ce que voit un joueur arrêté) ;
//! - **mouvement** : la caméra avance de côté et tourne pendant 32 images, puis l'image est
//!   comparée à la référence de sa position d'arrivée (traînées, retard de la lumière) ;
//! - **grain** : écart entre deux passages du même trajet avec d'autres tirages (scintillement) ;
//! - **temps** : médiane de chaque passe GPU, caméra en mouvement.
//!
//! `--frames 0` ne mesure que la caméra immobile (les autres colonnes n'ont alors aucun sens).
//!
//! `--start` : `capture` (d'office) commence chaque essai par une image isolée, calculée avec
//! beaucoup de tirages et sans cache de lumière ; elle pèse encore dans la moyenne à la fin de
//! l'essai. `game` commence comme un jeu : la caméra regardait ailleurs et découvre la scène, puis
//! attend `--settle` images avant de marcher.
//!
//! `--set` change des réglages du rendu : une technique se mesure en la coupant. Les temps sont ceux
//! du programme taillé pour la scène, que le jeu compile à côté de la partie ; ceux du programme
//! général, en attendant, se mesurent avec `{"ray_tracing":{"path_fitted":false}}`.
//! `--references` garde les images de référence d'un essai à l'autre (vider le dossier si une
//! scène, un matériau ou une lampe change).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use client::view3d::{SceneModels, with_offscreen_frame};
use glam::{Quat, Vec3};
use se_core::Engine;
use se_ecs::{RenderQuality, RenderSettings};
use se_render::{
    Camera3d, CompareSettings, Frame3d, ImageData, OffscreenRenderer, PathTraceSettings,
    PostSettings, RenderError, compare_images,
};
use serde_json::{Value, json};

const SCENES: [&str; 10] = [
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

struct Args {
    scenes: Vec<String>,
    size: (u32, u32),
    quality: RenderQuality,
    samples: u32,
    /// Rebonds de l'image de référence.
    bounces: u32,
    frames: u32,
    /// Images avant de juger une caméra immobile.
    settle: u32,
    set: Option<Value>,
    png: Option<PathBuf>,
    json: Option<PathBuf>,
    references: Option<PathBuf>,
    /// Essais commencés comme dans un jeu, sans image isolée de la scène.
    game: bool,
}

fn args() -> Result<Args> {
    let mut out = Args {
        scenes: SCENES.map(str::to_owned).to_vec(),
        size: (1920, 1080),
        quality: RenderQuality::Ultra,
        samples: 1024,
        bounces: PathTraceSettings::default().bounces,
        frames: 60,
        settle: PATH_FRAMES,
        set: None,
        png: None,
        json: None,
        references: None,
        game: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        let v = it
            .next()
            .with_context(|| format!("valeur manquante après {a}"))?;
        match a.as_str() {
            "--scenes" => out.scenes = v.split(',').map(str::to_owned).collect(),
            "--size" => {
                let (w, h) = v
                    .split_once('x')
                    .with_context(|| format!("--size attend LxH, reçu {v}"))?;
                out.size = (w.parse()?, h.parse()?);
            }
            "--quality" => out.quality = serde_json::from_value(json!(v)).context("--quality")?,
            "--samples" => out.samples = v.parse()?,
            "--bounces" => out.bounces = v.parse()?,
            "--frames" => out.frames = v.parse()?,
            "--settle" => out.settle = v.parse()?,
            "--set" => {
                out.set = Some(serde_json::from_str(&v).context("--set attend un objet JSON")?);
            }
            "--png" => out.png = Some(v.into()),
            "--json" => out.json = Some(v.into()),
            "--references" => out.references = Some(v.into()),
            "--start" => {
                out.game = match v.as_str() {
                    "game" => true,
                    "capture" => false,
                    _ => bail!("--start attend capture ou game, reçu {v}"),
                };
            }
            _ => bail!(
                "option inconnue « {a} » ; options : --scenes, --size, --quality, --samples, --bounces, --frames, --settle, --set, --png, --json, --references, --start"
            ),
        }
    }
    let known = |s: &str| SCENES.contains(&s) || s.ends_with(".sescene");
    if let Some(s) = out.scenes.iter().find(|s| !known(s)) {
        bail!(
            "scène inconnue « {s} » ; scènes : {}, ou un fichier .sescene",
            SCENES.join(", ")
        );
    }
    Ok(out)
}

/// Fichier d'une scène donnée par son nom, ou par son chemin s'il finit par `.sescene`.
fn scene_file(root: &Path, scene: &str) -> PathBuf {
    if scene.ends_with(".sescene") {
        PathBuf::from(scene)
    } else {
        root.join(format!("scenes/lumiere/{scene}.sescene"))
    }
}

/// Nom d'une scène dans le tableau et dans les images.
fn scene_name(scene: &str) -> String {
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

struct Measure {
    still: f32,
    moving: f32,
    grain: f32,
    passes: BTreeMap<String, f32>,
    total: f32,
}

impl Measure {
    fn light(&self) -> f32 {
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

/// Image de référence et son exposition, relues de `--references` si elles y sont déjà.
fn reference(
    r: &mut OffscreenRenderer,
    frame: &Frame3d<'_>,
    args: &Args,
    name: &str,
) -> Result<(ImageData, f32), RenderError> {
    let file = args.references.as_ref().map(|dir| {
        let (w, h) = args.size;
        dir.join(format!(
            "{name}_{w}x{h}_{}_{}.png",
            args.samples, args.bounces
        ))
    });
    if let Some(path) = &file
        && let Ok(text) = std::fs::read_to_string(path.with_extension("ev"))
        && let Ok(ev) = text.trim().parse()
    {
        return Ok((ImageData::from_png_file(path)?, ev));
    }
    let settings = PathTraceSettings {
        samples: args.samples,
        bounces: args.bounces,
    };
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

/// Image vue par une caméra arrêtée depuis `wait` images.
fn stand(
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
    args: &Args,
    name: &str,
) -> Result<Measure, RenderError> {
    let compare = CompareSettings::default();
    let mut frame = scene.clone();
    frame.dt = 1.0 / 60.0;
    let start = std::time::Instant::now();
    let step = |what: &str| eprintln!("  {name} : {what} ({:.1} s)", start.elapsed().as_secs_f32());
    let (truth, exposure) = reference(r, &frame, args, name)?;
    step("référence");
    frame.post.exposure.auto = false;
    frame.post.exposure.compensation = exposure;
    let still = stand(r, &frame, args.settle, args.game)?;
    // Comme en jeu, le joueur est déjà là depuis un moment quand il se met à marcher.
    let before = if args.game { args.settle } else { 0 };
    // `--frames 0` : la caméra immobile seule, pour essayer vite un réglage.
    let (first, second, warm_up) = if args.frames == 0 {
        (still.clone(), still.clone(), 0)
    } else {
        (
            walk(r, &frame, before, args.game)?,
            walk(r, &frame, before + 5, args.game)?,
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
    for i in 0..args.frames + warm_up {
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
    if let Some(dir) = &args.png {
        let save = |suffix: &str, image: &ImageData| -> Result<(), RenderError> {
            let path = dir.join(format!("{name}_{suffix}.png"));
            std::fs::write(&path, image.to_png()?).map_err(|e| file_error(&path, &e))
        };
        save("reference", &truth)?;
        save("immobile", &still)?;
        save("mouvement", &first)?;
    }
    Ok(Measure {
        still: compare_images(&truth, &still, compare)?.mean,
        moving,
        grain,
        passes: times
            .into_iter()
            .map(|(name, mut v)| (name, median(&mut v)))
            .collect(),
        total: median(&mut totals),
    })
}

fn main() -> Result<()> {
    let args = args()?;
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    for dir in [&args.png, &args.references].into_iter().flatten() {
        std::fs::create_dir_all(dir)?;
    }
    let mut renderer = OffscreenRenderer::new(args.size.0, args.size.1)?;
    println!("GPU : {}", renderer.gpu().adapter_summary());
    let mut rows = Vec::new();
    println!("| Scène | Immobile | Mouvement | Grain | Lumière (ms) | Image (ms) |");
    println!("|---|---|---|---|---|---|");
    for scene in &args.scenes {
        let name = &scene_name(scene);
        let mut engine = Engine::new(20.0)?;
        engine.load_scene(scene_file(&root, scene))?;
        let world = &mut engine.world;
        for mut s in world.query::<&mut RenderSettings>().iter_mut(world) {
            s.quality = Some(args.quality);
        }
        // Un moteur 3D neuf par scène : aucun reste de la précédente.
        let mut models = SceneModels::new(root.clone());
        let m = with_offscreen_frame(
            &mut renderer,
            args.size,
            &mut engine,
            &mut models,
            |r, frame| {
                let mut frame = frame.clone();
                if let Some(patch) = &args.set {
                    let wrong = |e: serde_json::Error| {
                        RenderError::Reference(format!("--set : réglage inconnu ({e})"))
                    };
                    let mut all = serde_json::to_value(&frame.post).map_err(wrong)?;
                    merge(&mut all, patch);
                    frame.post = serde_json::from_value::<PostSettings>(all).map_err(wrong)?;
                }
                // Le programme taillé pour la scène se mesure compilé, comme en jeu une fois prêt.
                r.renderer_3d()?.fit_light_now = true;
                measure(r, &frame, &args, name)
            },
        )?;
        println!(
            "| {name} | {:.3} | {:.3} | {:.3} | {:.2} | {:.2} |",
            m.still,
            m.moving,
            m.grain,
            m.light(),
            m.total
        );
        for (pass, ms) in m.passes.iter().filter(|(_, ms)| **ms >= 0.01) {
            println!("    {pass:<50} {ms:>8.3} ms");
        }
        rows.push(json!({
            "scene": name, "still": m.still, "moving": m.moving, "grain": m.grain,
            "light_ms": m.light(), "gpu_ms": m.total, "passes": m.passes,
        }));
    }
    if let Some(path) = &args.json {
        std::fs::write(path, serde_json::to_string_pretty(&rows)?)?;
    }
    Ok(())
}
