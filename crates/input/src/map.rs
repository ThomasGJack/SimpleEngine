use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{Binding, InputAssist, InputError};

/// Version actuelle du format `input.toml`. La version 2 ajoute `start`, `[settings]` et
/// `[contexts.<nom>]` ; les fichiers en version 1 (actions seules) restent lus.
pub const INPUT_MAP_VERSION: u32 = 2;

/// Nombre maximal de joueurs sur un même écran.
pub const MAX_LOCAL_PLAYERS: u8 = 8;

type RawActions = BTreeMap<String, Vec<String>>;
type Actions = BTreeMap<String, Vec<Binding>>;

#[derive(Serialize, Deserialize)]
struct RawMap {
    version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    start: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    settings: Option<InputSettings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    assist: Option<InputAssist>,
    #[serde(default)]
    actions: RawActions,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    contexts: BTreeMap<String, RawContext>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawContext {
    #[serde(default)]
    capture_mouse: bool,
    #[serde(default)]
    actions: RawActions,
}

/// Section `[settings]` d'`input.toml`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct InputSettings {
    /// Degrés tournés par unité de mouvement de la souris.
    pub mouse_sensitivity: f32,
    /// Degrés par seconde d'une visée au stick poussé à fond (ou à la touche tenue).
    pub stick_speed: f32,
    /// Inverse le haut et le bas de la souris.
    pub invert_mouse_y: bool,
    /// Zone morte des sticks (0 à 0,9).
    pub deadzone: f32,
    /// Joueurs sur cet écran au lancement (1 à [`MAX_LOCAL_PLAYERS`]).
    pub players: u8,
}

impl Default for InputSettings {
    fn default() -> Self {
        Self {
            mouse_sensitivity: 0.1,
            stick_speed: 180.0,
            invert_mouse_y: false,
            deadzone: crate::DEFAULT_DEADZONE,
            players: 1,
        }
    }
}

impl InputSettings {
    fn check(&self) -> Result<(), String> {
        for (name, value, max) in [
            ("mouse_sensitivity", self.mouse_sensitivity, 10.0),
            ("stick_speed", self.stick_speed, 3600.0),
            ("deadzone", self.deadzone, 0.9),
        ] {
            if !(0.0..=max).contains(&value) {
                return Err(format!(
                    "[settings] {name} = {value} : attendu de 0 à {max}"
                ));
            }
        }
        if !(1..=MAX_LOCAL_PLAYERS).contains(&self.players) {
            return Err(format!(
                "[settings] players = {} : attendu de 1 à {MAX_LOCAL_PLAYERS}",
                self.players
            ));
        }
        Ok(())
    }
}

/// Contexte de jeu (à pied, en voiture, menu) : ses actions ne répondent que quand il est actif.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct InputContext {
    /// La souris est cachée et gardée dans la fenêtre (visée) tant que ce contexte est actif.
    pub capture_mouse: bool,
    actions: Actions,
}

impl InputContext {
    /// Noms des actions du contexte, triés.
    pub fn actions(&self) -> impl Iterator<Item = &str> {
        self.actions.keys().map(String::as_str)
    }

    /// Liaisons d'une action du contexte.
    #[must_use]
    pub fn bindings(&self, action: &str) -> &[Binding] {
        self.actions.get(action).map_or(&[], Vec::as_slice)
    }
}

/// Résultat de [`InputMap::rebind`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Rebound {
    /// Action qui avait déjà cette entrée : elle a reçu l'ancienne en échange.
    pub swapped_with: Option<String>,
}

/// Actions → liaisons, lues depuis `input.toml`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct InputMap {
    settings: Option<InputSettings>,
    assist: Option<InputAssist>,
    start: Option<String>,
    actions: Actions,
    contexts: BTreeMap<String, InputContext>,
}

fn parse_actions(raw: &RawActions) -> Result<Actions, InputError> {
    raw.iter()
        .map(|(action, list)| {
            let bindings = list
                .iter()
                .map(|b| {
                    b.parse::<Binding>().map_err(|reason| InputError::Binding {
                        action: action.clone(),
                        binding: b.clone(),
                        reason,
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
            Ok((action.clone(), bindings))
        })
        .collect()
}

fn raw_actions(actions: &Actions) -> RawActions {
    actions
        .iter()
        .map(|(a, b)| (a.clone(), b.iter().map(ToString::to_string).collect()))
        .collect()
}

impl InputMap {
    /// Carte vide.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Ajoute (ou complète) une action valable dans tous les contextes.
    #[must_use]
    pub fn with(mut self, action: &str, bindings: impl IntoIterator<Item = Binding>) -> Self {
        self.actions
            .entry(action.to_owned())
            .or_default()
            .extend(bindings);
        self
    }

    /// Lit `input.toml`.
    ///
    /// # Errors
    /// [`InputError`] avec le fichier, l'action et la liaison fautives.
    pub fn load(path: impl AsRef<Path>) -> Result<Self, InputError> {
        let path = path.as_ref();
        let text = std::fs::read_to_string(path).map_err(|e| InputError::Io {
            path: path.to_path_buf(),
            reason: e.to_string(),
        })?;
        Self::from_toml_str(&text, path)
    }

    /// Lit le contenu d'un `input.toml` (`origin` sert aux messages d'erreur).
    ///
    /// # Errors
    /// Voir [`InputMap::load`].
    pub fn from_toml_str(text: &str, origin: &Path) -> Result<Self, InputError> {
        let invalid = |reason: String| InputError::Parse {
            path: origin.to_path_buf(),
            reason,
        };
        let raw: RawMap = toml::from_str(text).map_err(|e| invalid(e.to_string()))?;
        if !(1..=INPUT_MAP_VERSION).contains(&raw.version) {
            return Err(InputError::Version {
                path: origin.to_path_buf(),
                found: raw.version,
                expected: INPUT_MAP_VERSION,
            });
        }
        if let Some(settings) = &raw.settings {
            settings.check().map_err(invalid)?;
        }
        if let Some(assist) = &raw.assist {
            assist.check().map_err(invalid)?;
        }
        if let Some(start) = &raw.start
            && !raw.contexts.contains_key(start)
        {
            return Err(invalid(format!(
                "start = « {start} » : contexte inconnu ; contextes : {}",
                names(raw.contexts.keys())
            )));
        }
        let mut contexts = BTreeMap::new();
        for (name, context) in &raw.contexts {
            contexts.insert(
                name.clone(),
                InputContext {
                    capture_mouse: context.capture_mouse,
                    actions: parse_actions(&context.actions)?,
                },
            );
        }
        Ok(Self {
            settings: raw.settings,
            assist: raw.assist,
            start: raw.start,
            actions: parse_actions(&raw.actions)?,
            contexts,
        })
    }

    /// Réécrit la carte au format `input.toml` (ordre stable ; version 1 si elle n'utilise
    /// que des actions simples).
    ///
    /// # Errors
    /// Erreur de sérialisation TOML (ne devrait pas arriver).
    pub fn to_toml_string(&self) -> Result<String, toml::ser::Error> {
        let simple = self.settings.is_none() && self.assist.is_none() && self.contexts.is_empty();
        let raw = RawMap {
            version: if simple { 1 } else { INPUT_MAP_VERSION },
            start: self.start.clone(),
            settings: self.settings,
            assist: self.assist.clone(),
            actions: raw_actions(&self.actions),
            contexts: self
                .contexts
                .iter()
                .map(|(name, c)| {
                    let raw = RawContext {
                        capture_mouse: c.capture_mouse,
                        actions: raw_actions(&c.actions),
                    };
                    (name.clone(), raw)
                })
                .collect(),
        };
        toml::to_string_pretty(&raw)
    }

    /// Réglages (ceux par défaut si le fichier n'en donne pas).
    #[must_use]
    pub fn settings(&self) -> InputSettings {
        self.settings.unwrap_or_default()
    }

    /// Remplace les réglages.
    ///
    /// # Errors
    /// Texte lisible si une valeur sort de ses bornes.
    pub fn set_settings(&mut self, settings: InputSettings) -> Result<(), String> {
        settings.check()?;
        self.settings = Some(settings);
        Ok(())
    }

    /// Aides aux commandes (phase 165) ; aucune par défaut.
    #[must_use]
    pub fn assist(&self) -> InputAssist {
        self.assist.clone().unwrap_or_default()
    }

    pub(crate) fn assist_ref(&self) -> Option<&InputAssist> {
        self.assist.as_ref()
    }

    /// Remplace les aides aux commandes.
    ///
    /// # Errors
    /// Texte lisible si une valeur sort de ses bornes ou si une action n'existe pas.
    pub fn set_assist(&mut self, assist: InputAssist) -> Result<(), String> {
        assist.check()?;
        for action in assist.toggle.iter().chain(&assist.auto_repeat) {
            if !self.contains(action) {
                return Err(format!(
                    "[assist] action « {action} » inconnue ; actions : {}",
                    names(self.actions())
                ));
            }
        }
        self.assist = Some(assist);
        Ok(())
    }

    /// Remplace les liaisons d'une action existante, même par une liste vide.
    pub(crate) fn replace_bindings(
        &mut self,
        context: Option<&str>,
        action: &str,
        bindings: Vec<Binding>,
    ) {
        if let Some(slot) = self.layer_mut(context).and_then(|l| l.get_mut(action)) {
            *slot = bindings;
        }
    }

    /// Liaisons d'une action : celles de `[actions]`, sinon celles du premier contexte qui la
    /// connaît (vide si l'action n'existe pas).
    #[must_use]
    pub fn bindings(&self, action: &str) -> &[Binding] {
        self.actions
            .get(action)
            .or_else(|| self.contexts.values().find_map(|c| c.actions.get(action)))
            .map_or(&[], Vec::as_slice)
    }

    /// Liaisons d'une action de `[actions]` (`None`) ou d'un contexte.
    #[must_use]
    pub fn bindings_in(&self, context: Option<&str>, action: &str) -> &[Binding] {
        self.layer(context)
            .and_then(|a| a.get(action))
            .map_or(&[], Vec::as_slice)
    }

    /// `true` si `binding` peut agir dans `context`. Une liaison que la carte ne connaît nulle
    /// part compte aussi : un script la lit peut-être directement.
    #[must_use]
    pub fn may_serve(&self, binding: &Binding, context: Option<&str>) -> bool {
        let bound = |layer: Option<&str>| {
            self.layer(layer)
                .is_some_and(|actions| actions.values().any(|b| b.contains(binding)))
        };
        bound(None)
            || context.is_some_and(|c| bound(Some(c)))
            || !self.contexts.keys().any(|c| bound(Some(c)))
    }

    /// Noms de toutes les actions, contextes compris, triés et sans doublon.
    pub fn actions(&self) -> impl Iterator<Item = &str> {
        let all: BTreeSet<&str> = self
            .actions
            .keys()
            .chain(self.contexts.values().flat_map(|c| c.actions.keys()))
            .map(String::as_str)
            .collect();
        all.into_iter()
    }

    /// Actions de `[actions]`, valables dans tous les contextes.
    pub fn global_actions(&self) -> impl Iterator<Item = &str> {
        self.actions.keys().map(String::as_str)
    }

    /// Vrai si l'action existe (dans `[actions]` ou un contexte).
    #[must_use]
    pub fn contains(&self, action: &str) -> bool {
        self.actions.contains_key(action)
            || self
                .contexts
                .values()
                .any(|c| c.actions.contains_key(action))
    }

    /// Contextes, triés par nom.
    pub fn contexts(&self) -> impl Iterator<Item = (&str, &InputContext)> {
        self.contexts.iter().map(|(n, c)| (n.as_str(), c))
    }

    /// Un contexte par son nom.
    #[must_use]
    pub fn context(&self, name: &str) -> Option<&InputContext> {
        self.contexts.get(name)
    }

    /// Contexte actif au lancement : `start`, sinon le premier par ordre alphabétique.
    #[must_use]
    pub fn start_context(&self) -> Option<&str> {
        self.start
            .as_deref()
            .or_else(|| self.contexts.keys().next().map(String::as_str))
    }

    /// Crée un contexte ou règle sa capture de souris ; `start` en fait celui du lancement (le
    /// premier contexte créé le devient d'office).
    pub fn set_context(&mut self, name: &str, capture_mouse: Option<bool>, start: bool) {
        let first = self.contexts.is_empty();
        let context = self.contexts.entry(name.to_owned()).or_default();
        if let Some(capture) = capture_mouse {
            context.capture_mouse = capture;
        }
        if start || first {
            self.start = Some(name.to_owned());
        }
    }

    /// Supprime un contexte et ses actions. Faux s'il n'existait pas.
    pub fn remove_context(&mut self, name: &str) -> bool {
        let removed = self.contexts.remove(name).is_some();
        if self.start.as_deref() == Some(name) {
            self.start = self.contexts.keys().next().cloned();
        }
        removed
    }

    /// Remplace les liaisons d'une action de `[actions]` (`None`) ou d'un contexte (créé au
    /// besoin) ; une liste vide supprime l'action.
    pub fn set_action(&mut self, context: Option<&str>, action: &str, bindings: Vec<Binding>) {
        if let Some(name) = context
            && !self.contexts.contains_key(name)
        {
            self.set_context(name, None, false);
        }
        let layer = match context {
            Some(name) => self.contexts.get_mut(name).map(|c| &mut c.actions),
            None => Some(&mut self.actions),
        };
        if let Some(layer) = layer {
            if bindings.is_empty() {
                layer.remove(action);
            } else {
                layer.insert(action.to_owned(), bindings);
            }
        }
    }

    /// Le joueur choisit une nouvelle entrée pour `action` : elle remplace les liaisons du
    /// même genre (clavier et souris, ou manette). Si une autre action active en même temps
    /// l'utilisait déjà, elle reçoit l'ancienne en échange.
    ///
    /// # Errors
    /// Action inconnue, avec la liste des actions.
    pub fn rebind(
        &mut self,
        context: Option<&str>,
        action: &str,
        new: Binding,
    ) -> Result<Rebound, String> {
        // L'action peut être dans le contexte demandé, ou valable partout.
        let context = context.filter(|c| !self.bindings_in(Some(c), action).is_empty());
        let Some(current) = self.layer(context).and_then(|l| l.get(action)) else {
            return Err(format!(
                "action « {action} » inconnue ; actions : {}",
                names(self.actions())
            ));
        };
        let family = new.family();
        let old: Vec<Binding> = current
            .iter()
            .filter(|b| b.family() == family)
            .cloned()
            .collect();
        if old.contains(&new) && old.len() == 1 {
            return Ok(Rebound::default());
        }
        // Actions actives en même temps : `[actions]` avec tous les contextes, sinon le
        // contexte et `[actions]`.
        let mut layers: Vec<Option<String>> = vec![None];
        layers.extend(
            self.contexts
                .keys()
                .filter(|c| context.is_none_or(|own| own == *c))
                .map(|c| Some(c.clone())),
        );
        let mut swapped_with = None;
        for layer in layers {
            let Some(actions) = self.layer_mut(layer.as_deref()) else {
                continue;
            };
            for (other, bindings) in actions.iter_mut() {
                if other == action && layer.as_deref() == context {
                    continue;
                }
                let Some(at) = bindings.iter().position(|b| *b == new) else {
                    continue;
                };
                bindings.remove(at);
                if let Some(old) = old.first()
                    && *old != new
                    && !bindings.contains(old)
                {
                    bindings.insert(at, old.clone());
                }
                swapped_with.get_or_insert_with(|| other.clone());
            }
        }
        if let Some(bindings) = self.layer_mut(context).and_then(|l| l.get_mut(action)) {
            let at = bindings
                .iter()
                .position(|b| b.family() == family)
                .unwrap_or(bindings.len());
            bindings.retain(|b| b.family() != family);
            bindings.insert(at.min(bindings.len()), new);
        }
        Ok(Rebound { swapped_with })
    }

    /// Ce que le joueur a changé par rapport à `base` : carte réduite aux actions et réglages
    /// différents, à enregistrer dans son dossier et à réappliquer avec [`Self::overlay`].
    #[must_use]
    pub fn changes_from(&self, base: &Self) -> Self {
        let changed = |mine: &Actions, theirs: Option<&Actions>| -> Actions {
            mine.iter()
                .filter(|(a, b)| theirs.and_then(|t| t.get(*a)) != Some(*b))
                .map(|(a, b)| (a.clone(), b.clone()))
                .collect()
        };
        Self {
            settings: (self.settings() != base.settings()).then(|| self.settings()),
            assist: (self.assist() != base.assist()).then(|| self.assist()),
            start: None,
            actions: changed(&self.actions, Some(&base.actions)),
            contexts: self
                .contexts
                .iter()
                .filter_map(|(name, c)| {
                    let actions = changed(&c.actions, base.contexts.get(name).map(|b| &b.actions));
                    (!actions.is_empty()).then(|| {
                        let context = InputContext {
                            capture_mouse: c.capture_mouse,
                            actions,
                        };
                        (name.clone(), context)
                    })
                })
                .collect(),
        }
    }

    /// Applique les choix du joueur. Ce qui n'existe plus dans le jeu est ignoré ; le nombre de
    /// joueurs reste celui du jeu.
    pub fn overlay(&mut self, user: &Self) {
        if let Some(settings) = user.settings {
            self.settings = Some(InputSettings {
                players: self.settings().players,
                ..settings
            });
        }
        if let Some(assist) = &user.assist {
            let mut assist = assist.clone();
            assist.toggle.retain(|a| self.contains(a));
            assist.auto_repeat.retain(|a| self.contains(a));
            self.assist = Some(assist);
        }
        let layers = std::iter::once((None, &user.actions)).chain(
            user.contexts
                .iter()
                .map(|(name, c)| (Some(name.as_str()), &c.actions)),
        );
        for (context, actions) in layers {
            let Some(layer) = self.layer_mut(context) else {
                continue;
            };
            for (action, bindings) in actions {
                if let Some(slot) = layer.get_mut(action) {
                    slot.clone_from(bindings);
                }
            }
        }
    }

    fn layer(&self, context: Option<&str>) -> Option<&Actions> {
        match context {
            Some(name) => self.contexts.get(name).map(|c| &c.actions),
            None => Some(&self.actions),
        }
    }

    fn layer_mut(&mut self, context: Option<&str>) -> Option<&mut Actions> {
        match context {
            Some(name) => self.contexts.get_mut(name).map(|c| &mut c.actions),
            None => Some(&mut self.actions),
        }
    }

    /// Liaisons actives dans `context` : celles de `[actions]` (`false`) puis les siennes.
    pub(crate) fn active(
        &self,
        context: Option<&str>,
    ) -> impl Iterator<Item = (&String, &Vec<Binding>)> {
        self.actions.iter().chain(
            context
                .and_then(|c| self.layer(Some(c)))
                .into_iter()
                .flatten(),
        )
    }
}

fn names<S: AsRef<str>>(list: impl Iterator<Item = S>) -> String {
    let list: Vec<String> = list.map(|s| s.as_ref().to_owned()).collect();
    if list.is_empty() {
        "aucun".to_owned()
    } else {
        list.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHOOTER: &str = r#"
version = 2
start = "on_foot"
[settings]
mouse_sensitivity = 0.2
players = 4
[actions]
pause = ["Key:Escape", "Pad:Start"]
[contexts.on_foot]
capture_mouse = true
[contexts.on_foot.actions]
fire = ["Mouse:Left", "Pad:RightTrigger2"]
reload = ["Key:KeyR", "Pad:West"]
use = ["Key:KeyE", "Pad:North"]
[contexts.driving.actions]
horn = ["Mouse:Left", "Pad:LeftThumb"]
use = ["Key:KeyE", "Pad:North"]
"#;

    fn shooter() -> InputMap {
        InputMap::from_toml_str(SHOOTER, Path::new("input.toml")).unwrap()
    }

    fn binding(text: &str) -> Binding {
        text.parse().unwrap()
    }

    #[test]
    fn load_and_roundtrip() {
        let text = r#"
version = 1
[actions]
up = ["Key:ArrowUp", "Pad:DPadUp", "PadAxis:LeftStickY+"]
accept = ["Key:Enter"]
"#;
        let map = InputMap::from_toml_str(text, Path::new("input.toml")).unwrap();
        assert_eq!(map.bindings("up").len(), 3);
        assert_eq!(map.actions().collect::<Vec<_>>(), ["accept", "up"]);
        assert_eq!(map.start_context(), None);
        let written = map.to_toml_string().unwrap();
        assert!(written.contains("version = 1"), "{written}");
        let again = InputMap::from_toml_str(&written, Path::new("x")).unwrap();
        assert_eq!(again, map);
    }

    #[test]
    fn contexts_and_settings_roundtrip() {
        let map = shooter();
        assert_eq!(map.start_context(), Some("on_foot"));
        assert_eq!(map.settings().players, 4);
        assert_eq!(map.settings().stick_speed, 180.0);
        assert!(map.context("on_foot").unwrap().capture_mouse);
        assert!(!map.context("driving").unwrap().capture_mouse);
        assert_eq!(
            map.actions().collect::<Vec<_>>(),
            ["fire", "horn", "pause", "reload", "use"]
        );
        assert!(map.contains("horn"));
        let again =
            InputMap::from_toml_str(&map.to_toml_string().unwrap(), Path::new("x")).unwrap();
        assert_eq!(again, map);
    }

    #[test]
    fn bad_files_say_what_exists() {
        let error = |text: &str| {
            InputMap::from_toml_str(text, Path::new("input.toml"))
                .unwrap_err()
                .to_string()
        };
        let err = error("version = 1\n[actions]\njump = [\"Key:Espace\"]\n");
        assert!(
            err.contains("« jump »") && err.contains("Key:Espace"),
            "{err}"
        );
        let err = error("version = 7");
        assert!(err.contains("version 7"), "{err}");
        let err = error("version = 2\nstart = \"nage\"\n[contexts.voiture]\n");
        assert!(err.contains("« nage »") && err.contains("voiture"), "{err}");
        let err = error("version = 2\n[settings]\nplayers = 40\n");
        assert!(err.contains("players = 40") && err.contains('8'), "{err}");
        let err = error("version = 2\n[settings]\nsensibilite = 1.0\n");
        assert!(err.contains("mouse_sensitivity"), "{err}");
    }

    #[test]
    fn rebinding_swaps_only_what_is_active_together() {
        let mut map = shooter();
        // R est pris par « reload » dans le même contexte : échange.
        let r = map
            .rebind(Some("on_foot"), "fire", binding("Key:KeyR"))
            .unwrap();
        assert_eq!(r.swapped_with.as_deref(), Some("reload"));
        let on_foot = map.context("on_foot").unwrap();
        assert_eq!(
            on_foot.bindings("fire"),
            [binding("Key:KeyR"), binding("Pad:RightTrigger2")]
        );
        assert_eq!(
            on_foot.bindings("reload"),
            [binding("Mouse:Left"), binding("Pad:West")]
        );
        // Le klaxon (autre contexte) garde le clic gauche.
        assert_eq!(
            map.context("driving").unwrap().bindings("horn")[0],
            binding("Mouse:Left")
        );
        // Une action valable partout entre en conflit avec tous les contextes.
        let r = map
            .rebind(Some("on_foot"), "pause", binding("Key:KeyE"))
            .unwrap();
        assert_eq!(r.swapped_with.as_deref(), Some("use"));
        for c in ["on_foot", "driving"] {
            assert_eq!(
                map.context(c).unwrap().bindings("use")[0],
                binding("Key:Escape")
            );
        }
        let err = map.rebind(None, "voler", binding("Key:KeyV")).unwrap_err();
        assert!(err.contains("reload"), "{err}");
    }

    #[test]
    fn player_choices_survive_a_game_update() {
        let base = shooter();
        let mut mine = base.clone();
        mine.rebind(Some("driving"), "horn", binding("Key:KeyH"))
            .unwrap();
        mine.set_settings(InputSettings {
            mouse_sensitivity: 0.5,
            ..mine.settings()
        })
        .unwrap();
        let saved = mine.changes_from(&base);
        assert_eq!(saved.actions().collect::<Vec<_>>(), ["horn"]);
        assert_eq!(base.changes_from(&base), InputMap::new());
        let saved =
            InputMap::from_toml_str(&saved.to_toml_string().unwrap(), Path::new("x")).unwrap();
        // Le jeu a changé entre-temps : une action en plus, 2 joueurs, plus de « use ».
        let mut update = base.clone();
        update.set_action(None, "map", vec![binding("Key:KeyM")]);
        update.set_action(Some("driving"), "use", Vec::new());
        update
            .set_settings(InputSettings {
                players: 2,
                ..InputSettings::default()
            })
            .unwrap();
        update.overlay(&saved);
        assert_eq!(update.bindings("horn")[0], binding("Key:KeyH"));
        assert_eq!(update.bindings("map").len(), 1);
        assert_eq!(update.settings().mouse_sensitivity, 0.5);
        assert_eq!(update.settings().players, 2);
    }
}
