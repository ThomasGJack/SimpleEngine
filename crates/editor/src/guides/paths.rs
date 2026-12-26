//! Parcours guidés : de courtes suites d'étapes, une par envie (jeu 2D, monde 3D, voiture, en
//! ligne, avec une IA). Comme le tutoriel ([`crate::tutorial`]), ils regardent ce que fait la
//! personne et passent à la suite tout seuls ; ils n'agissent jamais à sa place.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use se_command::EntityId;
use se_race::{Phase, RaceState};
use serde_json::{Value, json};

use crate::state::{EditorState, PlayMode, Severity};
use crate::tutorial::Target;

/// Parcours terminés, dans le dossier de données de l'éditeur.
const DONE_FILE: &str = "parcours.json";
/// Déplacement à partir duquel un objet a vraiment été déplacé, en mètres.
const MOVED: f64 = 0.2;

/// Ce qui termine une étape.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Goal {
    /// Jouer pendant ce nombre de ticks (20 par seconde).
    Play(u64),
    /// Revenir à l'édition.
    Stop,
    /// Choisir l'entité de ce nom.
    Select(&'static str),
    /// Changer une valeur : entité, composant, chemin JSON.
    Change(&'static str, &'static str, &'static str),
    /// Ajouter une entité.
    Add,
    /// Ajouter une entité qui porte ce composant.
    AddWith(&'static str),
    /// Déplacer un objet choisi.
    Move,
    /// Enregistrer.
    Save,
    /// Lancer une partie à plusieurs.
    PlayTogether,
    /// L'arrêter.
    StopTogether,
    /// Une IA est branchée.
    AiReady,
    /// Une IA a utilisé un outil depuis le début de l'étape.
    AiUsed,
    /// Annuler une action.
    Undo,
}

/// Étape d'un parcours.
#[derive(Debug, Clone, Copy)]
pub struct GuideStep {
    /// Titre court.
    pub title: &'static str,
    /// Consigne.
    pub text: &'static str,
    /// Bouton à mettre en valeur.
    pub target: Option<Target>,
    /// Ce qui la termine.
    pub goal: Goal,
}

/// Parcours.
#[derive(Debug, Clone, Copy)]
pub struct Guide {
    /// Nom, pour `open_guide` et l'outil MCP `tutorial_start`.
    pub id: &'static str,
    /// Titre.
    pub title: &'static str,
    /// Ce qu'on y apprend.
    pub summary: &'static str,
    /// Durée indicative.
    pub minutes: u32,
    /// Modèle du projet créé.
    pub template: &'static str,
    /// Nom du projet créé.
    pub project: &'static str,
    /// Étapes.
    pub steps: &'static [GuideStep],
    /// Message de fin.
    pub end: &'static str,
    /// Page du wiki pour continuer.
    pub page: &'static str,
}

const fn step(
    title: &'static str,
    text: &'static str,
    target: Option<Target>,
    goal: Goal,
) -> GuideStep {
    GuideStep {
        title,
        text,
        target,
        goal,
    }
}

const STOP: GuideStep = step(
    "Arrête la partie",
    "Clique sur « Arrêter ». La scène revient comme avant la partie : tu peux tout essayer sans rien casser.",
    Some(Target::Stop),
    Goal::Stop,
);

const SAVE: GuideStep = step(
    "Enregistre",
    "Ouvre le menu Fichier et clique sur Enregistrer, ou fais Ctrl+S dans la vue.",
    Some(Target::File),
    Goal::Save,
);

/// Phrase proposée pour une première demande à une IA.
pub const FIRST_PHRASE: &str = "Avec SimpleEngine, regarde la scène ouverte dans l'éditeur, ajoute trois plateformes que le \
     héros peut atteindre en sautant, puis montre-moi une capture.";

/// Tous les parcours.
pub const GUIDES: &[Guide] = &[
    Guide {
        id: "premier-jeu-2d",
        title: "Premier jeu 2D",
        summary: "Joue à un jeu de plateforme, puis change-le : vitesse du héros, pièces en plus.",
        minutes: 5,
        template: "plateforme-2d",
        project: "Mon jeu 2D",
        steps: &[
            step(
                "Joue d'abord",
                "Clique sur « Jouer », puis place la souris sur la vue. Flèches pour marcher, Espace \
                 pour sauter.",
                Some(Target::Play),
                Goal::Play(60),
            ),
            STOP,
            step(
                "Choisis le héros",
                "Dans le panneau Objets, écris « heros » dans la case de recherche, puis clique sur son \
                 nom. Tu peux aussi cliquer sur lui dans la vue.",
                Some(Target::Hierarchy),
                Goal::Select("heros"),
            ),
            step(
                "Rends-le plus rapide",
                "L'Inspecteur montre ses réglages. Dans « Réglages du jeu », « Vitesse » est sa \
                 vitesse. Double-clique sur le nombre, écris 9, puis Entrée.",
                Some(Target::Inspector),
                Goal::Change("heros", "Data", "/speed"),
            ),
            step(
                "Ajoute une pièce",
                "Clique sur une pièce dans la vue, puis fais Ctrl+D : une copie apparaît.",
                None,
                Goal::Add,
            ),
            step(
                "Pose-la ailleurs",
                "Fais glisser la nouvelle pièce avec la souris, à un endroit que le héros peut \
                 atteindre.",
                None,
                Goal::Move,
            ),
            step(
                "Essaie tes changements",
                "Clique sur « Jouer » et va chercher ta pièce. Le héros court plus vite.",
                Some(Target::Play),
                Goal::Play(100),
            ),
            STOP,
            SAVE,
        ],
        end: "Tu sais jouer, changer un réglage, copier et placer un objet. C'est la base de tout \
              le reste.",
        page: "Tutoriel-jeu-de-plateforme-2D",
    },
    Guide {
        id: "monde-3d",
        title: "Monde 3D",
        summary: "Explore une île, pose des objets et éclaire-la.",
        minutes: 6,
        template: "collecte-3d",
        project: "Mon monde 3D",
        steps: &[
            step(
                "Visite l'île",
                "Clique sur « Jouer », puis place la souris sur la vue. Flèches pour marcher, Espace \
                 pour sauter.",
                Some(Target::Play),
                Goal::Play(60),
            ),
            STOP,
            step(
                "Pose un cube",
                "Clique sur « Ajouter ». Un cube apparaît devant toi. Molette : zoomer. Glisser \
                 dans le vide : tourner autour.",
                Some(Target::AddEntity),
                Goal::Add,
            ),
            step(
                "Déplace-le",
                "Fais glisser le cube sur le sol de l'île avec la souris.",
                None,
                Goal::Move,
            ),
            step(
                "Allume une lumière",
                "Dans le panneau Objets, ouvre le menu « Autres », puis clique sur « Lumière ». Elle \
                 éclaire ce qui l'entoure.",
                Some(Target::Other),
                Goal::AddWith("PointLight"),
            ),
            step(
                "Place la lumière",
                "Fais-la glisser près du cube. Dans l'Inspecteur, « Lampe » règle sa couleur \
                 et son intensité.",
                None,
                Goal::Move,
            ),
            SAVE,
            step(
                "Reviens sur l'île",
                "Clique sur « Jouer » et va voir ton cube et ta lumière.",
                Some(Target::Play),
                Goal::Play(100),
            ),
            STOP,
        ],
        end: "Tu sais poser et éclairer des objets en 3D. Le panneau Fichiers contient des murs, des \
              meubles et des arbres à faire glisser dans la vue.",
        page: "Tutoriel-aventure-3D",
    },
    Guide {
        id: "jeu-de-voiture",
        title: "Jeu de voiture",
        summary: "Lance une course, puis redessine le circuit à la souris.",
        minutes: 6,
        template: "jeu-de-voiture",
        project: "Ma course",
        steps: &[
            step(
                "Fais un tour",
                "Clique sur « Jouer », puis encore sur « Jouer » dans le menu du jeu. Flèches pour conduire, \
                 Espace pour le frein à main.",
                Some(Target::Play),
                Goal::Play(100),
            ),
            STOP,
            step(
                "Trouve le circuit",
                "Des points dessinent la route. Dans le panneau Objets, écris « Point 3 » dans la case \
                 de recherche, puis clique sur « Point 3 ».",
                Some(Target::Hierarchy),
                Goal::Select("Point 3"),
            ),
            step(
                "Déplace un virage",
                "Dans l'Inspecteur, change le premier nombre de la position d'une dizaine de \
                 mètres. La route, le relief et le décor se refont tout seuls.",
                Some(Target::Inspector),
                Goal::Change("Point 3", "Transform3d", "/translation"),
            ),
            step(
                "Essaie ton virage",
                "Clique sur « Jouer », puis encore sur « Jouer », et roule jusqu'au virage.",
                Some(Target::Play),
                Goal::Play(100),
            ),
            STOP,
            SAVE,
        ],
        end: "Ce circuit est à toi. Les tours, la météo et les voitures se changent en le demandant \
              à une IA : « Mets la nuit », « Fais 5 tours ».",
        page: "Tutoriel-jeu-de-voiture",
    },
    Guide {
        id: "jeu-en-ligne",
        title: "Jeu en ligne",
        summary: "Ouvre deux joueurs sur ton ordinateur et change l'arène.",
        minutes: 6,
        template: "arene-multijoueur",
        project: "Mon arène",
        steps: &[
            step(
                "Lance une partie à deux",
                "Clique sur « Jouer à plusieurs ». Un serveur démarre sur ton ordinateur et deux \
                 fenêtres de jeu s'ouvrent : une par joueur.",
                Some(Target::Together),
                Goal::PlayTogether,
            ),
            step(
                "Joue, puis arrête",
                "Déplace un joueur dans chaque fenêtre avec les flèches. Reviens ensuite ici et \
                 clique sur « Arrêter la partie ».",
                Some(Target::Together),
                Goal::StopTogether,
            ),
            step(
                "Choisis un rocher",
                "Clique sur un rocher dans la vue, puis fais Ctrl+D pour en ajouter un autre.",
                None,
                Goal::Add,
            ),
            step(
                "Barre la route",
                "Fais glisser le nouveau rocher à un endroit gênant pour les joueurs.",
                None,
                Goal::Move,
            ),
            step(
                "Rejoue à deux",
                "Clique sur « Jouer à plusieurs ». La scène est enregistrée, et les deux joueurs \
                 voient ton rocher.",
                Some(Target::Together),
                Goal::PlayTogether,
            ),
            step(
                "Termine la partie",
                "Clique sur « Arrêter la partie ».",
                Some(Target::Together),
                Goal::StopTogether,
            ),
        ],
        end: "Les règles sont dans un script qui tourne sur le serveur : c'est lui qui compte les \
              points, personne ne peut tricher. Le bouton Déployer met le serveur en ligne.",
        page: "Tutoriel-arene-multijoueur",
    },
    Guide {
        id: "creer-avec-une-ia",
        title: "Créer en parlant à une IA",
        summary: "Branche ton IA, demande-lui un changement et garde la main.",
        minutes: 8,
        template: "plateforme-2d",
        project: "Mon jeu avec une IA",
        steps: &[
            step(
                "Branche ton IA",
                "Ouvre le menu Aide, puis « Brancher une IA ». Choisis ton logiciel et suis les \
                 étapes. Si une IA est déjà branchée, ouvre-la.",
                Some(Target::Help),
                Goal::AiReady,
            ),
            step(
                "Demande quelque chose",
                "Copie la phrase ci-dessous et envoie-la à ton IA. Regarde la vue : les objets \
                 apparaissent pendant qu'elle travaille.",
                None,
                Goal::AiUsed,
            ),
            step(
                "Essaie son travail",
                "Attends la fin de sa réponse, puis clique sur « Jouer » et va voir les plateformes.",
                Some(Target::Play),
                Goal::Play(100),
            ),
            STOP,
            step(
                "Garde la main",
                "Ce que fait une IA s'annule comme le reste. Clique sur la vue, puis fais Ctrl+Z. \
                 Ctrl+Y remet ce que tu as annulé.",
                Some(Target::Undo),
                Goal::Undo,
            ),
            SAVE,
        ],
        end: "Demande une chose à la fois, dis ce que tu veux voir, puis essaie avec « Jouer ». Le \
              Journal IA garde la liste de tout ce que ton IA a fait.",
        page: "Premier-jeu-avec-l-IA",
    },
];

/// Parcours de nom `id`.
///
/// # Errors
/// Nom inconnu, avec la liste des noms.
pub fn guide(id: &str) -> Result<&'static Guide, String> {
    GUIDES.iter().find(|g| g.id == id).ok_or_else(|| {
        let known: Vec<&str> = GUIDES.iter().map(|g| g.id).collect();
        format!(
            "parcours « {id} » inconnu ; existants : {}",
            known.join(", ")
        )
    })
}

/// État de la scène au début d'une étape.
#[derive(Debug, Clone, Default)]
struct Start {
    entities: usize,
    with: usize,
    value: Option<Value>,
    calls: u64,
    redo: usize,
    places: HashMap<EntityId, [f64; 3]>,
}

/// Parcours en cours.
#[derive(Debug, Clone)]
pub struct GuideRun {
    /// Lequel.
    pub guide: &'static Guide,
    /// Rang de l'étape ; `steps.len()` : terminé.
    pub index: usize,
    /// Dossier de son projet.
    pub project: PathBuf,
    start: Start,
    played_from: Option<u64>,
}

impl GuideRun {
    /// Étape à faire, `None` à la fin.
    #[must_use]
    pub fn step(&self) -> Option<&'static GuideStep> {
        self.guide.steps.get(self.index)
    }
}

impl EditorState {
    /// Commence le parcours `id` dans un projet neuf, créé dans `parent`.
    ///
    /// # Errors
    /// Parcours inconnu, projet impossible à créer.
    pub fn start_guide(&mut self, id: &str, parent: &Path) -> Result<(), String> {
        let guide = guide(id)?;
        let name = crate::tutorial::free_project_name(guide.project, parent);
        let created = self.create_project(&name, parent, guide.template)?;
        self.guide = Some(GuideRun {
            guide,
            index: 0,
            project: created.dir,
            start: Start::default(),
            played_from: None,
        });
        self.enter_guide_step(0);
        Ok(())
    }

    /// Passe à l'étape suivante sans attendre l'action.
    pub fn skip_guide_step(&mut self) {
        if let Some(run) = &self.guide
            && run.step().is_some()
        {
            self.enter_guide_step(run.index + 1);
        }
    }

    /// Parcours terminés au moins une fois.
    #[must_use]
    pub fn finished_guides(&self) -> BTreeSet<String> {
        std::fs::read_to_string(self.recent_file.with_file_name(DONE_FILE))
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    fn remember_guide(&mut self, id: &str) {
        let mut done = self.finished_guides();
        if !done.insert(id.to_owned()) {
            return;
        }
        let file = self.recent_file.with_file_name(DONE_FILE);
        let saved = serde_json::to_vec_pretty(&done)
            .map_err(|e| e.to_string())
            .and_then(|text| se_core::write_atomic(&file, text).map_err(|e| e.to_string()));
        if let Err(e) = saved {
            self.say(
                Severity::Warn,
                format!("parcours : avancement non enregistré ({e})"),
            );
        }
    }

    fn enter_guide_step(&mut self, index: usize) {
        let Some(guide) = self.guide.as_ref().map(|r| r.guide) else {
            return;
        };
        let start = match guide.steps.get(index) {
            Some(step) => self.guide_start(step.goal),
            None => {
                self.remember_guide(guide.id);
                Start::default()
            }
        };
        if let Some(run) = &mut self.guide {
            run.index = index;
            run.start = start;
            run.played_from = None;
        }
    }

    fn guide_start(&mut self, goal: Goal) -> Start {
        let mut start = Start {
            entities: self.entity_count(),
            calls: self.ai_calls(),
            redo: self.history.redo_len(),
            ..Start::default()
        };
        match goal {
            Goal::AddWith(component) => start.with = self.count_with(component),
            Goal::Change(entity, component, path) => {
                start.value = self.named_value(entity, component, path);
            }
            Goal::Move => {
                for id in self.scene_ids() {
                    if let Some(place) = self.place_of(id) {
                        start.places.insert(id, place);
                    }
                }
            }
            _ => {}
        }
        start
    }

    fn scene_ids(&mut self) -> Vec<EntityId> {
        let world = &mut self.engine.world;
        world.query::<&EntityId>().iter(world).copied().collect()
    }

    fn component_value(&mut self, id: EntityId, component: &str) -> Option<Value> {
        let entity = self.entity(id)?;
        self.engine
            .registry
            .get(&self.engine.world, entity, component)
            .ok()
            .flatten()
    }

    fn count_with(&mut self, component: &str) -> usize {
        let ids = self.scene_ids();
        ids.into_iter()
            .filter(|id| self.component_value(*id, component).is_some())
            .count()
    }

    fn named_value(&mut self, name: &str, component: &str, path: &str) -> Option<Value> {
        let world = &mut self.engine.world;
        let id = world
            .query::<(&EntityId, &se_ecs::Name)>()
            .iter(world)
            .find(|(_, n)| n.0 == name)
            .map(|(id, _)| *id)?;
        self.component_value(id, component)?.pointer(path).cloned()
    }

    fn place_of(&mut self, id: EntityId) -> Option<[f64; 3]> {
        let value = self
            .component_value(id, "Transform3d")
            .or_else(|| self.component_value(id, "Transform"))?;
        let at = |i: usize| value["translation"][i].as_f64();
        Some([at(0)?, at(1)?, at(2).unwrap_or(0.0)])
    }

    /// Vérifie l'étape en cours ; appelé par [`EditorState::update`].
    pub fn update_guide(&mut self) {
        let Some((step, index)) = self
            .guide
            .as_ref()
            .and_then(|run| Some((run.step()?, run.index)))
        else {
            return;
        };
        if self.guide_goal_reached(step.goal) {
            // Un point de circuit choisi dans la liste n'a pas d'image : la vue va le chercher.
            if matches!(step.goal, Goal::Select(_))
                && let Some(id) = self.selected
                && self.component_value(id, "TrackPoint").is_some()
            {
                self.focus_request = Some(Some(id));
            }
            self.say(
                Severity::Info,
                format!("parcours : « {} » fait", step.title),
            );
            self.enter_guide_step(index + 1);
        }
    }

    fn guide_goal_reached(&mut self, goal: Goal) -> bool {
        let mode = self.mode();
        if let Goal::Play(ticks) = goal {
            let tick = self.engine.tick_count();
            // Dans le menu ou le compte à rebours d'une course, la partie n'a pas commencé.
            let world = &mut self.engine.world;
            let waiting = world
                .query::<&RaceState>()
                .iter(world)
                .any(|race| matches!(race.phase, Phase::Menu | Phase::Countdown));
            let Some(run) = &mut self.guide else {
                return false;
            };
            if mode != PlayMode::Playing || waiting {
                run.played_from = None;
                return false;
            }
            return tick.saturating_sub(*run.played_from.get_or_insert(tick)) >= ticks;
        }
        // Pendant la partie, les objets bougent et apparaissent tout seuls.
        let editing = mode == PlayMode::Edit;
        let Some(run) = &self.guide else {
            return false;
        };
        let (entities, with, calls, redo) = (
            run.start.entities,
            run.start.with,
            run.start.calls,
            run.start.redo,
        );
        match goal {
            Goal::Play(_) => false,
            Goal::Stop => editing,
            Goal::Select(name) => self
                .selected
                .and_then(|id| self.entity(id))
                .and_then(|e| self.engine.world.get::<se_ecs::Name>(e))
                .is_some_and(|n| n.0 == name),
            Goal::Change(entity, component, path) => {
                let before = run.start.value.clone();
                editing
                    && self
                        .named_value(entity, component, path)
                        .is_some_and(|now| Some(now) != before)
            }
            Goal::Add => editing && self.entity_count() > entities,
            Goal::AddWith(component) => {
                editing && self.entity_count() > entities && self.count_with(component) > with
            }
            Goal::Move => {
                editing
                    && self.selection().into_iter().any(|id| {
                        let Some(now) = self.place_of(id) else {
                            return false;
                        };
                        let Some(run) = &mut self.guide else {
                            return false;
                        };
                        let from = *run.start.places.entry(id).or_insert(now);
                        let far: f64 = (0..3).map(|i| (now[i] - from[i]).powi(2)).sum();
                        far.sqrt() > MOVED
                    })
            }
            Goal::Save => editing && !self.has_unsaved_changes(),
            Goal::PlayTogether => self.multiplayer_running(),
            Goal::StopTogether => !self.multiplayer_running(),
            Goal::AiReady => self.ai_connected(),
            Goal::AiUsed => self.ai_calls() > calls,
            Goal::Undo => self.history.redo_len() > redo,
        }
    }

    /// État du parcours pour l'outil MCP `tutorial_status`.
    #[must_use]
    pub fn guide_status(&self) -> Option<Value> {
        let run = self.guide.as_ref()?;
        let count = run.guide.steps.len();
        let step = run.step();
        Some(json!({
            "running": true,
            "guide": run.guide.id,
            "number": (run.index + 1).min(count),
            "count": count,
            "title": step.map_or(run.guide.title, |s| s.title),
            "instructions": step.map_or(run.guide.end, |s| s.text),
            "project": run.project.display().to_string(),
            "done": step.is_none(),
        }))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn guides_are_complete() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/wiki");
        for g in GUIDES {
            assert_eq!(GUIDES.iter().filter(|o| o.id == g.id).count(), 1);
            se_starter::template(g.template).unwrap();
            assert!(!g.steps.is_empty());
            assert!(root.join(format!("{}.md", g.page)).is_file(), "{}", g.page);
        }
        assert!(guide("rien").unwrap_err().contains("monde-3d"));
    }
}
