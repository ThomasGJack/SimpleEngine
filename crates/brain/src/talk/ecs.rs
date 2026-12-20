//! Dialogues dans l'ECS : le PNJ porte sa fiche ([`TalkNpc`]) et sa mémoire courte par
//! joueur ([`TalkMemory`]) ; le lore et les quêtes sont une ressource ([`TalkLore`]) que le
//! jeu tient à jour. Au moment de répondre, tout est lu dans le monde.
//!
//! **Le serveur décide** : le modèle propose une intention, [`validate_intent`] ne la garde
//! que si elle est permise (quête existante et proposée par ce PNJ, article vendu). Si la
//! machine est trop lente ou le modèle absent, la réponse indique de basculer sur les
//! dialogues écrits (phase 49).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use bevy_ecs::component::Component;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;
use se_command::{EntityId, entity_by_id, existing_ids};
use se_ecs::{ComponentRegistry, EcsError};
use se_script::ScriptExtensions;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::file::load_talk;
use super::infer::{GenOptions, Talker};
use super::world::{Intent, Persona, TalkWorld, Turn};

/// PNJ qui parle avec un modèle de dialogue.
#[derive(Component, Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TalkNpc {
    /// Chemin du `.setalk`, relatif à la racine du projet.
    pub model: String,
    /// Fiche (nom, métier, caractère, boutique, quêtes proposées).
    pub persona: Persona,
}

/// Mémoire courte du PNJ, par joueur (derniers échanges). Vit dans l'ECS : un modèle
/// rechargé ne perd rien.
#[derive(Component, Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TalkMemory {
    /// Joueur (identifiant d'entité) → derniers échanges.
    pub turns: BTreeMap<u64, Vec<Turn>>,
}

/// Lore et quêtes connus des PNJ (tenus à jour par le jeu).
#[derive(Resource, Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct TalkLore(pub TalkWorld);

/// Réglages des dialogues IA.
#[derive(Resource, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TalkSettings {
    /// Dialogues IA actifs (sinon : dialogues écrits).
    pub enabled: bool,
    /// Vitesse minimale mesurée (mots par seconde) pour garder le modèle.
    pub min_words_per_s: f32,
    /// Échanges gardés par joueur.
    pub memory_turns: usize,
}

impl Default for TalkSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            min_words_per_s: 15.0,
            memory_turns: 2,
        }
    }
}

/// Modèles chargés et vitesse mesurée de cette machine.
#[derive(Resource, Debug, Default)]
pub struct TalkLibrary {
    /// Racine du projet.
    pub root: PathBuf,
    models: BTreeMap<String, Arc<Talker>>,
    speed: BTreeMap<String, f32>,
}

impl TalkLibrary {
    /// Bibliothèque pour un projet.
    #[must_use]
    pub fn new(root: &Path) -> Self {
        Self {
            root: root.to_path_buf(),
            ..Self::default()
        }
    }

    /// Ajoute un modèle déjà en mémoire (tests, éditeur).
    pub fn insert(&mut self, rel: &str, talker: Talker) {
        self.models.insert(rel.to_owned(), Arc::new(talker));
        self.speed.remove(rel);
    }

    /// Oublie un modèle (il sera relu au prochain usage : rechargement à chaud).
    pub fn forget(&mut self, rel: &str) {
        self.models.remove(rel);
        self.speed.remove(rel);
    }

    /// Modèles chargés.
    #[must_use]
    pub fn loaded(&self) -> Vec<String> {
        self.models.keys().cloned().collect()
    }

    /// Modèle (chargé au besoin).
    ///
    /// # Errors
    /// Fichier absent ou abîmé (message lisible).
    pub fn get(&mut self, rel: &str) -> Result<Arc<Talker>, String> {
        if let Some(t) = self.models.get(rel) {
            return Ok(t.clone());
        }
        let (_, talker) = load_talk(&self.root, rel).map_err(|e| e.to_string())?;
        let t = Arc::new(talker);
        self.models.insert(rel.to_owned(), t.clone());
        Ok(t)
    }

    /// Vitesse de génération de cette machine pour ce modèle (mesurée une fois, en mots
    /// par seconde, contexte compris).
    pub fn speed(&mut self, rel: &str, talker: &Talker) -> f32 {
        if let Some(&s) = self.speed.get(rel) {
            return s;
        }
        let start = Instant::now();
        let mut s = talker.model.session();
        let n = 48.min(talker.model.config.context);
        for i in 0..n {
            s.feed((i % 200) as u32 + 20, true);
        }
        // ≈ 1,3 jeton par mot en français avec notre tokeniseur.
        let words = n as f32 / 1.3;
        let speed = words / start.elapsed().as_secs_f32().max(1e-6);
        self.speed.insert(rel.to_owned(), speed);
        speed
    }
}

/// Origine d'une réponse.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TalkSource {
    /// Générée par le modèle maison.
    Modele,
    /// Le jeu doit utiliser ses dialogues écrits.
    Ecrit,
}

/// Réponse d'un PNJ, prête pour le jeu.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TalkAnswer {
    /// Origine.
    pub source: TalkSource,
    /// Texte (vide si `source = ecrit`).
    pub text: String,
    /// Intention proposée par le modèle.
    pub proposed: Intent,
    /// Intention retenue par le serveur (`None` si refusée).
    pub accepted: Option<Intent>,
    /// Raison du repli ou du refus.
    pub reason: String,
    /// Secondes jusqu'à la première phrase.
    pub first_sentence_s: f32,
    /// Mots par seconde.
    pub words_per_s: f32,
}

/// Garde l'intention seulement si le monde la permet (décision du serveur).
#[must_use]
pub fn validate_intent(
    persona: &Persona,
    world: &TalkWorld,
    intent: &Intent,
) -> Result<Intent, String> {
    match intent {
        Intent::Aucune | Intent::Refuser => Ok(intent.clone()),
        Intent::DonnerQuete { quete } => {
            if !world.quests.iter().any(|q| &q.id == quete) {
                return Err(format!("quête « {quete} » inexistante"));
            }
            if !persona.quests.contains(quete) {
                return Err(format!(
                    "{} ne propose pas la quête « {quete} » (quêtes : {})",
                    persona.name,
                    persona.quests.join(", ")
                ));
            }
            Ok(intent.clone())
        }
        Intent::Vendre { objet } => {
            if persona.shop.iter().any(|s| &s.item == objet) {
                Ok(intent.clone())
            } else {
                Err(format!("{} ne vend pas « {objet} »", persona.name))
            }
        }
    }
}

fn entity_error(world: &mut World, id: EntityId) -> String {
    let ids: Vec<String> = existing_ids(world)
        .iter()
        .take(20)
        .map(|i| i.0.to_string())
        .collect();
    format!(
        "entité {id} introuvable ; IDs existants : {}",
        ids.join(", ")
    )
}

/// Le joueur `player` dit `text` au PNJ `npc` : réponse ancrée sur le monde, mémoire mise à
/// jour, intention validée par le serveur.
///
/// # Errors
/// PNJ introuvable ou sans [`TalkNpc`].
pub fn talk_ask(
    world: &mut World,
    npc: EntityId,
    player: EntityId,
    text: &str,
) -> Result<TalkAnswer, String> {
    let entity = entity_by_id(world, npc).map_err(|_| entity_error(world, npc))?;
    let Some(talk) = world.entity(entity).get::<TalkNpc>().cloned() else {
        return Err(format!(
            "entité {npc} sans composant TalkNpc : ajoutez-le (outil MCP talk_set_persona)"
        ));
    };
    let settings = world
        .get_resource::<TalkSettings>()
        .cloned()
        .unwrap_or_default();
    let written = |reason: String| TalkAnswer {
        source: TalkSource::Ecrit,
        text: String::new(),
        proposed: Intent::Aucune,
        accepted: None,
        reason,
        first_sentence_s: 0.0,
        words_per_s: 0.0,
    };
    if !settings.enabled {
        return Ok(written(
            "dialogues IA désactivés (TalkSettings.enabled)".into(),
        ));
    }
    let lore = world
        .get_resource::<TalkLore>()
        .map(|l| l.0.clone())
        .unwrap_or_default();
    let memory: Vec<Turn> = world
        .entity(entity)
        .get::<TalkMemory>()
        .and_then(|m| m.turns.get(&player.0).cloned())
        .unwrap_or_default();
    let Some(mut lib) = world.remove_resource::<TalkLibrary>() else {
        return Ok(written("aucune TalkLibrary installée".into()));
    };
    let talker = match lib.get(&talk.model) {
        Ok(t) => t,
        Err(e) => {
            world.insert_resource(lib);
            return Ok(written(format!("modèle indisponible : {e}")));
        }
    };
    let speed = lib.speed(&talk.model, &talker);
    world.insert_resource(lib);
    if speed < settings.min_words_per_s {
        return Ok(written(format!(
            "machine trop lente : {speed:.1} mots/s mesurés, {:.1} demandés",
            settings.min_words_per_s
        )));
    }
    // Même question, même tour → même réponse (graine tirée du contexte).
    let seed = npc.0.wrapping_mul(0x9E37_79B9).wrapping_add(player.0) ^ memory.len() as u64;
    let opts = GenOptions {
        seed,
        ..GenOptions::default()
    };
    let r = talker.reply(&talk.persona, &lore, &memory, text, &opts, |_| {});
    let (accepted, reason) = match validate_intent(&talk.persona, &lore, &r.intent) {
        Ok(i) => (Some(i), String::new()),
        Err(e) => (None, e),
    };
    // Mémoire courte dans l'ECS.
    let keep = settings.memory_turns.max(1);
    let mut e = world.entity_mut(entity);
    let mut mem = e.get::<TalkMemory>().cloned().unwrap_or_default();
    let turns = mem.turns.entry(player.0).or_default();
    turns.push(Turn {
        player: text.to_owned(),
        npc: r.text.clone(),
    });
    let excess = turns.len().saturating_sub(keep);
    turns.drain(..excess);
    e.insert(mem);
    Ok(TalkAnswer {
        source: TalkSource::Modele,
        words_per_s: r.words_per_s(),
        first_sentence_s: r.first_sentence_s,
        text: r.text,
        proposed: r.intent,
        accepted,
        reason,
    })
}

/// Enregistre les composants de dialogue.
///
/// # Errors
/// Nom déjà pris par un autre type.
pub fn register_talk_components(registry: &mut ComponentRegistry) -> Result<(), EcsError> {
    if !registry.contains("TalkNpc") {
        registry.register::<TalkNpc>("TalkNpc")?;
    }
    if !registry.contains("TalkMemory") {
        registry.register::<TalkMemory>("TalkMemory")?;
    }
    Ok(())
}

/// Installe les ressources de dialogue (bibliothèque, lore, réglages) et l'API Luau
/// `talk.ask(pnj, joueur, texte)`.
pub fn install_talk(world: &mut World, root: &Path) {
    match world.get_resource_mut::<TalkLibrary>() {
        Some(mut lib) if lib.root != root => *lib = TalkLibrary::new(root),
        Some(_) => {}
        None => {
            world.insert_resource(TalkLibrary::new(root));
        }
    }
    if !world.contains_resource::<TalkLore>() {
        world.insert_resource(TalkLore::default());
    }
    if !world.contains_resource::<TalkSettings>() {
        world.insert_resource(TalkSettings::default());
    }
    let mut ext = world
        .remove_resource::<ScriptExtensions>()
        .unwrap_or_default();
    let call = Arc::new(|world: &mut World, _: &ComponentRegistry, args: Value| {
        let get = |k: &str, i: usize| {
            args.get(k)
                .or_else(|| args.get(i))
                .cloned()
                .unwrap_or(Value::Null)
        };
        let npc = get("npc", 0).as_u64().filter(|v| *v >= 1);
        let player = get("player", 1).as_u64().filter(|v| *v >= 1);
        let text = get("text", 2);
        let (Some(npc), Some(player), Some(text)) = (npc, player, text.as_str()) else {
            return Err("talk.ask : {npc = id, player = id, text = \"…\"} attendu".to_owned());
        };
        let a = talk_ask(world, EntityId(npc), EntityId(player), text)?;
        Ok(json!(a))
    });
    let _ = ext.add("talk", "ask", call);
    world.insert_resource(ext);
}

/// Installe les dialogues IA sur un moteur (composants + ressources + API Luau).
///
/// # Errors
/// Nom de composant déjà pris.
pub fn install_talk_engine(engine: &mut se_core::Engine, root: &Path) -> Result<(), EcsError> {
    register_talk_components(&mut engine.registry)?;
    install_talk(&mut engine.world, root);
    Ok(())
}
