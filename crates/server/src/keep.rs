//! Copie de la partie (phase 215) : un fichier que l'ami désigné tient à jour chez lui, pour
//! reprendre la partie si l'hôte coupe.
//!
//! Le serveur hébergé réécrit la copie environ deux fois par seconde (`--keep F`) ; le jeu de l'hôte
//! n'en envoie à l'ami que les lignes changées. Un autre serveur repart de là avec
//! `--take-over F` : même monde, même tick, et chaque joueur retrouve son personnage.
//!
//! | Ligne (clé, tabulation, JSON) | Contenu |
//! |---|---|
//! | `H` | version, tick, identifiants donnés, `last` : l'hôte s'est arrêté proprement |
//! | `O` | ordre de la scène, s'il diffère de celui des identifiants |
//! | `P<jeton>` | session d'un joueur : personnage entier, position, couleur |
//! | `E<identifiant>` | une entité, comme dans une scène |

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use se_core::{Derived, SCENE_VERSION, SceneEntity, Tick, scene_entities, set_parent_id};
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{ComponentRegistry, ComponentWatch, EntityId};
use se_net::{Player, PlayerSession, WORLD_IDS_FILE, WORLD_SAVE_FILE, WORLD_TICK_FILE, WorldIds};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::GameServer;

const VERSION: u32 = 1;
/// Rythme normal.
const EVERY: Duration = Duration::from_millis(500);
/// La copie ne prend pas plus d'un cinquantième du temps du serveur : un monde énorme est copié
/// moins souvent.
const SHARE: u32 = 50;

/// Composants d'un avatar que le serveur recrée lui-même, ou qui ne valent que pour la connexion
/// en cours.
const REBUILT: &[&str] = &["Name", "Model3d", "Sprite", "Parent", "Seated"];

#[derive(Debug, Serialize, Deserialize)]
struct Head {
    version: u32,
    tick: u64,
    ids: String,
    last: bool,
}

#[derive(Debug, Serialize, Deserialize)]
struct Seat {
    name: String,
    position: [f32; 2],
    color_index: u64,
    state: Value,
}

struct Seen {
    line: String,
    archetype: usize,
    parent: Option<u64>,
}

/// Écrit la copie de la partie.
pub struct Keep {
    path: PathBuf,
    watches: Vec<ComponentWatch>,
    seen: HashMap<Entity, Seen>,
    last: se_ecs::change_detection::Tick,
    due: Instant,
    writer: Sender<String>,
}

impl std::fmt::Debug for Keep {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Keep({}, {} entités)",
            self.path.display(),
            self.seen.len()
        )
    }
}

impl Keep {
    /// Copie dans `path`, pour les composants de `registry`.
    ///
    /// # Errors
    /// Dossier impossible à créer, fil refusé.
    pub fn new(path: &Path, registry: &ComponentRegistry) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .with_context(|| format!("dossier de la copie « {} »", dir.display()))?;
        }
        let (writer, texts) = channel::<String>();
        let target = path.to_path_buf();
        std::thread::Builder::new()
            .name("copie de la partie".to_owned())
            .spawn(move || {
                while let Ok(mut text) = texts.recv() {
                    // Disque lent : seule la dernière copie compte.
                    while let Ok(newer) = texts.try_recv() {
                        text = newer;
                    }
                    if let Err(e) = se_core::write_atomic(&target, text) {
                        eprintln!("copie de la partie « {} » : {e}", target.display());
                    }
                }
            })?;
        Ok(Self {
            path: path.to_path_buf(),
            watches: registry
                .names()
                .iter()
                .filter_map(|name| registry.watch(name))
                .collect(),
            seen: HashMap::new(),
            last: se_ecs::change_detection::Tick::new(0),
            due: Instant::now(),
            writer,
        })
    }

    /// Réécrit la copie si c'est le moment et si un ami est là pour la prendre.
    pub fn beat(&mut self, game: &mut GameServer) {
        let start = Instant::now();
        if start < self.due || game.net.player_count() < 2 {
            return;
        }
        match self.text(game, false) {
            Ok(text) => {
                // Fil arrêté : son erreur est déjà dans le journal.
                let _ = self.writer.send(text);
            }
            Err(e) => eprintln!("copie de la partie impossible : {e:#}"),
        }
        self.due = start + EVERY.max(start.elapsed() * SHARE);
    }

    /// Dernière copie, l'hôte s'en va : écrite avant de rendre la main.
    ///
    /// # Errors
    /// Disque plein, composant non sérialisable.
    pub fn finish(mut self, game: &mut GameServer) -> Result<()> {
        let text = self.text(game, true)?;
        drop(self.writer);
        se_core::write_atomic(&self.path, text)
            .with_context(|| format!("copie de la partie « {} »", self.path.display()))
    }

    fn text(&mut self, game: &mut GameServer, last: bool) -> Result<String> {
        let world = &mut game.engine.world;
        let registry = &game.engine.registry;
        se_ecs::assign_ids(world, registry);
        let ids = WorldIds::save(world);
        let mut entities = scene_entities(world, registry);
        entities.retain(|e| world.get::<Player>(*e).is_none());
        let now = world.change_tick();
        let mut seen = HashMap::with_capacity(entities.len());
        let mut order = Vec::with_capacity(entities.len());
        for entity in entities {
            let Some(id) = world.get::<EntityId>(entity).map(|id| id.0) else {
                continue;
            };
            order.push((id, entity));
            let reader = world.entity(entity);
            let archetype = reader.archetype().id().index();
            let parent = parent_id_of(world, entity);
            let same = self.seen.remove(&entity).filter(|old| {
                old.archetype == archetype
                    && old.parent == parent
                    && !self
                        .watches
                        .iter()
                        .any(|w| w.changed(&reader, self.last, now))
            });
            let known = match same {
                Some(known) => known,
                None => {
                    let mut components = registry.serialize_entity(world, entity)?;
                    set_parent_id(&mut components, parent);
                    let saved = SceneEntity {
                        id: Some(id),
                        components,
                    };
                    Seen {
                        line: serde_json::to_string(&saved)?,
                        archetype,
                        parent,
                    }
                }
            };
            seen.insert(entity, known);
        }
        self.seen = seen;
        let tick = world.get_resource::<Tick>().map_or(0, |t| t.0);
        let head = Head {
            version: VERSION,
            tick,
            ids,
            last,
        };
        let mut text = format!("H\t{}\n", serde_json::to_string(&head)?);
        if !order.is_sorted_by_key(|(id, _)| *id) {
            let ids: Vec<u64> = order.iter().map(|(id, _)| *id).collect();
            text += &format!("O\t{}\n", serde_json::to_string(&ids)?);
        }
        for (session, avatar) in game.net.all_sessions(world) {
            let state = match avatar {
                Some(avatar) => whole_avatar(world, registry, avatar, session.state)?,
                None => session.state,
            };
            let seat = Seat {
                name: session.name,
                position: session.position.to_array(),
                color_index: session.color_index,
                state,
            };
            text += &format!("P{}\t{}\n", session.token, serde_json::to_string(&seat)?);
        }
        for (id, entity) in order {
            if let Some(seen) = self.seen.get(&entity) {
                text += &format!("E{id}\t{}\n", seen.line);
            }
        }
        // Tout ce qui sera écrit ensuite porte un tick plus récent.
        self.last = world.increment_change_tick();
        Ok(text)
    }
}

/// Parent sauvegardé : jamais un joueur, ni une entité recréée par le jeu.
fn parent_id_of(world: &World, entity: Entity) -> Option<u64> {
    let parent = se_ecs::parent_of(world, entity)?;
    let saved = world.get::<Player>(parent).is_none() && world.get::<Derived>(parent).is_none();
    let id = world.get::<EntityId>(parent)?.0;
    saved.then_some(id)
}

/// État d'un joueur : tout ce que porte son personnage, vie et hauteur comprises, et ce que la
/// sauvegarde habituelle y ajoute (place dans un véhicule, identifiant).
fn whole_avatar(
    world: &World,
    registry: &ComponentRegistry,
    avatar: Entity,
    saved: Value,
) -> Result<Value> {
    let mut state = match saved {
        Value::Object(state) => state,
        _ => serde_json::Map::new(),
    };
    for (name, value) in registry.serialize_entity(world, avatar)? {
        if !REBUILT.contains(&name.as_str()) {
            state.insert(name, value);
        }
    }
    Ok(Value::Object(state))
}

/// Partie lue dans une copie, prête à reprendre.
#[derive(Debug)]
pub struct Kept {
    /// Sessions des joueurs, pour [`se_net::NetServer::import_sessions`].
    pub sessions: Vec<PlayerSession>,
    /// Entités du monde.
    pub entities: usize,
}

/// Écrit dans `save_dir` le monde de la copie `path`, là où `--restore` le relit.
///
/// # Errors
/// Fichier absent, incomplet ou d'une version plus récente.
pub fn unpack(path: &Path, save_dir: &Path) -> Result<Kept> {
    let what = || format!("copie de la partie « {} »", path.display());
    let text = std::fs::read_to_string(path).with_context(what)?;
    let mut head = None;
    let mut order: Option<Vec<u64>> = None;
    let mut sessions = Vec::new();
    let mut entities: BTreeMap<u64, &str> = BTreeMap::new();
    for (n, line) in text.lines().enumerate() {
        let bad = || format!("{}, ligne {}", what(), n + 1);
        let (key, json) = line.split_once('\t').with_context(bad)?;
        match key.split_at_checked(1) {
            Some(("H", "")) => head = Some(serde_json::from_str::<Head>(json).with_context(bad)?),
            Some(("O", "")) => order = Some(serde_json::from_str(json).with_context(bad)?),
            Some(("P", token)) => {
                let seat: Seat = serde_json::from_str(json).with_context(bad)?;
                sessions.push(PlayerSession {
                    token: token.to_owned(),
                    name: seat.name,
                    position: seat.position.into(),
                    color_index: seat.color_index,
                    state: seat.state,
                });
            }
            Some(("E", id)) => {
                entities.insert(id.parse().with_context(bad)?, json);
            }
            _ => bail!("{} : clé « {key} » inconnue", bad()),
        }
    }
    let head = head.with_context(|| format!("{} : ligne H absente", what()))?;
    if head.version > VERSION {
        bail!(
            "{} : version {} plus récente que ce jeu ({VERSION}) ; mettre le jeu à jour",
            what(),
            head.version
        );
    }
    let count = entities.len();
    let mut lines = Vec::with_capacity(count);
    for id in order.unwrap_or_default() {
        lines.extend(entities.remove(&id));
    }
    lines.extend(entities.into_values());
    let scene = format!(
        "{{\"version\":{SCENE_VERSION},\"entities\":[\n{}\n]}}\n",
        lines.join(",\n")
    );
    std::fs::create_dir_all(save_dir)?;
    for (file, content) in [
        (WORLD_IDS_FILE, head.ids),
        (WORLD_TICK_FILE, format!("{}\n", head.tick)),
        (WORLD_SAVE_FILE, scene),
    ] {
        let path = save_dir.join(file);
        se_core::write_atomic(&path, content)
            .with_context(|| format!("écriture de « {} »", path.display()))?;
    }
    Ok(Kept {
        sessions,
        entities: count,
    })
}
