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

use se_debug::{PerfBaseline, PerfReport};
use se_ecs::RenderQuality;
use se_fidelity::{
    Ask, Board, Defect, Desk, FidelityError, PERF_FOLDER, Picture, Probe, ProbeError, Reading,
    Setup, Tolerance,
};
use se_render::{ImageData, OffscreenRenderer};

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
