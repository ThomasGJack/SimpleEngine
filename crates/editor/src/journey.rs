//! Parcours de l'éditeur (phase 146) : une suite de gestes (cliquer, glisser, écrire, jouer,
//! enregistrer, construire) et de vérifications, écrite en JSON (`.sejourney`) et rejouée dans
//! un éditeur sans fenêtre ([`HeadlessEditor`]), sur un projet neuf dans un dossier
//! temporaire. Les parcours du moteur ([`BUILTIN`]) tournent en CI ; l'IA rejoue les mêmes, ou
//! les siens, avec les outils MCP `list_journeys` et `run_journey`.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui::accesskit::Role;
use egui::{Key, Modifiers, PointerButton, Pos2, Rect};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::headless::{HeadlessEditor, Widget};
use crate::panels::Tab;
use crate::state::{EditorState, PlayMode, Severity};

/// Version du format `.sejourney`.
pub const JOURNEY_VERSION: u32 = 1;

/// Images accordées à un élément pour apparaître, ou à une vérification pour devenir vraie.
const PATIENCE: u32 = 90;

/// Taille de la fenêtre simulée, en points.
pub const WINDOW: (u32, u32) = (1440, 900);

/// Un parcours.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Journey {
    /// Version du format.
    #[serde(default = "version")]
    pub version: u32,
    /// Ce que le parcours vérifie, en une phrase.
    #[serde(default)]
    pub description: String,
    /// Modèle du projet créé avant la première étape ; absent : écran d'accueil, sans projet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// Commence sur une scène vide au lieu de la scène de départ du modèle.
    #[serde(default)]
    pub empty_scene: bool,
    /// Accepte des erreurs dans la console (sinon, la première arrête le parcours).
    #[serde(default)]
    pub allow_errors: bool,
    /// Étapes, dans l'ordre.
    pub steps: Vec<Step>,
}

fn version() -> u32 {
    JOURNEY_VERSION
}

/// Une étape.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Step {
    /// Clic gauche.
    Click(Target),
    /// Double-clic.
    DoubleClick(Target),
    /// Clic droit.
    RightClick(Target),
    /// Glisser d'un point à un autre.
    Drag {
        /// Départ.
        from: Target,
        /// Arrivée.
        to: Target,
        /// Touches tapées avant de relâcher (« R » : tourner l'asset tenu).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        keys: Vec<String>,
    },
    /// Clic droit maintenu dans la vue 3D : regarder de `from` vers `to`, puis avancer.
    Look {
        /// Départ de la souris.
        from: Target,
        /// Arrivée ; absente : la souris ne bouge pas.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<Target>,
        /// Touches enfoncées, à leur place sur un clavier QWERTY (« W » : avancer).
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        keys: Vec<String>,
        /// Images pendant lesquelles elles le restent (60 par seconde simulée).
        #[serde(default)]
        frames: u32,
    },
    /// Molette : points de défilement, positif vers le haut.
    Scroll {
        /// Où.
        at: Target,
        /// Combien.
        by: f32,
    },
    /// Texte tapé dans le champ actif.
    Type(String),
    /// Remplace le contenu d'un champ et valide avec Entrée.
    Fill {
        /// Champ, ou libellé à côté du champ.
        field: Target,
        /// Nouveau contenu.
        text: String,
    },
    /// Raccourci : « Ctrl+S », « Suppr », « Maj+F5 ».
    Key(String),
    /// Touches maintenues pendant les étapes suivantes (« Ctrl », « Maj », vide : aucune).
    Hold(String),
    /// Laisse passer des images (60 par seconde simulée).
    Wait(u32),
    /// Appelle un outil MCP, comme une IA connectée à l'éditeur.
    Tool {
        /// Nom de l'outil.
        name: String,
        /// Arguments.
        #[serde(default)]
        args: Map<String, Value>,
    },
    /// Vérifie l'état de l'éditeur.
    Expect(Box<Expect>),
}

/// Endroit de la fenêtre.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Target {
    /// Élément portant ce libellé (exact, sinon début du libellé).
    Label(String),
    /// Point du monde dans le viewport : `[x, y]` en 2D, `[x, y, z]` en 3D.
    World {
        /// Coordonnées, en mètres.
        #[serde(deserialize_with = "numbers")]
        world: Vec<f64>,
    },
    /// Entité de la scène, dans le viewport.
    Entity {
        /// Son nom.
        entity: String,
    },
    /// Champ de saisie le plus proche d'un libellé.
    Field {
        /// Libellé à côté ou au-dessus du champ.
        field: String,
        /// Rang du champ sur la ligne (0 : le premier).
        #[serde(default)]
        nth: usize,
    },
    /// Élément précis quand plusieurs portent le même libellé.
    Widget {
        /// Libellé.
        label: String,
        /// Panneau où chercher (« Hiérarchie », « Inspecteur »…).
        #[serde(default, rename = "in", skip_serializing_if = "Option::is_none")]
        panel: Option<String>,
        /// Rang parmi les éléments trouvés, de haut en bas.
        #[serde(default)]
        nth: usize,
    },
}

/// Nombres d'une cible : avec `arbitrary_precision`, `serde_json` ne sait pas lire un `f64` dans
/// une énumération sans étiquette.
fn numbers<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Vec<f64>, D::Error> {
    let numbers = Vec::<serde_json::Number>::deserialize(deserializer)?;
    Ok(numbers
        .iter()
        .filter_map(serde_json::Number::as_f64)
        .collect())
}

fn some_numbers<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Vec<f64>>, D::Error> {
    numbers(d).map(Some)
}

/// Vérification : chaque champ présent doit être vrai en même temps.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Expect {
    /// Nombre d'entités de la scène.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entities: Option<usize>,
    /// Une entité porte ce nom. Avec `component` : elle a ce composant.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entity: Option<String>,
    /// Aucune entité ne porte ce nom.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub no_entity: Option<String>,
    /// Composant de `entity` à lire.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub component: Option<String>,
    /// Valeur dans le composant (pointeur JSON, « /translation/0 »).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// Valeur attendue ; un nombre est comparé à `within` près.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    /// Le nombre lu dépasse cette valeur.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub above: Option<f64>,
    /// Le nombre lu est sous cette valeur.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub below: Option<f64>,
    /// Écart accepté sur `value` (défaut 0,001).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub within: Option<f64>,
    /// Entité sélectionnée, par son nom ; chaîne vide : aucune.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selected: Option<String>,
    /// Nombre d'objets sélectionnés.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selection: Option<usize>,
    /// Place de l'œil dans la vue 3D, en mètres, à `within` près sur chaque axe.
    #[serde(
        skip_serializing_if = "Option::is_none",
        deserialize_with = "some_numbers"
    )]
    pub eye: Option<Vec<f64>>,
    /// `edition`, `lecture` ou `pause`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    /// La scène a des modifications non enregistrées.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unsaved: Option<bool>,
    /// Une ligne de la console contient ce texte.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub console: Option<String>,
    /// Un élément portant ce libellé est visible.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub widget: Option<String>,
    /// Aucun élément visible ne porte ce libellé.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub no_widget: Option<String>,
    /// Fichier ou dossier présent dans le projet (`*` accepté dans le nom).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// Durée réelle accordée, en secondes (défaut : 90 images).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seconds: Option<f64>,
}

/// Résultat d'un parcours.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    /// Toutes les étapes ont réussi.
    pub ok: bool,
    /// Étapes réussies.
    pub done: usize,
    /// Étapes du parcours.
    pub total: usize,
    /// Première étape en échec (à partir de 1) et sa raison.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    /// Durée réelle.
    pub seconds: f64,
}

/// Parcours livrés avec le moteur : (identifiant, contenu).
pub const BUILTIN: &[(&str, &str)] = &[
    ("aide", include_str!("../parcours/aide.sejourney")),
    ("arbre", include_str!("../parcours/arbre.sejourney")),
    ("builder", include_str!("../parcours/builder.sejourney")),
    (
        "composants",
        include_str!("../parcours/composants.sejourney"),
    ),
    (
        "creer-annuler-retablir",
        include_str!("../parcours/creer-annuler-retablir.sejourney"),
    ),
    (
        "deplacer-a-la-souris",
        include_str!("../parcours/deplacer-a-la-souris.sejourney"),
    ),
    ("dossiers", include_str!("../parcours/dossiers.sejourney")),
    (
        "dupliquer-supprimer",
        include_str!("../parcours/dupliquer-supprimer.sejourney"),
    ),
    (
        "erreur-de-script",
        include_str!("../parcours/erreur-de-script.sejourney"),
    ),
    (
        "guide-creer-avec-une-ia",
        include_str!("../parcours/guide-creer-avec-une-ia.sejourney"),
    ),
    (
        "guide-jeu-de-voiture",
        include_str!("../parcours/guide-jeu-de-voiture.sejourney"),
    ),
    (
        "guide-jeu-en-ligne",
        include_str!("../parcours/guide-jeu-en-ligne.sejourney"),
    ),
    (
        "guide-monde-3d",
        include_str!("../parcours/guide-monde-3d.sejourney"),
    ),
    (
        "guide-premier-jeu-2d",
        include_str!("../parcours/guide-premier-jeu-2d.sejourney"),
    ),
    (
        "ia-et-humain",
        include_str!("../parcours/ia-et-humain.sejourney"),
    ),
    (
        "inspecteur",
        include_str!("../parcours/inspecteur.sejourney"),
    ),
    (
        "jouer-arreter",
        include_str!("../parcours/jouer-arreter.sejourney"),
    ),
    (
        "jouer-en-3d",
        include_str!("../parcours/jouer-en-3d.sejourney"),
    ),
    ("luxmetre", include_str!("../parcours/luxmetre.sejourney")),
    (
        "machine-a-la-souris",
        include_str!("../parcours/machine-a-la-souris.sejourney"),
    ),
    (
        "machine-dessai",
        include_str!("../parcours/machine-dessai.sejourney"),
    ),
    (
        "matiere-par-phrase",
        include_str!("../parcours/matiere-par-phrase.sejourney"),
    ),
    (
        "ne-rien-perdre",
        include_str!("../parcours/ne-rien-perdre.sejourney"),
    ),
    (
        "nouveau-projet",
        include_str!("../parcours/nouveau-projet.sejourney"),
    ),
    ("objets-3d", include_str!("../parcours/objets-3d.sejourney")),
    (
        "outils-au-clavier",
        include_str!("../parcours/outils-au-clavier.sejourney"),
    ),
    (
        "ouvrir-un-exemple",
        include_str!("../parcours/ouvrir-un-exemple.sejourney"),
    ),
    ("palette", include_str!("../parcours/palette.sejourney")),
    (
        "pause-et-pas-a-pas",
        include_str!("../parcours/pause-et-pas-a-pas.sejourney"),
    ),
    (
        "piece-meublee",
        include_str!("../parcours/piece-meublee.sejourney"),
    ),
    (
        "reglages-du-jeu",
        include_str!("../parcours/reglages-du-jeu.sejourney"),
    ),
    (
        "sauver-rouvrir",
        include_str!("../parcours/sauver-rouvrir.sejourney"),
    ),
    (
        "se-promener-3d",
        include_str!("../parcours/se-promener-3d.sejourney"),
    ),
    (
        "selection-multiple",
        include_str!("../parcours/selection-multiple.sejourney"),
    ),
    (
        "tous-les-panneaux",
        include_str!("../parcours/tous-les-panneaux.sejourney"),
    ),
    ("vetements", include_str!("../parcours/vetements.sejourney")),
    ("vue-3d", include_str!("../parcours/vue-3d.sejourney")),
];

impl Journey {
    /// Lit un parcours.
    ///
    /// # Errors
    /// JSON invalide, étape inconnue, version trop récente.
    pub fn parse(text: &str) -> Result<Self, String> {
        let journey: Self =
            serde_json::from_str(text).map_err(|e| format!("parcours illisible : {e}"))?;
        if journey.version > JOURNEY_VERSION {
            return Err(format!(
                "parcours en version {} : cet éditeur lit jusqu'à la version {JOURNEY_VERSION}",
                journey.version
            ));
        }
        Ok(journey)
    }

    /// Parcours livré avec le moteur.
    ///
    /// # Errors
    /// Identifiant inconnu.
    pub fn builtin(id: &str) -> Result<Self, String> {
        BUILTIN
            .iter()
            .find(|(name, _)| *name == id)
            .map(|(_, text)| Self::parse(text))
            .unwrap_or_else(|| {
                let known: Vec<&str> = BUILTIN.iter().map(|(name, _)| *name).collect();
                Err(format!(
                    "parcours « {id} » inconnu ; existants : {}",
                    known.join(", ")
                ))
            })
    }

    /// Rejoue le parcours dans un éditeur neuf, dans `dir` (dossier vide). Rend aussi
    /// l'éditeur dans son dernier état, pour une capture ou un examen.
    ///
    /// # Errors
    /// Éditeur impossible à créer ; un échec du parcours est dans le [`Report`].
    pub fn play(&self, dir: &Path) -> Result<(Report, Box<HeadlessEditor>), String> {
        let started = Instant::now();
        let mut player = Player::new(self, dir)?;
        let mut done = 0;
        let mut error = None;
        for (index, step) in self.steps.iter().enumerate() {
            let mut result = player.step(step);
            if result.is_ok() && !self.allow_errors {
                result = player.console_errors();
            }
            if let Err(e) = result {
                let step = serde_json::to_string(step).unwrap_or_default();
                error = Some(format!("étape {} {step} : {e}", index + 1));
                break;
            }
            done += 1;
        }
        let report = Report {
            ok: error.is_none(),
            done,
            total: self.steps.len(),
            error,
            seconds: started.elapsed().as_secs_f64(),
        };
        Ok((report, player.editor))
    }
}

/// Éditeur en train de rejouer un parcours.
struct Player {
    /// Sur le tas : l'éditeur entier pèse plus de 200 Ko, trop pour la pile d'un fil.
    editor: Box<HeadlessEditor>,
    dir: PathBuf,
    /// Jeu déjà compilé, copié par le bouton « Build » au lieu d'attendre une compilation.
    runtime: Option<PathBuf>,
}

/// Éditeur sans fenêtre neuf dans `dir`. Fonction à part : la pile prise par sa construction est
/// rendue avant de dessiner la première image.
#[inline(never)]
fn open_editor(dir: &Path) -> Result<Box<HeadlessEditor>, String> {
    let mut state = EditorState::new(dir.join("brouillon"), dir.join("mcp.toml")).map_err(debug)?;
    state.recent_file = dir.join("projets.json");
    state.projects_dir = dir.to_owned();
    HeadlessEditor::new(state, WINDOW)
        .map(Box::new)
        .map_err(debug)
}

impl Player {
    fn new(journey: &Journey, dir: &Path) -> Result<Self, String> {
        std::fs::create_dir_all(dir).map_err(|e| format!("« {} » : {e}", dir.display()))?;
        let mut editor = open_editor(dir)?;
        editor.ui.welcome.set_parent(dir);
        match &journey.project {
            Some(template) => {
                editor.state.create_project("Parcours", dir, template)?;
                editor.ui.welcome.open = false;
            }
            None => editor.ui.welcome.show(),
        }
        if journey.empty_scene {
            editor.state.new_scene();
        }
        editor.frames(3)?;
        Ok(Self {
            editor,
            dir: dir.to_path_buf(),
            runtime: runtime(),
        })
    }

    fn step(&mut self, step: &Step) -> Result<(), String> {
        // À chaque étape : ouvrir un projet repart d'un moteur neuf.
        if let Some(runtime) = &self.runtime {
            let world = &mut self.editor.state.engine.world;
            world.insert_resource(se_mcp::BuildRuntime(runtime.clone()));
        }
        match step {
            Step::Click(target) => self.click(target, PointerButton::Primary, 1),
            Step::DoubleClick(target) => self.click(target, PointerButton::Primary, 2),
            Step::RightClick(target) => self.click(target, PointerButton::Secondary, 1),
            Step::Drag { from, to, keys } => {
                let from = self.wait_for(from)?;
                let to = self.wait_for(to)?;
                let mut pressed = Vec::new();
                for keys in keys {
                    let (key, modifiers) = parse_keys(keys)?;
                    let key = key.ok_or_else(|| format!("« {keys} » : aucune touche"))?;
                    pressed.push((key, modifiers));
                }
                self.editor.drag_with_keys(from, to, 8, &pressed)
            }
            Step::Look {
                from,
                to,
                keys,
                frames,
            } => {
                let from = self.wait_for(from)?;
                let to = to.as_ref().map_or(Ok(from), |to| self.wait_for(to))?;
                let mut held = Vec::new();
                for name in keys {
                    match parse_keys(name)? {
                        (Some(key), _) => held.push(key),
                        _ => return Err(format!("« {name} » : aucune touche")),
                    }
                }
                self.editor.look(from, to, &held, *frames)
            }
            Step::Scroll { at, by } => {
                let at = self.wait_for(at)?;
                self.editor.scroll(at, *by)
            }
            Step::Type(text) => self.editor.type_text(text),
            Step::Fill { field, text } => {
                self.click(field, PointerButton::Primary, 1)?;
                self.editor.key(Key::A, Modifiers::COMMAND)?;
                self.editor.type_text(text)?;
                self.editor.key(Key::Enter, Modifiers::NONE)
            }
            Step::Key(keys) => {
                let (key, modifiers) = parse_keys(keys)?;
                let key = key.ok_or_else(|| format!("« {keys} » : aucune touche"))?;
                self.editor.key(key, modifiers)
            }
            Step::Hold(keys) => match parse_keys(keys)? {
                (None, modifiers) => self.editor.hold(modifiers),
                _ => Err(format!(
                    "« {keys} » : seules Ctrl, Maj et Alt se maintiennent"
                )),
            },
            Step::Wait(frames) => self.editor.frames(*frames),
            Step::Tool { name, args } => {
                self.editor
                    .state
                    .run_tool(name, Value::Object(args.clone()))?;
                self.editor.frames(2)
            }
            Step::Expect(expect) => self.expect(expect),
        }
    }

    fn click(&mut self, target: &Target, button: PointerButton, count: u32) -> Result<(), String> {
        let pos = self.wait_for(target)?;
        self.editor.click_at(pos, button, count)
    }

    /// La première erreur de la console arrête le parcours.
    fn console_errors(&self) -> Result<(), String> {
        let mut lines = self.editor.state.console.iter();
        match lines.find(|l| l.severity == Severity::Error) {
            Some(line) => Err(format!("erreur dans la console : {}", line.text)),
            None => Ok(()),
        }
    }

    /// Place de `target`, attendue quelques images si elle n'est pas encore à l'écran.
    fn wait_for(&mut self, target: &Target) -> Result<Pos2, String> {
        // Un point de la scène se vise quand la vue a fini de glisser.
        while self.editor.ui.view_gliding() {
            self.editor.frame()?;
        }
        let mut result = self.locate(target);
        if result.is_err()
            && let Target::Widget {
                panel: Some(panel), ..
            } = target
            && let Ok(area) = self.panel(panel)
        {
            result = self.scroll_to(target, area)?;
        }
        for _ in 0..PATIENCE {
            if result.is_ok() {
                break;
            }
            self.editor.frame()?;
            result = self.locate(target);
        }
        result
    }

    /// Fait défiler un panneau, du haut vers le bas, jusqu'à voir `target`.
    fn scroll_to(&mut self, target: &Target, area: Rect) -> Result<Result<Pos2, String>, String> {
        // Près du bas : le haut porte la recherche et les boutons.
        let at = Pos2::new(area.center().x, area.bottom() - 20.0);
        let mut result = self.locate(target);
        // Pas courts : egui étale un grand défilement sur beaucoup d'images.
        for step in [0.9, -0.4] {
            while result.is_err() {
                let before = self.editor.widgets().to_vec();
                self.editor.scroll(at, step * area.height())?;
                result = self.locate(target);
                if before == self.editor.widgets() {
                    break;
                }
            }
        }
        Ok(result)
    }

    fn locate(&mut self, target: &Target) -> Result<Pos2, String> {
        match target {
            Target::Label(label) => self.widget(label, None, 0).map(|w| w.rect.center()),
            Target::Widget { label, panel, nth } => self
                .widget(label, panel.as_deref(), *nth)
                .map(|w| w.rect.center()),
            Target::Field { field, nth } => self.field(field, *nth),
            Target::World { world } => self.world_to_screen(world),
            Target::Entity { entity } => self.entity_on_screen(entity),
        }
    }

    fn widget(&self, label: &str, panel: Option<&str>, nth: usize) -> Result<Widget, String> {
        let area = match panel {
            None => Rect::EVERYTHING,
            Some(name) => self.panel(name)?,
        };
        let shown: Vec<&Widget> = self
            .editor
            .widgets()
            .iter()
            .filter(|w| area.contains(w.rect.center()))
            .collect();
        let exact: Vec<&&Widget> = shown.iter().filter(|w| w.label.trim() == label).collect();
        let found = if exact.is_empty() {
            shown
                .iter()
                .filter(|w| w.label.trim_start().starts_with(label))
                .collect()
        } else {
            exact
        };
        // Un texte et le bouton qui le contient portent le même libellé : le bouton d'abord.
        let mut active: Vec<&&Widget> = found
            .iter()
            .copied()
            .filter(|w| w.role != Role::Label)
            .collect();
        if active.is_empty() {
            active = found;
        }
        let widget = active.get(nth).ok_or_else(|| {
            let mut labels: Vec<String> = shown
                .iter()
                .filter(|w| !w.label.is_empty())
                .map(|w| w.label.chars().take(40).collect())
                .collect();
            labels.dedup();
            labels.truncate(80);
            format!(
                "« {label} » introuvable{} ; à l'écran : {}",
                if nth > 0 {
                    format!(" (rang {nth})")
                } else {
                    String::new()
                },
                labels.join(" | ")
            )
        })?;
        if !widget.enabled {
            return Err(format!("« {label} » est grisé"));
        }
        Ok((**widget).clone())
    }

    /// Zone d'un panneau visible.
    fn panel(&self, name: &str) -> Result<Rect, String> {
        let tab = Tab::from_title(name).ok_or_else(|| format!("panneau « {name} » inconnu"))?;
        self.editor
            .ui
            .tab_rect(tab)
            .ok_or_else(|| format!("panneau « {name} » absent de l'écran"))
    }

    /// Champs de la ligne de `label`, sinon le premier en dessous.
    fn field(&self, label: &str, nth: usize) -> Result<Pos2, String> {
        let near = self.widget(label, None, 0)?.rect;
        let fields = self
            .editor
            .widgets()
            .iter()
            .filter(|w| w.value.is_some() || w.role == Role::CheckBox);
        let mut line: Vec<Rect> = Vec::new();
        let mut below: Vec<Rect> = Vec::new();
        for w in fields {
            if w.rect.center().x > near.center().x && w.rect.y_range().contains(near.center().y) {
                line.push(w.rect);
            } else if w.rect.top() >= near.center().y && w.rect.x_range().intersects(near.x_range())
            {
                below.push(w.rect);
            }
        }
        line.sort_by(|a, b| a.left().total_cmp(&b.left()));
        below.sort_by(|a, b| a.top().total_cmp(&b.top()));
        line.get(nth)
            .or_else(|| below.get(nth))
            .map(Rect::center)
            .ok_or_else(|| format!("aucun champ près de « {label} »"))
    }

    fn world_to_screen(&self, world: &[f64]) -> Result<Pos2, String> {
        let rect = self.editor.ui.viewport_rect;
        let viewport = &self.editor.viewport;
        let pos = match world {
            [x, y] => Some(viewport.world_to_screen(rect, glam::DVec2::new(*x, *y).as_vec2())),
            [x, y, z] => {
                let point = glam::DVec3::new(*x, *y, *z) - viewport.origin;
                viewport.project(rect, point.as_vec3())
            }
            _ => return Err("« world » attend [x, y] ou [x, y, z]".to_owned()),
        };
        pos.filter(|p| rect.contains(*p))
            .ok_or_else(|| format!("le point {world:?} est hors du viewport"))
    }

    fn entity_on_screen(&mut self, name: &str) -> Result<Pos2, String> {
        let id = self
            .editor
            .state
            .id_by_name(name)
            .ok_or_else(|| self.no_entity(name))?;
        let viewport = &self.editor.viewport;
        if let Some((_, sprite)) = viewport.last_sprites.iter().find(|(i, _)| *i == id) {
            return self.world_to_screen(&sprite.position.as_dvec2().to_array());
        }
        if let Some((_, model)) = viewport.last_models.iter().find(|(i, _)| *i == id) {
            let c = model.corners();
            let center = viewport.origin + ((c[0] + c[7]) * 0.5).as_dvec3();
            let center = self.world_to_screen(&center.to_array());
            return self.visible_point(id, c).map_or(center, Ok);
        }
        Err(format!("« {name} » n'est pas dessinée dans le viewport"))
    }

    /// Point de l'écran où un clic choisit `id` : son centre, sinon l'un des points de sa boîte
    /// (le milieu d'une table est vide, un autre objet peut être devant).
    fn visible_point(
        &mut self,
        id: se_command::EntityId,
        corners: [glam::Vec3; 8],
    ) -> Option<Pos2> {
        const TRIES: [f32; 7] = [0.5, 0.3, 0.7, 0.15, 0.85, 0.05, 0.95];
        let rect = self.editor.ui.viewport_rect;
        let (viewport, state) = (&self.editor.viewport, &mut self.editor.state);
        for y in TRIES {
            for x in TRIES {
                for z in TRIES {
                    let bottom = corners[0]
                        .lerp(corners[1], x)
                        .lerp(corners[4].lerp(corners[5], x), z);
                    let point = bottom + (corners[2] - corners[0]) * y;
                    let Some(pos) = viewport.project(rect, point).filter(|p| rect.contains(*p))
                    else {
                        continue;
                    };
                    let ray = viewport.ray(rect, pos);
                    if state.pick_solid(&viewport.last_models, ray).map(|(i, _)| i) == Some(id) {
                        return Some(pos);
                    }
                }
            }
        }
        None
    }

    fn no_entity(&mut self, name: &str) -> String {
        let mut names = self.editor.state.entity_names();
        names.truncate(40);
        format!(
            "entité « {name} » absente ; existantes : {}",
            names.join(", ")
        )
    }

    fn expect(&mut self, expect: &Expect) -> Result<(), String> {
        let started = Instant::now();
        let mut frames = 0;
        loop {
            let result = self.check(expect);
            let waiting = match expect.seconds {
                Some(s) => started.elapsed().as_secs_f64() < s,
                None => frames < PATIENCE,
            };
            if result.is_ok() || !waiting {
                return result;
            }
            self.editor.frame()?;
            frames += 1;
            if expect.seconds.is_some() {
                // Travail réel dans un autre fil (build) : inutile d'enchaîner les images.
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }

    fn check(&mut self, e: &Expect) -> Result<(), String> {
        let state = &mut self.editor.state;
        if let Some(count) = e.entities {
            let real = state.entity_count();
            if real != count {
                return Err(format!("{real} entités au lieu de {count}"));
            }
        }
        if let Some(name) = &e.no_entity
            && state.id_by_name(name).is_some()
        {
            return Err(format!("l'entité « {name} » existe encore"));
        }
        if let Some(name) = &e.selected {
            let real = state
                .selected
                .and_then(|id| state.name_of(id))
                .unwrap_or_default();
            if real != *name {
                return Err(format!("sélection : « {real} » au lieu de « {name} »"));
            }
        }
        if let Some(count) = e.selection {
            let real = state.selection_len();
            if real != count {
                return Err(format!("{real} objets sélectionnés au lieu de {count}"));
            }
        }
        if let Some(eye) = &e.eye {
            let orbit = self.editor.viewport.orbit;
            let real = orbit.ok_or("la vue n'est pas en 3D")?.eye().to_array();
            let within = e.within.unwrap_or(0.001);
            if eye.len() != 3 || eye.iter().zip(real).any(|(a, b)| (a - b).abs() > within) {
                return Err(format!("œil en {real:.3?} au lieu de {eye:?}"));
            }
        }
        if let Some(mode) = &e.mode {
            let real = match state.mode() {
                PlayMode::Edit => "edition",
                PlayMode::Playing => "lecture",
                PlayMode::Paused => "pause",
            };
            if real != mode {
                return Err(format!("mode « {real} » au lieu de « {mode} »"));
            }
        }
        if let Some(unsaved) = e.unsaved
            && state.has_unsaved_changes() != unsaved
        {
            return Err(if unsaved {
                "la scène est déjà enregistrée".to_owned()
            } else {
                "il reste des modifications non enregistrées".to_owned()
            });
        }
        if let Some(text) = &e.console
            && !state.console.iter().any(|l| l.text.contains(text.as_str()))
        {
            let last: Vec<&str> = state
                .console
                .iter()
                .rev()
                .take(6)
                .map(|l| l.text.as_str())
                .collect();
            return Err(format!(
                "« {text} » absent de la console ; dernières lignes : {}",
                last.join(" | ")
            ));
        }
        if let Some(label) = &e.widget {
            self.widget(label, None, 0)?;
        }
        if let Some(label) = &e.no_widget
            && self.widget(label, None, 0).is_ok()
        {
            return Err(format!("« {label} » est encore à l'écran"));
        }
        if let Some(path) = &e.file {
            self.check_file(path)?;
        }
        if let Some(name) = &e.entity {
            self.check_entity(name, e)?;
        }
        Ok(())
    }

    fn check_file(&self, pattern: &str) -> Result<(), String> {
        let root = self
            .editor
            .state
            .project
            .as_ref()
            .map_or(self.dir.as_path(), |p| p.dir.as_path());
        let path = root.join(pattern);
        let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
            return Err(format!("chemin « {pattern} » invalide"));
        };
        let name = name.to_string_lossy();
        let files: Vec<String> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|f| f.file_name().to_string_lossy().into_owned())
            .collect();
        let found = files.iter().any(|f| match name.split_once('*') {
            None => *f == name,
            Some((start, end)) => {
                f.len() >= start.len() + end.len() && f.starts_with(start) && f.ends_with(end)
            }
        });
        if found {
            Ok(())
        } else {
            Err(format!(
                "« {pattern} » absent ; dans « {} » : {}",
                dir.display(),
                files.join(", ")
            ))
        }
    }

    fn check_entity(&mut self, name: &str, e: &Expect) -> Result<(), String> {
        let Some(id) = self.editor.state.id_by_name(name) else {
            return Err(self.no_entity(name));
        };
        let Some(component) = &e.component else {
            return Ok(());
        };
        let state = &mut self.editor.state;
        let entity = state.entity(id).ok_or("entité supprimée")?;
        let value = state
            .engine
            .registry
            .get(&state.engine.world, entity, component)
            .map_err(|e| e.to_string())?
            .ok_or_else(|| format!("« {name} » n'a pas de {component}"))?;
        let real = match &e.path {
            None => &value,
            Some(path) => value
                .pointer(path)
                .ok_or_else(|| format!("{component} : « {path} » absent de {value}"))?,
        };
        let at = format!("« {name} », {component}{}", e.path.as_deref().unwrap_or(""));
        if let Some(wanted) = &e.value {
            let same = match (real.as_f64(), wanted.as_f64()) {
                (Some(a), Some(b)) => (a - b).abs() <= e.within.unwrap_or(0.001),
                _ => real == wanted,
            };
            if !same {
                return Err(format!("{at} : {real} au lieu de {wanted}"));
            }
        }
        for (limit, above) in [(e.above, true), (e.below, false)] {
            let Some(limit) = limit else { continue };
            let number = real
                .as_f64()
                .ok_or_else(|| format!("{at} : {real} n'est pas un nombre"))?;
            if (above && number <= limit) || (!above && number >= limit) {
                let word = if above { "au-dessus" } else { "au-dessous" };
                return Err(format!("{at} : {number} n'est pas {word} de {limit}"));
            }
        }
        Ok(())
    }
}

fn debug(e: anyhow::Error) -> String {
    format!("{e:#}")
}

/// Exécutable du jeu à mettre dans les builds des parcours : celui de l'installation, celui
/// compilé à côté de l'éditeur, sinon le programme en cours. Un parcours vérifie le geste et le
/// contenu du dossier ; il ne recompile pas le moteur.
fn runtime() -> Option<PathBuf> {
    if let Some(path) = se_build::bundled_runtime(&se_build::default_workspace()) {
        return Some(path);
    }
    let exe = std::env::current_exe().ok()?;
    let name = format!("client{}", std::env::consts::EXE_SUFFIX);
    exe.ancestors()
        .skip(1)
        .take(2)
        .map(|dir| dir.join(&name))
        .find(|p| p.is_file())
        .or(Some(exe))
}

/// « Ctrl+Maj+D » : touche (s'il y en a une) et modificateurs.
fn parse_keys(text: &str) -> Result<(Option<Key>, Modifiers), String> {
    let mut modifiers = Modifiers::NONE;
    let mut key = None;
    for part in text.split('+').map(str::trim).filter(|p| !p.is_empty()) {
        match part {
            "Ctrl" => modifiers |= Modifiers::COMMAND | Modifiers::CTRL,
            "Maj" => modifiers |= Modifiers::SHIFT,
            "Alt" => modifiers |= Modifiers::ALT,
            other => {
                let name = match other {
                    "Suppr" => "Delete",
                    "Inser" => "Insert",
                    "Échap" => "Escape",
                    "Entrée" => "Enter",
                    "Espace" => "Space",
                    "Droite" => "ArrowRight",
                    "Gauche" => "ArrowLeft",
                    "Haut" => "ArrowUp",
                    "Bas" => "ArrowDown",
                    "PageSuiv" => "PageDown",
                    "PagePréc" => "PageUp",
                    name => name,
                };
                key = Some(
                    Key::from_name(name).ok_or_else(|| format!("touche « {other} » inconnue"))?,
                );
            }
        }
    }
    Ok((key, modifiers))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn keys_are_read_in_french() {
        let (key, m) = parse_keys("Ctrl+Maj+D").unwrap();
        assert_eq!(key, Some(Key::D));
        assert!(m.command && m.shift && !m.alt);
        assert_eq!(parse_keys("Suppr").unwrap().0, Some(Key::Delete));
        assert_eq!(parse_keys("Ctrl").unwrap().0, None);
        assert!(parse_keys("Ctrl+Zorglub").unwrap_err().contains("Zorglub"));
    }

    #[test]
    fn unknown_steps_and_newer_versions_are_refused() {
        let e = Journey::parse(r#"{ "steps": [{ "clic": "Play" }] }"#).unwrap_err();
        assert!(e.contains("clic") && e.contains("click"), "{e}");
        let e = Journey::parse(r#"{ "version": 99, "steps": [] }"#).unwrap_err();
        assert!(e.contains("99"), "{e}");
        let e = Journey::builtin("rien").unwrap_err();
        assert!(e.contains("rien"), "{e}");
    }
}
