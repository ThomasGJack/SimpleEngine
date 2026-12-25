//! Navigation entre écrans `.seui` : pile d'écrans, superpositions, valeurs mémorisées,
//! actions des boutons, liaisons ECS et rechargement à chaud.
//!
//! Actions reconnues par le flux : `back`, `open:<écran>` (empile), `replace:<écran>` (remplace le
//! sommet), `reset:<écran>` (vide la pile puis ouvre). Toute autre action (`play`, `quit`…) est rendue
//! au jeu dans [`FlowEvent::Action`].

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use glam::Vec2;
use serde::Serialize;

use crate::edit::TextEdit;
use crate::map::MapView;
use crate::seui::{Bindings, MapSource, SEUI_EXTENSION, ScreenDoc, build_screen};
use crate::theme::{THEME_FILE, Theme, ThemeFile};
use crate::transition::Transition;
use crate::tree::{Ui, UiInput, UiValue, WidgetInfo};
use crate::{AccessibilitySettings, Font, UiError};

/// Ce qui s'est passé pendant une image.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum FlowEvent {
    /// Action du jeu déclenchée par un bouton (`play`, `quit`, `buy:pomme`…).
    Action {
        /// Action.
        action: String,
        /// Écran d'origine.
        screen: String,
        /// Bouton.
        widget: Option<String>,
    },
    /// Valeur modifiée par le joueur ou l'IA (mémorisée).
    Changed {
        /// Identifiant du widget.
        key: String,
        /// Nouvelle valeur.
        value: UiValue,
    },
    /// Écran ouvert (sommet de la pile).
    Opened {
        /// Écran.
        screen: String,
    },
    /// Objet pris dans un emplacement (A / clic), en attente d'être posé.
    Picked {
        /// Emplacement d'origine.
        from: String,
    },
    /// Objet déplacé d'un emplacement à un autre (échange si la cible était occupée).
    Moved {
        /// Emplacement d'origine.
        from: String,
        /// Emplacement d'arrivée.
        to: String,
    },
    /// Clic sur une carte.
    MapClicked {
        /// Identifiant de la carte.
        key: String,
        /// Point du monde visé (m) : X vers l'est, Y vers le nord.
        position: [f32; 2],
    },
    /// Le focus a bougé (son de navigation).
    Focus,
}

/// Couche affichée : un écran construit.
pub struct Layer {
    /// Nom de l'écran.
    pub name: String,
    /// Arbre d'UI construit.
    pub ui: Ui,
    bindings: Bindings,
    overlay: bool,
    hud: bool,
    pause: bool,
    back: String,
    transition: Transition,
    /// Avancement de l'apparition (1 = posé).
    progress: f32,
}

/// Demande de contenu d'une carte.
#[derive(Debug, Clone, Copy)]
pub struct MapRequest<'a> {
    /// Ce que la carte suit.
    pub source: &'a MapSource,
    /// Distance du centre au bord (m), 0 pour le monde entier.
    pub range: f32,
    /// Écran.
    pub screen: &'a str,
}

impl Layer {
    /// Donne aux widgets liés (`bind`, `bind_max`) la valeur de leur chemin
    /// `Entité.Composant.champ`.
    pub fn apply_bindings(&mut self, resolve: &dyn Fn(&str) -> Option<serde_json::Value>) {
        for (id, path, max) in &self.bindings.entries {
            if let Some(v) = resolve(path) {
                let value = match &v {
                    serde_json::Value::Number(n) => UiValue::Number(n.as_f64().unwrap_or(0.0)),
                    serde_json::Value::Bool(b) => UiValue::Bool(*b),
                    serde_json::Value::String(s) => UiValue::Text(s.clone()),
                    other => UiValue::Text(other.to_string()),
                };
                let value = match (self.ui.value(*id), value) {
                    // Deux décimales au plus : un chronomètre ne s'affiche pas « 12.349999904 ».
                    (UiValue::Text(_), UiValue::Number(n)) => {
                        UiValue::Text(format!("{}", (n * 100.0).round() / 100.0))
                    }
                    (_, v) => v,
                };
                let value = match (self.bindings.templates.get(id), value) {
                    (Some(template), UiValue::Text(t)) => UiValue::Text(template.replace("{}", &t)),
                    (_, v) => v,
                };
                let _ = self.ui.set_value(*id, value);
            }
            // Pas encore de valeur : « Score : » plutôt que « Score : {} ».
            if let Some(template) = self.bindings.templates.get(id)
                && self.ui.value(*id) == UiValue::Text(template.clone())
            {
                let empty = UiValue::Text(template.replace("{}", ""));
                let _ = self.ui.set_value(*id, empty);
            }
            if let Some(m) = max.as_deref().and_then(resolve).and_then(|v| v.as_f64()) {
                self.ui.set_bar_max(*id, m);
            }
        }
        for (id, path) in &self.bindings.reds {
            if let Some(red) = resolve(path).and_then(|v| v.as_f64()) {
                self.ui.set_gauge_red(*id, red);
            }
        }
        let mut changed = false;
        for (id, condition) in &self.bindings.conditions {
            let shown = condition.holds(resolve(&condition.path).as_ref());
            changed |= self.ui.set_hidden(*id, !shown);
        }
        if changed {
            // Sans attendre l'image suivante : un panneau qui apparaît a déjà sa place.
            let size = self.ui.size();
            let _ = self.ui.layout(size.x, size.y);
        }
    }

    /// Chemins liés à l'ECS.
    #[must_use]
    pub fn binding_paths(&self) -> Vec<String> {
        self.bindings
            .entries
            .iter()
            .flat_map(|(_, p, m)| std::iter::once(p.clone()).chain(m.clone()))
            .chain(self.bindings.reds.iter().map(|(_, p)| p.clone()))
            .chain(self.bindings.conditions.iter().map(|(_, c)| c.path.clone()))
            .collect()
    }

    /// `true` si l'écran montre une carte.
    #[must_use]
    pub fn has_map(&self) -> bool {
        !self.bindings.maps.is_empty()
    }

    /// Demandes des cartes de l'écran.
    fn map_requests(&self) -> impl Iterator<Item = MapRequest<'_>> {
        self.bindings.maps.iter().filter_map(|(id, source)| {
            let UiValue::Number(range) = self.ui.value(*id) else {
                return None;
            };
            Some(MapRequest {
                source,
                range: range as f32,
                screen: &self.name,
            })
        })
    }

    /// Voir [`UiFlow::update_maps`].
    pub fn update_maps(&mut self, view: &mut dyn FnMut(&MapRequest<'_>) -> MapView) {
        for (id, source) in &self.bindings.maps {
            let UiValue::Number(range) = self.ui.value(*id) else {
                continue;
            };
            let new = view(&MapRequest {
                source,
                range: range as f32,
                screen: &self.name,
            });
            self.ui.set_map(*id, new);
        }
    }
}

/// État lisible par l'IA (MCP `ui_list`).
#[derive(Debug, Clone, Serialize)]
pub struct FlowSnapshot {
    /// Écrans connus.
    pub screens: Vec<String>,
    /// Pile ouverte (le dernier est au sommet).
    pub stack: Vec<String>,
    /// Widgets de l'écran au sommet.
    pub widgets: Vec<WidgetInfo>,
}

/// Pile d'écrans `.seui` chargés depuis un dossier. Ressource ECS non-`Send` (taffy) : le client
/// l'insère avec `insert_non_send` et le MCP la pilote directement.
pub struct UiFlow {
    dir: PathBuf,
    font: Font,
    theme: Theme,
    docs: BTreeMap<String, (ScreenDoc, Option<SystemTime>)>,
    layers: Vec<Layer>,
    values: BTreeMap<String, UiValue>,
    size: Vec2,
    errors: Vec<String>,
    pending: Vec<FlowEvent>,
    /// Nombre d'événements en attente, depuis le premier, que les scripts ont déjà reçus.
    told: usize,
    /// L'image en cours est celle d'un panneau posé dans le monde : il ne se ferme pas.
    in_panel: bool,
    /// Emplacement dont l'objet est « en main » (glisser-déposer à la manette : A prend, A pose).
    held: Option<String>,
    translations: BTreeMap<String, String>,
    right_to_left: bool,
    accessibility: AccessibilitySettings,
    theme_stamp: Option<SystemTime>,
    /// Écrans fermés qui finissent de disparaître.
    leaving: Vec<Layer>,
    /// [`UiFlow::advance`] est appelé : les écrans s'animent. Sinon (captures, tests, serveur),
    /// un écran ouvert est tout de suite posé.
    animated: bool,
    /// Augmente quand un écran, le thème, la langue ou l'accessibilité change.
    revision: u64,
}

fn mtime(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

impl UiFlow {
    /// Charge tous les `.seui` de `dir` (sous-dossiers compris). Les fichiers invalides sont
    /// signalés dans [`UiFlow::errors`] sans bloquer les autres.
    ///
    /// # Errors
    /// [`UiError::Screen`] si le dossier est illisible.
    pub fn new(dir: impl Into<PathBuf>, font: Font, theme: Theme) -> Result<Self, UiError> {
        let mut flow = Self {
            dir: dir.into(),
            font,
            theme,
            docs: BTreeMap::new(),
            layers: Vec::new(),
            values: BTreeMap::new(),
            size: Vec2::new(1280.0, 720.0),
            errors: Vec::new(),
            pending: Vec::new(),
            told: 0,
            in_panel: false,
            held: None,
            translations: BTreeMap::new(),
            right_to_left: false,
            accessibility: AccessibilitySettings::default(),
            theme_stamp: None,
            leaving: Vec::new(),
            animated: false,
            revision: 0,
        };
        flow.scan()?;
        Ok(flow)
    }

    fn files(&self) -> Result<Vec<PathBuf>, UiError> {
        let mut out = Vec::new();
        if !self.dir.exists() {
            // Jeu sans écrans à lui : ceux du moteur sont ajoutés avec `insert`.
            return Ok(out);
        }
        let mut stack = vec![self.dir.clone()];
        if !self.dir.exists() {
            // Jeu sans écrans à lui : seuls ceux du moteur existent.
            return Ok(out);
        }
        while let Some(d) = stack.pop() {
            let entries = std::fs::read_dir(&d).map_err(|e| UiError::Screen {
                path: d.display().to_string(),
                reason: format!("dossier d'écrans illisible : {e}"),
            })?;
            for e in entries.flatten() {
                let p = e.path();
                if p.is_dir() {
                    stack.push(p);
                } else if p.extension().is_some_and(|x| x == SEUI_EXTENSION) {
                    out.push(p);
                }
            }
        }
        out.sort();
        Ok(out)
    }

    /// Relit les fichiers modifiés ; renvoie les écrans rechargés (et reconstruit ceux affichés).
    ///
    /// # Errors
    /// [`UiError::Screen`] si le dossier est illisible.
    pub fn scan(&mut self) -> Result<Vec<String>, UiError> {
        let mut changed = Vec::new();
        self.errors.clear();
        self.scan_theme()?;
        for path in self.files()? {
            let stamp = mtime(&path);
            let known = self
                .docs
                .values()
                .any(|(d, t)| *t == stamp && self.path_of(&d.name) == path);
            if known {
                continue;
            }
            match ScreenDoc::load(&path) {
                Ok(doc) => {
                    let expected = self.name_of(&path);
                    if doc.name != expected {
                        self.errors.push(format!(
                            "{} : le nom « {} » ne correspond pas au fichier (attendu « {expected} »)",
                            path.display(),
                            doc.name
                        ));
                        continue;
                    }
                    changed.push(doc.name.clone());
                    self.docs.insert(doc.name.clone(), (doc, stamp));
                }
                Err(e) => self.errors.push(e.to_string()),
            }
        }
        self.revision += u64::from(!changed.is_empty());
        for name in &changed {
            self.rebuild(name)?;
        }
        Ok(changed)
    }

    /// Relit `theme.toml` s'il a changé. Un thème invalide est signalé et l'ancien reste.
    fn scan_theme(&mut self) -> Result<(), UiError> {
        let path = self.dir.join(THEME_FILE);
        let stamp = mtime(&path);
        if stamp == self.theme_stamp {
            return Ok(());
        }
        match ThemeFile::load_or_default(&path).and_then(|f| f.theme()) {
            Ok(theme) => {
                self.theme_stamp = stamp;
                self.set_theme(theme)
            }
            Err(e) => {
                self.errors.push(e.to_string());
                Ok(())
            }
        }
    }

    /// Thème des écrans.
    #[must_use]
    pub fn theme(&self) -> &Theme {
        &self.theme
    }

    /// Change le thème des écrans ; ceux qui sont ouverts sont reconstruits.
    ///
    /// # Errors
    /// Écran impossible à reconstruire.
    pub fn set_theme(&mut self, theme: Theme) -> Result<(), UiError> {
        if self.theme == theme {
            return Ok(());
        }
        self.theme = theme;
        self.rebuild_open()
    }

    /// Police des écrans.
    #[must_use]
    pub fn font(&self) -> &Font {
        &self.font
    }

    /// Change la police des écrans (écritures ajoutées après coup) ; ceux qui sont ouverts sont
    /// reconstruits.
    ///
    /// # Errors
    /// Écran impossible à reconstruire.
    pub fn set_font(&mut self, font: Font) -> Result<(), UiError> {
        self.font = font;
        self.rebuild_open()
    }

    /// Affichage de jeu (score, vie) à montrer d'office : l'écran `hud`, sinon le seul écran
    /// marqué `"hud": true`.
    #[must_use]
    pub fn main_hud(&self) -> Option<&str> {
        self.only("hud", |doc| doc.hud)
    }

    /// Menu à ouvrir avec Échap : l'écran `pause`, sinon le seul écran marqué `"pause": true`.
    #[must_use]
    pub fn main_menu(&self) -> Option<&str> {
        self.only("pause", |doc| doc.pause)
    }

    fn only(&self, name: &str, wanted: impl Fn(&ScreenDoc) -> bool) -> Option<&str> {
        if let Some((name, _)) = self.docs.get_key_value(name) {
            return Some(name);
        }
        let mut found = self.docs.iter().filter(|(_, (doc, _))| wanted(doc));
        match (found.next(), found.next()) {
            (Some((name, _)), None) => Some(name),
            _ => None,
        }
    }

    /// Réglages d'accessibilité du joueur, appliqués à tous les écrans : taille des textes,
    /// contraste élevé, mouvement réduit (pas de transition).
    ///
    /// # Errors
    /// Écran impossible à reconstruire.
    pub fn set_accessibility(&mut self, settings: &AccessibilitySettings) -> Result<(), UiError> {
        if self.accessibility == *settings {
            return Ok(());
        }
        self.accessibility = settings.clone();
        self.rebuild_open()
    }

    /// Réglages d'accessibilité des écrans.
    #[must_use]
    pub fn accessibility(&self) -> &AccessibilitySettings {
        &self.accessibility
    }

    /// Mémorise une valeur sans événement (réglage déjà appliqué par le jeu) : les écrans
    /// ouverts et les suivants la montrent.
    pub fn remember(&mut self, key: &str, value: UiValue) {
        for l in &mut self.layers {
            if let Some(id) = l.ui.find(key) {
                // Widget d'un autre genre sous ce nom : sa valeur reste.
                let _ = l.ui.set_value(id, value.clone());
            }
        }
        self.values.insert(key.to_owned(), value);
    }

    fn rebuild_open(&mut self) -> Result<(), UiError> {
        self.revision += 1;
        let mut open = self.stack();
        open.sort();
        open.dedup();
        for name in open {
            self.rebuild(&name)?;
        }
        Ok(())
    }

    fn name_of(&self, path: &Path) -> String {
        let rel = path.strip_prefix(&self.dir).unwrap_or(path);
        let s = rel
            .with_extension("")
            .to_string_lossy()
            .replace(['/', '\\'], ".");
        s.trim_start_matches('.').to_owned()
    }

    /// Chemin du fichier d'un écran (`options.audio` → `<dossier>/options.audio.seui`, ou le
    /// sous-dossier s'il existe déjà).
    #[must_use]
    pub fn path_of(&self, name: &str) -> PathBuf {
        let flat = self.dir.join(format!("{name}.{SEUI_EXTENSION}"));
        if flat.exists() {
            return flat;
        }
        let nested = self
            .dir
            .join(format!("{}.{SEUI_EXTENSION}", name.replace('.', "/")));
        if nested.exists() { nested } else { flat }
    }

    /// Dossier des écrans.
    #[must_use]
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Fichiers invalides lors du dernier chargement.
    #[must_use]
    pub fn errors(&self) -> &[String] {
        &self.errors
    }

    /// Noms des écrans connus.
    #[must_use]
    pub fn screens(&self) -> Vec<String> {
        self.docs.keys().cloned().collect()
    }

    /// Document d'un écran.
    ///
    /// # Errors
    /// [`UiError::UnknownScreen`].
    pub fn doc(&self, name: &str) -> Result<&ScreenDoc, UiError> {
        self.docs
            .get(name)
            .map(|(d, _)| d)
            .ok_or_else(|| self.unknown(name))
    }

    /// Ajoute ou remplace un écran en mémoire (éditeur d'UI, tests). Reconstruit s'il est affiché.
    ///
    /// # Errors
    /// [`UiError::Screen`] si l'écran est invalide.
    pub fn insert(&mut self, doc: ScreenDoc) -> Result<(), UiError> {
        doc.validate(&doc.name)?;
        let name = doc.name.clone();
        self.docs.insert(name.clone(), (doc, None));
        self.revision += 1;
        self.rebuild(&name)
    }

    fn unknown(&self, name: &str) -> UiError {
        UiError::UnknownScreen {
            name: name.to_owned(),
            existing: if self.docs.is_empty() {
                "aucun".to_owned()
            } else {
                self.screens().join(", ")
            },
        }
    }

    /// Construit un écran hors de la pile, à la taille `size` : panneau placé dans la 3D.
    ///
    /// # Errors
    /// [`UiError::UnknownScreen`] ou écran invalide.
    pub fn build_panel(&self, name: &str, size: Vec2) -> Result<Layer, UiError> {
        let mut layer = self.build(name)?;
        layer.ui.layout(size.x, size.y)?;
        Ok(layer)
    }

    /// Numéro de l'apparence des écrans : un panneau construit avant un changement de fichier,
    /// de thème, de langue ou d'accessibilité est à refaire.
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Une image d'un panneau hors de la pile : mêmes entrées, actions et valeurs que les
    /// écrans. `replace:<écran>` change le contenu du panneau, `open:<écran>` ouvre l'écran
    /// devant le joueur.
    ///
    /// # Errors
    /// Mise en page ou ouverture d'écran.
    pub fn panel_frame(
        &mut self,
        panel: Layer,
        input: &UiInput,
        size: Vec2,
    ) -> (Layer, Result<Vec<FlowEvent>, UiError>) {
        // Le panneau prend la place de la pile le temps de l'image. Il est aussi gardé au fond :
        // `reset` et `replace` ne laissent jamais la pile vide.
        let before = (self.size, self.animated);
        let layers = std::mem::replace(&mut self.layers, vec![panel]);
        let leaving = std::mem::take(&mut self.leaving);
        let pending = std::mem::take(&mut self.pending);
        let told = std::mem::take(&mut self.told);
        let held = self.held.take();
        self.animated = false;
        self.in_panel = true;
        let result = self.frame(input, size);
        self.in_panel = false;
        (self.size, self.animated) = before;
        self.leaving = leaving;
        self.held = held;
        let queued = std::mem::replace(&mut self.pending, pending);
        self.pending.extend(queued);
        self.told = told;
        let mut shown = std::mem::replace(&mut self.layers, layers);
        let panel = shown.remove(0);
        for layer in shown {
            self.enter(layer);
        }
        (panel, result)
    }

    fn build(&self, name: &str) -> Result<Layer, UiError> {
        let doc = self.doc(name)?;
        let mut ui = Ui::new(self.font.clone());
        ui.set_theme(self.theme.clone());
        self.accessibility.apply_to_ui(&mut ui);
        let values = &self.values;
        let bindings = build_screen(&mut ui, doc, &|k| values.get(k).cloned(), &|k| {
            self.translations.get(k).cloned()
        })?;
        ui.set_right_to_left(self.right_to_left);
        ui.layout(self.size.x, self.size.y)?;
        Ok(Layer {
            name: name.to_owned(),
            ui,
            bindings,
            overlay: doc.overlay,
            hud: doc.hud,
            pause: doc.pause,
            back: doc
                .back
                .clone()
                .unwrap_or_else(|| if doc.hud { "none" } else { "back" }.to_owned()),
            transition: doc.transition.unwrap_or_default(),
            progress: 1.0,
        })
    }

    fn rebuild(&mut self, name: &str) -> Result<(), UiError> {
        for i in 0..self.layers.len() {
            if self.layers[i].name == name {
                let focus = self.layers[i]
                    .ui
                    .focus()
                    .and_then(|f| self.layers[i].ui.key_of(f).map(str::to_owned));
                let mut layer = self.build(name)?;
                if let Some(id) = focus.and_then(|k| layer.ui.find(&k)) {
                    layer.ui.set_focus(Some(id));
                }
                layer.progress = self.layers[i].progress;
                layer.ui.set_effect(self.layers[i].ui.effect());
                self.layers[i] = layer;
            }
        }
        Ok(())
    }

    /// Donne la langue des écrans : textes par clé (`@menu.play` dans un `.seui`) et sens de
    /// lecture (arabe, hébreu : interface en miroir). Les écrans ouverts sont reconstruits.
    ///
    /// # Errors
    /// Écran impossible à reconstruire.
    pub fn set_language(
        &mut self,
        translations: BTreeMap<String, String>,
        right_to_left: bool,
    ) -> Result<(), UiError> {
        if self.translations == translations && self.right_to_left == right_to_left {
            return Ok(());
        }
        self.translations = translations;
        self.right_to_left = right_to_left;
        self.rebuild_open()
    }

    /// Modifie le champ de texte qui a le focus (clavier, IME, IA) et mémorise sa valeur.
    /// Faux si aucun champ n'a le focus.
    pub fn edit_text(&mut self, edit: &TextEdit) -> bool {
        let Some(ui) = self.top_mut() else {
            return false;
        };
        let Some(id) = ui.focused_input().map(|(id, _)| id) else {
            return false;
        };
        let changed = ui.editor_mut(id).is_some_and(|e| e.apply(edit));
        if changed && let Some(key) = ui.key_of(id).map(str::to_owned) {
            let value = ui.value(id);
            self.values.insert(key.clone(), value.clone());
            self.pending.push(FlowEvent::Changed { key, value });
        }
        true
    }

    /// Un écran d'options livré avec le moteur s'ouvre même si le projet ne l'a pas importé.
    fn add_builtin(&mut self, name: &str) -> Result<(), UiError> {
        if !self.docs.contains_key(name)
            && let Some(doc) = crate::templates::builtin(name)
        {
            self.insert(doc?)?;
        }
        Ok(())
    }

    /// Empile un écran.
    ///
    /// # Errors
    /// [`UiError::UnknownScreen`].
    pub fn open(&mut self, name: &str) -> Result<(), UiError> {
        self.held = None;
        self.add_builtin(name)?;
        let layer = self.build(name)?;
        self.enter(layer);
        Ok(())
    }

    /// Met un écran au sommet ; il apparaît selon sa transition si l'interface est animée.
    fn enter(&mut self, mut layer: Layer) {
        if self.animated {
            layer.progress = 0.0;
        }
        self.layers.push(layer);
        self.apply_effects();
    }

    /// Fait disparaître un écran retiré de la pile.
    fn leave(&mut self, layer: Option<Layer>) {
        if let Some(layer) = layer.filter(|_| self.animated) {
            self.leaving.push(layer);
        }
        self.apply_effects();
    }

    fn apply_effects(&mut self) {
        let still = self.accessibility.reduced_motion;
        for l in self.layers.iter_mut().chain(&mut self.leaving) {
            if still {
                l.progress = 1.0;
            }
            l.ui.set_effect(l.transition.effect(l.progress));
        }
    }

    /// Fait avancer transitions et barres de `dt` secondes. À appeler une fois par image dans
    /// une fenêtre ; sans cet appel, tout s'affiche immédiatement dans son état final.
    pub fn advance(&mut self, dt: f32) {
        self.animated = true;
        let still = self.accessibility.reduced_motion;
        for l in &mut self.layers {
            l.progress = (l.progress + l.transition.step(dt)).min(1.0);
            l.ui.animate(if still { f32::INFINITY } else { dt });
        }
        for l in &mut self.leaving {
            l.progress -= l.transition.step(dt);
        }
        self.leaving.retain(|l| !still && l.progress > 0.0);
        self.apply_effects();
    }

    /// Met les barres à leur valeur sans attendre la fin de leur glissement.
    pub fn settle_bars(&mut self) {
        for l in &mut self.layers {
            l.ui.animate(f32::INFINITY);
        }
    }

    /// `true` tant qu'un écran apparaît ou disparaît.
    #[must_use]
    pub fn in_transition(&self) -> bool {
        !self.leaving.is_empty() || self.layers.iter().any(|l| l.progress < 1.0)
    }

    /// Remplace l'écran au sommet.
    ///
    /// # Errors
    /// [`UiError::UnknownScreen`].
    pub fn replace(&mut self, name: &str) -> Result<(), UiError> {
        self.held = None;
        self.add_builtin(name)?;
        let layer = self.build(name)?;
        let old = self.layers.pop();
        self.leave(old);
        self.enter(layer);
        Ok(())
    }

    /// Vide la pile puis ouvre un écran.
    ///
    /// # Errors
    /// [`UiError::UnknownScreen`].
    pub fn reset(&mut self, name: &str) -> Result<(), UiError> {
        self.held = None;
        self.add_builtin(name)?;
        let layer = self.build(name)?;
        let old = self.layers.pop();
        self.layers.clear();
        self.leave(old);
        self.enter(layer);
        Ok(())
    }

    /// Ferme l'écran au sommet ; renvoie `false` s'il ne reste qu'un écran (rien n'est fermé).
    pub fn back(&mut self) -> bool {
        self.held = None;
        if self.layers.len() > 1 {
            let old = self.layers.pop();
            self.leave(old);
            true
        } else {
            false
        }
    }

    /// Ferme l'écran au sommet, même s'il est seul : le jeu reprend la main. `false` s'il n'y en
    /// avait pas.
    pub fn close_top(&mut self) -> bool {
        self.held = None;
        let old = self.layers.pop();
        let closed = old.is_some();
        self.leave(old);
        closed
    }

    /// Ferme tous les menus ; les affichages de jeu (score, vie) restent.
    pub fn close_menus(&mut self) {
        self.held = None;
        self.layers
            .retain(|l| !l.pause && (l.hud || l.ui.focusables().is_empty()));
    }

    /// Un menu est ouvert : il prend le clavier, la manette et le doigt. Un simple affichage
    /// (textes seuls, ou écran `hud`) les laisse au jeu.
    #[must_use]
    pub fn takes_input(&self) -> bool {
        self.layers
            .last()
            .is_some_and(|l| !l.hud && !l.ui.focusables().is_empty())
    }

    /// Un écran ouvert arrête le jeu solo (`"pause": true`).
    #[must_use]
    pub fn pauses_game(&self) -> bool {
        self.layers.iter().any(|l| l.pause)
    }

    /// Ferme l'écran `name` où qu'il soit dans la pile, même s'il est seul. `false` s'il n'était
    /// pas ouvert.
    pub fn close(&mut self, name: &str) -> bool {
        let before = self.layers.len();
        self.layers.retain(|l| l.name != name);
        self.held = None;
        self.layers.len() != before
    }

    /// Pile ouverte.
    #[must_use]
    pub fn stack(&self) -> Vec<String> {
        self.layers.iter().map(|l| l.name.clone()).collect()
    }

    /// Écran au sommet.
    #[must_use]
    pub fn current(&self) -> Option<&str> {
        self.layers.last().map(|l| l.name.as_str())
    }

    /// Arbre de l'écran au sommet.
    #[must_use]
    pub fn top(&self) -> Option<&Ui> {
        self.layers.last().map(|l| &l.ui)
    }

    /// Arbre de l'écran au sommet (mutable).
    pub fn top_mut(&mut self) -> Option<&mut Ui> {
        self.layers.last_mut().map(|l| &mut l.ui)
    }

    /// Couches à dessiner, de bas en haut : depuis le dernier écran plein jusqu'au sommet, avec
    /// les écrans qui finissent de disparaître.
    #[must_use]
    pub fn visible(&self) -> Vec<&Ui> {
        // Un écran plein qui apparaît laisse voir celui qu'il recouvre jusqu'à la fin.
        let start = self
            .layers
            .iter()
            .rposition(|l| !l.overlay && l.progress >= 1.0)
            .unwrap_or(0);
        self.layers[start..]
            .iter()
            .chain(&self.leaving)
            .map(|l| &l.ui)
            .collect()
    }

    /// Remplit les cartes des écrans ouverts : `view` reçoit la source, la portée en mètres
    /// (0 : monde entier), l'écran et l'identifiant de la carte.
    pub fn update_maps(&mut self, view: &mut dyn FnMut(&MapRequest<'_>) -> MapView) {
        for layer in &mut self.layers {
            layer.update_maps(view);
        }
    }

    /// Cartes des écrans ouverts, dans l'ordre où [`UiFlow::update_maps`] les demande.
    #[must_use]
    pub fn map_requests(&self) -> Vec<MapRequest<'_>> {
        self.layers.iter().flat_map(Layer::map_requests).collect()
    }

    /// Ce que montrent les cartes des écrans ouverts, avec leur identifiant.
    #[must_use]
    pub fn map_views(&self) -> Vec<(String, &MapView)> {
        self.layers
            .iter()
            .flat_map(|l| {
                l.bindings.maps.iter().filter_map(|(id, _)| {
                    let key = l.ui.key_of(*id).unwrap_or(&l.name).to_owned();
                    Some((key, l.ui.map_view(*id)?))
                })
            })
            .collect()
    }

    /// Valeur d'un widget d'un écran ouvert (n'importe où dans la pile), sinon la valeur
    /// mémorisée.
    #[must_use]
    pub fn setting(&self, key: &str) -> Option<UiValue> {
        self.layers
            .iter()
            .rev()
            .find_map(|l| Some(l.ui.value(l.ui.find(key)?)))
            .or_else(|| self.values.get(key).cloned())
    }

    /// `true` si un écran ouvert montre une carte.
    #[must_use]
    pub fn has_map(&self) -> bool {
        self.layers.iter().any(Layer::has_map)
    }

    /// Valeur mémorisée d'un widget (persiste entre les ouvertures d'écran).
    #[must_use]
    pub fn stored(&self, key: &str) -> Option<&UiValue> {
        self.values.get(key)
    }

    /// Toutes les valeurs mémorisées (à sauvegarder dans les réglages du jeu).
    #[must_use]
    pub fn values(&self) -> &BTreeMap<String, UiValue> {
        &self.values
    }

    /// Remplace les valeurs mémorisées (chargement des réglages) et reconstruit l'affichage.
    ///
    /// # Errors
    /// Erreur de reconstruction.
    pub fn set_values(&mut self, values: BTreeMap<String, UiValue>) -> Result<(), UiError> {
        self.values = values;
        for name in self.stack() {
            self.rebuild(&name)?;
        }
        Ok(())
    }

    /// Lit la valeur d'un widget de l'écran au sommet, ou la valeur mémorisée.
    ///
    /// # Errors
    /// [`UiError::UnknownKey`] avec la liste des widgets de l'écran.
    pub fn value(&self, key: &str) -> Result<UiValue, UiError> {
        match self.top() {
            Some(ui) => match ui.find(key) {
                Some(id) => Ok(ui.value(id)),
                None => self.values.get(key).cloned().ok_or_else(|| {
                    ui.require(key).err().unwrap_or(UiError::UnknownKey {
                        key: key.to_owned(),
                        existing: "aucun".into(),
                    })
                }),
            },
            None => self.values.get(key).cloned().ok_or(UiError::UnknownKey {
                key: key.to_owned(),
                existing: "aucun écran ouvert".into(),
            }),
        }
    }

    /// Change la valeur d'un widget de l'écran au sommet et la mémorise.
    ///
    /// # Errors
    /// [`UiError::UnknownKey`], [`UiError::BadValue`].
    pub fn set_value(&mut self, key: &str, value: UiValue) -> Result<FlowEvent, UiError> {
        let ui = self.top_mut().ok_or(UiError::UnknownKey {
            key: key.to_owned(),
            existing: "aucun écran ouvert".into(),
        })?;
        let id = ui.require(key)?;
        ui.set_value(id, value)?;
        let v = ui.value(id);
        self.values.insert(key.to_owned(), v.clone());
        let event = FlowEvent::Changed {
            key: key.to_owned(),
            value: v.clone(),
        };
        self.pending.push(event.clone());
        let preset = self.apply_preset(key, &v);
        self.pending.extend(preset);
        Ok(event)
    }

    /// Donne une valeur sans événement : le changement ne vient pas du joueur. Le widget peut
    /// être sur n'importe quel écran ouvert (un HUD sous un menu), ou sur un écran encore fermé,
    /// qui la montrera en s'ouvrant.
    ///
    /// # Errors
    /// [`UiError::UnknownKey`], [`UiError::UnknownWidget`], [`UiError::BadValue`].
    pub fn set_value_quietly(&mut self, key: &str, value: UiValue) -> Result<(), UiError> {
        let on_top = self.top().is_some_and(|ui| ui.find(key).is_some());
        let below = !on_top && self.layers.iter().any(|l| l.ui.find(key).is_some());
        if below {
            self.remember(key, value);
            return Ok(());
        }
        if !on_top && self.docs.values().any(|(doc, _)| doc.node(key).is_some()) {
            self.values.insert(key.to_owned(), value);
            return Ok(());
        }
        let waiting = self.pending.len();
        let done = self.set_value(key, value);
        self.pending.truncate(waiting);
        done.map(|_| ())
    }

    /// Active un bouton de l'écran au sommet comme un clic (et exécute son action).
    ///
    /// # Errors
    /// [`UiError::UnknownKey`] ; erreur d'ouverture d'écran.
    pub fn click(&mut self, key: &str) -> Result<Vec<FlowEvent>, UiError> {
        let ui = self.top_mut().ok_or(UiError::UnknownKey {
            key: key.to_owned(),
            existing: "aucun écran ouvert".into(),
        })?;
        let id = ui.require(key)?;
        ui.set_focus(Some(id));
        let events = if let Some(action) = ui.action_of(id).map(str::to_owned) {
            self.run_action(&action, Some(key.to_owned()))?
        } else if matches!(ui.value(id), UiValue::Item { .. }) {
            self.slot_activate(key)
        } else if ui.adjust(id, 1) {
            // Interrupteur / choix : un clic change la valeur.
            let v = ui.value(id);
            self.values.insert(key.to_owned(), v.clone());
            let mut events = vec![FlowEvent::Changed {
                key: key.to_owned(),
                value: v.clone(),
            }];
            events.extend(self.apply_preset(key, &v));
            events
        } else {
            Vec::new()
        };
        self.pending.extend(events.iter().cloned());
        Ok(events)
    }

    /// Taille virtuelle de la dernière image.
    #[must_use]
    pub fn size(&self) -> Vec2 {
        self.size
    }

    /// Événements en attente que les scripts n'ont pas encore reçus. Ils restent en attente
    /// pour l'affichage.
    pub fn take_untold(&mut self) -> Vec<FlowEvent> {
        let new = self.pending.get(self.told..).unwrap_or_default().to_vec();
        self.told = self.pending.len();
        new
    }

    /// Retire les événements en attente choisis par `mine` ; les autres attendent encore.
    pub fn take_events_if(&mut self, mine: impl Fn(&FlowEvent) -> bool) -> Vec<FlowEvent> {
        let told = std::mem::take(&mut self.told);
        let mut taken = Vec::new();
        for (i, event) in std::mem::take(&mut self.pending).into_iter().enumerate() {
            if mine(&event) {
                taken.push(event);
            } else {
                self.told += usize::from(i < told);
                self.pending.push(event);
            }
        }
        taken
    }

    /// Nombre d'événements en attente.
    #[must_use]
    pub fn waiting(&self) -> usize {
        self.pending.len()
    }

    /// Remet des événements en attente : le jeu les recevra à sa prochaine [`UiFlow::frame`].
    pub fn push_events(&mut self, events: impl IntoIterator<Item = FlowEvent>) {
        self.pending.extend(events);
    }

    /// Événements en attente (venus du MCP) ; [`UiFlow::frame`] les rend aussi.
    pub fn take_events(&mut self) -> Vec<FlowEvent> {
        self.told = 0;
        std::mem::take(&mut self.pending)
    }

    fn drop_held(&mut self) {
        if let Some(from) = self.held.take()
            && let Some(ui) = self.top_mut()
            && let Some(id) = ui.find(&from)
        {
            ui.set_slot_selected(id, false);
        }
    }

    /// Glisser-déposer à la manette ou à la souris : un premier A / clic prend l'objet d'un
    /// emplacement, le second le pose (échange avec l'objet de la cible). Même emplacement : annule.
    pub fn slot_activate(&mut self, key: &str) -> Vec<FlowEvent> {
        let Some(from) = self.held.clone() else {
            let Some(ui) = self.top_mut() else {
                return Vec::new();
            };
            let Some(id) = ui.find(key) else {
                return Vec::new();
            };
            if matches!(ui.value(id), UiValue::Item { ref item, .. } if item.is_empty()) {
                return Vec::new(); // emplacement vide : rien à prendre
            }
            ui.set_slot_selected(id, true);
            self.held = Some(key.to_owned());
            return vec![FlowEvent::Picked {
                from: key.to_owned(),
            }];
        };
        self.drop_held();
        if from == key {
            return Vec::new();
        }
        let Some(ui) = self.top_mut() else {
            return Vec::new();
        };
        let (Some(a), Some(b)) = (ui.find(&from), ui.find(key)) else {
            return Vec::new();
        };
        let (va, vb) = (ui.value(a), ui.value(b));
        if ui.set_value(a, vb.clone()).is_err() || ui.set_value(b, va.clone()).is_err() {
            return Vec::new();
        }
        self.values.insert(from.clone(), vb.clone());
        self.values.insert(key.to_owned(), va.clone());
        vec![
            FlowEvent::Moved {
                from: from.clone(),
                to: key.to_owned(),
            },
            FlowEvent::Changed {
                key: from,
                value: vb,
            },
            FlowEvent::Changed {
                key: key.to_owned(),
                value: va,
            },
        ]
    }

    /// Emplacement dont l'objet est en main.
    #[must_use]
    pub fn held(&self) -> Option<&str> {
        self.held.as_deref()
    }

    /// Exécute une action (`back`, `open:…`, `replace:…`, `reset:…`, ou action du jeu).
    ///
    /// # Errors
    /// Écran inconnu.
    pub fn run_action(
        &mut self,
        action: &str,
        widget: Option<String>,
    ) -> Result<Vec<FlowEvent>, UiError> {
        let screen = self.current().unwrap_or_default().to_owned();
        let before = self.current().map(str::to_owned);
        if action == "none" {
            return Ok(Vec::new());
        }
        if action == "back" {
            if !self.back() {
                // Écran seul : un bouton « Reprendre » le ferme ; Échap ferme un menu posé sur le
                // jeu, mais pas un menu principal, qui laisserait un écran vide.
                let over_game = self.takes_input() && self.layers.last().is_some_and(|l| l.overlay);
                if !self.in_panel && (widget.is_some() || over_game) {
                    self.close_top();
                }
                return Ok(vec![FlowEvent::Action {
                    action: "back".into(),
                    screen,
                    widget,
                }]);
            }
        } else if let Some(name) = action.strip_prefix("open:") {
            self.open(name)?;
        } else if let Some(name) = action.strip_prefix("replace:") {
            self.replace(name)?;
        } else if let Some(name) = action.strip_prefix("reset:") {
            self.reset(name)?;
        } else {
            return Ok(vec![FlowEvent::Action {
                action: action.to_owned(),
                screen,
                widget,
            }]);
        }
        let mut out = Vec::new();
        if self.current().map(str::to_owned) != before
            && let Some(c) = self.current()
        {
            out.push(FlowEvent::Opened {
                screen: c.to_owned(),
            });
        }
        Ok(out)
    }

    /// Préréglage : si un écran ouvert déclare `presets[key][valeur]`, règle d'un coup les widgets
    /// listés (valeurs mémorisées + widgets de l'écran au sommet) et renvoie leurs changements.
    pub fn apply_preset(&mut self, key: &str, value: &UiValue) -> Vec<FlowEvent> {
        let UiValue::Text(label) = value else {
            return Vec::new();
        };
        let set = self.layers.iter().rev().find_map(|l| {
            self.docs
                .get(&l.name)
                .and_then(|(doc, _)| doc.presets.get(key))
                .and_then(|p| p.get(label))
                .cloned()
        });
        let Some(set) = set else {
            return Vec::new();
        };
        let mut events = Vec::new();
        for (k, v) in set {
            let mut stored = v.clone();
            if let Some(ui) = self.top_mut()
                && let Some(id) = ui.find(&k)
                && ui.set_value(id, v).is_ok()
            {
                stored = ui.value(id);
            }
            self.values.insert(k.clone(), stored.clone());
            events.push(FlowEvent::Changed {
                key: k,
                value: stored,
            });
        }
        events
    }

    /// Une image : mise en page à la taille virtuelle, entrées sur l'écran au sommet, actions.
    ///
    /// # Errors
    /// Mise en page ou ouverture d'écran.
    pub fn frame(&mut self, input: &UiInput, size: Vec2) -> Result<Vec<FlowEvent>, UiError> {
        self.size = size;
        for l in &mut self.layers {
            l.ui.layout(size.x, size.y)?;
        }
        for l in &mut self.leaving {
            l.ui.layout(size.x, size.y)?;
        }
        let mut events = self.take_events();
        let Some(layer) = self.layers.last_mut() else {
            return Ok(events);
        };
        let kept;
        let input = if layer.hud {
            kept = UiInput {
                back: input.back,
                pointer: input.pointer,
                click: input.click,
                ..UiInput::default()
            };
            &kept
        } else {
            input
        };
        let response = layer.ui.handle_input(input);
        if layer.hud && input.pointer.is_none() {
            layer.ui.set_focus(None);
        }
        if response.focus_changed {
            events.push(FlowEvent::Focus);
        }
        if let Some((id, at)) = response.map_click {
            events.push(FlowEvent::MapClicked {
                key: layer.ui.key_of(id).unwrap_or_default().to_owned(),
                position: at.to_array(),
            });
        }
        if let Some(id) = response.changed
            && let Some(key) = layer.ui.key_of(id).map(str::to_owned)
        {
            let v = layer.ui.value(id);
            self.values.insert(key.clone(), v.clone());
            events.push(FlowEvent::Changed {
                key: key.clone(),
                value: v.clone(),
            });
            events.extend(self.apply_preset(&key, &v));
        }
        let layer = self
            .layers
            .last_mut()
            .ok_or(UiError::Layout("pile vide".into()))?;
        let slot_key = response
            .activated
            .filter(|id| matches!(layer.ui.value(*id), UiValue::Item { .. }))
            .and_then(|id| layer.ui.key_of(id).map(str::to_owned));
        if let Some(id) = response.activated
            && let Some(action) = layer.ui.action_of(id).map(str::to_owned)
        {
            let key = layer.ui.key_of(id).map(str::to_owned);
            events.extend(self.run_action(&action, key)?);
        } else if let Some(key) = slot_key {
            events.extend(self.slot_activate(&key));
        } else if response.back && self.held.is_some() {
            // Retour avec un objet en main : on le repose.
            self.drop_held();
        } else if response.back {
            let back = layer.back.clone();
            events.extend(self.run_action(&back, None)?);
        }
        Ok(events)
    }

    /// Met à jour les widgets liés à l'ECS (`bind`, `bind_max`) de toutes les couches.
    /// `resolve` renvoie la valeur d'un chemin `Entité.Composant.champ`.
    pub fn apply_bindings(&mut self, resolve: &dyn Fn(&str) -> Option<serde_json::Value>) {
        for layer in &mut self.layers {
            layer.apply_bindings(resolve);
        }
    }

    /// Liaisons ECS de l'écran au sommet (chemins).
    #[must_use]
    pub fn binding_paths(&self) -> Vec<String> {
        self.layers.iter().flat_map(Layer::binding_paths).collect()
    }

    /// État pour l'IA.
    #[must_use]
    pub fn snapshot(&self) -> FlowSnapshot {
        FlowSnapshot {
            screens: self.screens(),
            stack: self.stack(),
            widgets: self.top().map(Ui::widgets_info).unwrap_or_default(),
        }
    }
}
