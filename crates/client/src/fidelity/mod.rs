//! Phase 192 : tableau de fidélité complet. Les sondes de `se_fidelity`, plus celles qui ont
//! besoin du rendu : lumière, images gardées et vitesse.

pub mod images;
pub mod keys;
pub mod light;
pub mod pour;
pub mod speed;

use std::path::{Path, PathBuf};

use glam::Vec3;
use se_debug::{PerfBaseline, PerfReport};
use se_ecs::RenderQuality;
use se_fidelity::{
    Ask, Board, Curve, Defect, Desk, FidelityError, PERF_FOLDER, Picture, Probe, ProbeError,
    Reading, Setup, Tolerance,
};
use se_render::{FireTrialAsk, ImageData, OffscreenRenderer, Quality};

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
fn baseline_file(folder: &Path) -> PathBuf {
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
    folder.join(format!("baseline-{os}-{arch}{build}.seperf"))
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
        let file = baseline_file(&self.folder);
        let before = if file.is_file() {
            PerfBaseline::load(&file).map_err(failed)?
        } else {
            now.save(&file).map_err(failed)?;
            now.clone()
        };
        let report = PerfReport::compare(&before, &now, SLOWER);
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
                    .costing(
                        c.current_ms,
                        if c.metric == "tick" { "tick" } else { "image" },
                    )
            })
            .collect())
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
    board.add_probe(Box::new(Images {
        assets: assets.to_path_buf(),
    }));
    board.add_probe(Box::new(Speed {
        scene: assets.join("scenes/sprites_1000.sescene"),
        folder: project.join(PERF_FOLDER),
    }));
    board.add_probe(Box::new(Pour));
    board.add_probe(Box::new(Fire));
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
