//! Phase 192 : tableau de fidélité complet. Les sondes de `se_fidelity`, plus celles qui ont
//! besoin du rendu : lumière, images gardées et vitesse.

pub mod camera;
pub mod caustics;
pub mod images;
pub mod keys;
pub mod light;
pub mod pour;
pub mod room;
pub mod speed;

use std::path::{Path, PathBuf};

use glam::Vec3;
use se_character::{Figure, PortraitAsk};
use se_debug::{PerfBaseline, PerfReport};
use se_ecs::RenderQuality;
use se_fidelity::{
    Ask, Board, Curve, Defect, Desk, FidelityError, PERF_FOLDER, Picture, Probe, ProbeError,
    Reading, Setup, Tolerance,
};
use se_render::{FireTrialAsk, ImageData, OffscreenRenderer, Quality};

use crate::portrait::PortraitStudio;
use light::{LightMeasure, LightTrial};

/// Ralentissement permis (%), celui de `scripts/perf-check`.
const SLOWER: f64 = 25.0;

/// Lampes deux fois trop fortes dans une seule scène : le défaut volontaire ne doit toucher
/// que ses lignes.
const FAULTY_SCENE: &str = "salle_lampes";

fn failed(e: impl std::fmt::Display) -> ProbeError {
    ProbeError::Failed(format!("{e:#}"))
}

fn picture(title: &str, image: &ImageData) -> Result<Picture, ProbeError> {
    Ok(Picture {
        title: title.to_owned(),
        png: image.to_png().map_err(failed)?,
    })
}

/// Lumière temps réel face au tracé de chemins. Mesures : « scène/still », « scène/moving ».
pub struct Light {
    assets: PathBuf,
    trial: LightTrial,
}

impl Light {
    /// Scènes de `assets`, essai réglé par `trial` ; la qualité est celle du tableau.
    #[must_use]
    pub fn new(assets: PathBuf, trial: LightTrial) -> Self {
        Self { assets, trial }
    }
}

/// Tirages par pixel de l'image de référence. En ultra, le grain d'une référence plus rapide
/// (0,028 à 2 048 tirages) compterait dans un écart jugé à 0,05 ; ailleurs l'écart est bien
/// plus grand que lui.
const FINE: u32 = 4096;
const QUICK: u32 = 512;

/// Réglages du tableau : l'image d'un joueur déjà là depuis une seconde, en 1080p. L'exemple
/// `banc_ecart_lumiere` rend les mêmes valeurs avec les mêmes.
#[must_use]
pub fn light_trial() -> LightTrial {
    LightTrial {
        samples: FINE,
        game: true,
        settle: 60,
        ..LightTrial::default()
    }
}

/// Efface les images de référence gardées pour `quality` : le mode complet les refait.
fn forget(folder: &Path, quality: RenderQuality) -> std::io::Result<()> {
    let mark = format!("_{quality:?}_");
    for entry in std::fs::read_dir(folder)? {
        let path = entry?.path();
        if path
            .file_name()
            .is_some_and(|n| n.to_string_lossy().contains(&mark))
        {
            std::fs::remove_file(path)?;
        }
    }
    Ok(())
}

impl Probe for Light {
    fn name(&self) -> &'static str {
        "light"
    }

    fn sources(&self) -> &'static [&'static str] {
        &["crates/render", "crates/client/src/view3d.rs"]
    }

    fn per_quality(&self) -> bool {
        true
    }

    fn measure(&mut self, ask: &Ask<'_>) -> Result<Vec<Reading>, ProbeError> {
        let quality: RenderQuality =
            serde_json::from_value(serde_json::json!(ask.quality)).map_err(failed)?;
        let (w, h) = self.trial.size;
        let mut renderer =
            OffscreenRenderer::new(w, h).map_err(|e| ProbeError::Unavailable(e.to_string()))?;
        if let Some(folder) = &self.trial.references {
            std::fs::create_dir_all(folder).map_err(failed)?;
            if ask.fresh {
                forget(folder, quality).map_err(failed)?;
            }
        }
        let mut out = Vec::new();
        for scene in light::SCENES
            .into_iter()
            .filter(|s| ask.wants(&format!("{s}/")))
        {
            let faulty = ask.defect == Some(Defect::Lamp) && scene == FAULTY_SCENE;
            let trial = LightTrial {
                quality,
                samples: if quality == RenderQuality::Ultra {
                    self.trial.samples
                } else {
                    self.trial.samples.min(QUICK)
                },
                lamps: if faulty { 2.0 } else { 1.0 },
                ..self.trial.clone()
            };
            let m =
                light::measure_scene(&mut renderer, &self.assets, scene, &trial).map_err(failed)?;
            out.extend(light_readings(scene, &m)?.map(|r| r.faulty(faulty)));
        }
        Ok(out)
    }
}

fn light_readings(scene: &str, m: &LightMeasure) -> Result<[Reading; 2], ProbeError> {
    let reading = |what: &str, gap: f32, image: &ImageData| -> Result<Reading, ProbeError> {
        let mut r = Reading::new(format!("{scene}/{what}"), f64::from(gap))
            .costing(m.total.into(), "image");
        r.pictures = vec![picture("moteur", image)?, picture("référence", &m.truth)?];
        Ok(r)
    };
    Ok([
        reading("still", m.still, &m.still_image)?,
        reading("moving", m.moving, &m.moving_image)?,
    ])
}

/// Visage du jeu face à l'image de référence (phase 193). Mesures : « teinte/lumière » (%).
pub struct Faces {
    assets: PathBuf,
}

/// Peaux du tableau : part de mélanine et de sang.
const FACES: [(&str, f64, f64); 3] = [
    ("claire", 0.03, 0.02),
    ("mate", 0.11, 0.03),
    ("noire", 0.36, 0.03),
];
/// Tirages par pixel de la référence : son grain compte alors pour moins d'un demi pour cent.
const FACE_SAMPLES: u32 = 512;

impl Probe for Faces {
    fn name(&self) -> &'static str {
        "portrait"
    }

    fn sources(&self) -> &'static [&'static str] {
        &[
            "crates/render",
            "crates/living",
            "crates/client/src/portrait.rs",
        ]
    }

    fn measure(&mut self, ask: &Ask<'_>) -> Result<Vec<Reading>, ProbeError> {
        let renderer =
            OffscreenRenderer::new(16, 16).map_err(|e| ProbeError::Unavailable(e.to_string()))?;
        if renderer.gpu().is_software() {
            return Err(ProbeError::Unavailable(
                "douze portraits de référence demandent une vraie carte graphique".to_owned(),
            ));
        }
        drop(renderer);
        let catalog = se_character::Catalog::load(&self.assets).map_err(failed)?;
        let (bare, _) = Figure::from_description("une femme chauve de 30 ans", 7, &catalog);
        let mut studio = PortraitStudio::new(self.assets.clone());
        let mut out = Vec::new();
        for (name, melanin, blood) in FACES {
            let skin = serde_json::json!({
                "skin": { "melanine": melanin, "sang": blood, "rousseur": 0.0 },
                "hair": { "style": "chauve", "barbe": "aucune" },
            });
            let figure = bare.patched(&skin, &catalog).map_err(failed)?;
            let mut character = figure.to_character(&catalog);
            character.parts.remove("chapeau");
            for light in se_character::PORTRAIT_LIGHTS {
                let measure = format!("{name}/{light}");
                if !ask.wants(&measure) {
                    continue;
                }
                let start = std::time::Instant::now();
                let ask = PortraitAsk {
                    light: light.to_owned(),
                    turn: 25.0,
                    size: (480, 600),
                    samples: FACE_SAMPLES,
                };
                let shot = studio
                    .take(&character, Some(&figure), &ask)
                    .map_err(failed)?;
                let Some(gap) = shot.gap else {
                    return Err(ProbeError::Unavailable(shot.note.unwrap_or_default()));
                };
                let ms = start.elapsed().as_secs_f64() * 1000.0;
                let mut r = Reading::new(measure, f64::from(gap) * 100.0).costing(ms, "essai");
                r.pictures = vec![Picture {
                    title: "moteur, puis référence".to_owned(),
                    png: shot.png,
                }];
                out.push(r);
            }
        }
        Ok(out)
    }
}

/// Lumière aux points de la pièce de référence, face à un autre logiciel (phase 186). Mesures :
/// « scène/point/lux » et « scène/point/nits ».
pub struct Room {
    assets: PathBuf,
}

/// Erreur type visée, bien sous les tolérances, et tirages par point au plus.
const ROOM_PRECISION: (f32, u32) = (0.003, 1 << 20);

impl Probe for Room {
    fn name(&self) -> &'static str {
        "room"
    }

    fn sources(&self) -> &'static [&'static str] {
        &["crates/render", "crates/client/src/view3d.rs"]
    }

    fn measure(&mut self, ask: &Ask<'_>) -> Result<Vec<Reading>, ProbeError> {
        let mut renderer =
            OffscreenRenderer::new(320, 180).map_err(|e| ProbeError::Unavailable(e.to_string()))?;
        let support = renderer.gpu().ray_tracing();
        if !support.ray_query {
            return Err(ProbeError::Unavailable(support.reason));
        }
        let mut out = Vec::new();
        for scene in room::ROOMS {
            let wanted: Vec<String> = room::points(scene)
                .map_err(failed)?
                .into_iter()
                .map(|p| p.name)
                .filter(|p| ask.wants(&format!("{scene}/{p}/")))
                .collect();
            if wanted.is_empty() {
                continue;
            }
            let read =
                room::measure_points(&mut renderer, &self.assets, scene, &wanted, ROOM_PRECISION)
                    .map_err(failed)?;
            for m in read {
                let name = format!("{scene}/{}", m.point.name);
                let lux = f64::from(m.lux[room::BOUNCES.len() - 1]);
                out.push(Reading::new(format!("{name}/lux"), lux));
                if let Some(nits) = m.luminance {
                    out.push(Reading::new(format!("{name}/nits"), nits.into()));
                }
            }
        }
        Ok(out)
    }
}

/// Images gardées avec les tests. Mesures : « scène/mean » et « scène/visible » (%).
pub struct Images {
    assets: PathBuf,
}

impl Probe for Images {
    fn name(&self) -> &'static str {
        "images"
    }

    fn sources(&self) -> &'static [&'static str] {
        &["crates/render", "crates/render2d", "crates/client/src"]
    }

    fn measure(&mut self, ask: &Ask<'_>) -> Result<Vec<Reading>, ProbeError> {
        let folder = images::folder();
        if !folder.is_dir() {
            return Err(ProbeError::Unavailable(
                "les images gardées sont avec les sources du moteur".to_owned(),
            ));
        }
        OffscreenRenderer::new(16, 16).map_err(|e| ProbeError::Unavailable(e.to_string()))?;
        let mut out = Vec::new();
        for (name, scene) in images::SCENES {
            if !ask.wants(&format!("{name}/")) {
                continue;
            }
            let kept =
                ImageData::from_png_file(folder.join(format!("{name}.png"))).map_err(failed)?;
            let (image, gpu) = images::draw(&self.assets, name, scene).map_err(failed)?;
            let gap = images::compare(&kept, &image).map_err(failed)?;
            for (what, value) in [("mean", gap.mean), ("visible", gap.visible * 100.0)] {
                let mut r = Reading::new(format!("{name}/{what}"), f64::from(value));
                r.cost = gpu.map(|ms| se_fidelity::Cost { ms, per: "image" });
                r.pictures = vec![
                    picture("moteur", &image)?,
                    picture("image gardée", &kept)?,
                    picture("écarts", &gap.heatmap)?,
                ];
                out.push(r);
            }
        }
        Ok(out)
    }
}

/// Ralentissement depuis la mesure gardée par `scripts/perf-check` sur cette machine.
/// Mesures : « tick », « rendu », « gpu » (%).
pub struct Speed {
    scene: PathBuf,
    folder: PathBuf,
}

/// Mesure gardée de cette machine. Un moteur compilé sans optimisation a la sienne.
fn baseline_file(folder: &Path, name: &str) -> PathBuf {
    let arch = if cfg!(windows) {
        std::env::var("PROCESSOR_ARCHITECTURE").unwrap_or_else(|_| "AMD64".to_owned())
    } else {
        std::env::consts::ARCH.to_owned()
    };
    let os = match std::env::consts::OS {
        "linux" => "Linux",
        "macos" => "Darwin",
        other => other,
    };
    let build = if cfg!(debug_assertions) { "-debug" } else { "" };
    folder.join(format!("{name}-{os}-{arch}{build}.seperf"))
}

impl Probe for Speed {
    fn name(&self) -> &'static str {
        "speed"
    }

    fn sources(&self) -> &'static [&'static str] {
        &["crates"]
    }

    fn measure(&mut self, _: &Ask<'_>) -> Result<Vec<Reading>, ProbeError> {
        // Comme `scripts/perf-check` : même scène, même nombre de ticks, même seuil.
        let (now, _) = speed::bench(&self.scene, 400).map_err(failed)?;
        slowdowns(&baseline_file(&self.folder, "baseline"), &now, |metric| {
            if metric == "tick" { "tick" } else { "image" }
        })
    }
}

/// Ralentissement de chaque métrique depuis la mesure gardée dans `file`, créée au premier
/// passage. `per` : à quoi se rapporte la durée d'une métrique.
fn slowdowns(
    file: &Path,
    now: &PerfBaseline,
    per: fn(&str) -> &'static str,
) -> Result<Vec<Reading>, ProbeError> {
    let before = if file.is_file() {
        PerfBaseline::load(file).map_err(failed)?
    } else {
        now.save(file).map_err(failed)?;
        now.clone()
    };
    let report = PerfReport::compare(&before, now, SLOWER);
    Ok(report
        .comparisons
        .iter()
        .map(|c| {
            // Le seuil de `perf_check` ignore aussi les écarts de quelques microsecondes.
            let slower = if c.status == "régression" {
                c.change_pct
            } else {
                c.change_pct.clamp(0.0, SLOWER)
            };
            Reading::new(c.metric.clone(), slower)
                .within(Tolerance::Absolute(SLOWER))
                .costing(c.current_ms, per(&c.metric))
        })
        .collect())
}

/// Vitesse de l'ECS seul, face à la mesure gardée sur cette machine (phase 218). Mesures :
/// « creer », « supprimer », « acces » et « lancer » (%).
struct EcsSpeed {
    folder: PathBuf,
    objects: usize,
}

/// Lignes du banc suivies par le tableau, et leur nom de mesure.
const ECS_LINES: [(&str, &str); 4] = [
    ("créer un par un", "creer"),
    ("supprimer", "supprimer"),
    ("lire un objet par son entité", "acces"),
    ("lancer 100 systèmes vides", "lancer"),
];

impl Probe for EcsSpeed {
    fn name(&self) -> &'static str {
        "ecs"
    }

    fn sources(&self) -> &'static [&'static str] {
        &["crates/ecs", "crates/core", "vendor"]
    }

    fn measure(&mut self, _: &Ask<'_>) -> Result<Vec<Reading>, ProbeError> {
        let lines = se_core::ecs_bench_here(self.objects, 9).map_err(failed)?;
        let samples = ECS_LINES
            .iter()
            .filter_map(|(line, metric)| {
                let line = lines.iter().find(|l| l.name == *line)?;
                // Le passage le plus rapide : c'est lui qui varie le moins.
                Some(((*metric).to_owned(), vec![line.best_ms]))
            })
            .collect();
        let now = PerfBaseline::from_samples("ecs", &samples);
        slowdowns(&baseline_file(&self.folder, "ecs"), &now, |_| "passage")
    }
}

/// Deux liquides versés en temps réel, au rythme d'une partie. Mesures : « image » (ms) et
/// « late » (images en retard).
struct Pour;

impl Probe for Pour {
    fn name(&self) -> &'static str {
        "pour"
    }

    fn sources(&self) -> &'static [&'static str] {
        &[
            "crates/liquid",
            "crates/render",
            "crates/client/src/drops_view.rs",
        ]
    }

    fn measure(&mut self, _: &Ask<'_>) -> Result<Vec<Reading>, ProbeError> {
        let trial = pour::PourTrial::default();
        let mut renderer = OffscreenRenderer::new(trial.size.0, trial.size.1)
            .map_err(|e| ProbeError::Unavailable(e.to_string()))?;
        if renderer.gpu().is_software() {
            return Err(ProbeError::Unavailable(
                "le temps réel se mesure sur une vraie carte graphique".to_owned(),
            ));
        }
        let seconds = pour::run(&mut renderer, &trial, |_| {}).map_err(failed)?;
        let count = seconds.len().max(1) as f64;
        let mean = |of: fn(&pour::Second) -> f64| seconds.iter().map(of).sum::<f64>() / count;
        let image = mean(|s| s.image.mean());
        let late = seconds.last().map_or(0, |s| s.late);
        let share = 100.0 * f64::from(late) / (count * pour::RATE);
        Ok(vec![
            Reading::new("image", image).costing(mean(|s| s.flow.mean()), "image"),
            Reading::new("late", share).costing(mean(|s| s.gpu.mean()), "image"),
        ])
    }
}

/// Feux d'essai du tableau : nom, puissance (kW), diamètre du foyer (m).
const FIRES: [(&str, f32, f32); 2] = [("60kw", 60.0, 0.4), ("300kw", 300.0, 0.8)];

/// Un feu en air calme face aux lois publiées (phase 191). Mesures : « feu/height » (m),
/// « feu/puffing » (Hz), « feu/temperature_1 » à « _5 » (°C) et « feu/speed_1 » à « _5 » (m/s), de
/// 0,3 à 1,5 m pour 60 kW et aux mêmes hauteurs réduites pour les autres.
struct Fire;

impl Probe for Fire {
    fn name(&self) -> &'static str {
        "fire"
    }

    fn sources(&self) -> &'static [&'static str] {
        &["crates/render/src/three/volume", "crates/look/src/fire.rs"]
    }

    fn per_quality(&self) -> bool {
        true
    }

    fn measure(&mut self, ask: &Ask<'_>) -> Result<Vec<Reading>, ProbeError> {
        let quality = match serde_json::from_value(serde_json::json!(ask.quality)) {
            Ok(RenderQuality::Low) => Quality::Low,
            Ok(RenderQuality::Medium) => Quality::Medium,
            Ok(RenderQuality::Ultra) => Quality::Ultra,
            Ok(_) => Quality::High,
            Err(e) => return Err(failed(e)),
        };
        let mut renderer =
            OffscreenRenderer::new(16, 16).map_err(|e| ProbeError::Unavailable(e.to_string()))?;
        let (gpu, three) = renderer.gpu_and_renderer_3d().map_err(failed)?;
        let mut out = Vec::new();
        for (name, power, diameter) in FIRES {
            if !ask.wants(&format!("{name}/")) {
                continue;
            }
            let fire = se_ecs::SmokeFire {
                radius: Some(0.5 * diameter),
                soot: 0.015,
                ..se_ecs::SmokeFire::fire(power)
            };
            let system = se_look::volume_system((1, Vec3::ZERO), &fire, (0.0, None), Vec3::ZERO)
                .ok_or_else(|| ProbeError::Failed(format!("{name} : feu éteint")))?;
            let trial = FireTrialAsk {
                quality,
                ..FireTrialAsk::default()
            };
            let start = std::time::Instant::now();
            let trial = three
                .fire_trial(gpu, &system, &[], &trial)
                .ok_or_else(|| ProbeError::Failed("la carte graphique n'a pas répondu".into()))?;
            // Coût d'une seconde de feu, départ compris (6 s).
            let ms = start.elapsed().as_secs_f64() * 1e3 / f64::from(trial.seconds + 6.0);
            let profile = crate::fire_trial::profile(power, diameter, &trial);
            let mut push = |what: String, value: f32, curve: Option<Curve>| {
                let mut r =
                    Reading::new(format!("{name}/{what}"), f64::from(value)).costing(ms, "seconde");
                r.curve = curve;
                out.push(r);
            };
            push("height".into(), profile.flame_height, None);
            push("puffing".into(), profile.puffing, None);
            for (i, z) in profile.compared().into_iter().enumerate() {
                let Some(p) = profile.at(z) else { continue };
                let curve = |y: &str, read: fn(&se_ecs::FirePoint) -> [f32; 2]| {
                    let line = |k: usize| {
                        let points = profile.points.iter();
                        points
                            .map(|p| [f64::from(p.height), f64::from(read(p)[k])])
                            .collect()
                    };
                    (i == 0).then(|| Curve {
                        x: "hauteur (m)".to_owned(),
                        y: y.to_owned(),
                        measured: line(0),
                        expected: line(1),
                    })
                };
                let hot = curve("température (°C)", |p| [p.celsius, p.law_celsius]);
                let fast = curve("vitesse (m/s)", |p| [p.speed, p.law_speed]);
                push(format!("temperature_{}", i + 1), p.celsius, hot);
                push(format!("speed_{}", i + 1), p.speed, fast);
            }
        }
        Ok(out)
    }
}

/// Tableau complet. `assets` : ceux du moteur. `project` : dossier où garder les mesures de
/// cette machine ; les `.seref` de son dossier `fidelity` s'ajoutent.
///
/// # Errors
/// Référence illisible.
pub fn board(assets: &Path, project: &Path, trial: LightTrial) -> Result<Board, FidelityError> {
    let mut board = Board::builtin()?;
    let trial = LightTrial {
        references: Some(project.join(PERF_FOLDER).join("references")),
        ..trial
    };
    board.add_probe(Box::new(Light::new(assets.to_path_buf(), trial)));
    board.add_probe(Box::new(Faces {
        assets: assets.to_path_buf(),
    }));
    board.add_probe(Box::new(Room {
        assets: assets.to_path_buf(),
    }));
    board.add_probe(Box::new(caustics::Caustics));
    board.add_probe(Box::new(Images {
        assets: assets.to_path_buf(),
    }));
    board.add_probe(Box::new(Speed {
        scene: assets.join("scenes/sprites_1000.sescene"),
        folder: project.join(PERF_FOLDER),
    }));
    board.add_probe(Box::new(EcsSpeed {
        folder: project.join(PERF_FOLDER),
        objects: 100_000,
    }));
    board.add_probe(Box::new(Pour));
    board.add_probe(Box::new(Fire));
    board.add_probe(Box::new(camera::Photo {
        assets: assets.to_path_buf(),
    }));
    board.add_folder(&project.join("fidelity"))?;
    keys::add(&mut board, project)?;
    Ok(board)
}

/// Le tableau complet pour [`se_fidelity::Desk`] : l'éditeur, le client et l'IA le lancent
/// pendant que le moteur tourne.
#[must_use]
pub fn desk(assets: PathBuf) -> Desk {
    Desk::new(move |project| {
        Ok(Setup {
            board: board(&assets, project, light_trial())?,
            assets: assets.clone(),
            machine: machine(),
        })
    })
}

/// Système et carte graphique.
#[must_use]
pub fn machine() -> String {
    match OffscreenRenderer::new(16, 16) {
        Ok(r) => format!("{}, {}", se_fidelity::system(), r.gpu().adapter_summary()),
        Err(_) => format!("{}, sans carte graphique", se_fidelity::system()),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn ecs_speed_is_compared_with_the_first_run() {
        let folder = std::env::temp_dir().join(format!("se_ecs_speed_{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let mut probe = EcsSpeed {
            folder: folder.clone(),
            objects: 500,
        };
        let ask = Ask {
            lines: &[],
            quality: "high",
            defect: None,
            fresh: false,
            assets: None,
        };
        let first = probe.measure(&ask).unwrap();
        assert_eq!(first.len(), ECS_LINES.len());
        // La première mesure est la référence : aucun écart.
        assert!(first.iter().all(|r| r.value == 0.0));

        // Référence dix fois plus rapide : chaque ligne assez longue est signalée.
        let file = baseline_file(&folder, "ecs");
        let slow = PerfBaseline::from_samples(
            "ecs",
            &ECS_LINES
                .iter()
                .map(|(_, m)| ((*m).to_owned(), vec![10.0]))
                .collect(),
        );
        PerfBaseline::from_samples(
            "ecs",
            &ECS_LINES
                .iter()
                .map(|(_, m)| ((*m).to_owned(), vec![1.0]))
                .collect(),
        )
        .save(&file)
        .unwrap();
        let after = slowdowns(&file, &slow, |_| "passage").unwrap();
        assert!(after.iter().all(|r| r.value > SLOWER));
        std::fs::remove_dir_all(folder).unwrap();
    }
}
