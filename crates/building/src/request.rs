//! Requêtes du monde modifiable : ce qu'un joueur (ou le serveur, ou une IA via MCP)
//! demande. Le serveur **valide** chaque requête (soutien, collisions, permissions, coûts)
//! puis la transforme en [`Command`] : la modification passe par `se_command` (annulable
//! depuis le MCP, journalisée), jamais par un accès direct au monde.

use std::collections::BTreeSet;

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use se_command::{Command, EntityId, MatterLibrary};
use se_destruction::StructurePart;
use se_destruction::structure::build::StructureRequest;
use se_destruction::structure::pieces;
use se_ecs::{ComponentRegistry, SerializedComponents};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::catalog;
use crate::components::{
    BuildClock, BuildPiece, BuildRules, Door, Furniture, GroundEdit, Key, Ledger, PieceKind, Plant,
    PlantStage, Property, Rights, Roommate, Tree, TreeState,
};
use crate::error::BuildError;
use crate::grid::{
    CELL_SIZE, Cell, Edge, MAX_LEVEL, Side, Slot, level_of, snap_angle, snap_fine, surface_height,
};
use crate::index::{FurnitureInfo, ObjectKind, PieceInfo, WorldObjects, slot_of};

/// Taille maximale d'une parcelle (cases de côté).
pub const MAX_PROPERTY_CELLS: i32 = 64;
/// Distance minimale entre deux plantes (m).
pub const PLANT_SPACING: f32 = 0.5;
/// Distance minimale entre un arbre et une plante (m).
pub const TREE_PLANT_SPACING: f32 = 1.5;
/// Distance minimale entre deux arbres (m).
pub const TREE_SPACING: f32 = 2.0;

/// Qui fait la demande.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Actor {
    /// Le serveur lui-même (outils MCP d'administration, mise en place) : tous les droits.
    System,
    /// Un joueur (ou un bot), par son nom.
    Player(String),
}

impl Actor {
    /// Joueur `name`, ou [`Actor::System`] si `name` est absent ou vide.
    #[must_use]
    pub fn from_name(name: Option<&str>) -> Self {
        match name.map(str::trim) {
            Some(n) if !n.is_empty() => Self::Player(n.to_owned()),
            _ => Self::System,
        }
    }

    /// Nom affiché (« système » pour le serveur).
    #[must_use]
    pub fn name(&self) -> &str {
        match self {
            Self::System => "système",
            Self::Player(n) => n,
        }
    }

    fn is(&self, name: &str) -> bool {
        matches!(self, Self::Player(n) if n == name)
    }
}

const fn yes() -> bool {
    true
}

/// Une action sur le monde modifiable (JSON `{"action": "place", ...}`), envoyée par un
/// client (`ClientMessage::Action`), un outil MCP ou un bot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case", deny_unknown_fields)]
pub enum BuildRequest {
    /// Pose une pièce modulaire sur la grande grille.
    Place {
        /// Type de pièce.
        kind: PieceKind,
        /// Case `[x, niveau, z]`.
        cell: [i32; 3],
        /// Quarts de tour (0 à 3) ; pour un mur : côté de la case.
        #[serde(default)]
        rotation: u8,
    },
    /// Démolit une pièce (refusé si d'autres pièces ou des meubles reposent dessus).
    Remove {
        /// uid de la pièce.
        uid: u64,
    },
    /// Pose un meuble à l'intérieur d'une construction.
    PlaceFurniture {
        /// Type (`bed`, `table`…).
        kind: String,
        /// Position (m) ; `y` choisit le niveau.
        position: [f32; 3],
        /// Rotation (degrés).
        #[serde(default)]
        rotation: f32,
        /// Accroche à la grille fine (0,5 m) et au quart de tour.
        #[serde(default = "yes")]
        snap: bool,
    },
    /// Déplace (ou tourne) un meuble.
    MoveFurniture {
        /// uid du meuble.
        uid: u64,
        /// Nouvelle position (m).
        position: [f32; 3],
        /// Nouvelle rotation (degrés).
        #[serde(default)]
        rotation: f32,
        /// Accroche à la grille fine.
        #[serde(default = "yes")]
        snap: bool,
    },
    /// Ramasse un meuble (rendu en entier si les coûts sont activés).
    PickUpFurniture {
        /// uid du meuble.
        uid: u64,
    },
    /// Creuse (`depth > 0`) ou remblaie (`depth < 0`) le sol.
    Dig {
        /// Centre X (m).
        x: f32,
        /// Centre Z (m).
        z: f32,
        /// Rayon (m).
        radius: f32,
        /// Profondeur au centre (m).
        depth: f32,
    },
    /// Sème une graine.
    Plant {
        /// Espèce.
        species: String,
        /// Position X (m).
        x: f32,
        /// Position Z (m).
        z: f32,
    },
    /// Récolte une plante mûre.
    Harvest {
        /// uid de la plante.
        uid: u64,
    },
    /// Plante un arbre (serveur, ou joueur dans sa parcelle).
    SpawnTree {
        /// Espèce.
        species: String,
        /// Position X (m).
        x: f32,
        /// Position Z (m).
        z: f32,
    },
    /// Donne un coup de hache (dégâts fixés par le serveur).
    Chop {
        /// uid de l'arbre.
        uid: u64,
    },
    /// Ouvre ou ferme une porte.
    ToggleDoor {
        /// uid de la porte.
        uid: u64,
    },
    /// Verrouille ou déverrouille une porte (propriétaire).
    LockDoor {
        /// uid de la porte.
        uid: u64,
        /// Nouvel état.
        locked: bool,
    },
    /// Crée une parcelle (serveur uniquement).
    CreateProperty {
        /// Nom affiché.
        name: String,
        /// Première case `[x, z]`.
        min: [i32; 2],
        /// Dernière case `[x, z]` (incluse).
        max: [i32; 2],
        /// Propriétaire initial.
        #[serde(default)]
        owner: Option<String>,
    },
    /// Change le propriétaire d'une parcelle (`None` = la libérer).
    SetOwner {
        /// uid de la propriété.
        property: u64,
        /// Nouveau propriétaire.
        owner: Option<String>,
    },
    /// Ajoute (ou met à jour) un colocataire.
    AddRoommate {
        /// uid de la propriété.
        property: u64,
        /// Joueur.
        name: String,
        /// Droits (tous par défaut).
        #[serde(default)]
        rights: Rights,
    },
    /// Retire un colocataire.
    RemoveRoommate {
        /// uid de la propriété.
        property: u64,
        /// Joueur.
        name: String,
    },
    /// Donne une clé d'une porte à un joueur.
    GiveKey {
        /// uid de la porte.
        door: u64,
        /// Joueur qui reçoit la clé.
        to: String,
    },
    /// Reprend (détruit) une clé.
    RevokeKey {
        /// uid de la clé.
        key: u64,
    },
}

impl BuildRequest {
    /// Nom court de l'action (`place`, `chop`…).
    #[must_use]
    pub fn action(&self) -> &'static str {
        match self {
            Self::Place { .. } => "place",
            Self::Remove { .. } => "remove",
            Self::PlaceFurniture { .. } => "place_furniture",
            Self::MoveFurniture { .. } => "move_furniture",
            Self::PickUpFurniture { .. } => "pick_up_furniture",
            Self::Dig { .. } => "dig",
            Self::Plant { .. } => "plant",
            Self::Harvest { .. } => "harvest",
            Self::SpawnTree { .. } => "spawn_tree",
            Self::Chop { .. } => "chop",
            Self::ToggleDoor { .. } => "toggle_door",
            Self::LockDoor { .. } => "lock_door",
            Self::CreateProperty { .. } => "create_property",
            Self::SetOwner { .. } => "set_owner",
            Self::AddRoommate { .. } => "add_roommate",
            Self::RemoveRoommate { .. } => "remove_roommate",
            Self::GiveKey { .. } => "give_key",
            Self::RevokeKey { .. } => "revoke_key",
        }
    }
}

/// Requête validée, prête à être exécutée.
#[derive(Debug, Clone, PartialEq)]
pub struct Planned {
    /// Commande à exécuter (directement ou via un `CommandHistory` pour l'undo).
    pub command: Command,
    /// Résumé lisible (« mur 12 posé sur le bord nord de la case (0, 0, 0) »).
    pub summary: String,
    /// Objet créé ou visé.
    pub uid: Option<u64>,
    /// Objets supprimés par la commande.
    pub removed: Vec<u64>,
}

/// Résultat d'une requête appliquée.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Outcome {
    /// Objet créé ou visé.
    pub uid: Option<u64>,
    /// Résumé lisible.
    pub summary: String,
}

/// Valide `request` pour `actor` et prépare la commande, sans rien modifier (sauf la
/// réservation d'un uid).
///
/// # Errors
/// [`BuildError`] avec un message qui dit ce qui manque et ce qui existe.
pub fn plan(
    world: &mut World,
    actor: &Actor,
    request: &BuildRequest,
) -> Result<Planned, BuildError> {
    if !world.contains_resource::<WorldObjects>() {
        return Err(BuildError::NotInstalled);
    }
    crate::index::sync_changes(world);
    let mut idx = world
        .remove_resource::<WorldObjects>()
        .ok_or(BuildError::NotInstalled)?;
    let rules = world
        .get_resource::<BuildRules>()
        .cloned()
        .unwrap_or_default();
    let clock = world.get_resource::<BuildClock>().map_or(0, |c| c.tick);
    let result = Ctx {
        world,
        idx: &mut idx,
        rules,
        clock,
        actor,
    }
    .plan(request);
    world.insert_resource(idx);
    result
}

/// Valide puis applique `request` (bots, requêtes réseau) : la commande est exécutée avec
/// [`Command::apply`], sans historique.
///
/// # Errors
/// Refus de validation, ou commande rejetée par le monde.
pub fn apply(
    world: &mut World,
    registry: &ComponentRegistry,
    actor: &Actor,
    request: &BuildRequest,
) -> Result<Outcome, BuildError> {
    let planned = plan(world, actor, request)?;
    planned.command.clone().apply(world, registry)?;
    after_command(world, &planned);
    Ok(Outcome {
        uid: planned.uid,
        summary: planned.summary,
    })
}

/// Met l'index à jour après l'exécution de `planned.command` par un autre chemin
/// (historique MCP).
pub fn after_command(world: &mut World, planned: &Planned) {
    if let Some(mut idx) = world.get_resource_mut::<WorldObjects>() {
        for uid in &planned.removed {
            idx.forget(*uid);
        }
    }
    crate::index::sync_changes(world);
}

/// Empreinte au sol d'un meuble (rectangle englobant après rotation).
#[must_use]
pub fn furniture_footprint(f: &Furniture) -> FurnitureInfo {
    let (w, d) = catalog::furniture(&f.kind).map_or((1.0, 1.0), |s| (s.width, s.depth));
    footprint(w, d, f.position, f.rotation)
}

fn footprint(w: f32, d: f32, pos: [f32; 3], rotation: f32) -> FurnitureInfo {
    let (s, c) = rotation.to_radians().sin_cos();
    let hw = (w * c.abs() + d * s.abs()) * 0.5;
    let hd = (w * s.abs() + d * c.abs()) * 0.5;
    FurnitureInfo {
        level: level_of(pos[1]),
        rect: [pos[0] - hw, pos[2] - hd, pos[0] + hw, pos[2] + hd],
    }
}

fn overlaps(a: [f32; 4], b: [f32; 4]) -> bool {
    const EPS: f32 = 1e-3;
    a[0] < b[2] - EPS && b[0] < a[2] - EPS && a[1] < b[3] - EPS && b[1] < a[3] - EPS
}

fn val<T: Serialize>(t: &T) -> Value {
    serde_json::to_value(t).unwrap_or(Value::Null)
}

fn finite(values: &[f32], what: &str) -> Result<(), BuildError> {
    if values.iter().all(|v| v.is_finite()) {
        Ok(())
    } else {
        Err(BuildError::Invalid(format!("{what} : nombre non fini")))
    }
}

fn fmt_list(items: &[String], empty: &str) -> String {
    if items.is_empty() {
        return empty.to_owned();
    }
    let mut out: Vec<String> = items.iter().take(20).cloned().collect();
    if items.len() > 20 {
        out.push(format!("… ({} au total)", items.len()));
    }
    out.join(", ")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Right {
    Build,
    Furnish,
    Open,
}

impl Right {
    const fn verb(self) -> &'static str {
        match self {
            Self::Build => "construire",
            Self::Furnish => "meubler",
            Self::Open => "ouvrir",
        }
    }

    const fn granted(self, r: Rights) -> bool {
        match self {
            Self::Build => r.build,
            Self::Furnish => r.furnish,
            Self::Open => r.open,
        }
    }
}

struct Ctx<'a> {
    world: &'a World,
    idx: &'a mut WorldObjects,
    rules: BuildRules,
    clock: u64,
    actor: &'a Actor,
}

impl Ctx<'_> {
    fn plan(&mut self, req: &BuildRequest) -> Result<Planned, BuildError> {
        match req {
            BuildRequest::Place {
                kind,
                cell,
                rotation,
            } => self.place(*kind, Cell::from_array(*cell), *rotation),
            BuildRequest::Remove { uid } => self.remove(*uid),
            BuildRequest::PlaceFurniture {
                kind,
                position,
                rotation,
                snap,
            } => self.place_furniture(kind, *position, *rotation, *snap),
            BuildRequest::MoveFurniture {
                uid,
                position,
                rotation,
                snap,
            } => self.move_furniture(*uid, *position, *rotation, *snap),
            BuildRequest::PickUpFurniture { uid } => self.pick_up(*uid),
            BuildRequest::Dig {
                x,
                z,
                radius,
                depth,
            } => self.dig(*x, *z, *radius, *depth),
            BuildRequest::Plant { species, x, z } => self.plant(species, *x, *z),
            BuildRequest::Harvest { uid } => self.harvest(*uid),
            BuildRequest::SpawnTree { species, x, z } => self.spawn_tree(species, *x, *z),
            BuildRequest::Chop { uid } => self.chop(*uid),
            BuildRequest::ToggleDoor { uid } => self.toggle_door(*uid),
            BuildRequest::LockDoor { uid, locked } => self.lock_door(*uid, *locked),
            BuildRequest::CreateProperty {
                name,
                min,
                max,
                owner,
            } => self.create_property(name, *min, *max, owner.as_deref()),
            BuildRequest::SetOwner { property, owner } => {
                self.set_owner(*property, owner.as_deref())
            }
            BuildRequest::AddRoommate {
                property,
                name,
                rights,
            } => self.add_roommate(*property, name, *rights),
            BuildRequest::RemoveRoommate { property, name } => {
                self.remove_roommate(*property, name)
            }
            BuildRequest::GiveKey { door, to } => self.give_key(*door, to),
            BuildRequest::RevokeKey { key } => self.revoke_key(*key),
        }
    }

    // ----- accès -----

    fn uids_of(&self, kind: ObjectKind) -> Vec<String> {
        let mut v: Vec<u64> = self
            .idx
            .kinds
            .iter()
            .filter(|(_, k)| **k == kind)
            .map(|(u, _)| *u)
            .collect();
        v.sort_unstable();
        v.iter().map(ToString::to_string).collect()
    }

    fn object<T: bevy_ecs::component::Component>(
        &self,
        uid: u64,
        kind: ObjectKind,
        what: &str,
    ) -> Result<(Entity, &T), BuildError> {
        let found = self
            .idx
            .entity(uid)
            .and_then(|e| self.world.get::<T>(e).map(|c| (e, c)));
        found.ok_or_else(|| {
            BuildError::NotFound(format!(
                "{what} {uid} introuvable ; {what}s existant(e)s : {}",
                fmt_list(&self.uids_of(kind), "aucun(e)")
            ))
        })
    }

    fn entity_id(&self, uid: u64) -> Result<EntityId, BuildError> {
        self.idx
            .entity(uid)
            .and_then(|e| self.world.get::<EntityId>(e).copied())
            .ok_or_else(|| {
                BuildError::NotFound(format!(
                    "objet {uid} sans identifiant d'entité (EntityId) : il n'a pas été créé par une commande"
                ))
            })
    }

    fn create(uid: u64, parts: Vec<(&str, Value)>) -> Command {
        let mut components = SerializedComponents::new();
        components.insert("WorldObject".to_owned(), json!({ "uid": uid }));
        for (name, value) in parts {
            components.insert(name.to_owned(), value);
        }
        Command::CreateEntity {
            id: None,
            components,
            scene_order: None,
        }
    }

    fn set(&self, uid: u64, name: &str, value: Value) -> Result<Command, BuildError> {
        Ok(Command::SetComponent {
            id: self.entity_id(uid)?,
            name: name.to_owned(),
            value,
        })
    }

    fn delete(&self, uid: u64) -> Result<Command, BuildError> {
        Ok(Command::DeleteEntity {
            id: self.entity_id(uid)?,
        })
    }

    fn batch(label: &str, mut commands: Vec<Command>) -> Command {
        if commands.len() == 1
            && let Some(c) = commands.pop()
        {
            return c;
        }
        Command::Batch {
            label: label.to_owned(),
            commands,
        }
    }

    // ----- permissions -----

    fn property(&self, uid: u64) -> Option<&Property> {
        self.idx
            .entity(uid)
            .and_then(|e| self.world.get::<Property>(e))
    }

    fn property_at(&self, x: i32, z: i32) -> Option<(u64, &Property)> {
        let uid = self.idx.parcel_at(x, z)?;
        Some((uid, self.property(uid)?))
    }

    fn describe_parcels(&self) -> String {
        let list: Vec<String> = self
            .idx
            .property_uids()
            .into_iter()
            .filter_map(|u| {
                self.property(u).map(|p| {
                    format!(
                        "{u} « {} » cases ({}, {})-({}, {}) à {}",
                        p.name,
                        p.min[0],
                        p.min[1],
                        p.max[0],
                        p.max[1],
                        p.owner.as_deref().unwrap_or("personne")
                    )
                })
            })
            .collect();
        fmt_list(&list, "aucune")
    }

    fn denied_in(&self, uid: u64, p: &Property, what: &str, right: Right) -> BuildError {
        match &p.owner {
            None => BuildError::Denied(format!(
                "{what} est dans la parcelle {uid} « {} » qui n'a pas de propriétaire ; prends-la \
                 d'abord (property_set_owner avec ton nom « {} »)",
                p.name,
                self.actor.name()
            )),
            Some(owner) => BuildError::Denied(format!(
                "{what} est dans la propriété {uid} « {} » qui appartient à « {owner} » ; \
                 colocataires : {} ; tu (« {} ») n'as pas le droit de {}",
                p.name,
                p.describe_roommates(),
                self.actor.name(),
                right.verb()
            )),
        }
    }

    fn has_right(&self, p: &Property, right: Right) -> bool {
        match self.actor {
            Actor::System => true,
            Actor::Player(name) => {
                p.owner.as_deref() == Some(name.as_str())
                    || p.roommate(name).is_some_and(|r| right.granted(r.rights))
            }
        }
    }

    /// Vérifie le droit `right` sur la colonne `(x, z)`. `wild_ok` : permis hors parcelle.
    fn require(
        &self,
        right: Right,
        x: i32,
        z: i32,
        what: &str,
        wild_ok: bool,
    ) -> Result<(), BuildError> {
        if *self.actor == Actor::System {
            return Ok(());
        }
        match self.property_at(x, z) {
            Some((uid, p)) => {
                if self.has_right(p, right) {
                    Ok(())
                } else {
                    Err(self.denied_in(uid, p, what, right))
                }
            }
            None if wild_ok || self.rules.allow_wild_build => Ok(()),
            None => Err(BuildError::Denied(format!(
                "{what} est hors de toute parcelle ; un joueur ne peut {} que dans une parcelle où \
                 il en a le droit ; parcelles : {}",
                right.verb(),
                self.describe_parcels()
            ))),
        }
    }

    fn require_point(
        &self,
        right: Right,
        x: f32,
        z: f32,
        what: &str,
        wild_ok: bool,
    ) -> Result<(), BuildError> {
        let c = Cell::containing([x, 0.0, z]);
        self.require(right, c.x, c.z, what, wild_ok)
    }

    /// Seul le propriétaire (ou le serveur) peut faire ça.
    fn require_owner(&self, uid: u64, p: &Property, what: &str) -> Result<(), BuildError> {
        match (self.actor, &p.owner) {
            (Actor::System, _) => Ok(()),
            (Actor::Player(n), Some(o)) if n == o => Ok(()),
            (actor, owner) => Err(BuildError::Denied(format!(
                "{what} : seul le propriétaire de la propriété {uid} « {} » ({}) peut le faire ; \
                 tu es « {} »",
                p.name,
                owner
                    .as_deref()
                    .map_or("aucun propriétaire".to_owned(), |o| format!("« {o} »")),
                actor.name()
            ))),
        }
    }

    // ----- coûts -----

    /// Commande de mise à jour du compte du joueur : `delta` négatif = dépense.
    fn ledger_change(&mut self, delta: &[(&str, i64)]) -> Result<Option<Command>, BuildError> {
        let Actor::Player(who) = self.actor else {
            return Ok(None);
        };
        if delta.iter().all(|(_, d)| *d == 0) {
            return Ok(None);
        }
        let spending = delta.iter().any(|(_, d)| *d < 0);
        if spending && !self.rules.costs {
            return Ok(None);
        }
        // Créé avec la première dépense ou le premier gain, dans la même annulation.
        let known = self.idx.ledger;
        let mut ledger = match known {
            Some(uid) => {
                let (_, ledger) = self.object::<Ledger>(uid, ObjectKind::Ledger, "registre")?;
                ledger.clone()
            }
            None => Ledger::default(),
        };
        let account = ledger.accounts.entry(who.clone()).or_default();
        let mut missing = Vec::new();
        for (item, d) in delta {
            let have = i64::from(account.get(*item).copied().unwrap_or(0));
            let next = have + d;
            if next < 0 {
                missing.push(format!("il faut {} {item}, tu en as {have}", -d));
            } else {
                account.insert((*item).to_owned(), u32::try_from(next).unwrap_or(u32::MAX));
            }
        }
        if !missing.is_empty() {
            return Err(BuildError::Cost(format!(
                "{} (« {who} ») ; abats des arbres pour le bois, creuse pour la pierre",
                missing.join(" ; ")
            )));
        }
        account.retain(|_, v| *v > 0);
        Ok(Some(match known {
            Some(uid) => self.set(uid, "Ledger", val(&ledger))?,
            None => Self::create(self.idx.allocate_uid(), vec![("Ledger", val(&ledger))]),
        }))
    }

    fn costs_of(kind: PieceKind, factor: i64) -> Vec<(&'static str, i64)> {
        catalog::piece_cost(kind)
            .iter()
            .map(|(m, n)| (*m, i64::from(*n) * factor))
            .collect()
    }

    fn refund(&self, items: &[(&'static str, u32)]) -> Vec<(&'static str, i64)> {
        if !self.rules.costs {
            return Vec::new();
        }
        items
            .iter()
            .map(|(m, n)| (*m, i64::from(*n * self.rules.refund_percent / 100)))
            .collect()
    }

    // ----- soutien -----

    fn surface(&self, cell: Cell, ignore: Option<u64>) -> Option<(u64, PieceInfo)> {
        self.idx
            .at(Slot::Surface(cell))
            .filter(|(u, _)| Some(*u) != ignore)
    }

    fn walkable(&self, cell: Cell, ignore: Option<u64>) -> bool {
        self.surface(cell, ignore)
            .is_some_and(|(_, p)| p.kind.is_walkable())
    }

    fn wall(&self, edge: Edge, ignore: Option<u64>) -> Option<(u64, PieceInfo)> {
        self.idx
            .at(Slot::Edge(edge))
            .filter(|(u, p)| Some(*u) != ignore && p.kind.is_edge())
    }

    /// Un sol ou un toit du niveau `cell.y ≥ 1` porté directement par un mur en dessous.
    fn wall_below(&self, cell: Cell, ignore: Option<u64>) -> bool {
        cell.y >= 1
            && cell
                .at_level(cell.y - 1)
                .edges()
                .iter()
                .any(|e| self.wall(*e, ignore).is_some())
    }

    fn support(
        &self,
        kind: PieceKind,
        cell: Cell,
        rotation: u8,
        ignore: Option<u64>,
    ) -> Result<(), String> {
        match kind {
            PieceKind::Foundation => Ok(()),
            PieceKind::Floor | PieceKind::Roof => {
                if self.wall_below(cell, ignore) {
                    return Ok(());
                }
                let overhang = cell.neighbors().iter().any(|n| {
                    self.surface(*n, ignore).is_some_and(|(_, p)| {
                        matches!(p.kind, PieceKind::Floor | PieceKind::Roof)
                            && self.wall_below(*n, ignore)
                    })
                });
                if overhang {
                    Ok(())
                } else {
                    Err(format!(
                        "{} en {cell} doit reposer sur un mur du niveau {} (sur un des 4 bords de \
                         la case) ou prolonger d'une case un sol ou un toit porté par des murs ; il \
                         n'y a ni mur sous cette case ni sol porté à côté",
                        kind.label(),
                        cell.y - 1
                    ))
                }
            }
            PieceKind::Wall | PieceKind::Door | PieceKind::Window => {
                let side = Side::from_rotation(rotation);
                let edge = Edge::of(cell, side);
                let [a, b] = edge.cells();
                if self.walkable(a, ignore) || self.walkable(b, ignore) {
                    return Ok(());
                }
                if cell.y >= 1 && self.wall(edge.at_level(cell.y - 1), ignore).is_some() {
                    return Ok(());
                }
                Err(format!(
                    "{} sur le bord {} de la case {cell} doit reposer sur une fondation ou un sol \
                     (case {a} ou {b}) ou sur un mur juste en dessous ; aucun des deux n'existe \
                     (pose d'abord une fondation au niveau 0 ou un sol)",
                    kind.label(),
                    side.name()
                ))
            }
            PieceKind::Stairs => {
                if self.walkable(cell, ignore) {
                    Ok(())
                } else {
                    Err(format!(
                        "l'escalier en {cell} doit être posé sur une fondation ou un sol de la même case"
                    ))
                }
            }
        }
    }

    fn piece_name(uid: u64, p: &PieceInfo) -> String {
        format!("{} {uid} en {}", p.kind.label(), p.cell)
    }

    // ----- pièces -----

    fn place(&mut self, kind: PieceKind, cell: Cell, rotation: u8) -> Result<Planned, BuildError> {
        if rotation > 3 {
            return Err(BuildError::Invalid(format!(
                "rotation {rotation} invalide : 0 à 3 (quarts de tour ; mur : 0 = côté +Z, 1 = +X, 2 = −Z, 3 = −X)"
            )));
        }
        if !(0..=MAX_LEVEL).contains(&cell.y) {
            return Err(BuildError::Invalid(format!(
                "niveau {} invalide : 0 à {MAX_LEVEL}",
                cell.y
            )));
        }
        match kind {
            PieceKind::Foundation if cell.y != 0 => {
                return Err(BuildError::Invalid(format!(
                    "une fondation se pose au niveau 0 (demandé : {}) ; aux étages, pose un sol (floor)",
                    cell.y
                )));
            }
            PieceKind::Floor | PieceKind::Roof if cell.y == 0 => {
                return Err(BuildError::Invalid(format!(
                    "{} se pose au niveau 1 ou plus (sur des murs) ; au niveau 0, pose une fondation",
                    kind.label()
                )));
            }
            _ => {}
        }
        let what = format!("{} en {cell}", kind.label());
        self.require(Right::Build, cell.x, cell.z, &what, false)?;
        let slot = slot_of(kind, cell, rotation);
        if let Some((uid, other)) = self.idx.at(slot) {
            return Err(BuildError::Occupied(format!(
                "cet emplacement de {what} est déjà pris par {} ; démolis-la (build_remove {uid}) ou choisis une autre case/rotation",
                Self::piece_name(uid, &other)
            )));
        }
        if kind.is_surface() || kind == PieceKind::Stairs {
            // Pas de construction sur un toit.
            if kind == PieceKind::Stairs
                && let Some((uid, p)) = self.surface(cell, None)
                && p.kind == PieceKind::Roof
            {
                return Err(BuildError::Unsupported(format!(
                    "on ne construit pas sur {}",
                    Self::piece_name(uid, &p)
                )));
            }
        }
        if kind.is_edge() {
            let edge = Edge::of(cell, Side::from_rotation(rotation));
            let roof_only = edge.cells().iter().all(|c| {
                self.surface(*c, None)
                    .is_some_and(|(_, p)| p.kind == PieceKind::Roof)
            });
            if roof_only {
                return Err(BuildError::Unsupported(format!(
                    "{what} : on ne construit pas sur un toit ; remplace-le par un sol (floor)"
                )));
            }
        }
        if kind == PieceKind::Foundation {
            self.check_no_nature_on(cell)?;
        }
        self.support(kind, cell, rotation, None)
            .map_err(BuildError::Unsupported)?;
        let ledger = self.ledger_change(&Self::costs_of(kind, -1))?;
        let uid = self.idx.allocate_uid();
        let piece = BuildPiece {
            kind,
            cell: cell.to_array(),
            rotation,
            builder: self.actor.name().to_owned(),
        };
        let mut parts = vec![("BuildPiece", val(&piece))];
        if kind == PieceKind::Door {
            parts.push(("Door", val(&Door::default())));
        }
        let mut create = Self::create(uid, parts);
        if let Command::CreateEntity { components, .. } = &mut create {
            self.bear_like_neighbors(uid, &piece, components)?;
        }
        let mut commands = vec![create];
        commands.extend(ledger);
        let side = if kind.is_edge() {
            format!(" (côté {})", Side::from_rotation(rotation).name())
        } else {
            String::new()
        };
        Ok(Planned {
            command: Self::batch(&format!("poser {}", kind.id()), commands),
            summary: format!(
                "{} {uid} posé(e) en {cell}{side} par « {} »",
                kind.label(),
                self.actor.name()
            ),
            uid: Some(uid),
            removed: Vec::new(),
        })
    }

    fn check_no_nature_on(&self, cell: Cell) -> Result<(), BuildError> {
        let rect = cell.rect();
        let c = cell.floor_center();
        for uid in self.idx.nature_near(c[0], c[2]) {
            let pos = self
                .idx
                .plants
                .get(&uid)
                .or_else(|| self.idx.trees.get(&uid));
            if let Some(p) = pos
                && p[0] >= rect[0]
                && p[0] < rect[2]
                && p[1] >= rect[1]
                && p[1] < rect[3]
            {
                let what = if self.idx.trees.contains_key(&uid) {
                    "l'arbre"
                } else {
                    "la plante"
                };
                return Err(BuildError::Occupied(format!(
                    "{what} {uid} est sur la case {cell} ; récolte-la ou abats-le ailleurs, ou choisis une autre case"
                )));
            }
        }
        Ok(())
    }

    /// Pièces et meubles qui ne tiendraient plus si `uid` disparaissait.
    fn dependents(&self, uid: u64, info: &PieceInfo) -> (Vec<String>, Vec<String>) {
        let mut candidates: BTreeSet<u64> = BTreeSet::new();
        let mut furniture = Vec::new();
        let cell = info.cell;
        if info.kind.is_surface() {
            for e in cell.edges() {
                candidates.extend(self.idx.at(Slot::Edge(e)).map(|(u, _)| u));
            }
            candidates.extend(self.idx.at(Slot::Volume(cell)).map(|(u, _)| u));
            for n in cell.neighbors() {
                candidates.extend(self.surface(n, None).map(|(u, _)| u));
            }
            let rect = cell.rect();
            for f in self.idx.furniture_near(cell) {
                if let Some(fi) = self.idx.furniture.get(&f)
                    && fi.level == cell.y
                    && overlaps(fi.rect, rect)
                {
                    furniture.push(f);
                }
            }
        } else if info.kind.is_edge() {
            let edge = Edge::of(cell, Side::from_rotation(info.rotation));
            for c in edge.cells() {
                let up = c.at_level(cell.y + 1);
                candidates.extend(self.surface(up, None).map(|(u, _)| u));
                for n in up.neighbors() {
                    candidates.extend(self.surface(n, None).map(|(u, _)| u));
                }
            }
            candidates.extend(
                self.idx
                    .at(Slot::Edge(edge.at_level(cell.y + 1)))
                    .map(|(u, _)| u),
            );
        }
        candidates.remove(&uid);
        let pieces = candidates
            .into_iter()
            .filter_map(|c| {
                let p = self.idx.piece(c)?;
                self.support(p.kind, p.cell, p.rotation, Some(uid))
                    .is_err()
                    .then(|| Self::piece_name(c, &p))
            })
            .collect();
        let furniture = furniture
            .into_iter()
            .map(|f| {
                let kind = self
                    .idx
                    .entity(f)
                    .and_then(|e| self.world.get::<Furniture>(e))
                    .map_or("meuble".to_owned(), |x| x.kind.clone());
                format!("{f} ({kind})")
            })
            .collect();
        (pieces, furniture)
    }

    /// Une pièce posée contre une construction porteuse (phase 160) porte elle aussi.
    fn bear_like_neighbors(
        &self,
        uid: u64,
        piece: &BuildPiece,
        components: &mut SerializedComponents,
    ) -> Result<(), BuildError> {
        let cell = piece.cell();
        let near = |c: &Cell| {
            (c.x - cell.x).abs() <= 1 && (c.y - cell.y).abs() <= 1 && (c.z - cell.z).abs() <= 1
        };
        let bearing = |uid: &u64| {
            let entity = self.idx.entity(*uid);
            entity.is_some_and(|e| self.world.get::<StructurePart>(e).is_some())
        };
        let Some(material) = pieces::matter_of(piece.kind.id()) else {
            return Ok(());
        };
        let joined = self.idx.pieces.iter();
        if !joined.into_iter().any(|(u, p)| near(&p.cell) && bearing(u)) {
            return Ok(());
        }
        let library =
            MatterLibrary::of(self.world).map_err(|e| BuildError::Invalid(e.to_string()))?;
        let (transform, tint) = crate::visual::piece_visual(piece, false);
        let mut present = serde_json::Map::new();
        present.insert("Transform3d".to_owned(), val(&transform));
        present.insert(
            "Model3d".to_owned(),
            serde_json::json!({ "model": crate::visual::CUBE_MODEL, "tint": tint }),
        );
        present.insert(
            "Collider3d".to_owned(),
            val(&crate::visual::piece_collider()),
        );
        pieces::bear(
            &library,
            &mut present,
            material,
            uid,
            &StructureRequest::default(),
        )
        .map_err(BuildError::Invalid)?;
        // Le son traverse déjà la pièce d'après son solide ; un moteur sans audio ne connaît
        // pas ce composant.
        present.remove("AudioOccluder");
        components.extend(present);
        Ok(())
    }

    fn remove(&mut self, uid: u64) -> Result<Planned, BuildError> {
        let (_, piece) = self.object::<BuildPiece>(uid, ObjectKind::Piece, "pièce")?;
        let kind = piece.kind;
        let info = self.idx.piece(uid).ok_or_else(|| {
            BuildError::NotFound(format!("pièce {uid} absente de l'index de construction"))
        })?;
        let name = Self::piece_name(uid, &info);
        self.require(Right::Build, info.cell.x, info.cell.z, &name, false)?;
        let (pieces, furniture) = self.dependents(uid, &info);
        if !pieces.is_empty() || !furniture.is_empty() {
            let mut why = Vec::new();
            if !pieces.is_empty() {
                why.push(format!(
                    "{} repose(nt) dessus (démolis-les d'abord)",
                    pieces.join(", ")
                ));
            }
            if !furniture.is_empty() {
                why.push(format!(
                    "meuble(s) posé(s) dessus : {} (ramasse-les d'abord)",
                    furniture.join(", ")
                ));
            }
            return Err(BuildError::Unsupported(format!(
                "impossible de démolir {name} : {}",
                why.join(" ; ")
            )));
        }
        let mut commands = vec![self.delete(uid)?];
        let mut removed = vec![uid];
        for (key, _) in self.idx.keys_of(uid) {
            commands.push(self.delete(key)?);
            removed.push(key);
        }
        commands.extend(self.ledger_change(&self.refund(catalog::piece_cost(kind)))?);
        let keys = removed.len() - 1;
        Ok(Planned {
            command: Self::batch(&format!("démolir {uid}"), commands),
            summary: if keys > 0 {
                format!("{name} démoli(e) ({keys} clé(s) détruite(s))")
            } else {
                format!("{name} démoli(e)")
            },
            uid: Some(uid),
            removed,
        })
    }

    // ----- meubles -----

    fn check_furniture(
        &self,
        spec: &catalog::FurnitureSpec,
        position: [f32; 3],
        rotation: f32,
        ignore: Option<u64>,
    ) -> Result<FurnitureInfo, BuildError> {
        let info = footprint(spec.width, spec.depth, position, rotation);
        let level = info.level;
        let r = info.rect;
        let what = format!(
            "{} en ({:.1}, {:.1}) niveau {level}",
            spec.label, position[0], position[2]
        );
        let shrink = 0.01;
        let points = [
            [r[0] + shrink, r[1] + shrink],
            [r[2] - shrink, r[1] + shrink],
            [r[0] + shrink, r[3] - shrink],
            [r[2] - shrink, r[3] - shrink],
            [(r[0] + r[2]) * 0.5, (r[1] + r[3]) * 0.5],
        ];
        let mut cells: Vec<Cell> = points
            .iter()
            .map(|p| Cell::containing([p[0], 0.0, p[1]]).at_level(level))
            .collect();
        cells.sort();
        cells.dedup();
        for c in &cells {
            if !self.walkable(*c, None) {
                return Err(BuildError::Unsupported(format!(
                    "{what} dépasse du sol : la case {c} n'a ni fondation ni sol au niveau {level} ; \
                     un meuble se pose à l'intérieur d'une construction"
                )));
            }
            if let Some((uid, p)) = self.idx.at(Slot::Volume(*c)) {
                return Err(BuildError::Occupied(format!(
                    "{what} : {} occupe la case",
                    Self::piece_name(uid, &p)
                )));
            }
        }
        let mut edges: Vec<Edge> = cells.iter().flat_map(|c| c.edges()).collect();
        edges.sort();
        edges.dedup();
        for e in edges {
            if let Some((uid, p)) = self.wall(e, None)
                && e.crosses(r)
            {
                return Err(BuildError::Occupied(format!(
                    "{what} traverse {} ; déplace-le ou tourne-le",
                    Self::piece_name(uid, &p)
                )));
            }
        }
        let center = Cell::containing([position[0], 0.0, position[2]]).at_level(level);
        for f in self.idx.furniture_near(center) {
            if Some(f) == ignore {
                continue;
            }
            if let Some(fi) = self.idx.furniture.get(&f)
                && fi.level == level
                && overlaps(fi.rect, r)
            {
                let kind = self
                    .idx
                    .entity(f)
                    .and_then(|e| self.world.get::<Furniture>(e))
                    .map_or("meuble".to_owned(), |x| x.kind.clone());
                return Err(BuildError::Occupied(format!(
                    "{what} chevauche le meuble {f} ({kind})"
                )));
            }
        }
        self.require_point(Right::Furnish, position[0], position[2], &what, false)?;
        Ok(info)
    }

    fn snap_pose(position: [f32; 3], rotation: f32, snap: bool) -> ([f32; 3], f32) {
        let level = level_of(position[1]);
        let y = surface_height(level);
        if snap {
            (
                [snap_fine(position[0]), y, snap_fine(position[2])],
                snap_angle(rotation),
            )
        } else {
            ([position[0], y, position[2]], rotation.rem_euclid(360.0))
        }
    }

    fn furniture_spec(kind: &str) -> Result<&'static catalog::FurnitureSpec, BuildError> {
        catalog::furniture(kind).ok_or_else(|| {
            BuildError::NotFound(format!(
                "meuble « {kind} » inconnu ; meubles : {}",
                catalog::furniture_ids()
            ))
        })
    }

    fn place_furniture(
        &mut self,
        kind: &str,
        position: [f32; 3],
        rotation: f32,
        snap: bool,
    ) -> Result<Planned, BuildError> {
        finite(&position, "position")?;
        finite(&[rotation], "rotation")?;
        let spec = Self::furniture_spec(kind)?;
        let (position, rotation) = Self::snap_pose(position, rotation, snap);
        self.check_furniture(spec, position, rotation, None)?;
        let ledger = self.ledger_change(&[(catalog::WOOD, -i64::from(spec.wood))])?;
        let uid = self.idx.allocate_uid();
        let f = Furniture {
            kind: spec.id.to_owned(),
            position,
            rotation,
            owner: self.actor.name().to_owned(),
        };
        let mut commands = vec![Self::create(uid, vec![("Furniture", val(&f))])];
        commands.extend(ledger);
        Ok(Planned {
            command: Self::batch(&format!("poser {}", spec.id), commands),
            summary: format!(
                "{} {uid} posé(e) en ({}, {}, {}) à {}°",
                spec.label, position[0], position[1], position[2], rotation
            ),
            uid: Some(uid),
            removed: Vec::new(),
        })
    }

    fn move_furniture(
        &mut self,
        uid: u64,
        position: [f32; 3],
        rotation: f32,
        snap: bool,
    ) -> Result<Planned, BuildError> {
        finite(&position, "position")?;
        finite(&[rotation], "rotation")?;
        let (_, f) = self.object::<Furniture>(uid, ObjectKind::Furniture, "meuble")?;
        let mut f = f.clone();
        let spec = Self::furniture_spec(&f.kind)?;
        let what = format!("le meuble {uid} ({})", spec.label);
        self.require_point(Right::Furnish, f.position[0], f.position[2], &what, false)?;
        let (position, rotation) = Self::snap_pose(position, rotation, snap);
        self.check_furniture(spec, position, rotation, Some(uid))?;
        f.position = position;
        f.rotation = rotation;
        Ok(Planned {
            command: self.set(uid, "Furniture", val(&f))?,
            summary: format!(
                "{what} déplacé en ({}, {}, {}) à {}°",
                position[0], position[1], position[2], rotation
            ),
            uid: Some(uid),
            removed: Vec::new(),
        })
    }

    fn pick_up(&mut self, uid: u64) -> Result<Planned, BuildError> {
        let (_, f) = self.object::<Furniture>(uid, ObjectKind::Furniture, "meuble")?;
        let what = format!("le meuble {uid} ({})", f.kind);
        self.require_point(Right::Furnish, f.position[0], f.position[2], &what, false)?;
        let wood = catalog::furniture(&f.kind).map_or(0, |s| s.wood);
        let refund = if self.rules.costs {
            vec![(catalog::WOOD, i64::from(wood))]
        } else {
            Vec::new()
        };
        let mut commands = vec![self.delete(uid)?];
        commands.extend(self.ledger_change(&refund)?);
        Ok(Planned {
            command: Self::batch(&format!("ramasser {uid}"), commands),
            summary: format!("{what} ramassé"),
            uid: Some(uid),
            removed: vec![uid],
        })
    }

    // ----- sol, plantes, arbres -----

    fn dig(&mut self, x: f32, z: f32, radius: f32, depth: f32) -> Result<Planned, BuildError> {
        finite(&[x, z, radius, depth], "creuser")?;
        if !(0.25..=self.rules.max_dig_radius).contains(&radius) {
            return Err(BuildError::Invalid(format!(
                "rayon {radius} m invalide : entre 0,25 et {} m",
                self.rules.max_dig_radius
            )));
        }
        if depth == 0.0 || depth.abs() > self.rules.max_dig_depth {
            return Err(BuildError::Invalid(format!(
                "profondeur {depth} m invalide : non nulle, au plus {} m (négative = remblayer)",
                self.rules.max_dig_depth
            )));
        }
        let what = format!("le trou en ({x:.1}, {z:.1})");
        self.require_point(Right::Build, x, z, &what, true)?;
        let lo = Cell::containing([x - radius, 0.0, z - radius]);
        let hi = Cell::containing([x + radius, 0.0, z + radius]);
        for cx in lo.x..=hi.x {
            for cz in lo.z..=hi.z {
                let cell = Cell::new(cx, 0, cz);
                if let Some((uid, p)) = self.surface(cell, None)
                    && p.kind == PieceKind::Foundation
                {
                    let r = cell.rect();
                    let nx = x.clamp(r[0], r[2]);
                    let nz = z.clamp(r[1], r[3]);
                    if (nx - x).powi(2) + (nz - z).powi(2) < radius * radius {
                        return Err(BuildError::Unsupported(format!(
                            "{what} (rayon {radius} m) toucherait {} : on ne creuse pas sous une fondation",
                            Self::piece_name(uid, &p)
                        )));
                    }
                }
            }
        }
        let stone = (radius * radius * depth.abs()).round().max(1.0) as i64;
        let delta = if depth > 0.0 { stone } else { -stone };
        let ledger = self.ledger_change(&[(catalog::STONE, delta)])?;
        let uid = self.idx.allocate_uid();
        let edit = GroundEdit {
            x,
            z,
            radius,
            depth,
        };
        let mut commands = vec![Self::create(uid, vec![("GroundEdit", val(&edit))])];
        commands.extend(ledger);
        let verb = if depth > 0.0 { "creusé" } else { "remblayé" };
        Ok(Planned {
            command: Self::batch("creuser", commands),
            summary: format!(
                "sol {verb} en ({x}, {z}) : rayon {radius} m, profondeur {depth} m (modification {uid})"
            ),
            uid: Some(uid),
            removed: Vec::new(),
        })
    }

    fn check_spacing(
        &self,
        x: f32,
        z: f32,
        plant_gap: f32,
        tree_gap: f32,
    ) -> Result<(), BuildError> {
        for uid in self.idx.nature_near(x, z) {
            let (pos, gap, what) = if let Some(p) = self.idx.plants.get(&uid) {
                (*p, plant_gap, "la plante")
            } else if let Some(p) = self.idx.trees.get(&uid) {
                (*p, tree_gap, "l'arbre")
            } else {
                continue;
            };
            let d = ((pos[0] - x).powi(2) + (pos[1] - z).powi(2)).sqrt();
            if d < gap {
                return Err(BuildError::Occupied(format!(
                    "trop près de {what} {uid} ({d:.2} m, minimum {gap} m)"
                )));
            }
        }
        let cell = Cell::containing([x, 0.0, z]);
        if let Some((uid, p)) = self.surface(cell, None) {
            return Err(BuildError::Occupied(format!(
                "on ne plante pas sur {}",
                Self::piece_name(uid, &p)
            )));
        }
        Ok(())
    }

    fn plant(&mut self, species: &str, x: f32, z: f32) -> Result<Planned, BuildError> {
        finite(&[x, z], "position")?;
        let spec = catalog::plant(species).ok_or_else(|| {
            BuildError::NotFound(format!(
                "plante « {species} » inconnue ; plantes : {}",
                catalog::plant_ids()
            ))
        })?;
        let what = format!("la plante en ({x:.1}, {z:.1})");
        self.require_point(Right::Build, x, z, &what, true)?;
        self.check_spacing(x, z, PLANT_SPACING, TREE_PLANT_SPACING)?;
        let uid = self.idx.allocate_uid();
        let plant = Plant {
            species: spec.id.to_owned(),
            x,
            z,
            planted_at: self.clock,
            stage: PlantStage::Seed,
            planter: self.actor.name().to_owned(),
        };
        Ok(Planned {
            command: Self::create(uid, vec![("Plant", val(&plant))]),
            summary: format!(
                "{} {uid} semé(e) en ({x}, {z}) ; pousse dans {} ticks, mûr(e) dans {} ticks",
                spec.id, spec.sprout_ticks, spec.mature_ticks
            ),
            uid: Some(uid),
            removed: Vec::new(),
        })
    }

    fn harvest(&mut self, uid: u64) -> Result<Planned, BuildError> {
        let (_, p) = self.object::<Plant>(uid, ObjectKind::Plant, "plante")?;
        let p = p.clone();
        let what = format!("la plante {uid} ({})", p.species);
        self.require_point(Right::Build, p.x, p.z, &what, true)?;
        let spec = catalog::plant(&p.species);
        if p.stage != PlantStage::Mature {
            let left = spec.map_or(0, |s| {
                (p.planted_at + s.mature_ticks).saturating_sub(self.clock)
            });
            return Err(BuildError::State(format!(
                "{what} est au stade « {} » ; mûre dans {left} ticks ({:.0} s à 20 Hz)",
                p.stage.label(),
                left as f64 / 20.0
            )));
        }
        let (item, n) = spec.map_or(("récolte", 1), |s| s.harvest);
        let mut commands = vec![self.delete(uid)?];
        commands.extend(self.ledger_change(&[(item, i64::from(n))])?);
        Ok(Planned {
            command: Self::batch(&format!("récolter {uid}"), commands),
            summary: format!("{what} récoltée : {n} {item}"),
            uid: Some(uid),
            removed: vec![uid],
        })
    }

    fn spawn_tree(&mut self, species: &str, x: f32, z: f32) -> Result<Planned, BuildError> {
        finite(&[x, z], "position")?;
        let spec = catalog::tree(species).ok_or_else(|| {
            BuildError::NotFound(format!(
                "arbre « {species} » inconnu ; arbres : {}",
                catalog::tree_ids()
            ))
        })?;
        let what = format!("l'arbre en ({x:.1}, {z:.1})");
        self.require_point(Right::Build, x, z, &what, false)?;
        self.check_spacing(x, z, TREE_PLANT_SPACING, TREE_SPACING)?;
        let uid = self.idx.allocate_uid();
        let tree = Tree {
            species: spec.id.to_owned(),
            x,
            z,
            hp: spec.hp,
            max_hp: spec.hp,
            state: TreeState::Standing,
            felled_at: None,
        };
        Ok(Planned {
            command: Self::create(uid, vec![("Tree", val(&tree))]),
            summary: format!("{} {uid} planté en ({x}, {z}) ({} PV)", spec.id, spec.hp),
            uid: Some(uid),
            removed: Vec::new(),
        })
    }

    fn chop(&mut self, uid: u64) -> Result<Planned, BuildError> {
        let (_, t) = self.object::<Tree>(uid, ObjectKind::Tree, "arbre")?;
        let mut t = t.clone();
        let what = format!("l'arbre {uid} ({})", t.species);
        self.require_point(Right::Build, t.x, t.z, &what, true)?;
        let spec = catalog::tree(&t.species);
        if t.state == TreeState::Stump {
            let left = spec.map_or(0, |s| {
                (t.felled_at.unwrap_or(0) + s.regrow_ticks).saturating_sub(self.clock)
            });
            return Err(BuildError::State(format!(
                "{what} est déjà abattu (souche) ; il repousse dans {left} ticks"
            )));
        }
        t.hp = t.hp.saturating_sub(self.rules.chop_damage.max(1));
        let mut ledger = None;
        let summary = if t.hp == 0 {
            t.state = TreeState::Stump;
            t.felled_at = Some(self.clock);
            let wood = spec.map_or(5, |s| s.wood);
            ledger = self.ledger_change(&[(catalog::WOOD, i64::from(wood))])?;
            format!("{what} abattu : il reste une souche ; +{wood} bois")
        } else {
            format!("{what} touché : {}/{} PV", t.hp, t.max_hp)
        };
        let mut commands = vec![self.set(uid, "Tree", val(&t))?];
        commands.extend(ledger);
        Ok(Planned {
            command: Self::batch(&format!("abattre {uid}"), commands),
            summary,
            uid: Some(uid),
            removed: Vec::new(),
        })
    }

    // ----- portes, propriétés, clés -----

    fn door(&self, uid: u64) -> Result<(PieceInfo, Door), BuildError> {
        let (e, piece) = self.object::<BuildPiece>(uid, ObjectKind::Piece, "porte")?;
        if piece.kind != PieceKind::Door {
            let doors: Vec<String> = self
                .idx
                .pieces
                .iter()
                .filter(|(_, p)| p.kind == PieceKind::Door)
                .map(|(u, _)| u.to_string())
                .collect();
            return Err(BuildError::NotFound(format!(
                "l'objet {uid} est {}, pas une porte ; portes : {}",
                piece.kind.label(),
                fmt_list(&doors, "aucune")
            )));
        }
        let door = self.world.get::<Door>(e).copied().unwrap_or_default();
        let info = self
            .idx
            .piece(uid)
            .ok_or_else(|| BuildError::NotFound(format!("porte {uid} absente de l'index")))?;
        Ok((info, door))
    }

    fn toggle_door(&mut self, uid: u64) -> Result<Planned, BuildError> {
        let (info, mut door) = self.door(uid)?;
        if door.locked && *self.actor != Actor::System {
            let name = self.actor.name().to_owned();
            let has_key = self.idx.keys_of(uid).iter().any(|(_, h)| *h == name);
            let prop = self.property_at(info.cell.x, info.cell.z);
            let allowed = has_key || prop.is_some_and(|(_, p)| self.has_right(p, Right::Open));
            if !allowed {
                let holders: Vec<String> =
                    self.idx.keys_of(uid).into_iter().map(|(_, h)| h).collect();
                let owner = match prop {
                    Some((_, p)) => format!(
                        "appartient à « {} » ; colocataires : {}",
                        p.owner.as_deref().unwrap_or("personne"),
                        p.describe_roommates()
                    ),
                    None => "n'est dans aucune propriété".to_owned(),
                };
                return Err(BuildError::Denied(format!(
                    "la porte {uid} {owner} ; elle est verrouillée et tu (« {name} ») n'as pas de clé \
                     (clés données à : {})",
                    fmt_list(&holders, "personne")
                )));
            }
        }
        door.open = !door.open;
        Ok(Planned {
            command: self.set(uid, "Door", val(&door))?,
            summary: format!(
                "porte {uid} {}",
                if door.open { "ouverte" } else { "fermée" }
            ),
            uid: Some(uid),
            removed: Vec::new(),
        })
    }

    fn lock_door(&mut self, uid: u64, locked: bool) -> Result<Planned, BuildError> {
        let (info, mut door) = self.door(uid)?;
        let what = format!("verrouiller la porte {uid}");
        match self.property_at(info.cell.x, info.cell.z) {
            Some((pu, p)) => self.require_owner(pu, p, &what)?,
            None if *self.actor == Actor::System => {}
            None => {
                return Err(BuildError::Denied(format!(
                    "{what} : la porte n'est dans aucune propriété ; seul le serveur peut la (dé)verrouiller"
                )));
            }
        }
        door.locked = locked;
        Ok(Planned {
            command: self.set(uid, "Door", val(&door))?,
            summary: format!(
                "porte {uid} {}",
                if locked {
                    "verrouillée"
                } else {
                    "déverrouillée"
                }
            ),
            uid: Some(uid),
            removed: Vec::new(),
        })
    }

    fn create_property(
        &mut self,
        name: &str,
        min: [i32; 2],
        max: [i32; 2],
        owner: Option<&str>,
    ) -> Result<Planned, BuildError> {
        if *self.actor != Actor::System {
            return Err(BuildError::Denied(format!(
                "seul le serveur crée des parcelles (outil MCP property_create) ; tu es « {} »",
                self.actor.name()
            )));
        }
        if name.trim().is_empty() {
            return Err(BuildError::Invalid("nom de parcelle vide".to_owned()));
        }
        if min[0] > max[0] || min[1] > max[1] {
            return Err(BuildError::Invalid(format!(
                "min {min:?} doit être ≤ max {max:?} (cases [x, z], max inclus)"
            )));
        }
        let (w, d) = (max[0] - min[0] + 1, max[1] - min[1] + 1);
        if w > MAX_PROPERTY_CELLS || d > MAX_PROPERTY_CELLS {
            return Err(BuildError::Invalid(format!(
                "parcelle de {w} × {d} cases : au plus {MAX_PROPERTY_CELLS} × {MAX_PROPERTY_CELLS}"
            )));
        }
        let mut overlap = BTreeSet::new();
        for x in min[0]..=max[0] {
            for z in min[1]..=max[1] {
                if let Some(u) = self.idx.parcel_at(x, z) {
                    overlap.insert(u);
                }
            }
        }
        if !overlap.is_empty() {
            let list: Vec<String> = overlap.iter().map(ToString::to_string).collect();
            return Err(BuildError::Occupied(format!(
                "la parcelle ({}, {})-({}, {}) chevauche les propriétés {} ; parcelles : {}",
                min[0],
                min[1],
                max[0],
                max[1],
                list.join(", "),
                self.describe_parcels()
            )));
        }
        let owner = owner.map(str::trim).filter(|o| !o.is_empty());
        let uid = self.idx.allocate_uid();
        let p = Property {
            name: name.to_owned(),
            owner: owner.map(str::to_owned),
            roommates: Vec::new(),
            min,
            max,
        };
        Ok(Planned {
            command: Self::create(uid, vec![("Property", val(&p))]),
            summary: format!(
                "propriété {uid} « {name} » créée : cases ({}, {})-({}, {}) ({w} × {d}, {:.0} × {:.0} m), propriétaire : {}",
                min[0],
                min[1],
                max[0],
                max[1],
                w as f32 * CELL_SIZE,
                d as f32 * CELL_SIZE,
                owner.unwrap_or("aucun")
            ),
            uid: Some(uid),
            removed: Vec::new(),
        })
    }

    fn set_owner(&mut self, uid: u64, owner: Option<&str>) -> Result<Planned, BuildError> {
        let (_, p) = self.object::<Property>(uid, ObjectKind::Property, "propriété")?;
        let mut p = p.clone();
        let owner = owner.map(str::trim).filter(|o| !o.is_empty());
        let claiming = p.owner.is_none() && owner.is_some_and(|o| self.actor.is(o));
        if !claiming {
            self.require_owner(uid, &p, "changer de propriétaire")?;
        }
        let changed = p.owner.as_deref() != owner;
        let summary = match owner {
            Some(o) => format!("propriété {uid} « {} » : propriétaire « {o} »", p.name),
            None => format!("propriété {uid} « {} » libérée", p.name),
        };
        let cleared = changed && !p.roommates.is_empty();
        if changed {
            p.owner = owner.map(str::to_owned);
            p.roommates.clear();
        }
        Ok(Planned {
            command: self.set(uid, "Property", val(&p))?,
            summary: if cleared {
                format!("{summary} (colocataires retirés)")
            } else {
                summary
            },
            uid: Some(uid),
            removed: Vec::new(),
        })
    }

    fn add_roommate(
        &mut self,
        uid: u64,
        name: &str,
        rights: Rights,
    ) -> Result<Planned, BuildError> {
        let (_, p) = self.object::<Property>(uid, ObjectKind::Property, "propriété")?;
        let mut p = p.clone();
        self.require_owner(uid, &p, "ajouter un colocataire")?;
        let name = name.trim();
        if name.is_empty() {
            return Err(BuildError::Invalid("nom de colocataire vide".to_owned()));
        }
        if p.owner.as_deref() == Some(name) {
            return Err(BuildError::Invalid(format!(
                "« {name} » est déjà propriétaire de la propriété {uid}"
            )));
        }
        match p.roommates.iter_mut().find(|r| r.name == name) {
            Some(r) => r.rights = rights,
            None => p.roommates.push(Roommate {
                name: name.to_owned(),
                rights,
            }),
        }
        Ok(Planned {
            command: self.set(uid, "Property", val(&p))?,
            summary: format!(
                "« {name} » colocataire de la propriété {uid} « {} » ({})",
                p.name,
                rights.describe()
            ),
            uid: Some(uid),
            removed: Vec::new(),
        })
    }

    fn remove_roommate(&mut self, uid: u64, name: &str) -> Result<Planned, BuildError> {
        let (_, p) = self.object::<Property>(uid, ObjectKind::Property, "propriété")?;
        let mut p = p.clone();
        self.require_owner(uid, &p, "retirer un colocataire")?;
        let before = p.roommates.len();
        p.roommates.retain(|r| r.name != name);
        if p.roommates.len() == before {
            return Err(BuildError::NotFound(format!(
                "« {name} » n'est pas colocataire de la propriété {uid} ; colocataires : {}",
                p.describe_roommates()
            )));
        }
        Ok(Planned {
            command: self.set(uid, "Property", val(&p))?,
            summary: format!("« {name} » n'est plus colocataire de la propriété {uid}"),
            uid: Some(uid),
            removed: Vec::new(),
        })
    }

    fn door_owner_check(&self, door: u64, info: &PieceInfo, what: &str) -> Result<(), BuildError> {
        match self.property_at(info.cell.x, info.cell.z) {
            Some((pu, p)) => self.require_owner(pu, p, what),
            None if *self.actor == Actor::System => Ok(()),
            None => Err(BuildError::Denied(format!(
                "{what} : la porte {door} n'est dans aucune propriété ; seul le serveur gère ses clés"
            ))),
        }
    }

    fn give_key(&mut self, door: u64, to: &str) -> Result<Planned, BuildError> {
        let (info, _) = self.door(door)?;
        let to = to.trim();
        if to.is_empty() {
            return Err(BuildError::Invalid(
                "destinataire de la clé vide".to_owned(),
            ));
        }
        self.door_owner_check(door, &info, "donner une clé")?;
        if let Some((k, _)) = self.idx.keys_of(door).into_iter().find(|(_, h)| h == to) {
            return Err(BuildError::Occupied(format!(
                "« {to} » a déjà la clé {k} de la porte {door}"
            )));
        }
        let uid = self.idx.allocate_uid();
        let key = Key {
            door,
            holder: to.to_owned(),
        };
        Ok(Planned {
            command: Self::create(uid, vec![("Key", val(&key))]),
            summary: format!("clé {uid} de la porte {door} donnée à « {to} »"),
            uid: Some(uid),
            removed: Vec::new(),
        })
    }

    fn revoke_key(&mut self, key: u64) -> Result<Planned, BuildError> {
        let (_, k) = self.object::<Key>(key, ObjectKind::Key, "clé")?;
        let k = k.clone();
        if !self.actor.is(&k.holder) {
            let info = self.idx.piece(k.door).ok_or_else(|| {
                BuildError::NotFound(format!("porte {} de la clé {key} introuvable", k.door))
            })?;
            self.door_owner_check(k.door, &info, "reprendre une clé")?;
        }
        Ok(Planned {
            command: self.delete(key)?,
            summary: format!(
                "clé {key} de la porte {} reprise à « {} »",
                k.door, k.holder
            ),
            uid: Some(key),
            removed: vec![key],
        })
    }
}
