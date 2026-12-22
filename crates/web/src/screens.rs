//! Écrans du jeu dans la page : menus, affichage de jeu, options. Mêmes fichiers `.seui`, même
//! moteur d'interface (`se_ui`) que sur PC.
//!
//! La page n'exécute pas de script : l'affichage de jeu ([`UiFlow::main_hud`]) s'ouvre seul,
//! Échap ouvre le menu de pause ([`UiFlow::main_menu`]), et un script du serveur commande le
//! reste ([`se_ui::orders`]). Indépendant du navigateur : fichiers, touches et souris sont donnés
//! par la page, ou par un test.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

use glam::Vec2;
use se_ui::{
    AccessibilitySettings, DEFAULT_FONT, DEFAULT_VIRTUAL_HEIGHT, EditKey, FALLBACK_FONTS,
    FlowEvent, Font, SCREEN_LIST_FILE, ScreenDoc, ScreenList, TextEdit, Theme, ThemeFile, UiFlow,
    UiInput, UiValue, orders,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Début des identifiants des réglages du joueur.
const OPTIONS: &str = "options.";
/// Ordres du serveur gardés en attendant les écrans.
const MAX_ORDERS: usize = 64;

/// Réglages du joueur, gardés par le navigateur d'une partie à l'autre.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Saved {
    accessibility: Option<AccessibilitySettings>,
    values: BTreeMap<String, UiValue>,
}

/// Écrans de la partie.
#[derive(Default)]
pub struct Screens {
    flow: Option<UiFlow>,
    /// Fichiers à demander.
    wanted: Vec<String>,
    /// Fichiers demandés, pas encore reçus.
    awaited: BTreeSet<String>,
    docs: Vec<ScreenDoc>,
    font: Option<Font>,
    /// Polices de secours déjà demandées.
    fallbacks: bool,
    theme: Option<Theme>,
    /// Accessibilité : choix du joueur, sinon du projet.
    access: AccessibilitySettings,
    saved: Saved,
    /// `saved` a changé depuis [`Self::take_saved`].
    dirty: bool,
    orders: VecDeque<Value>,
    input: UiInput,
    /// Dernière valeur donnée à chaque liaison.
    bound: HashMap<String, Value>,
    hud_shown: bool,
    /// Erreurs à montrer dans la console, chacune une fois.
    errors: Vec<String>,
}

impl Screens {
    /// `saved` : réglages rendus par [`Self::take_saved`] lors d'une partie précédente.
    #[must_use]
    pub fn new(saved: Option<&str>) -> Self {
        let mut screens = Self {
            saved: saved
                .and_then(|text| serde_json::from_str(text).ok())
                .unwrap_or_default(),
            ..Self::default()
        };
        if let Some(access) = &screens.saved.accessibility {
            screens.access = access.clone();
        }
        screens.want(SCREEN_LIST_FILE);
        screens
    }

    fn want(&mut self, path: &str) {
        if self.awaited.insert(path.to_owned()) {
            self.wanted.push(path.to_owned());
        }
    }

    /// Fichiers à télécharger, relatifs aux assets ; répondre par [`Self::give`].
    pub fn wanted(&mut self) -> Vec<String> {
        std::mem::take(&mut self.wanted)
    }

    /// Donne un fichier demandé. `false` : il n'est pas pour les écrans.
    pub fn give(&mut self, path: &str, content: &Result<Vec<u8>, String>) -> bool {
        if !self.awaited.remove(path) {
            return false;
        }
        match content {
            Ok(bytes) => {
                if let Err(e) = self.read(path, bytes) {
                    self.errors.push(e);
                }
            }
            // Jeu sans écran : rien à signaler.
            Err(_) if path == SCREEN_LIST_FILE => {}
            Err(e) => self.errors.push(format!("interface : {e}")),
        }
        if self.awaited.is_empty()
            && let Err(e) = self.build()
        {
            self.errors.push(e);
        }
        true
    }

    fn read(&mut self, path: &str, bytes: &[u8]) -> Result<(), String> {
        if path.ends_with(".ttf") {
            let font = Font::from_bytes(bytes.to_vec(), path).map_err(|e| e.to_string())?;
            self.font = Some(match self.font.take() {
                // La police principale passe devant celles de secours, quel que soit l'ordre
                // d'arrivée.
                Some(known) if path == DEFAULT_FONT => font.with_fallback(&known),
                Some(known) => known.with_fallback(&font),
                None => font,
            });
            if let (Some(flow), Some(font)) = (&mut self.flow, &self.font) {
                flow.set_font(font.clone()).map_err(|e| e.to_string())?;
            }
            return Ok(());
        }
        let text = std::str::from_utf8(bytes).map_err(|e| format!("{path} : {e}"))?;
        if path == SCREEN_LIST_FILE {
            let list: ScreenList =
                serde_json::from_str(text).map_err(|e| format!("{path} : {e}"))?;
            if !list.is_empty() {
                self.want(DEFAULT_FONT);
                list.files().for_each(|file| self.want(file));
            }
        } else if path.ends_with(se_ui::SEUI_EXTENSION) {
            self.docs
                .push(ScreenDoc::parse(text, path).map_err(|e| e.to_string())?);
        } else if path.ends_with(se_ui::THEME_FILE) {
            let theme = ThemeFile::from_toml(text).and_then(|t| t.theme());
            self.theme = Some(theme.map_err(|e| e.to_string())?);
        } else {
            let settings = AccessibilitySettings::from_toml(text).map_err(|e| e.to_string())?;
            if self.saved.accessibility.is_none() {
                self.access = settings;
            }
        }
        Ok(())
    }

    /// Tous les fichiers sont là : prépare les écrans.
    fn build(&mut self) -> Result<(), String> {
        let (None, Some(font)) = (&self.flow, &self.font) else {
            return Ok(());
        };
        let theme = self.theme.take().unwrap_or_else(Theme::forge_doux);
        let mut flow = UiFlow::new("ui", font.clone(), theme).map_err(|e| e.to_string())?;
        for doc in self.docs.drain(..) {
            let text = serde_json::to_string(&doc).unwrap_or_default();
            if !font.missing_glyphs(&text).is_empty() {
                self.fallbacks = true;
            }
            if let Err(e) = flow.insert(doc) {
                self.errors.push(e.to_string());
            }
        }
        flow.set_values(self.saved.values.clone())
            .map_err(|e| e.to_string())?;
        self.access.show_in(&mut flow).map_err(|e| e.to_string())?;
        self.flow = Some(flow);
        if self.fallbacks {
            FALLBACK_FONTS.iter().for_each(|file| self.want(file));
        }
        Ok(())
    }

    /// Ordre d'un script du serveur, exécuté dès que les écrans sont prêts.
    pub fn order(&mut self, order: Value) {
        // Les options livrées avec le moteur s'ouvrent même si le jeu n'a pas d'écran.
        if self.flow.is_none() && self.awaited.is_empty() {
            self.want(DEFAULT_FONT);
        }
        if self.orders.len() < MAX_ORDERS {
            self.orders.push_back(order);
        }
    }

    /// Un menu est ouvert : les touches sont pour lui.
    #[must_use]
    pub fn takes_input(&self) -> bool {
        self.flow.as_ref().is_some_and(UiFlow::takes_input)
    }

    /// Touche pressée. `code` : place sur le clavier (`KeyW`) ; `key` : ce qu'elle écrit.
    /// `true` : elle n'est pas pour le jeu.
    pub fn key(&mut self, code: &str, key: &str) -> bool {
        let Some(flow) = &mut self.flow else {
            return false;
        };
        let typing = flow.top().is_some_and(|ui| ui.focused_input().is_some());
        if typing {
            let edit = match key {
                "ArrowLeft" => Some(EditKey::Left),
                "ArrowRight" => Some(EditKey::Right),
                "Home" => Some(EditKey::Home),
                "End" => Some(EditKey::End),
                "Backspace" => Some(EditKey::Backspace),
                "Delete" => Some(EditKey::Delete),
                _ => None,
            };
            let edit = edit.map(TextEdit::Key).or_else(|| {
                // Une touche nommée (« Enter ») compte plusieurs lettres, une touche de texte une.
                (key.chars().count() == 1).then(|| TextEdit::Insert(key.to_owned()))
            });
            if let Some(edit) = edit {
                return flow.edit_text(&edit);
            }
        }
        if !flow.takes_input() {
            if code == "Escape"
                && let Some(menu) = flow.main_menu().map(str::to_owned)
            {
                if let Err(e) = flow.open(&menu) {
                    self.errors.push(e.to_string());
                }
                return true;
            }
            return false;
        }
        let input = &mut self.input;
        match code {
            "ArrowUp" | "KeyW" => input.up = true,
            "ArrowDown" | "KeyS" => input.down = true,
            "ArrowLeft" | "KeyA" => input.left = true,
            "ArrowRight" | "KeyD" => input.right = true,
            "Enter" | "NumpadEnter" | "Space" => input.accept = true,
            "Escape" | "Backspace" => input.back = true,
            _ => {}
        }
        true
    }

    /// Souris ou doigt en `at` (de 0 à 1 dans l'image). `true` : le geste est pour l'interface.
    pub fn pointer(&mut self, at: Vec2, pressed: bool) -> bool {
        let Some((menu, ui)) = self
            .flow
            .as_ref()
            .and_then(|flow| Some((flow.takes_input(), flow.top()?)))
        else {
            return false;
        };
        let at = at * ui.size();
        let taken = menu || ui.hit(at).is_some();
        // Un déplacement juste après un clic ne l'emporte pas ailleurs.
        if !self.input.click {
            self.input.pointer = Some(at);
        }
        if pressed && taken {
            self.input.click = true;
            self.input.pointer = Some(at);
        }
        taken
    }

    /// Une image de `size` pixels. `resolve` : valeur d'un chemin `Entité.Composant.champ`.
    pub fn frame(
        &mut self,
        size: (u32, u32),
        dt: f32,
        resolve: &dyn Fn(&str) -> Option<Value>,
    ) -> Vec<FlowEvent> {
        let Some(flow) = &mut self.flow else {
            return Vec::new();
        };
        if !self.hud_shown {
            self.hud_shown = true;
            if let Some(hud) = flow.main_hud().map(str::to_owned)
                && let Err(e) = flow.open(&hud)
            {
                self.errors.push(e.to_string());
            }
        }
        for order in self.orders.drain(..) {
            if let Some(Err(e)) = orders::obey(flow, &order) {
                self.errors
                    .push(format!("écran demandé par le serveur : {e}"));
            }
        }
        flow.advance(dt.min(0.1));
        let aspect = size.0.max(1) as f32 / size.1.max(1) as f32;
        let ui_size = Vec2::new(DEFAULT_VIRTUAL_HEIGHT * aspect, DEFAULT_VIRTUAL_HEIGHT);
        let input = std::mem::take(&mut self.input);
        let events = flow.frame(&input, ui_size).unwrap_or_else(|e| {
            self.errors.push(e.to_string());
            Vec::new()
        });
        let mut foreign = false;
        for path in flow.binding_paths() {
            let Some(value) = resolve(&path) else {
                continue;
            };
            if self.bound.get(&path) != Some(&value) {
                if let (Some(text), Some(font)) = (value.as_str(), &self.font) {
                    foreign |= !font.missing_glyphs(text).is_empty();
                }
                self.bound.insert(path, value);
            }
        }
        flow.apply_bindings(&|path| self.bound.get(path).cloned());
        if foreign && !self.fallbacks {
            self.fallbacks = true;
            FALLBACK_FONTS.iter().for_each(|file| self.want(file));
        }
        self.keep(&events);
        events
    }

    /// Applique et garde les réglages choisis par le joueur.
    fn keep(&mut self, events: &[FlowEvent]) {
        let Some(flow) = &mut self.flow else {
            return;
        };
        if self.access.choose(events) {
            self.saved.accessibility = Some(self.access.clone());
            self.dirty = true;
            if let Err(e) = self.access.show_in(flow) {
                self.errors.push(e.to_string());
            }
        }
        for event in events {
            if let FlowEvent::Changed { key, value } = event
                && key.starts_with(OPTIONS)
            {
                self.saved.values.insert(key.clone(), value.clone());
                self.dirty = true;
            }
        }
    }

    /// Réglages à garder pour la prochaine partie, s'ils ont changé.
    pub fn take_saved(&mut self) -> Option<String> {
        std::mem::take(&mut self.dirty)
            .then(|| serde_json::to_string(&self.saved).ok())
            .flatten()
    }

    /// Volume choisi dans `options.audio` (0 à 1).
    #[must_use]
    pub fn volume(&self) -> f32 {
        match self.saved.values.get("options.audio.master") {
            Some(UiValue::Number(v)) => (*v as f32 / 100.0).clamp(0.0, 1.0),
            _ => 1.0,
        }
    }

    /// Écrans, une fois prêts.
    #[must_use]
    pub fn flow(&self) -> Option<&UiFlow> {
        self.flow.as_ref()
    }

    /// Éléments nommés à l'écran, avec leur valeur et leur place pour 720 unités de haut (console
    /// de la page, tests).
    #[must_use]
    pub fn widgets(&self) -> BTreeMap<String, se_ui::WidgetInfo> {
        let layers = self.flow.as_ref().map(UiFlow::visible).unwrap_or_default();
        let widgets = layers.iter().flat_map(|ui| ui.widgets_info());
        widgets.filter_map(|w| Some((w.key.clone()?, w))).collect()
    }

    /// Erreurs depuis le dernier appel.
    pub fn take_errors(&mut self) -> Vec<String> {
        std::mem::take(&mut self.errors)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HUD: &str = r#"{"version":1,"name":"hud","hud":true,"root":{"type":"panel","children":[
        {"type":"text","id":"hud.score","text":"Score : {}","bind":"@joueur.Data.score"}]}}"#;
    const PAUSE: &str = r#"{"version":1,"name":"pause","overlay":true,"pause":true,"focus":"pause.go",
        "root":{"type":"panel","children":[
        {"type":"button","id":"pause.go","text":"Reprendre","action":"back"},
        {"type":"button","id":"pause.son","text":"Son","action":"open:options.audio"},
        {"type":"button","id":"pause.quit","text":"Quitter","action":"quit"}]}}"#;

    fn font(path: &str) -> Vec<u8> {
        let found = se_ui::engine_fonts().find(|(file, _)| *file == path);
        found.map(|(_, bytes)| bytes.to_vec()).unwrap()
    }

    /// Télécharge tout ce que les écrans demandent.
    fn load(screens: &mut Screens) -> Vec<String> {
        let mut asked = Vec::new();
        loop {
            let wanted = screens.wanted();
            if wanted.is_empty() {
                return asked;
            }
            for path in wanted {
                let content = match path.as_str() {
                    SCREEN_LIST_FILE => {
                        br#"{"version":1,"screens":["ui/hud.seui","ui/pause.seui"]}"#.to_vec()
                    }
                    "ui/hud.seui" => HUD.into(),
                    "ui/pause.seui" => PAUSE.into(),
                    font_file => font(font_file),
                };
                assert!(screens.give(&path, &Ok(content)));
                asked.push(path);
            }
        }
    }

    fn run(screens: &mut Screens, score: &str) -> Vec<FlowEvent> {
        let score = Value::from(score);
        let resolve = |path: &str| (path == "@joueur.Data.score").then(|| score.clone());
        // La seconde image montre ce que la première a ouvert.
        let mut events = screens.frame((1280, 720), 0.2, &resolve);
        events.extend(screens.frame((1280, 720), 0.2, &resolve));
        assert_eq!(screens.take_errors(), Vec::<String>::new());
        events
    }

    fn shown(screens: &Screens) -> Vec<String> {
        screens.flow().unwrap().stack()
    }

    #[test]
    fn a_game_shows_its_hud_and_its_menu() {
        let mut screens = Screens::new(None);
        assert_eq!(load(&mut screens).len(), 4);
        run(&mut screens, "12");
        assert_eq!(shown(&screens), ["hud"]);
        let score = screens.flow().unwrap().value("hud.score").unwrap();
        assert_eq!(score, UiValue::Text("Score : 12".into()));
        // L'affichage laisse le clavier au jeu.
        assert!(!screens.key("KeyW", "w") && !screens.pointer(Vec2::splat(0.9), true));
        assert!(screens.key("Escape", "Escape") && screens.takes_input());
        run(&mut screens, "12");
        assert_eq!(shown(&screens), ["hud", "pause"]);
        assert!(screens.key("KeyS", "s"));
        run(&mut screens, "12");
        screens.key("Enter", "Enter");
        run(&mut screens, "12");
        assert_eq!(shown(&screens).last().unwrap(), "options.audio");
        screens.key("Escape", "Escape");
        run(&mut screens, "12");
        screens.key("Escape", "Escape");
        run(&mut screens, "12");
        assert_eq!(shown(&screens), ["hud"]);
    }

    #[test]
    fn other_scripts_bring_their_fonts_when_needed() {
        let mut screens = Screens::new(None);
        load(&mut screens);
        run(&mut screens, "12");
        assert!(screens.wanted().is_empty());
        run(&mut screens, "東京");
        assert_eq!(load(&mut screens).len(), FALLBACK_FONTS.len());
        let font = screens.flow().unwrap().font();
        assert!(font.missing_glyphs("Score : 東京 مرحبا").is_empty());
        run(&mut screens, "東京");
    }

    #[test]
    fn settings_last_and_the_server_can_open_screens() {
        let mut screens = Screens::new(None);
        // Jeu sans écran : l'ordre du serveur fait venir la police, puis les options du moteur.
        for path in screens.wanted() {
            screens.give(&path, &Err("HTTP 404".into()));
        }
        let open =
            |screen: &str| serde_json::json!({"name": orders::OPEN, "data": {"screen": screen}});
        screens.order(open("options.audio"));
        load(&mut screens);
        run(&mut screens, "");
        assert_eq!(shown(&screens), ["options.audio"]);
        let changed = |key: &str, value| FlowEvent::Changed {
            key: key.into(),
            value,
        };
        screens.keep(&[
            changed("options.audio.master", UiValue::Number(40.0)),
            changed("options.accessibility.contrast", UiValue::Bool(true)),
        ]);
        let saved = screens.take_saved().unwrap();
        assert_eq!(screens.take_saved(), None);
        let mut next = Screens::new(Some(&saved));
        assert_eq!(next.volume(), 0.4);
        load(&mut next);
        run(&mut next, "");
        assert!(next.flow().unwrap().accessibility().high_contrast);
    }
}
