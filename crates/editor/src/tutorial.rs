//! Tutoriel interactif (phase 109) : du premier objet au premier jeu compilé.
//!
//! Le tutoriel ne fait rien à la place de l'utilisateur : il regarde l'état de l'éditeur et
//! passe à l'étape suivante quand l'action demandée a été faite, avec la souris ou par MCP
//! (`tutorial_start`, `tutorial_status`, `tutorial_skip`, `tutorial_stop`). L'avancement est
//! gardé dans le dossier de données de l'éditeur : on peut reprendre plus tard.

use std::path::{Path, PathBuf};

use se_command::{Command, EntityId};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::guides::paths::Goal;
use crate::state::{EditorState, PlayMode, Severity};

/// Nom du projet créé par le tutoriel.
pub const PROJECT_NAME: &str = "Mon premier jeu";
/// Modèle de jeu du tutoriel.
pub const TEMPLATE: &str = "plateforme-2d";
/// Fichier d'avancement, dans le dossier de données de l'éditeur.
pub const PROGRESS_FILE: &str = "tutoriel.json";
/// Durée de jeu demandée à la première étape, en ticks (8 s).
const PLAY_TICKS: u64 = 160;

/// Script donné à l'objet par « Ajouter un script ».
pub const OBJECT_SCRIPT: &str = r#"--!strict
-- Ce script fait aller et venir l'objet qui le porte, de gauche à droite.
-- Change un nombre, enregistre avec Ctrl+S, puis clique sur Jouer.

local DISTANCE: number = 1 -- distance parcourue de chaque côté, en mètres
local SPEED: number = 2 -- vitesse du va-et-vient

-- Le moteur appelle on_tick 20 fois par seconde.
-- « self » est l'objet, « dt » le temps écoulé depuis l'appel précédent.
function on_tick(self: number, dt: number)
    local is_3d = entity.get(self, "Transform3d") ~= nil
    local component = if is_3d then "Transform3d" else "Transform"
    local transform = entity.get(self, component)
    local time = world.tick() * dt
    local step = math.sin(time * SPEED) - math.sin((time - dt) * SPEED)
    transform.translation[1] += step * DISTANCE
    entity.set(self, component, transform)
end
"#;

/// Étape du tutoriel, dans l'ordre.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    /// Lancer le jeu et le jouer.
    Play,
    /// Revenir à l'édition.
    Stop,
    /// Créer un objet.
    Create,
    /// Le déplacer.
    Move,
    /// Changer sa couleur.
    Color,
    /// Lui ajouter un script.
    AddScript,
    /// Changer le script.
    EditScript,
    /// Voir le résultat.
    Replay,
    /// Enregistrer la scène.
    Save,
    /// Compiler le jeu.
    Build,
    /// Terminé.
    Done,
}

/// Endroit de l'éditeur à mettre en valeur.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// Bouton « Play ».
    Play,
    /// Bouton « Stop ».
    Stop,
    /// Bouton « + Entité ».
    AddEntity,
    /// Couleur, dans l'inspecteur.
    Color,
    /// Bouton « Ajouter un script ».
    AddScript,
    /// Onglet « Code ».
    Code,
    /// Menu « Fichier ».
    File,
    /// Bouton « Build ».
    Build,
    /// Onglet « Hiérarchie ».
    Hierarchy,
    /// Onglet « Inspecteur ».
    Inspector,
    /// Menu « Autre » de la hiérarchie.
    Other,
    /// Bouton « Jouer à plusieurs » ou « Arrêter la partie ».
    Together,
    /// Menu « Aide ».
    Help,
    /// Bouton « Annuler ».
    Undo,
}

/// Premier nom de projet libre dans `parent` : « Mon jeu », « Mon jeu 2 »…
pub(crate) fn free_project_name(base: &str, parent: &Path) -> String {
    (1..1_000)
        .map(|n| {
            if n == 1 {
                base.to_owned()
            } else {
                format!("{base} {n}")
            }
        })
        .find(|n| se_starter::planned_dir(n, parent).is_ok())
        .unwrap_or_else(|| base.to_owned())
}

impl Step {
    /// Toutes les étapes, la fin comprise.
    pub const ALL: [Self; 11] = [
        Self::Play,
        Self::Stop,
        Self::Create,
        Self::Move,
        Self::Color,
        Self::AddScript,
        Self::EditScript,
        Self::Replay,
        Self::Save,
        Self::Build,
        Self::Done,
    ];

    /// Numéro, à partir de 1.
    #[must_use]
    pub fn number(self) -> usize {
        Self::ALL.iter().position(|s| *s == self).unwrap_or(0) + 1
    }

    /// Nombre d'étapes à faire (sans la fin).
    #[must_use]
    pub fn count() -> usize {
        Self::ALL.len() - 1
    }

    fn next(self) -> Self {
        Self::ALL.get(self.number()).copied().unwrap_or(Self::Done)
    }

    /// Titre court.
    #[must_use]
    pub fn title(self) -> &'static str {
        match self {
            Self::Play => "Joue à ton jeu",
            Self::Stop => "Reviens à l'édition",
            Self::Create => "Crée ton premier objet",
            Self::Move => "Place l'objet",
            Self::Color => "Choisis sa couleur",
            Self::AddScript => "Ajoute ton premier script",
            Self::EditScript => "Modifie le script",
            Self::Replay => "Regarde le résultat",
            Self::Save => "Enregistre",
            Self::Build => "Exporte ton jeu",
            Self::Done => "Ton jeu est prêt",
        }
    }

    /// Ce que l'utilisateur doit faire.
    #[must_use]
    pub fn instructions(self) -> &'static str {
        match self {
            Self::Play => {
                "Clique sur « Jouer », en haut, puis place la souris sur la vue du jeu.\n\n\
                 Flèches gauche et droite : marcher. Espace : sauter. Essaie de ramasser une \
                 pièce."
            }
            Self::Stop => {
                "Clique sur le carré « Arrêter ». La scène revient comme avant : tu peux tout essayer en \
                 jouant sans rien casser."
            }
            Self::Create => {
                "Clique sur « Ajouter », en haut à gauche. Un carré blanc apparaît au centre de \
                 la vue. Tout ce qui est dans le jeu est un objet : le héros, une pièce, un arbre."
            }
            Self::Move => {
                "Fais glisser le carré avec la souris et pose-le où tu veux dans le niveau.\n\n\
                 Molette : zoomer. Clic droit maintenu : déplacer la vue."
            }
            Self::Color => {
                "L'inspecteur, à droite de la vue, montre les réglages de l'objet sélectionné. Dans \
                 « Image », clique sur le carré de couleur et choisis-en une autre."
            }
            Self::AddScript => {
                "Un script dit à un objet ce qu'il doit faire. En bas de l'inspecteur, clique \
                 sur « Ajouter un script ». Il s'ouvre dans l'onglet Code."
            }
            Self::EditScript => {
                "Dans l'onglet Code, trouve la ligne qui commence par « local DISTANCE ». \
                 Remplace 1 par 3, puis clique sur « Enregistrer le script »."
            }
            Self::Replay => {
                "Clique sur « Jouer » et regarde ton carré : il va et vient sur 3 mètres de chaque \
                 côté. Clique ensuite sur « Arrêter »."
            }
            Self::Save => {
                "Ouvre le menu Fichier et clique sur Enregistrer, ou fais Ctrl+S dans la vue."
            }
            Self::Build => {
                "Ouvre le menu « Exporter » et clique sur « Jeu pour ordinateur ». L'éditeur prépare un dossier avec ton jeu, à lancer ou à \
                 donner sans installer SimpleEngine. Le résultat s'affiche dans Messages."
            }
            Self::Done => {
                "Tu as créé un objet, écrit un script et compilé ton jeu. Donne le dossier du \
                 jeu à qui tu veux : il se lance d'un double-clic."
            }
        }
    }

    /// Boutons à mettre en valeur.
    #[must_use]
    pub fn target(self) -> Option<Target> {
        match self {
            Self::Play | Self::Replay => Some(Target::Play),
            Self::Stop => Some(Target::Stop),
            Self::Create => Some(Target::AddEntity),
            Self::Color => Some(Target::Color),
            Self::AddScript => Some(Target::AddScript),
            Self::EditScript => Some(Target::Code),
            Self::Save => Some(Target::File),
            Self::Build => Some(Target::Build),
            Self::Move | Self::Done => None,
        }
    }
}

/// Avancement enregistré.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Progress {
    version: u32,
    step: Step,
    project: PathBuf,
}

/// Tutoriel en cours.
#[derive(Debug, Clone)]
pub struct Tutorial {
    /// Étape à faire.
    pub step: Step,
    /// Dossier du projet du tutoriel.
    pub project: PathBuf,
    /// Position de l'objet au début de l'étape « Place l'objet ».
    origin: Option<[f64; 2]>,
    /// Tick de départ de la lecture en cours.
    played_from: Option<u64>,
    /// Le jeu a été lancé pendant l'étape « Regarde le résultat ».
    replayed: bool,
    /// Dernier build terminé avant l'étape « Compile ton jeu ».
    build_before: u64,
}

impl Tutorial {
    fn new(step: Step, project: PathBuf) -> Self {
        Self {
            step,
            project,
            origin: None,
            played_from: None,
            replayed: false,
            build_before: 0,
        }
    }
}

fn progress_file(state: &EditorState) -> PathBuf {
    state.recent_file.with_file_name(PROGRESS_FILE)
}

fn load_progress(file: &Path) -> Option<Progress> {
    let progress: Progress = serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()?;
    (progress.version == 1 && progress.step != Step::Done && progress.project.is_dir())
        .then_some(progress)
}

impl EditorState {
    /// Un tutoriel commencé peut être repris.
    #[must_use]
    pub fn tutorial_resumable(&self) -> bool {
        load_progress(&progress_file(self)).is_some()
    }

    /// Commence le tutoriel dans un nouveau projet créé dans `parent`, ou reprend celui qui
    /// n'est pas terminé si `resume`.
    ///
    /// # Errors
    /// Projet impossible à créer ou à ouvrir.
    pub fn start_tutorial(&mut self, parent: &Path, resume: bool) -> Result<(), String> {
        if resume && let Some(progress) = load_progress(&progress_file(self)) {
            self.open_project(&progress.project)?;
            self.tutorial = Some(Tutorial::new(progress.step, progress.project));
            self.enter_step(progress.step);
            return Ok(());
        }
        let name = free_project_name(PROJECT_NAME, parent);
        let created = self.create_project(&name, parent, TEMPLATE)?;
        self.tutorial = Some(Tutorial::new(Step::Play, created.dir));
        self.enter_step(Step::Play);
        Ok(())
    }

    /// Quitte le tutoriel ; l'avancement est gardé.
    pub fn stop_tutorial(&mut self) {
        self.tutorial = None;
        self.guide = None;
    }

    /// Passe à l'étape suivante sans attendre l'action.
    pub fn skip_tutorial_step(&mut self) {
        self.skip_guide_step();
        if let Some(step) = self.tutorial.as_ref().map(|t| t.step) {
            self.enter_step(step.next());
        }
    }

    /// Entre dans une étape : repères de départ et avancement enregistré.
    fn enter_step(&mut self, step: Step) {
        let origin = (step == Step::Move)
            .then(|| self.tutorial_object_position())
            .flatten();
        let build_before = se_mcp::last_build(&self.engine.world).map_or(0, |(seq, _)| seq);
        let Some(tutorial) = &mut self.tutorial else {
            return;
        };
        *tutorial = Tutorial {
            origin,
            build_before,
            ..Tutorial::new(step, tutorial.project.clone())
        };
        let progress = Progress {
            version: 1,
            step,
            project: tutorial.project.clone(),
        };
        let file = progress_file(self);
        let saved = serde_json::to_vec_pretty(&progress)
            .map_err(|e| e.to_string())
            .and_then(|text| {
                se_core::write_atomic(&file, &text).map_err(|e| format!("{} : {e}", file.display()))
            });
        if let Err(e) = saved {
            self.say(
                Severity::Warn,
                format!("tutoriel : avancement non enregistré ({e})"),
            );
        }
    }

    /// Objet que l'étape en cours règle dans l'Inspecteur, s'il n'est pas (ou plus) choisi.
    pub fn step_selection(&mut self) -> Option<EntityId> {
        if self.mode() != PlayMode::Edit {
            return None;
        }
        let wanted = match self.tutorial.as_ref().map(|t| t.step) {
            Some(Step::Color | Step::AddScript) => self.tutorial_object(),
            Some(_) => None,
            None => match self.guide.as_ref()?.step()?.goal {
                Goal::Change(name, ..) => self.id_by_name(name),
                _ => None,
            },
        }?;
        (self.selected != Some(wanted)).then_some(wanted)
    }

    /// Vérifie l'étape en cours ; appelé par [`EditorState::update`].
    pub fn update_tutorial(&mut self) {
        let Some(step) = self.tutorial.as_ref().map(|t| t.step) else {
            return;
        };
        // L'objet a été supprimé : ces étapes seraient sans issue.
        let needs_object = matches!(
            step,
            Step::Move | Step::Color | Step::AddScript | Step::EditScript
        );
        if needs_object && self.mode() == PlayMode::Edit && self.tutorial_object().is_none() {
            self.enter_step(Step::Create);
            return;
        }
        if self.tutorial_step_done(step) {
            let next = step.next();
            self.say(
                Severity::Info,
                format!("tutoriel : « {} » fait", step.title()),
            );
            self.enter_step(next);
        }
    }

    fn tutorial_step_done(&mut self, step: Step) -> bool {
        match step {
            Step::Play => {
                let tick = self.engine.tick_count();
                let playing = self.mode() == PlayMode::Playing;
                let Some(tutorial) = &mut self.tutorial else {
                    return false;
                };
                if !playing {
                    tutorial.played_from = None;
                    return false;
                }
                let from = *tutorial.played_from.get_or_insert(tick);
                tick.saturating_sub(from) >= PLAY_TICKS
            }
            Step::Stop => self.mode() == PlayMode::Edit,
            Step::Create => self.tutorial_object().is_some(),
            Step::Move => {
                let Some(now) = self.tutorial_object_position() else {
                    return false;
                };
                let Some(tutorial) = &mut self.tutorial else {
                    return false;
                };
                let from = *tutorial.origin.get_or_insert(now);
                (now[0] - from[0]).hypot(now[1] - from[1]) > 0.2
            }
            Step::Color => self
                .tutorial_object_component("Sprite")
                .is_some_and(|s| s["color"] != json!([1.0, 1.0, 1.0, 1.0])),
            Step::AddScript => self.tutorial_script().is_some(),
            Step::EditScript => self
                .tutorial_script()
                .and_then(|file| std::fs::read_to_string(file).ok())
                .is_some_and(|text| text != OBJECT_SCRIPT),
            Step::Replay => {
                let mode = self.mode();
                let Some(tutorial) = &mut self.tutorial else {
                    return false;
                };
                tutorial.replayed |= mode == PlayMode::Playing;
                tutorial.replayed && mode == PlayMode::Edit
            }
            Step::Save => self.mode() == PlayMode::Edit && !self.has_unsaved_changes(),
            Step::Build => {
                let before = self.tutorial.as_ref().map_or(0, |t| t.build_before);
                se_mcp::last_build(&self.engine.world)
                    .is_some_and(|(seq, result)| seq > before && result.is_ok())
            }
            Step::Done => false,
        }
    }

    /// Objet créé par l'utilisateur : le dernier carré blanc sans image (le modèle n'en a pas).
    fn tutorial_object(&mut self) -> Option<EntityId> {
        let world = &mut self.engine.world;
        let mut query = world.query::<(&EntityId, &se_ecs::Sprite)>();
        query
            .iter(world)
            .filter(|(_, sprite)| sprite.image == client::view::BUILTIN_WHITE)
            .map(|(id, _)| *id)
            .max_by_key(|id| id.0)
    }

    fn tutorial_object_component(&mut self, component: &str) -> Option<Value> {
        let id = self.tutorial_object()?;
        let entity = self.entity(id)?;
        self.engine
            .registry
            .get(&self.engine.world, entity, component)
            .ok()
            .flatten()
    }

    fn tutorial_object_position(&mut self) -> Option<[f64; 2]> {
        let t = self.tutorial_object_component("Transform")?;
        Some([t["translation"][0].as_f64()?, t["translation"][1].as_f64()?])
    }

    fn tutorial_script(&mut self) -> Option<PathBuf> {
        let script = self.tutorial_object_component("Script")?;
        let file = self
            .assets_root
            .join("scripts")
            .join(script["path"].as_str()?);
        file.is_file().then_some(file)
    }

    /// Crée un script de départ pour l'objet `id` et le lui attache, en une action annulable ; un
    /// objet qui en a déjà un le garde, le nouveau s'y ajoute.
    /// Renvoie son chemin dans `scripts/`.
    pub fn add_script(&mut self, id: EntityId) -> Option<String> {
        let entity = self.entity(id)?;
        let name = self
            .engine
            .world
            .get::<se_ecs::Name>(entity)
            .map(|n| n.0.clone())
            .unwrap_or_default();
        let stem = crate::scenes::file_stem(&name).unwrap_or_else(|| "objet".to_owned());
        let scripts = self.assets_root.join("scripts");
        let file = (1..)
            .map(|n| {
                if n == 1 {
                    format!("{stem}.luau")
                } else {
                    format!("{stem}-{n}.luau")
                }
            })
            .find(|f| !scripts.join(f).exists())?;
        let script = match self.engine.world.get::<se_script::Script>(entity) {
            Some(had) if !had.path.is_empty() => {
                let more: Vec<&str> = had.paths().skip(1).chain([file.as_str()]).collect();
                json!({ "path": had.path, "more": more })
            }
            _ => json!({ "path": file }),
        };
        self.execute(Command::Batch {
            label: format!("ajouter le script « {file} »"),
            commands: vec![
                Command::WriteFile {
                    path: scripts.join(&file).display().to_string(),
                    contents: Some(OBJECT_SCRIPT.as_bytes().to_vec()),
                },
                Command::SetComponent {
                    id,
                    name: "Script".to_owned(),
                    value: script,
                },
            ],
        })?;
        Some(file)
    }

    /// État du tutoriel pour l'outil MCP `tutorial_status`.
    #[must_use]
    pub fn tutorial_status(&self) -> Value {
        if let Some(guide) = self.guide_status() {
            return guide;
        }
        match &self.tutorial {
            None => json!({ "running": false,
                "resumable": self.tutorial_resumable(),
                "guides": crate::guides::paths::GUIDES.iter().map(|g| json!({
                    "guide": g.id, "title": g.title, "summary": g.summary, "minutes": g.minutes,
                })).collect::<Vec<_>>(),
            }),
            Some(t) => json!({
                "running": true,
                "step": t.step,
                "number": t.step.number().min(Step::count()),
                "count": Step::count(),
                "title": t.step.title(),
                "instructions": t.step.instructions(),
                "project": t.project.display().to_string(),
                "done": t.step == Step::Done,
            }),
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn steps_are_in_order() {
        assert_eq!(Step::Play.number(), 1);
        assert_eq!(Step::Build.next(), Step::Done);
        assert_eq!(Step::Done.next(), Step::Done);
        assert_eq!(Step::Done.number(), Step::count() + 1);
    }
}
