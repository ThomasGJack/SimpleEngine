//! Index du monde modifiable (ressource [`WorldObjects`]) : qui occupe quelle case, quelle
//! parcelle couvre quelle case, où sont les meubles, plantes et arbres. Il sert aux
//! validations (soutien, collisions, permissions) sans parcourir tout le monde.
//!
//! L'ECS reste la seule source de vérité : l'index est reconstruit à partir des composants.
//! [`sync`] le met à jour (changements détectés par `bevy_ecs` + disparitions), y compris
//! après une modification faite par un autre chemin (MCP `set_component`, undo…). Il note
//! aussi les objets à sauvegarder ([`crate::take_changes`]).

use std::collections::{BTreeSet, HashMap};

use bevy_ecs::entity::Entity;
use bevy_ecs::query::{Changed, Or, With};
use bevy_ecs::resource::Resource;
use bevy_ecs::system::{Query, SystemState};
use bevy_ecs::world::{Mut, World};

use se_destruction::structure::pieces::ruined;
use se_destruction::{Breakable, Fallen, Rubble, RubbleShards, StructurePart, StructureWear};
use se_ecs::Transform3d;
use se_physics::Collider3d;

use crate::components::{
    BuildPiece, Door, Furniture, GroundEdit, Key, Ledger, PieceKind, Plant, Property, Tree,
    WorldObject,
};
use crate::grid::{Cell, Edge, Side, Slot};

/// Nature d'un objet du monde (d'après ses composants).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ObjectKind {
    /// [`BuildPiece`].
    Piece,
    /// [`Furniture`].
    Furniture,
    /// [`GroundEdit`].
    GroundEdit,
    /// [`Plant`].
    Plant,
    /// [`Tree`].
    Tree,
    /// [`Property`].
    Property,
    /// [`Key`].
    Key,
    /// [`Ledger`].
    Ledger,
    /// Aucun composant de nature (objet incomplet).
    Unknown,
}

impl ObjectKind {
    /// Toutes les natures connues.
    pub const ALL: [Self; 8] = [
        Self::Piece,
        Self::Furniture,
        Self::GroundEdit,
        Self::Plant,
        Self::Tree,
        Self::Property,
        Self::Key,
        Self::Ledger,
    ];

    /// Nom court (colonne `kind` en base, filtres MCP).
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::Piece => "piece",
            Self::Furniture => "furniture",
            Self::GroundEdit => "ground_edit",
            Self::Plant => "plant",
            Self::Tree => "tree",
            Self::Property => "property",
            Self::Key => "key",
            Self::Ledger => "ledger",
            Self::Unknown => "unknown",
        }
    }

    /// Nature d'après le nom court.
    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.id() == id)
    }

    /// Nature de `entity`.
    #[must_use]
    pub fn of(world: &World, entity: Entity) -> Self {
        let Ok(e) = world.get_entity(entity) else {
            return Self::Unknown;
        };
        if e.contains::<BuildPiece>() {
            Self::Piece
        } else if e.contains::<Furniture>() {
            Self::Furniture
        } else if e.contains::<GroundEdit>() {
            Self::GroundEdit
        } else if e.contains::<Plant>() {
            Self::Plant
        } else if e.contains::<Tree>() {
            Self::Tree
        } else if e.contains::<Property>() {
            Self::Property
        } else if e.contains::<Key>() {
            Self::Key
        } else if e.contains::<Ledger>() {
            Self::Ledger
        } else {
            Self::Unknown
        }
    }
}

/// Plus grand uid suivi par le compteur (entier exact en Luau et en JSON).
const MAX_UID: u64 = (1 << 53) - 1;

/// Résumé d'une pièce dans l'index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PieceInfo {
    /// Type.
    pub kind: PieceKind,
    /// Case.
    pub cell: Cell,
    /// Rotation.
    pub rotation: u8,
}

impl PieceInfo {
    /// Emplacement occupé.
    #[must_use]
    pub fn slot(&self) -> Slot {
        slot_of(self.kind, self.cell, self.rotation)
    }
}

/// Emplacement d'une pièce `kind` posée en `cell` avec `rotation`.
#[must_use]
pub fn slot_of(kind: PieceKind, cell: Cell, rotation: u8) -> Slot {
    if kind.is_edge() {
        Slot::Edge(Edge::of(cell, Side::from_rotation(rotation)))
    } else if kind == PieceKind::Stairs {
        Slot::Volume(cell)
    } else {
        Slot::Surface(cell)
    }
}

/// Empreinte d'un meuble dans l'index.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FurnitureInfo {
    /// Niveau.
    pub level: i32,
    /// Rectangle au sol `[xmin, zmin, xmax, zmax]`.
    pub rect: [f32; 4],
}

type ColumnKey = (i32, i32);

/// Index des objets du monde modifiable (ressource ECS).
#[derive(Resource, Debug, Default)]
pub struct WorldObjects {
    pub(crate) by_uid: HashMap<u64, Entity>,
    pub(crate) kinds: HashMap<u64, ObjectKind>,
    pub(crate) slots: HashMap<Slot, u64>,
    pub(crate) pieces: HashMap<u64, PieceInfo>,
    pub(crate) furniture: HashMap<u64, FurnitureInfo>,
    pub(crate) furniture_cells: HashMap<Cell, BTreeSet<u64>>,
    pub(crate) plants: HashMap<u64, [f32; 2]>,
    pub(crate) trees: HashMap<u64, [f32; 2]>,
    pub(crate) nature_cells: HashMap<ColumnKey, BTreeSet<u64>>,
    pub(crate) properties: HashMap<u64, ([i32; 2], [i32; 2])>,
    pub(crate) parcel_cells: HashMap<ColumnKey, u64>,
    pub(crate) keys: HashMap<u64, (u64, String)>,
    pub(crate) ledger: Option<u64>,
    pub(crate) dirty: BTreeSet<u64>,
    pub(crate) removed: BTreeSet<u64>,
    pub(crate) next_uid: u64,
}

impl WorldObjects {
    /// Nombre d'objets indexés.
    #[must_use]
    pub fn len(&self) -> usize {
        self.by_uid.len()
    }

    /// Vrai si aucun objet n'est indexé.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.by_uid.is_empty()
    }

    /// Entité de l'objet `uid`.
    #[must_use]
    pub fn entity(&self, uid: u64) -> Option<Entity> {
        self.by_uid.get(&uid).copied()
    }

    /// Nature de l'objet `uid`.
    #[must_use]
    pub fn kind(&self, uid: u64) -> Option<ObjectKind> {
        self.kinds.get(&uid).copied()
    }

    /// Tous les uid, triés.
    #[must_use]
    pub fn uids(&self) -> Vec<u64> {
        let mut v: Vec<u64> = self.by_uid.keys().copied().collect();
        v.sort_unstable();
        v
    }

    /// Nombre d'objets par nature.
    #[must_use]
    pub fn count(&self, kind: ObjectKind) -> usize {
        self.kinds.values().filter(|k| **k == kind).count()
    }

    /// Pièce qui occupe `slot`.
    #[must_use]
    pub fn at(&self, slot: Slot) -> Option<(u64, PieceInfo)> {
        let uid = *self.slots.get(&slot)?;
        Some((uid, *self.pieces.get(&uid)?))
    }

    /// Résumé de la pièce `uid`.
    #[must_use]
    pub fn piece(&self, uid: u64) -> Option<PieceInfo> {
        self.pieces.get(&uid).copied()
    }

    /// Parcelle qui couvre la case `(x, z)`.
    #[must_use]
    pub fn parcel_at(&self, x: i32, z: i32) -> Option<u64> {
        self.parcel_cells.get(&(x, z)).copied()
    }

    /// uid des propriétés, triés.
    #[must_use]
    pub fn property_uids(&self) -> Vec<u64> {
        let mut v: Vec<u64> = self.properties.keys().copied().collect();
        v.sort_unstable();
        v
    }

    /// Clés existantes de la porte `door` : `(uid de la clé, porteur)`.
    #[must_use]
    pub fn keys_of(&self, door: u64) -> Vec<(u64, String)> {
        let mut v: Vec<(u64, String)> = self
            .keys
            .iter()
            .filter(|(_, (d, _))| *d == door)
            .map(|(uid, (_, holder))| (*uid, holder.clone()))
            .collect();
        v.sort();
        v
    }

    /// Meubles dont le centre est dans une case voisine de `cell` (même niveau), 3 × 3.
    pub(crate) fn furniture_near(&self, cell: Cell) -> Vec<u64> {
        let mut out = Vec::new();
        for dx in -1..=1 {
            for dz in -1..=1 {
                if let Some(set) = self.furniture_cells.get(&cell.offset(dx, dz)) {
                    out.extend(set.iter().copied());
                }
            }
        }
        out
    }

    /// Plantes et arbres dont la position est dans une colonne voisine (3 × 3).
    pub(crate) fn nature_near(&self, x: f32, z: f32) -> Vec<u64> {
        let c = Cell::containing([x, 0.0, z]);
        let mut out = Vec::new();
        for dx in -1..=1 {
            for dz in -1..=1 {
                if let Some(set) = self.nature_cells.get(&(c.x + dx, c.z + dz)) {
                    out.extend(set.iter().copied());
                }
            }
        }
        out
    }

    /// Réserve un nouvel uid.
    pub(crate) fn allocate_uid(&mut self) -> u64 {
        self.next_uid = self.next_uid.max(1);
        let uid = self.next_uid;
        self.next_uid += 1;
        uid
    }

    /// Les prochains uid seront plus grands que `uid`. Un uid démesuré (écrit à la main dans
    /// une scène) ne compte pas : la suite repartirait d'un nombre que ni la base ni Luau ne
    /// savent garder exactement.
    pub(crate) fn skip_uids(&mut self, uid: u64) {
        if uid <= MAX_UID {
            self.next_uid = self.next_uid.max(uid + 1);
        }
    }

    /// Prochain uid libre.
    #[must_use]
    pub fn next_uid(&self) -> u64 {
        self.next_uid.max(1)
    }

    fn unindex(&mut self, uid: u64) {
        self.kinds.remove(&uid);
        if let Some(info) = self.pieces.remove(&uid) {
            let slot = info.slot();
            if self.slots.get(&slot) == Some(&uid) {
                self.slots.remove(&slot);
            }
        }
        if let Some(info) = self.furniture.remove(&uid) {
            let cell = furniture_cell(&info);
            if let Some(set) = self.furniture_cells.get_mut(&cell) {
                set.remove(&uid);
            }
        }
        for pos in [self.plants.remove(&uid), self.trees.remove(&uid)]
            .into_iter()
            .flatten()
        {
            let c = Cell::containing([pos[0], 0.0, pos[1]]);
            if let Some(set) = self.nature_cells.get_mut(&(c.x, c.z)) {
                set.remove(&uid);
            }
        }
        if let Some((min, max)) = self.properties.remove(&uid) {
            for x in min[0]..=max[0] {
                for z in min[1]..=max[1] {
                    if self.parcel_cells.get(&(x, z)) == Some(&uid) {
                        self.parcel_cells.remove(&(x, z));
                    }
                }
            }
        }
        self.keys.remove(&uid);
        if self.ledger == Some(uid) {
            self.ledger = None;
        }
    }

    fn index(&mut self, world: &World, uid: u64, entity: Entity) {
        self.unindex(uid);
        self.by_uid.insert(uid, entity);
        self.skip_uids(uid);
        let kind = ObjectKind::of(world, entity);
        self.kinds.insert(uid, kind);
        match kind {
            ObjectKind::Piece => {
                if let Some(p) = world.get::<BuildPiece>(entity) {
                    let info = PieceInfo {
                        kind: p.kind,
                        cell: p.cell(),
                        rotation: p.rotation % 4,
                    };
                    // Brisée ou tombée, elle ne porte plus rien et laisse sa place.
                    if !ruined(world, entity) {
                        self.slots.insert(info.slot(), uid);
                    }
                    self.pieces.insert(uid, info);
                }
            }
            ObjectKind::Furniture => {
                if let Some(f) = world.get::<Furniture>(entity) {
                    let info = crate::request::furniture_footprint(f);
                    self.furniture_cells
                        .entry(furniture_cell(&info))
                        .or_default()
                        .insert(uid);
                    self.furniture.insert(uid, info);
                }
            }
            ObjectKind::Plant => {
                if let Some(p) = world.get::<Plant>(entity) {
                    self.add_nature(uid, [p.x, p.z], false);
                }
            }
            ObjectKind::Tree => {
                if let Some(t) = world.get::<Tree>(entity) {
                    self.add_nature(uid, [t.x, t.z], true);
                }
            }
            ObjectKind::Property => {
                if let Some(p) = world.get::<Property>(entity) {
                    for x in p.min[0]..=p.max[0] {
                        for z in p.min[1]..=p.max[1] {
                            self.parcel_cells.insert((x, z), uid);
                        }
                    }
                    self.properties.insert(uid, (p.min, p.max));
                }
            }
            ObjectKind::Key => {
                if let Some(k) = world.get::<Key>(entity) {
                    self.keys.insert(uid, (k.door, k.holder.clone()));
                }
            }
            ObjectKind::Ledger => self.ledger = Some(uid),
            ObjectKind::GroundEdit | ObjectKind::Unknown => {}
        }
    }

    fn add_nature(&mut self, uid: u64, pos: [f32; 2], tree: bool) {
        let c = Cell::containing([pos[0], 0.0, pos[1]]);
        self.nature_cells.entry((c.x, c.z)).or_default().insert(uid);
        if tree {
            self.trees.insert(uid, pos);
        } else {
            self.plants.insert(uid, pos);
        }
    }

    /// Retire un objet supprimé.
    pub(crate) fn forget(&mut self, uid: u64) {
        self.unindex(uid);
        if self.by_uid.remove(&uid).is_some() {
            self.removed.insert(uid);
            self.dirty.remove(&uid);
        }
    }
}

fn furniture_cell(info: &FurnitureInfo) -> Cell {
    let cx = (info.rect[0] + info.rect[2]) * 0.5;
    let cz = (info.rect[1] + info.rect[3]) * 0.5;
    Cell::containing([cx, 0.0, cz]).at_level(info.level)
}

/// Pièce porteuse (phase 160) qui s'abîme, tombe ou est remise en place.
type BearingChanged = (
    With<StructurePart>,
    Or<(
        Changed<StructurePart>,
        Changed<Breakable>,
        Changed<Rubble>,
        Changed<RubbleShards>,
        Changed<StructureWear>,
        Changed<Fallen>,
        Changed<Collider3d>,
        (With<Fallen>, Changed<Transform3d>),
    )>,
);

type ChangedObjects = Query<
    'static,
    'static,
    (Entity, &'static WorldObject),
    Or<(
        Changed<WorldObject>,
        Changed<BuildPiece>,
        Changed<Door>,
        Changed<Furniture>,
        Changed<GroundEdit>,
        Changed<Plant>,
        Changed<Tree>,
        Changed<Property>,
        Changed<Key>,
        Changed<Ledger>,
        BearingChanged,
    )>,
>;

/// Détection des changements (ressource interne).
#[derive(Resource)]
pub(crate) struct ChangeTracker(SystemState<ChangedObjects>);

impl ChangeTracker {
    pub(crate) fn new(world: &mut World) -> Self {
        Self(SystemState::new(world))
    }
}

/// Met l'index à jour : objets disparus (suppression par n'importe quel chemin), puis
/// objets créés ou modifiés depuis le dernier appel. Appelé à chaque tick et après chaque
/// modification par un outil. Sans effet si le monde modifiable n'est pas installé.
pub fn sync(world: &mut World) {
    world.try_resource_scope(|world, mut idx: Mut<'_, WorldObjects>| sync_with(world, &mut idx));
}

fn sync_with(world: &mut World, idx: &mut WorldObjects) {
    let gone: Vec<u64> = idx
        .by_uid
        .iter()
        .filter(|(uid, e)| world.get::<WorldObject>(**e).map(|w| w.uid) != Some(**uid))
        .map(|(uid, _)| *uid)
        .collect();
    for uid in gone {
        idx.forget(uid);
    }
    sync_changes_with(world, idx);
}

/// Comme [`sync`] sans la recherche des disparitions (après une action dont on connaît les
/// suppressions).
pub(crate) fn sync_changes(world: &mut World) {
    world.try_resource_scope(|world, mut idx: Mut<'_, WorldObjects>| {
        sync_changes_with(world, &mut idx);
    });
}

fn sync_changes_with(world: &mut World, idx: &mut WorldObjects) {
    let Some(mut tracker) = world.remove_resource::<ChangeTracker>() else {
        return;
    };
    let changed: Vec<(Entity, u64)> = {
        match tracker.0.get(world) {
            Ok(query) => query.iter().map(|(e, w)| (e, w.uid)).collect(),
            Err(_) => Vec::new(),
        }
    };
    world.insert_resource(tracker);
    // Les modifications suivantes porteront un tick plus récent que cette lecture.
    world.increment_change_tick();
    for (entity, uid) in changed {
        // Un uid repris par une autre entité (undo d'une suppression) : l'ancienne a disparu.
        idx.index(world, uid, entity);
        idx.removed.remove(&uid);
        idx.dirty.insert(uid);
        crate::visual::refresh_visual(world, entity);
    }
}
