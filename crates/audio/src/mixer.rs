//! Console de mixage du projet (phase 128), en texte : `assets/audio/mixer.toml`.
//!
//! ```toml
//! version = 1
//! default_mix = "game"
//!
//! [limiter]
//! ceiling_db = -1.0
//!
//! [[buses]]
//! name = "footsteps"
//! parent = "effects"      # suit aussi le volume des effets
//! volume = 0.8
//!
//! [[ducking]]             # la musique baisse sous la voix
//! trigger = "voice"
//! targets = ["music", "ambience"]
//! amount_db = -10.0
//!
//! [[mixes]]               # réglages d'un état du jeu
//! name = "menu"
//! fade_secs = 0.4
//! volumes = { effects = 0.2, ambience = 0.2 }
//! ```
//!
//! Tout est facultatif : sans fichier, les six bus standard existent, la musique et l'ambiance
//! baissent sous la voix et le limiteur protège la sortie.
//!
//! Le mixage demandé vit dans la ressource ECS [`MixDirector`] : scripts (`audio.set_mix`) et
//! outils MCP la modifient, la boucle audio l'applique.

use std::collections::BTreeMap;
use std::path::Path;

use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::{AudioError, Bus, LimiterConfig};

/// Version actuelle du format `mixer.toml`.
pub const MIXER_CONFIG_VERSION: u32 = 1;

/// Chemin par défaut de la console, relatif aux assets.
pub const MIXER_CONFIG_FILE: &str = "audio/mixer.toml";

/// Nombre maximal de bus (standard compris).
pub const MAX_BUSES: usize = 64;

/// Volume maximal d'un bus dans la console : +12 dB, le limiteur protège la sortie.
pub const MAX_BUS_GAIN: f32 = 4.0;

fn one() -> f32 {
    1.0
}

fn is_zero(v: &f32) -> bool {
    *v == 0.0
}

/// Un bus de la console.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BusConfig {
    /// Nom (ex. « footsteps »).
    pub name: String,
    /// Volume de base (1.0 = inchangé, jusqu'à [`MAX_BUS_GAIN`]).
    #[serde(default = "one")]
    pub volume: f32,
    /// Bus dont le volume s'applique aussi à celui-ci.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// Coupe les graves sous cette fréquence (Hz) ; 0 = rien.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub low_cut_hz: f32,
    /// Coupe les aigus au-dessus de cette fréquence (Hz) ; 0 = rien.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub high_cut_hz: f32,
}

impl BusConfig {
    /// Bus sans filtre, au volume normal.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            volume: 1.0,
            parent: None,
            low_cut_hz: 0.0,
            high_cut_hz: 0.0,
        }
    }
}

/// « Les bus `targets` baissent tant que `trigger` s'entend. »
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DuckingConfig {
    /// Bus déclencheur (avec ses sous-bus).
    pub trigger: String,
    /// Bus atténués (avec leurs sous-bus).
    pub targets: Vec<String>,
    /// Atténuation en dB (négatif).
    #[serde(default = "DuckingConfig::default_amount")]
    pub amount_db: f32,
    /// Niveau du déclencheur (dBFS) à partir duquel la règle agit.
    #[serde(default = "DuckingConfig::default_threshold")]
    pub threshold_db: f32,
    /// Durée de la baisse (s).
    #[serde(default = "DuckingConfig::default_attack")]
    pub attack_secs: f32,
    /// Maintien après le dernier son (s) : évite de remonter entre deux mots.
    #[serde(default = "DuckingConfig::default_hold")]
    pub hold_secs: f32,
    /// Durée de la remontée (s).
    #[serde(default = "DuckingConfig::default_release")]
    pub release_secs: f32,
}

impl DuckingConfig {
    fn default_amount() -> f32 {
        -10.0
    }
    fn default_threshold() -> f32 {
        -45.0
    }
    fn default_attack() -> f32 {
        0.15
    }
    fn default_hold() -> f32 {
        0.4
    }
    fn default_release() -> f32 {
        0.8
    }

    /// Règle aux réglages par défaut (−10 dB).
    #[must_use]
    pub fn new(trigger: impl Into<String>, targets: Vec<String>) -> Self {
        Self {
            trigger: trigger.into(),
            targets,
            amount_db: Self::default_amount(),
            threshold_db: Self::default_threshold(),
            attack_secs: Self::default_attack(),
            hold_secs: Self::default_hold(),
            release_secs: Self::default_release(),
        }
    }
}

/// Réglages d'un état du jeu (menu, pause, combat…).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MixConfig {
    /// Nom (ex. « menu »).
    pub name: String,
    /// Durée du fondu vers cet état (s).
    #[serde(default = "MixConfig::default_fade")]
    pub fade_secs: f32,
    /// État de musique dynamique (`music.toml`) qui choisit ce mixage tout seul.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub music_state: Option<String>,
    /// Volume par bus, multiplié au volume de base ; un bus absent garde 1.0.
    #[serde(default)]
    pub volumes: BTreeMap<String, f32>,
}

impl MixConfig {
    fn default_fade() -> f32 {
        0.5
    }

    /// Mixage nommé, avec ses volumes.
    #[must_use]
    pub fn new(name: impl Into<String>, volumes: &[(&str, f32)]) -> Self {
        Self {
            name: name.into(),
            fade_secs: Self::default_fade(),
            music_state: None,
            volumes: volumes.iter().map(|(b, v)| ((*b).to_owned(), *v)).collect(),
        }
    }
}

/// Volume des sons du monde, calculés d'après la matière des objets (0 : coupés).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WorldMix {
    /// Objets qui se cognent.
    pub impacts: f32,
    /// Objets qui glissent ou roulent, et gaz qui s'échappe.
    pub frictions: f32,
    /// Pas des personnages.
    pub steps: f32,
    /// Objets qui cassent, et explosions.
    pub breaks: f32,
}

impl Default for WorldMix {
    fn default() -> Self {
        Self {
            impacts: 1.0,
            frictions: 1.0,
            steps: 1.0,
            breaks: 1.0,
        }
    }
}

/// Contenu de `mixer.toml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MixerConfig {
    /// Version du format.
    pub version: u32,
    /// Mixage appliqué quand aucun autre n'est demandé.
    #[serde(default = "default_mix")]
    pub default_mix: String,
    /// Limiteur de sortie.
    #[serde(default)]
    pub limiter: LimiterConfig,
    /// Bus ; les bus standard absents du fichier sont ajoutés avec leurs réglages par défaut.
    #[serde(default)]
    pub buses: Vec<BusConfig>,
    /// Atténuations ; clé absente = règles par défaut, `ducking = []` = aucune.
    #[serde(default = "default_ducking")]
    pub ducking: Vec<DuckingConfig>,
    /// États du jeu ; clé absente = `game`, `menu`, `pause`, `cinematic`.
    #[serde(default = "default_mixes")]
    pub mixes: Vec<MixConfig>,
    /// Sons du monde : chocs, frottements, pas et casses.
    #[serde(default)]
    pub world: WorldMix,
}

fn default_mix() -> String {
    "game".to_owned()
}

fn default_buses() -> Vec<BusConfig> {
    Bus::ALL
        .map(|b| {
            let mut bus = BusConfig::new(b.name());
            if b == Bus::Radio {
                bus.low_cut_hz = 300.0;
                bus.high_cut_hz = 4000.0;
            }
            bus
        })
        .to_vec()
}

fn default_ducking() -> Vec<DuckingConfig> {
    vec![DuckingConfig::new(
        "voice",
        vec!["music".to_owned(), "ambience".to_owned()],
    )]
}

fn default_mixes() -> Vec<MixConfig> {
    vec![
        MixConfig::new("game", &[]),
        MixConfig::new("menu", &[("effects", 0.25), ("ambience", 0.25)]),
        MixConfig::new(
            "pause",
            &[
                ("music", 0.4),
                ("effects", 0.0),
                ("ambience", 0.0),
                ("voice", 0.0),
                ("radio", 0.0),
            ],
        ),
        MixConfig::new("cinematic", &[("effects", 0.7), ("ambience", 0.7)]),
    ]
}

impl Default for MixerConfig {
    fn default() -> Self {
        Self {
            version: MIXER_CONFIG_VERSION,
            default_mix: default_mix(),
            limiter: LimiterConfig::default(),
            buses: default_buses(),
            ducking: default_ducking(),
            mixes: default_mixes(),
            world: WorldMix::default(),
        }
    }
}

fn join<'a>(names: impl Iterator<Item = &'a str>) -> String {
    let list: Vec<&str> = names.collect();
    if list.is_empty() {
        "(aucun)".to_owned()
    } else {
        list.join(", ")
    }
}

fn in_range(what: &str, value: f32, min: f32, max: f32) -> Result<(), String> {
    if (min..=max).contains(&value) {
        Ok(())
    } else {
        Err(format!(
            "{what} = {value} hors limites (de {min} à {max} attendu)"
        ))
    }
}

impl MixerConfig {
    /// Lit une console depuis son texte TOML, complète les bus standard et vérifie le tout.
    ///
    /// # Errors
    /// Message lisible : ligne fautive, ou ce qui manque et ce qui existe.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut config: Self = toml::from_str(text).map_err(|e| e.to_string())?;
        let missing: Vec<BusConfig> = default_buses()
            .into_iter()
            .filter(|b| config.bus(&b.name).is_none())
            .collect();
        config.buses.extend(missing);
        config.validate()?;
        Ok(config)
    }

    /// Lit et vérifie un fichier `mixer.toml`.
    ///
    /// # Errors
    /// [`AudioError::Mixer`] si le fichier manque, est mal formé ou incohérent.
    pub fn load(path: &Path) -> Result<Self, AudioError> {
        std::fs::read_to_string(path)
            .map_err(|e| e.to_string())
            .and_then(|text| Self::parse(&text))
            .map_err(|reason| AudioError::Mixer {
                path: path.to_path_buf(),
                reason,
            })
    }

    /// Console du projet, ou celle par défaut si le fichier n'existe pas.
    ///
    /// # Errors
    /// Voir [`Self::load`].
    pub fn load_or_default(assets: &Path) -> Result<Self, AudioError> {
        let path = assets.join(MIXER_CONFIG_FILE);
        if path.exists() {
            Self::load(&path)
        } else {
            Ok(Self::default())
        }
    }

    /// Texte TOML de la console, vérifiée.
    ///
    /// # Errors
    /// Message lisible si la console est incohérente.
    pub fn to_toml(&self) -> Result<String, String> {
        self.validate()?;
        toml::to_string_pretty(self).map_err(|e| e.to_string())
    }

    /// Un bus par nom.
    #[must_use]
    pub fn bus(&self, name: &str) -> Option<&BusConfig> {
        self.buses.iter().find(|b| b.name == name)
    }

    /// Un mixage par nom.
    #[must_use]
    pub fn mix(&self, name: &str) -> Option<&MixConfig> {
        self.mixes.iter().find(|m| m.name == name)
    }

    /// Noms des bus, séparés par des virgules.
    #[must_use]
    pub fn bus_names(&self) -> String {
        join(self.buses.iter().map(|b| b.name.as_str()))
    }

    /// Noms des mixages, séparés par des virgules.
    #[must_use]
    pub fn mix_names(&self) -> String {
        join(self.mixes.iter().map(|m| m.name.as_str()))
    }

    /// Le bus et tous ses ancêtres, du plus proche au plus lointain.
    pub(crate) fn chain<'a>(&'a self, name: &'a str) -> impl Iterator<Item = &'a BusConfig> {
        std::iter::successors(self.bus(name), |b| {
            b.parent.as_deref().and_then(|p| self.bus(p))
        })
        .take(MAX_BUSES)
    }

    /// Vérifie la cohérence de la console.
    ///
    /// # Errors
    /// Message lisible décrivant le problème et ce qui existe.
    pub fn validate(&self) -> Result<(), String> {
        if self.version != MIXER_CONFIG_VERSION {
            return Err(format!(
                "version {} non prise en charge (attendue : {MIXER_CONFIG_VERSION})",
                self.version
            ));
        }
        in_range("limiter.ceiling_db", self.limiter.ceiling_db, -24.0, 0.0)?;
        in_range("limiter.release_secs", self.limiter.release_secs, 0.01, 5.0)?;
        let world = &self.world;
        in_range("world.impacts", world.impacts, 0.0, 4.0)?;
        in_range("world.frictions", world.frictions, 0.0, 4.0)?;
        in_range("world.steps", world.steps, 0.0, 4.0)?;
        in_range("world.breaks", world.breaks, 0.0, 4.0)?;
        if self.buses.len() > MAX_BUSES {
            return Err(format!(
                "{} bus : {MAX_BUSES} au plus, bus standard compris",
                self.buses.len()
            ));
        }
        for (i, b) in self.buses.iter().enumerate() {
            let valid = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_';
            if b.name.is_empty() || !b.name.chars().all(valid) {
                return Err(format!(
                    "nom de bus « {} » refusé : minuscules, chiffres et _ (ex. « footsteps »)",
                    b.name
                ));
            }
            if self.buses[..i].iter().any(|o| o.name == b.name) {
                return Err(format!("bus « {} » défini deux fois", b.name));
            }
            let what = |field: &str| format!("bus « {} » : {field}", b.name);
            in_range(&what("volume"), b.volume, 0.0, MAX_BUS_GAIN)?;
            in_range(&what("low_cut_hz"), b.low_cut_hz, 0.0, 20_000.0)?;
            in_range(&what("high_cut_hz"), b.high_cut_hz, 0.0, 20_000.0)?;
            if b.high_cut_hz > 0.0 && b.low_cut_hz >= b.high_cut_hz {
                return Err(format!(
                    "bus « {} » : low_cut_hz ({}) doit être sous high_cut_hz ({}), sinon rien ne passe",
                    b.name, b.low_cut_hz, b.high_cut_hz
                ));
            }
            if let Some(parent) = &b.parent {
                self.known_bus(parent, &what("parent"))?;
                if self.chain(&b.name).skip(1).any(|a| a.name == b.name) {
                    return Err(format!(
                        "bus « {} » : il est son propre parent (boucle par « {parent} »)",
                        b.name
                    ));
                }
            }
        }
        for d in &self.ducking {
            self.known_bus(&d.trigger, "ducking.trigger")?;
            for t in &d.targets {
                self.known_bus(t, "ducking.targets")?;
                if self.is_inside(t, &d.trigger) || self.is_inside(&d.trigger, t) {
                    return Err(format!(
                        "ducking : « {} » ne peut pas s'atténuer lui-même (cible « {t} »)",
                        d.trigger
                    ));
                }
            }
            if d.targets.is_empty() {
                return Err(format!(
                    "ducking « {} » : aucune cible ; bus : {}",
                    d.trigger,
                    self.bus_names()
                ));
            }
            in_range("ducking.amount_db", d.amount_db, -60.0, 0.0)?;
            in_range("ducking.threshold_db", d.threshold_db, -90.0, 0.0)?;
            for (what, v) in [
                ("ducking.attack_secs", d.attack_secs),
                ("ducking.hold_secs", d.hold_secs),
                ("ducking.release_secs", d.release_secs),
            ] {
                in_range(what, v, 0.0, 30.0)?;
            }
        }
        for (i, m) in self.mixes.iter().enumerate() {
            if m.name.trim().is_empty() {
                return Err(format!("le mixage n° {} n'a pas de nom", i + 1));
            }
            if self.mixes[..i].iter().any(|o| o.name == m.name) {
                return Err(format!("mixage « {} » défini deux fois", m.name));
            }
            in_range(
                &format!("mixage « {} » : fade_secs", m.name),
                m.fade_secs,
                0.0,
                60.0,
            )?;
            for (bus, v) in &m.volumes {
                self.known_bus(bus, &format!("mixage « {} »", m.name))?;
                in_range(
                    &format!("mixage « {} » : {bus}", m.name),
                    *v,
                    0.0,
                    MAX_BUS_GAIN,
                )?;
            }
        }
        if self.mix(&self.default_mix).is_none() {
            return Err(format!(
                "default_mix « {} » absent ; mixages : {}",
                self.default_mix,
                self.mix_names()
            ));
        }
        Ok(())
    }

    fn known_bus(&self, name: &str, what: &str) -> Result<(), String> {
        if self.bus(name).is_some() {
            Ok(())
        } else {
            Err(format!(
                "{what} : bus « {name} » inconnu ; bus : {}",
                self.bus_names()
            ))
        }
    }

    /// `true` si `bus` est `ancestor` ou un de ses sous-bus.
    pub(crate) fn is_inside(&self, bus: &str, ancestor: &str) -> bool {
        self.chain(bus).any(|b| b.name == ancestor)
    }
}

/// Mixage demandé par le jeu.
#[derive(Resource, Debug, Clone, Default)]
pub struct MixDirector {
    config: MixerConfig,
    requested: Option<String>,
    fade: Option<f32>,
    revision: u64,
}

impl MixDirector {
    /// Chef de mixage pour une console.
    #[must_use]
    pub fn new(config: MixerConfig) -> Self {
        Self {
            config,
            ..Self::default()
        }
    }

    /// Console actuelle.
    #[must_use]
    pub fn config(&self) -> &MixerConfig {
        &self.config
    }

    /// Compteur de changements de la console (rechargement à chaud).
    #[must_use]
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Remplace la console ; le mixage demandé est gardé s'il existe encore.
    pub fn set_config(&mut self, config: MixerConfig) {
        if self
            .requested
            .as_ref()
            .is_some_and(|m| config.mix(m).is_none())
        {
            self.requested = None;
        }
        self.config = config;
        self.revision += 1;
    }

    /// Demande un mixage ; `fade_secs` remplace le fondu du fichier.
    ///
    /// # Errors
    /// [`AudioError::UnknownMix`] avec la liste des mixages.
    pub fn request(&mut self, name: &str, fade_secs: Option<f32>) -> Result<(), AudioError> {
        if self.config.mix(name).is_none() {
            return Err(AudioError::UnknownMix {
                name: name.to_owned(),
                known: self.config.mix_names(),
            });
        }
        self.requested = Some(name.to_owned());
        self.fade = fade_secs.map(|s| s.clamp(0.0, 60.0));
        Ok(())
    }

    /// Rend la main : mixage de l'état musical, sinon celui par défaut.
    pub fn release(&mut self, fade_secs: Option<f32>) {
        self.requested = None;
        self.fade = fade_secs.map(|s| s.clamp(0.0, 60.0));
    }

    /// Mixage demandé explicitement.
    #[must_use]
    pub fn requested(&self) -> Option<&str> {
        self.requested.as_deref()
    }

    /// Mixage à appliquer et durée du fondu : la demande, sinon celui lié à l'état musical,
    /// sinon celui par défaut.
    #[must_use]
    pub fn desired(&self, music_state: Option<&str>) -> Option<(&str, f32)> {
        let by_music = || {
            let state = music_state?;
            self.config
                .mixes
                .iter()
                .find(|m| m.music_state.as_deref() == Some(state))
        };
        let mix = self
            .requested
            .as_deref()
            .and_then(|m| self.config.mix(m))
            .or_else(by_music)
            .or_else(|| self.config.mix(&self.config.default_mix))?;
        Some((mix.name.as_str(), self.fade.unwrap_or(mix.fade_secs)))
    }
}

/// Charge la console du projet dans la ressource [`MixDirector`] (celle par défaut si le
/// fichier est absent). Le mixage demandé est gardé au rechargement.
///
/// # Errors
/// [`AudioError::Mixer`] si le fichier existe mais est invalide ; la console en place reste.
pub fn load_mix_director(world: &mut World, assets: &Path) -> Result<(), AudioError> {
    let config = MixerConfig::load_or_default(assets)?;
    match world.get_resource_mut::<MixDirector>() {
        Some(director) if *director.config() == config => {}
        Some(mut director) => director.set_config(config),
        None => world.insert_resource(MixDirector::new(config)),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_file_is_completed_and_roundtrips() {
        let config = MixerConfig::parse(
            "version = 1\n[[buses]]\nname = \"footsteps\"\nparent = \"effects\"\nvolume = 0.5\n",
        )
        .unwrap();
        assert_eq!(config.buses.len(), 7);
        assert_eq!(config.ducking.len(), 1);
        assert!(config.mix("pause").is_some());
        assert!(config.is_inside("footsteps", "effects"));
        assert_eq!(
            MixerConfig::parse(&config.to_toml().unwrap()).unwrap(),
            config
        );
        assert!(
            MixerConfig::parse("version = 1\nducking = []\n")
                .unwrap()
                .ducking
                .is_empty()
        );
    }

    #[test]
    fn errors_say_what_is_wrong_and_what_exists() {
        for (text, expected) in [
            ("version = 9", "attendue : 1"),
            ("version = 1\ndefault_mix = \"x\"", "game, menu, pause"),
            (
                "version = 1\n[[buses]]\nname = \"a\"\nparent = \"zzz\"",
                "a, music, effects",
            ),
            (
                "version = 1\n[[buses]]\nname = \"a\"\nparent = \"b\"\n[[buses]]\nname = \"b\"\nparent = \"a\"",
                "boucle",
            ),
            (
                "version = 1\n[[buses]]\nname = \"a\"\nvolume = 9.0",
                "hors limites",
            ),
            (
                "version = 1\n[[buses]]\nname = \"a\"\nlow_cut_hz = 900\nhigh_cut_hz = 100",
                "rien ne passe",
            ),
            (
                "version = 1\n[[ducking]]\ntrigger = \"voice\"\ntargets = [\"voice\"]",
                "lui-même",
            ),
            (
                "version = 1\n[[mixes]]\nname = \"game\"\nvolumes = { pluie = 1.0 }",
                "« pluie » inconnu",
            ),
        ] {
            let err = MixerConfig::parse(text).unwrap_err();
            assert!(err.contains(expected), "{text} → {err}");
        }
    }

    #[test]
    fn request_beats_music_state_which_beats_default() {
        let mut config = MixerConfig::default();
        let mut combat = MixConfig::new("fight", &[("ambience", 0.3)]);
        combat.music_state = Some("combat".to_owned());
        config.mixes.push(combat);
        let mut d = MixDirector::new(config);
        assert_eq!(d.desired(None), Some(("game", 0.5)));
        assert_eq!(d.desired(Some("combat")), Some(("fight", 0.5)));
        d.request("pause", Some(0.1)).unwrap();
        assert_eq!(d.desired(Some("combat")), Some(("pause", 0.1)));
        d.release(None);
        assert_eq!(d.desired(Some("calme")), Some(("game", 0.5)));
        let err = d.request("boss", None).unwrap_err().to_string();
        assert!(err.contains("game, menu, pause, cinematic, fight"), "{err}");
    }
}
