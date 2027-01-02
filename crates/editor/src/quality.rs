//! Qualité de l'image dans l'éditeur : un choix pour se promener dans la scène, un autre pour
//! l'essai (« Jouer »).
//!
//! Ce sont des préférences de la personne sur cet ordinateur : ni le projet ni le jeu exporté
//! ne changent, et les captures de l'IA gardent la qualité du jeu.

use std::path::{Path, PathBuf};

use client::auto_tune::Tuned;
use client::player_options::PlayerOptions;
use client::view_quality::{ViewQuality, at_game_quality};
use se_ecs::{AutoTune, RenderQuality};
use serde::{Deserialize, Serialize};

use crate::prefs::Prefs;
use crate::state::{EditorState, PlayMode, Severity};

/// Choix proposés : valeur (`None` : celle du jeu), nom dans l'outil MCP, nom affiché.
pub const CHOICES: [(Option<RenderQuality>, &str, &str); 5] = [
    (None, "game", "Comme le jeu"),
    (Some(RenderQuality::Low), "low", "Faible"),
    (Some(RenderQuality::Medium), "medium", "Moyenne"),
    (Some(RenderQuality::High), "high", "Haute"),
    (Some(RenderQuality::Ultra), "ultra", "Ultra"),
];

/// Qualités choisies ; `None` : celle du jeu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PreviewQuality {
    /// Vue de la scène.
    pub scene: Option<RenderQuality>,
    /// Pendant « Jouer ».
    pub play: Option<RenderQuality>,
}

/// Nom d'un choix dans l'outil MCP, aussi celui de l'option `--quality` du jeu.
#[must_use]
pub fn name(quality: Option<RenderQuality>) -> &'static str {
    CHOICES
        .iter()
        .find(|c| c.0 == quality)
        .map_or("auto", |c| c.1)
}

/// Nom affiché d'un choix.
#[must_use]
pub fn label(quality: Option<RenderQuality>) -> &'static str {
    CHOICES
        .iter()
        .find(|c| c.0 == quality)
        .map_or("Automatique", |c| c.2)
}

/// Choix de ce nom.
///
/// # Errors
/// Nom inconnu ; le message donne ceux qui existent.
pub fn parse(text: &str) -> Result<Option<RenderQuality>, String> {
    CHOICES
        .iter()
        .find(|c| c.1 == text)
        .map(|c| c.0)
        .ok_or_else(|| {
            let known = CHOICES.map(|c| c.1).join(", ");
            format!("qualité « {text} » inconnue, valeurs possibles : {known}")
        })
}

impl EditorState {
    /// Qualités choisies, lues dans les préférences la première fois.
    pub fn quality(&mut self) -> PreviewQuality {
        let file = &self.recent_file;
        *self
            .quality
            .get_or_insert_with(|| Prefs::load(&Prefs::file(file)).quality)
    }

    /// Change les qualités. L'interface les enregistre dans les préférences.
    pub fn set_quality(&mut self, new: PreviewQuality) {
        let old = self.quality();
        self.quality = Some(new);
        // Le dernier choix gagne sur celui fait dans le menu d'options du jeu essayé.
        if old.play != new.play
            && let Some(mut player) = self.engine.world.get_resource_mut::<PlayerOptions>()
        {
            player.forget_quality();
        }
        self.follow_quality();
    }

    /// Relit les réglages trouvés pour ce projet sur cet ordinateur. Ils restent hors du projet :
    /// ils ne valent que pour cette machine.
    pub(crate) fn open_tuning(&mut self, project: &Path) {
        let dir = tuning_dir(&self.recent_file, project);
        if let Some(e) = client::auto_tune::set_dir(&mut self.engine.world, &dir, false) {
            self.say(Severity::Warn, e);
        }
    }

    /// Avance le réglage automatique d'une mesure, si l'on en a demandé un.
    pub(crate) fn tune_step(&mut self) {
        if !self.tuner.called(&self.engine.world) {
            return;
        }
        let scene = (self.scene_path.as_deref())
            .and_then(|p| p.strip_prefix(&self.assets_root).ok())
            .map(|p| p.to_string_lossy().replace('\\', "/"));
        if let Some(mut tune) = self.engine.world.get_resource_mut::<AutoTune>() {
            tune.scene = scene;
        }
        let was = self.tuner.running();
        let (tuner, size) = (&mut self.tuner, self.tune_size);
        at_game_quality(&mut self.engine, |engine| tuner.step(engine, size));
        if was && !self.tuner.running() {
            let report =
                (self.engine.world.get_resource::<AutoTune>()).and_then(|t| t.report.clone());
            match report {
                Some(Ok(report)) => {
                    let lines = client::auto_tune::lines(&report);
                    self.say(Severity::Info, lines.join("\n"));
                }
                Some(Err(e)) => self.say(Severity::Warn, format!("réglage automatique : {e}")),
                None => {}
            }
        }
    }

    /// Donne au rendu la qualité du moment : celle de la scène, ou celle de l'essai.
    pub(crate) fn follow_quality(&mut self) {
        self.quality_of(self.mode() != PlayMode::Edit);
    }

    /// Qualité de la prochaine image : l'essai (`playing`), ou la scène.
    pub(crate) fn quality_of(&mut self, playing: bool) {
        let chosen = self.quality();
        let quality = if playing { chosen.play } else { chosen.scene };
        let world = &mut self.engine.world;
        // Phase 175 : la scène se construit avec la qualité du projet, pas celle de la machine.
        if let Some(mut tuned) = world.get_resource_mut::<Tuned>() {
            let active = playing && chosen.play.is_none();
            if tuned.active != active {
                tuned.active = active;
            }
        }
        match quality {
            Some(quality) => {
                let view = ViewQuality { quality, playing };
                if world.get_resource() != Some(&view) {
                    world.insert_resource(view);
                }
            }
            None => {
                world.remove_resource::<ViewQuality>();
            }
        }
    }
}

/// Dossier des réglages d'un projet, à côté des préférences de l'éditeur.
fn tuning_dir(recent: &Path, project: &Path) -> PathBuf {
    let name: String = (project.to_string_lossy().chars())
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect();
    recent
        .with_file_name("reglages")
        .join(name.trim_matches('-'))
}
