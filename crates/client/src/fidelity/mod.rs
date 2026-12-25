//! Phase 192 : tableau de fidélité complet. Les sondes de `se_fidelity`, plus celles qui ont
//! besoin du rendu : lumière, images gardées et vitesse.

pub mod images;
pub mod light;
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

/// Réglages du tableau. L'exemple `banc_ecart_lumiere` rend les mêmes valeurs avec les mêmes.
#[must_use]
pub fn light_trial() -> LightTrial {
    LightTrial {
        size: (1280, 720),
        samples: 512,
        ..LightTrial::default()
    }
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
        let mut out = Vec::new();
        for scene in light::SCENES
            .into_iter()
            .filter(|s| ask.wants(&format!("{s}/")))
        {
            let faulty = ask.defect == Some(Defect::Lamp) && scene == FAULTY_SCENE;
            let trial = LightTrial {
                quality,
                lamps: if faulty { 2.0 } else { 1.0 },
                ..self.trial.clone()
            };
            let m =
                light::measure_scene(&mut renderer, &self.assets, scene, &trial).map_err(failed)?;
            out.extend(light_readings(scene, &m)?);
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

/// Tableau complet. `assets` : ceux du moteur. `project` : dossier où garder les mesures de
/// cette machine ; les `.seref` de son dossier `fidelity` s'ajoutent.
///
/// # Errors
/// Référence illisible.
pub fn board(assets: &Path, project: &Path, trial: LightTrial) -> Result<Board, FidelityError> {
    let mut board = Board::builtin()?;
    board.add_probe(Box::new(Light::new(assets.to_path_buf(), trial)));
    board.add_probe(Box::new(Images {
        assets: assets.to_path_buf(),
    }));
    board.add_probe(Box::new(Speed {
        scene: assets.join("scenes/sprites_1000.sescene"),
        folder: project.join(PERF_FOLDER),
    }));
    board.add_folder(&project.join("fidelity"))?;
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
