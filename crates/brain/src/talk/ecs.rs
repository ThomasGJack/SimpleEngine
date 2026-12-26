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

use se_command::{EntityId, entity_by_id, existing_ids};
use se_ecs::component::Component;
use se_ecs::resource::Resource;
use se_ecs::world::World;
use se_ecs::{ComponentRegistry, EcsError};
use se_script::{ApiFunction, ApiSpec, ScriptExtensions, api};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::file::load_talk;
use super::infer::{GenOptions, Talker};
use super::recall::{Recollection, choose, faithful};
use super::world::{Intent, Persona, TalkWorld, Turn};
use crate::machine::{MachineProfile, TalkTier, choose_tier};

/// PNJ qui parle avec un modèle de dialogue.
#[derive(Component, Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TalkNpc {
    /// Chemin du `.setalk`, relatif à la racine du projet.
    pub model: String,
    /// Fiche (nom, métier, caractère, boutique, quêtes proposées).
    pub persona: Persona,
    /// Phase 69 : répliques écrites dites quand le modèle n'est pas utilisable (machine
    /// trop lente, modèle absent, dialogues IA désactivés).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub written: Vec<String>,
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

/// Ce qu'un PNJ apporte à une conversation : ses souvenirs, le plus marquant d'abord, et son
/// humeur envers celui qui parle (un trait de caractère mis en avant).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TalkContext {
    /// Souvenirs.
    pub memories: Vec<Recollection>,
    /// Trait qui passe devant les autres (« méfiant » envers un voleur).
    pub attitude: Option<String>,
}

/// D'où viennent les souvenirs d'un PNJ (phase 163) : posé par le système qui les tient.
#[derive(Resource, Clone, Copy)]
pub struct TalkMemories(
    /// `(monde, PNJ, celui qui parle)`.
    pub fn(&mut World, EntityId, EntityId) -> TalkContext,
);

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
    /// Phase 69 : modèle « micro » des petites machines (relatif à la racine ; vide :
    /// aucun).
    pub micro_model: String,
    /// Phase 69 : niveau imposé (`None` : choisi automatiquement d'après la machine et la
    /// vitesse mesurée, voir [`crate::machine::choose_tier`]).
    pub tier: Option<TalkTier>,
}

impl Default for TalkSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            min_words_per_s: 15.0,
            memory_turns: 2,
            micro_model: String::new(),
            tier: None,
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
    tier: Option<TalkTier>,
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
        self.tier = None;
    }

    /// Niveau de dialogue déjà choisi pour cette machine.
    #[must_use]
    pub fn tier(&self) -> Option<TalkTier> {
        self.tier
    }

    /// Choisit (une fois) le niveau de dialogue de cette machine : profil, vitesse du petit
    /// modèle `petit` et du micro `settings.micro_model` s'il existe.
    pub fn decide_tier(&mut self, petit: &str, settings: &TalkSettings) -> TalkTier {
        if let Some(t) = settings.tier {
            return t;
        }
        if let Some(t) = self.tier {
            return t;
        }
        let mut measure = |rel: &str| -> Option<f32> {
            if rel.is_empty() {
                return None;
            }
            let t = self.get(rel).ok()?;
            Some(self.speed(rel, &t))
        };
        let petit_wps = measure(petit);
        let micro = settings.micro_model.clone();
        let micro_wps = measure(&micro);
        let tier = choose_tier(
            &MachineProfile::detect(),
            petit_wps,
            micro_wps,
            settings.min_words_per_s,
        );
        self.tier = Some(tier);
        tier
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
    /// Modèle utilisé (vide pour les dialogues écrits).
    #[serde(default)]
    pub model: String,
    /// Niveau de dialogue de cette machine (`ecrit`, `micro`, `petit`).
    #[serde(default)]
    pub tier: String,
}

/// Garde l'intention seulement si le monde la permet (décision du serveur).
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
    let answer = answer(world, npc, player, text)?;
    // Le visage suit la réponse, sans rien animer (phase 200).
    if let Ok(entity) = entity_by_id(world, npc)
        && !answer.text.is_empty()
    {
        se_character::say(world, entity, &se_character::Line::new(&answer.text))?;
    }
    Ok(answer)
}

/// Réponse du PNJ, sans son visage.
fn answer(
    world: &mut World,
    npc: EntityId,
    player: EntityId,
    text: &str,
) -> Result<TalkAnswer, String> {
    let entity = entity_by_id(world, npc).map_err(|_| entity_error(world, npc))?;
    let Some(mut talk) = world.entity(entity).get::<TalkNpc>().cloned() else {
        return Err(format!(
            "entité {npc} sans composant TalkNpc : ajoutez-le (outil MCP talk_set_persona)"
        ));
    };
    let settings = world
        .get_resource::<TalkSettings>()
        .cloned()
        .unwrap_or_default();
    let context = match world.get_resource::<TalkMemories>().copied() {
        Some(source) => (source.0)(world, npc, player),
        None => TalkContext::default(),
    };
    if let Some(a) = context.attitude {
        talk.persona.traits.retain(|t| *t != a);
        talk.persona.traits.insert(0, a);
    }
    let turns: Vec<Turn> = world
        .entity(entity)
        .get::<TalkMemory>()
        .and_then(|m| m.turns.get(&player.0).cloned())
        .unwrap_or_default();
    let recalled = choose(&context.memories, text, &turns).map(|i| context.memories[i].clone());
    // Réplique écrite choisie par la question (même question → même réplique).
    let line = if let Some(r) = &recalled {
        // Même sans modèle, il raconte ce qu'il sait.
        r.sentence()
    } else if talk.written.is_empty() {
        String::new()
    } else {
        let h = text
            .bytes()
            .fold(npc.0, |h, b| h.wrapping_mul(31).wrapping_add(u64::from(b)));
        talk.written[(h % talk.written.len() as u64) as usize].clone()
    };
    let written = |reason: String| TalkAnswer {
        source: TalkSource::Ecrit,
        text: line.clone(),
        proposed: Intent::Aucune,
        accepted: None,
        reason,
        first_sentence_s: 0.0,
        words_per_s: 0.0,
        model: String::new(),
        tier: TalkTier::Ecrit.as_str().to_owned(),
    };
    if !settings.enabled {
        return Ok(written(
            "dialogues IA désactivés (TalkSettings.enabled)".into(),
        ));
    }
    let mut lore = world
        .get_resource::<TalkLore>()
        .map(|l| l.0.clone())
        .unwrap_or_default();
    lore.memories = context.memories;
    let memory = turns;
    let Some(mut lib) = world.remove_resource::<TalkLibrary>() else {
        return Ok(written("aucune TalkLibrary installée".into()));
    };
    // Phase 69 : niveau choisi une fois pour cette machine (micro, petit ou écrit).
    let tier = lib.decide_tier(&talk.model, &settings);
    let model = match tier {
        TalkTier::Petit => talk.model.clone(),
        TalkTier::Micro => settings.micro_model.clone(),
        TalkTier::Ecrit => String::new(),
    };
    let talker = if model.is_empty() {
        None
    } else {
        lib.get(&model).ok()
    };
    // Modèles absents (avant de rendre la bibliothèque) : message lisible.
    let missing: Vec<String> = [talk.model.as_str(), settings.micro_model.as_str()]
        .into_iter()
        .filter(|m| talker.is_none() && !m.is_empty() && lib.get(m).is_err())
        .map(str::to_owned)
        .collect();
    world.insert_resource(lib);
    let Some(talker) = talker else {
        return Ok(written(if missing.is_empty() {
            format!(
                "machine trop lente pour les modèles de dialogue (minimum {:.1} mots/s) : \
                 dialogues écrits",
                settings.min_words_per_s
            )
        } else {
            format!("modèle indisponible : {}", missing.join(", "))
        }));
    };
    // Même question, même tour → même réponse (graine tirée du contexte).
    let seed = npc.0.wrapping_mul(0x9E37_79B9).wrapping_add(player.0) ^ memory.len() as u64;
    let opts = GenOptions {
        seed,
        ..GenOptions::default()
    };
    let mut r = talker.reply(&talk.persona, &lore, &memory, text, &opts, |_| {});
    // Le modèle choisit le ton, jamais les faits.
    let mut kept = String::new();
    if let Some(m) = &recalled
        && !faithful(m, &r.text)
    {
        r.text = m.sentence();
        kept = "souvenir dit mot pour mot : le modèle s'en écartait".into();
    }
    let (accepted, reason) = match validate_intent(&talk.persona, &lore, &r.intent) {
        Ok(i) => (Some(i), kept),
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
        model,
        tier: tier.as_str().to_owned(),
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

/// Description de `talk.ask` (phase 136).
const ASK: ApiSpec = api(
    "talk",
    "ask",
    &[("args", "{npc: EntityId, player: EntityId, text: string}")],
    "{source: string, text: string, proposed: any, accepted: any?, reason: string, first_sentence_s: number, words_per_s: number, model: string, tier: string}",
    "Pose une question à un PNJ (composant TalkNpc) et renvoie sa réponse. source = \"ecrit\" quand une réplique écrite est utilisée.",
    "local client = entity.create({ Name = \"Client\" })\ntalk.configure({ enabled = false }) -- répliques écrites seulement\nentity.set(self, \"TalkNpc\", { written = { \"Bonjour, voyageur.\" } })\nlocal reponse = talk.ask({ npc = self, player = client, text = \"Bonjour !\" })\nlog.info(reponse.text)",
);

/// Description de `talk.reload` (phase 136).
const RELOAD: ApiSpec = api(
    "talk",
    "reload",
    &[("args", "{prefix: string?}?")],
    "{reloaded: {string}}",
    "Relit sur le disque les modèles de dialogue dont le chemin commence par prefix (tous par défaut).",
    "log.info(#talk.reload({ prefix = \"talk/\" }).reloaded, \"modèle(s) relu(s)\")",
);

/// Description de `talk.configure` (phase 136).
const CONFIGURE: ApiSpec = api(
    "talk",
    "configure",
    &[(
        "args",
        "{micro_model: string?, min_words_per_s: number?, enabled: boolean?, tier: string?}",
    )],
    "{micro_model: string, tier: string}",
    "Règle les dialogues générés. tier : \"auto\", \"petit\", \"micro\" ou \"ecrit\" (répliques écrites seulement).",
    "local reglages = talk.configure({ tier = \"auto\", min_words_per_s = 15 })\nlog.info(reglages.tier)",
);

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
    let _ = ext.add_described(ApiFunction::from(&ASK), call);
    // Phase 69 : `talk.reload({prefix = "ma-ressource/"})` relit les modèles changés.
    let reload = Arc::new(|world: &mut World, _: &ComponentRegistry, args: Value| {
        let prefix = args
            .get("prefix")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let mut forgotten = Vec::new();
        if let Some(mut lib) = world.get_resource_mut::<TalkLibrary>() {
            for rel in lib.loaded() {
                if rel.starts_with(&prefix) {
                    lib.forget(&rel);
                    forgotten.push(rel);
                }
            }
        }
        Ok(json!({ "reloaded": forgotten }))
    });
    let _ = ext.add_described(ApiFunction::from(&RELOAD), reload);
    // Phase 69 : `talk.configure({micro_model = "…", min_words_per_s = 15, tier = "auto"})`.
    let configure = Arc::new(|world: &mut World, _: &ComponentRegistry, args: Value| {
        let mut s = world
            .get_resource::<TalkSettings>()
            .cloned()
            .unwrap_or_default();
        if let Some(m) = args.get("micro_model").and_then(Value::as_str) {
            s.micro_model = m.to_owned();
        }
        if let Some(w) = args.get("min_words_per_s").and_then(Value::as_f64) {
            s.min_words_per_s = w as f32;
        }
        if let Some(e) = args.get("enabled").and_then(Value::as_bool) {
            s.enabled = e;
        }
        match args.get("tier").and_then(Value::as_str) {
            None | Some("auto") => {}
            Some(t) => {
                s.tier = Some(serde_json::from_value(json!(t)).map_err(|_| {
                    format!(
                        "talk.configure : tier « {t} » inconnu ; permis : auto, petit, micro, ecrit"
                    )
                })?);
            }
        }
        let tier = s.tier.map_or("auto", TalkTier::as_str);
        let out = json!({ "micro_model": s.micro_model, "tier": tier });
        world.insert_resource(s);
        if let Some(mut lib) = world.get_resource_mut::<TalkLibrary>() {
            lib.tier = None;
        }
        Ok(out)
    });
    let _ = ext.add_described(ApiFunction::from(&CONFIGURE), configure);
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
