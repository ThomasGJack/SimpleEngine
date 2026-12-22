//! Ressources ECS qui relient les scripts au jeu : actions d'entrée, demandes audio, traductions.
//!
//! Les scripts ne touchent ni au clavier, ni à la carte son, ni aux fichiers : la fenêtre
//! (client, éditeur) remplit [`ScriptActions`] et [`ScriptI18n`], et joue les demandes
//! déposées dans [`ScriptAudio`]. Tout cet état vit dans le monde ECS, rien dans Luau.

use std::collections::{BTreeMap, BTreeSet};

use bevy_ecs::resource::Resource;
use se_i18n::Translator;

/// Actions d'un joueur vues par les scripts (voir [`ScriptActions`]).
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct PlayerActions {
    pressed: BTreeSet<String>,
    values: BTreeMap<String, f32>,
    motions: BTreeMap<String, f32>,
    just_pressed: BTreeSet<String>,
    just_released: BTreeSet<String>,
    /// Contexte d'entrées du joueur (à pied, en voiture…), `None` : celui de départ.
    pub context: Option<String>,
    /// Ce qu'il a en main : « keyboard », « gamepad » ou « none ».
    pub device: String,
}

impl PlayerActions {
    /// Note l'état d'une action pour cette image (`value` entre 0 et 1).
    pub fn record(&mut self, action: &str, pressed: bool, value: f32) {
        let was = self.pressed.contains(action);
        if pressed && !was {
            self.pressed.insert(action.to_owned());
            self.just_pressed.insert(action.to_owned());
        } else if !pressed && was {
            self.pressed.remove(action);
            self.just_released.insert(action.to_owned());
        }
        if value > 0.0 {
            self.values.insert(action.to_owned(), value.min(1.0));
        } else {
            self.values.remove(action);
        }
    }

    /// Ajoute un mouvement (degrés ou crans), cumulé jusqu'au tick de scripts suivant.
    pub fn record_motion(&mut self, action: &str, amount: f32) {
        if amount.is_finite() && amount != 0.0 {
            *self.motions.entry(action.to_owned()).or_default() += amount;
        }
    }

    /// Relâche tout.
    pub fn release_all(&mut self) {
        for name in std::mem::take(&mut self.pressed) {
            self.just_released.insert(name);
        }
        self.values.clear();
        self.motions.clear();
    }

    fn end_tick(&mut self) {
        self.just_pressed.clear();
        self.just_released.clear();
        self.motions.clear();
    }

    /// Action enfoncée.
    #[must_use]
    pub fn pressed(&self, action: &str) -> bool {
        self.pressed.contains(action)
    }

    /// Action enfoncée depuis le tick précédent.
    #[must_use]
    pub fn just_pressed(&self, action: &str) -> bool {
        self.just_pressed.contains(action)
    }

    /// Action relâchée depuis le tick précédent.
    #[must_use]
    pub fn just_released(&self, action: &str) -> bool {
        self.just_released.contains(action)
    }

    /// Valeur analogique (0 à 1).
    #[must_use]
    pub fn value(&self, action: &str) -> f32 {
        self.values.get(action).copied().unwrap_or(0.0)
    }

    /// Mouvement depuis le tick précédent : degrés (souris, stick) ou crans (molette).
    #[must_use]
    pub fn motion(&self, action: &str) -> f32 {
        self.motions.get(action).copied().unwrap_or(0.0)
    }
}

/// Vibration demandée par un script.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RumbleRequest {
    /// Joueur (à partir de 1).
    pub player: u8,
    /// Moteur lourd, 0 à 1.
    pub strong: f32,
    /// Moteur léger, 0 à 1.
    pub weak: f32,
    /// Durée.
    pub seconds: f32,
}

/// Changement de réglage demandé par un script.
#[derive(Debug, Clone, PartialEq)]
pub enum InputRequest {
    /// Le joueur choisit une nouvelle touche pour cette action.
    Rebind {
        /// Action d'`input.toml`.
        action: String,
        /// Joueur dont on attend l'entrée (à partir de 1).
        player: u8,
    },
    /// Abandonne le choix en cours.
    CancelRebind,
    /// Revient aux touches du jeu.
    ResetBindings,
    /// Sensibilité de la souris (degrés par unité de mouvement).
    MouseSensitivity(f32),
    /// Sensibilité de la souris par rapport à celle du jeu (1 : la même).
    MouseScale(f32),
    /// Inverse la visée verticale à la souris.
    InvertMouse(bool),
    /// Réglages tactiles à changer, par nom (`scale`, `gyro`…).
    Touch(serde_json::Map<String, serde_json::Value>),
    /// Le joueur déplace ses boutons tactiles du doigt (`true`), ou a fini.
    EditTouch(bool),
}

/// Écran tactile vu par les scripts.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct TouchView {
    /// Doigts posés : numéro et place (0 à 1, depuis le coin en haut à gauche).
    pub fingers: Vec<(u64, [f32; 2])>,
    /// Réglages en place, par nom ; vide sans commandes tactiles.
    pub settings: serde_json::Map<String, serde_json::Value>,
    /// L'appareil a un gyroscope.
    pub gyro: bool,
}

/// Nombre maximal de vibrations et de réglages en attente.
const MAX_PENDING_INPUT: usize = 64;

/// État des actions (`input.toml`) vu par les scripts, mis à jour à chaque image.
///
/// Les fronts (`just_pressed`, `just_released`) et les mouvements sont gardés jusqu'au tick de
/// scripts suivant : un appui court entre deux ticks n'est jamais perdu, et n'est vu qu'une fois.
/// Les méthodes sans joueur concernent le premier.
#[derive(Resource, Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ScriptActions {
    known: BTreeSet<String>,
    contexts: BTreeSet<String>,
    start_context: Option<String>,
    players: Vec<PlayerActions>,
    /// Liaisons actuelles de chaque action, pour les afficher (`"Key:KeyE"`).
    pub bindings: BTreeMap<String, Vec<String>>,
    /// Sensibilité actuelle de la souris.
    pub mouse_sensitivity: f32,
    /// Capture de la souris imposée par un script ; `None` : le contexte décide.
    pub capture_mouse: Option<bool>,
    /// Action dont le joueur choisit la touche en ce moment.
    pub rebinding: Option<String>,
    /// Écran tactile et gyroscope.
    pub touch: TouchView,
    #[serde(skip)]
    rumbles: Vec<RumbleRequest>,
    #[serde(skip)]
    requests: Vec<InputRequest>,
}

impl Default for ScriptActions {
    fn default() -> Self {
        Self {
            known: BTreeSet::new(),
            contexts: BTreeSet::new(),
            start_context: None,
            players: vec![PlayerActions::default()],
            bindings: BTreeMap::new(),
            mouse_sensitivity: 0.1,
            capture_mouse: None,
            rebinding: None,
            touch: TouchView::default(),
            rumbles: Vec::new(),
            requests: Vec::new(),
        }
    }
}

impl ScriptActions {
    /// Actions connues (noms d'`input.toml`), toutes relâchées, pour un joueur.
    #[must_use]
    pub fn new(actions: impl IntoIterator<Item = String>) -> Self {
        Self {
            known: actions.into_iter().collect(),
            ..Self::default()
        }
    }

    /// `input.toml` relu : nouvelles actions et contextes. Les joueurs gardent leur contexte
    /// s'il existe encore ; les actions disparues sont relâchées.
    pub fn set_known(
        &mut self,
        actions: impl IntoIterator<Item = String>,
        contexts: impl IntoIterator<Item = String>,
        start_context: Option<String>,
    ) {
        self.known = actions.into_iter().collect();
        self.contexts = contexts.into_iter().collect();
        self.start_context = start_context;
        for p in &mut self.players {
            p.pressed.retain(|a| self.known.contains(a));
            p.values.retain(|a, _| self.known.contains(a));
            if p.context
                .as_ref()
                .is_none_or(|c| !self.contexts.contains(c))
            {
                p.context.clone_from(&self.start_context);
            }
        }
    }

    /// Noms des actions connues.
    pub fn known(&self) -> impl Iterator<Item = &str> {
        self.known.iter().map(String::as_str)
    }

    /// Vrai si l'action existe.
    #[must_use]
    pub fn contains(&self, action: &str) -> bool {
        self.known.contains(action)
    }

    /// Noms des contextes d'`input.toml`.
    pub fn contexts(&self) -> impl Iterator<Item = &str> {
        self.contexts.iter().map(String::as_str)
    }

    /// Nombre de joueurs sur cet écran.
    #[must_use]
    pub fn player_count(&self) -> u8 {
        self.players.len() as u8
    }

    /// Change le nombre de joueurs (1 à [`MAX_SCRIPT_PLAYERS`]).
    pub fn set_player_count(&mut self, count: u8) {
        let start = self.start_context.clone();
        self.players
            .resize_with(usize::from(count.clamp(1, MAX_SCRIPT_PLAYERS)), || {
                PlayerActions {
                    context: start.clone(),
                    ..PlayerActions::default()
                }
            });
    }

    /// Actions d'un joueur (à partir de 1).
    ///
    /// # Errors
    /// Joueur absent, avec le nombre de joueurs.
    pub fn player(&self, player: u8) -> Result<&PlayerActions, String> {
        usize::from(player)
            .checked_sub(1)
            .and_then(|i| self.players.get(i))
            .ok_or_else(|| no_player(player, self.players.len()))
    }

    /// Actions d'un joueur (à partir de 1), modifiables.
    ///
    /// # Errors
    /// Voir [`Self::player`].
    pub fn player_mut(&mut self, player: u8) -> Result<&mut PlayerActions, String> {
        let count = self.players.len();
        usize::from(player)
            .checked_sub(1)
            .and_then(|i| self.players.get_mut(i))
            .ok_or_else(|| no_player(player, count))
    }

    /// Change le contexte d'un joueur : ce qu'il tenait est relâché.
    ///
    /// # Errors
    /// Joueur ou contexte inconnu, avec ce qui existe.
    pub fn set_context(&mut self, player: u8, context: &str) -> Result<(), String> {
        if !self.contexts.contains(context) {
            let known: Vec<&str> = self.contexts().collect();
            return Err(format!(
                "contexte d'entrées « {context} » inconnu ; contextes d'input.toml : {}",
                if known.is_empty() {
                    "aucun (outil MCP set_input_context)".to_owned()
                } else {
                    known.join(", ")
                }
            ));
        }
        let p = self.player_mut(player)?;
        if p.context.as_deref() != Some(context) {
            p.release_all();
            p.context = Some(context.to_owned());
        }
        Ok(())
    }

    /// Note l'état d'une action du premier joueur pour cette image (`value` entre 0 et 1).
    pub fn record(&mut self, action: &str, pressed: bool, value: f32) {
        self.players[0].record(action, pressed, value);
    }

    /// Relâche tout, pour tous les joueurs (perte de focus, arrêt de la simulation).
    pub fn release_all(&mut self) {
        for p in &mut self.players {
            p.release_all();
        }
    }

    /// Fin de partie : contexte de départ, souris libre, plus de demande en attente.
    pub fn reset_session(&mut self) {
        self.release_all();
        for p in &mut self.players {
            p.context.clone_from(&self.start_context);
        }
        self.capture_mouse = None;
        self.rebinding = None;
        self.rumbles.clear();
        self.requests.clear();
    }

    /// Oublie les fronts et les mouvements déjà vus par un tick de scripts.
    pub fn end_tick(&mut self) {
        for p in &mut self.players {
            p.end_tick();
        }
    }

    /// Action enfoncée.
    #[must_use]
    pub fn pressed(&self, action: &str) -> bool {
        self.players[0].pressed(action)
    }

    /// Action enfoncée depuis le tick précédent.
    #[must_use]
    pub fn just_pressed(&self, action: &str) -> bool {
        self.players[0].just_pressed(action)
    }

    /// Action relâchée depuis le tick précédent.
    #[must_use]
    pub fn just_released(&self, action: &str) -> bool {
        self.players[0].just_released(action)
    }

    /// Valeur analogique (0 à 1).
    #[must_use]
    pub fn value(&self, action: &str) -> f32 {
        self.players[0].value(action)
    }

    /// Demande une vibration.
    pub fn rumble(&mut self, request: RumbleRequest) {
        push_bounded(&mut self.rumbles, request);
    }

    /// Vibrations en attente, retirées de la file.
    pub fn drain_rumbles(&mut self) -> Vec<RumbleRequest> {
        std::mem::take(&mut self.rumbles)
    }

    /// Demande un changement de réglage.
    pub fn request(&mut self, request: InputRequest) {
        push_bounded(&mut self.requests, request);
    }

    /// Réglages en attente, retirés de la file.
    pub fn drain_requests(&mut self) -> Vec<InputRequest> {
        std::mem::take(&mut self.requests)
    }
}

/// Nombre maximal de joueurs sur un même écran (comme `se_input::MAX_LOCAL_PLAYERS`).
pub const MAX_SCRIPT_PLAYERS: u8 = 8;

fn no_player(player: u8, count: usize) -> String {
    format!(
        "joueur {player} absent : {count} joueur(s) sur cet écran, numérotés à partir de 1 (input.set_players)"
    )
}

/// Sans fenêtre (serveur, headless), personne ne vide la file : les plus récentes sont gardées.
fn push_bounded<T>(queue: &mut Vec<T>, item: T) {
    if queue.len() >= MAX_PENDING_INPUT {
        queue.remove(0);
    }
    queue.push(item);
}

/// Demande audio d'un script, jouée par la fenêtre après le tick.
#[derive(Debug, Clone, PartialEq)]
pub enum AudioRequest {
    /// Joue un son une fois sur un bus (`music`, `effects`, `ui`, `voice`, `ambience`,
    /// `radio`, ou un bus du projet).
    Play {
        /// Bus.
        bus: String,
        /// Chemin relatif aux assets.
        path: String,
    },
    /// Lance une musique en boucle (remplace la précédente).
    Music {
        /// Chemin relatif aux assets.
        path: String,
    },
    /// Arrête la musique.
    StopMusic,
    /// Demande un état de musique dynamique (`audio/music.toml`), ex. « combat ».
    MusicState {
        /// Nom de l'état.
        state: String,
        /// Durée en secondes ; `None` = jusqu'à `release`.
        hold_secs: Option<f32>,
        /// `true` : retire la demande au lieu de la poser.
        release: bool,
    },
    /// Passe à un mixage de la console (`audio/mixer.toml`), ex. « pause ».
    Mix {
        /// Nom du mixage ; `None` = rend la main au mixage par défaut.
        mix: Option<String>,
        /// Durée du fondu ; `None` = celle de la console.
        fade_secs: Option<f32>,
    },
    /// Casque (`headphones`), enceintes (`speakers`) ou choix automatique (`auto`).
    Listening {
        /// Choix, vérifié par [`AUDIO_LISTENING`].
        mode: String,
    },
    /// Change le volume d'un bus (0 à 1).
    Volume {
        /// Bus.
        bus: String,
        /// Volume.
        volume: f32,
    },
}

/// Nombre maximal de demandes audio en attente.
pub const MAX_PENDING_AUDIO: usize = 256;

/// Bus audio toujours présents ; ceux du projet s'y ajoutent ([`ScriptAudio::set_console`]).
pub const AUDIO_BUSES: [&str; 6] = ["music", "effects", "ui", "voice", "ambience", "radio"];

/// Mixages présents tant que le projet n'en définit pas d'autres.
pub const AUDIO_MIXES: [&str; 4] = ["game", "menu", "pause", "cinematic"];

/// Façons d'écouter les sons placés dans le monde.
pub const AUDIO_LISTENING: [&str; 3] = ["auto", "headphones", "speakers"];

/// File des demandes audio des scripts + volumes demandés (lisibles par `audio.volume`).
#[derive(Resource, Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ScriptAudio {
    #[serde(skip)]
    requests: Vec<AudioRequest>,
    volumes: BTreeMap<String, f32>,
    buses: Vec<String>,
    mixes: Vec<String>,
    mix: Option<String>,
}

impl Default for ScriptAudio {
    fn default() -> Self {
        Self {
            requests: Vec::new(),
            volumes: BTreeMap::new(),
            buses: AUDIO_BUSES.map(str::to_owned).to_vec(),
            mixes: AUDIO_MIXES.map(str::to_owned).to_vec(),
            mix: None,
        }
    }
}

impl ScriptAudio {
    /// Ajoute une demande (le volume est mémorisé tout de suite).
    pub fn push(&mut self, request: AudioRequest) {
        if let AudioRequest::Volume { bus, volume } = &request {
            self.volumes.insert(bus.clone(), volume.clamp(0.0, 1.0));
        }
        if let AudioRequest::Mix { mix, .. } = &request {
            self.mix.clone_from(mix);
        }
        // Sans fenêtre (serveur, headless), personne ne vide la file : on garde les plus récentes.
        if self.requests.len() >= MAX_PENDING_AUDIO {
            self.requests.remove(0);
        }
        self.requests.push(request);
    }

    /// Volume actuel d'un bus.
    #[must_use]
    pub fn volume(&self, bus: &str) -> Option<f32> {
        self.check_bus(bus).ok()?;
        Some(self.volumes.get(bus).copied().unwrap_or(1.0))
    }

    /// Reprend l'état lisible par les scripts (partie rejouée) ; les demandes déjà en attente
    /// restent.
    pub fn restore(&mut self, state: Self) {
        let requests = std::mem::take(&mut self.requests);
        *self = Self { requests, ..state };
    }

    /// Bus et mixages de la console du projet.
    pub fn set_console(&mut self, buses: Vec<String>, mixes: Vec<String>) {
        self.buses = buses;
        self.mixes = mixes;
    }

    /// Noms des bus.
    #[must_use]
    pub fn buses(&self) -> &[String] {
        &self.buses
    }

    /// Mixage demandé par les scripts.
    #[must_use]
    pub fn mix(&self) -> Option<&str> {
        self.mix.as_deref()
    }

    /// Oublie le mixage demandé (arrêt de la partie).
    pub fn clear_mix(&mut self) {
        self.mix = None;
    }

    /// Vérifie qu'un bus existe.
    ///
    /// # Errors
    /// Message avec la liste des bus.
    pub fn check_bus(&self, bus: &str) -> Result<(), String> {
        check_known("bus audio", "bus", bus, &self.buses)
    }

    /// Vérifie qu'un mixage existe.
    ///
    /// # Errors
    /// Message avec la liste des mixages.
    pub fn check_mix(&self, mix: &str) -> Result<(), String> {
        check_known("mixage", "mixages", mix, &self.mixes)
    }

    /// Fixe un volume sans créer de demande (réglages chargés par le jeu).
    pub fn set_known_volume(&mut self, bus: &str, volume: f32) {
        self.volumes.insert(bus.to_owned(), volume.clamp(0.0, 1.0));
    }

    /// Récupère et vide les demandes en attente.
    pub fn drain(&mut self) -> Vec<AudioRequest> {
        std::mem::take(&mut self.requests)
    }

    /// Demandes en attente (tests).
    #[must_use]
    pub fn pending(&self) -> &[AudioRequest] {
        &self.requests
    }
}

fn check_known(what: &str, list: &str, name: &str, known: &[String]) -> Result<(), String> {
    if known.iter().any(|k| k == name) {
        Ok(())
    } else {
        Err(format!(
            "{what} « {name} » inconnu ; {list} : {}",
            known.join(", ")
        ))
    }
}

/// Traductions du jeu, lisibles par `i18n.t`.
#[derive(Resource, Debug, Clone)]
pub struct ScriptI18n(pub Translator);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edges_survive_until_tick() {
        let mut a = ScriptActions::new(["jump".to_owned()]);
        a.record("jump", true, 1.0);
        a.record("jump", true, 1.0);
        assert!(a.just_pressed("jump") && a.pressed("jump"));
        a.end_tick();
        assert!(!a.just_pressed("jump") && a.pressed("jump"));
        // Appui puis relâchement entre deux ticks : les deux fronts sont vus.
        a.record("jump", false, 0.0);
        a.record("jump", true, 1.0);
        a.record("jump", false, 0.0);
        assert!(a.just_pressed("jump") && a.just_released("jump") && !a.pressed("jump"));
    }

    #[test]
    fn players_have_their_own_actions_and_context() {
        let mut a = ScriptActions::new(["fire".to_owned()]);
        a.set_known(
            ["fire".to_owned()],
            ["on_foot".to_owned(), "driving".to_owned()],
            Some("on_foot".to_owned()),
        );
        a.set_player_count(2);
        a.player_mut(2).unwrap().record("fire", true, 1.0);
        a.player_mut(2).unwrap().record_motion("fire", 2.0);
        a.player_mut(2).unwrap().record_motion("fire", 1.5);
        assert!(!a.pressed("fire") && a.player(2).unwrap().just_pressed("fire"));
        assert_eq!(a.player(2).unwrap().motion("fire"), 3.5);
        a.set_context(2, "driving").unwrap();
        let two = a.player(2).unwrap();
        assert!(!two.pressed("fire") && two.just_released("fire"));
        assert_eq!(two.context.as_deref(), Some("driving"));
        assert_eq!(a.player(1).unwrap().context.as_deref(), Some("on_foot"));
        a.end_tick();
        assert_eq!(a.player(2).unwrap().motion("fire"), 0.0);
        assert!(a.player(3).unwrap_err().contains("2 joueur(s)"));
        assert!(a.player(0).is_err());
        let err = a.set_context(1, "nage").unwrap_err();
        assert!(err.contains("driving, on_foot"), "{err}");
        a.reset_session();
        assert_eq!(a.player(2).unwrap().context.as_deref(), Some("on_foot"));
    }

    /// Phase 111 : une partie rejouée retrouve tous les joueurs, leur contexte et le mixage.
    #[test]
    fn state_survives_a_session_file() {
        let mut a = ScriptActions::new(["fire".to_owned()]);
        a.set_player_count(2);
        a.player_mut(2).unwrap().record("fire", true, 1.0);
        a.player_mut(2).unwrap().record_motion("fire", 2.5);
        let text = serde_json::to_string(&a).unwrap();
        assert_eq!(serde_json::from_str::<ScriptActions>(&text).unwrap(), a);

        let mut q = ScriptAudio::default();
        q.push(AudioRequest::Mix {
            mix: Some("pause".into()),
            fade_secs: None,
        });
        let text = serde_json::to_string(&q).unwrap();
        let mut replayed = ScriptAudio::default();
        replayed.push(AudioRequest::StopMusic);
        replayed.restore(serde_json::from_str(&text).unwrap());
        assert_eq!(replayed.mix(), Some("pause"));
        assert_eq!(replayed.pending(), [AudioRequest::StopMusic]);
    }

    #[test]
    fn audio_queue_keeps_volumes() {
        let mut q = ScriptAudio::default();
        q.push(AudioRequest::Volume {
            bus: "music".into(),
            volume: 2.0,
        });
        assert_eq!(q.volume("music"), Some(1.0));
        assert_eq!(q.drain().len(), 1);
        assert!(q.pending().is_empty());
    }
}
