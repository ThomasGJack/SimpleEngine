//! Images clés d'un projet : celles de `golden_capture`, redessinées à partir de la scène gardée
//! avec elles et comparées comme `golden_check`.

use std::path::{Path, PathBuf};

use se_build::{PROJECT_EXTENSION, ProjectFile};
use se_debug::{GoldenTolerance, golden};
use se_fidelity::{Ask, Board, FidelityError, Picture, Probe, ProbeError, Reading, Subject};
use se_mcp::{GoldenShot, golden_shots};
use se_render::{OffscreenRenderer, TextureFilter};

use super::failed;
use crate::app::engine_of_scene;
use crate::capture::Capturer;

struct Keys {
    assets: PathBuf,
    filter: TextureFilter,
    shots: Vec<GoldenShot>,
}

/// Ajoute au tableau une ligne par image clé de `project`.
///
/// # Errors
/// Réglages d'une image illisibles.
pub fn add(board: &mut Board, project: &Path) -> Result<(), FidelityError> {
    let all = golden_shots(project).map_err(|reason| FidelityError::File {
        path: project.join("golden").display().to_string(),
        reason,
    })?;
    let count = all.len();
    // Les images d'avant la phase 192 n'ont pas leur scène : impossible de les redessiner ici.
    let shots: Vec<GoldenShot> = all.into_iter().filter(|s| s.scene.is_file()).collect();
    if shots.is_empty() {
        return Ok(());
    }
    let old = match count - shots.len() {
        0 => String::new(),
        n => format!(" ({n} à refaire avec golden_capture)"),
    };
    let limit = GoldenTolerance::default().max_ratio * 100.0;
    let mut text = format!(
        "version = 1\nid = \"projet\"\ntitle = \"Images clés du projet{old}\"\norder = 97\n"
    );
    for GoldenShot { name, .. } in &shots {
        text += &format!(
            "[[line]]\nid = \"{name}\"\ntitle = \"{name} : pixels changés\"\nexpected = 0.0\n\
             unit = \"%\"\ntolerance = \"{limit} %\"\nsource = \"golden/{name}.png\"\n\
             probe = \"keys\"\nmeasure = \"{name}\"\n"
        );
    }
    board.add_subject(Subject::parse("golden", &text)?)?;
    let settings = std::fs::read_dir(project)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == PROJECT_EXTENSION))
        .find_map(|p| ProjectFile::load(&p).ok());
    let linear = settings.as_ref().is_some_and(|p| p.filter == "linear");
    board.add_probe(Box::new(Keys {
        assets: settings.map_or_else(|| project.join("assets"), |p| p.assets_dir(project)),
        filter: if linear {
            TextureFilter::Linear
        } else {
            TextureFilter::Nearest
        },
        shots,
    }));
    Ok(())
}

impl Keys {
    fn check(&self, shot: &GoldenShot) -> anyhow::Result<Reading> {
        let mut engine = engine_of_scene(shot.scene.clone(), self.assets.clone())?;
        let mut capturer = Capturer::new(self.assets.clone(), self.filter);
        let png = capturer
            .capture(&mut engine, &shot.request)
            .map_err(anyhow::Error::msg)?;
        let result = golden::check_file(&shot.png, &png, GoldenTolerance::default(), None)?;
        let mut reading = Reading::new(shot.name.clone(), result.ratio * 100.0);
        reading.cost = capturer
            .gpu_frame_ms()
            .map(|ms| se_fidelity::Cost { ms, per: "image" });
        reading.pictures = vec![
            Picture {
                title: "moteur".to_owned(),
                png,
            },
            Picture {
                title: "image clé".to_owned(),
                png: std::fs::read(&shot.png)?,
            },
            Picture {
                title: "écarts".to_owned(),
                png: result.diff_png()?,
            },
        ];
        Ok(reading)
    }
}

impl Probe for Keys {
    fn name(&self) -> &'static str {
        "keys"
    }

    fn sources(&self) -> &'static [&'static str] {
        &["crates/render", "crates/render2d", "crates/client/src"]
    }

    fn measure(&mut self, ask: &Ask<'_>) -> Result<Vec<Reading>, ProbeError> {
        OffscreenRenderer::new(16, 16).map_err(|e| ProbeError::Unavailable(e.to_string()))?;
        self.shots
            .iter()
            .filter(|s| ask.wants(&s.name))
            .map(|s| self.check(s).map_err(failed))
            .collect()
    }
}
