//! Pièces d'une voiture prêtes à dessiner : le modèle découpé d'après ses noms, puis plié.
//!
//! Tout se calcule hors de l'image, à partir du seul fichier et des dégâts reçus : deux
//! joueurs obtiennent la même épave.

use std::collections::{BTreeMap, HashMap};

use glam::{Quat, Vec2, Vec3};
use se_core::blades::Blades;
use se_render::{DetailVertex, MaterialData, MeshData, ModelData, Skeleton, Vertex3d};
use se_vehicle::damage::details::detail;
use se_vehicle::damage::parts::{Named, Place, hinge, named, usual_place};
use se_vehicle::damage::{Axle, Dent, Detail, Lamp, Layout, Parts, Role, bent, bent_normal};
use se_vehicle::mechanism::names::stand_in;
use se_vehicle::mechanism::{Part, Rig};

use super::lamps::Sockets;

/// Arête de tôle la plus longue près d'un choc (m) : plus courte que les plis à montrer.
const FINE: f32 = 0.09;
/// Découpes successives au plus.
const MAX_CUTS: usize = 4;
/// Triangles d'une pièce pliée au plus.
const MAX_TRIANGLES: usize = 150_000;
/// Largeur (m) et hauteur au-dessus du verre d'une fissure.
const CRACK: (f32, f32) = (0.004, 0.004);

/// Ce que devient une pièce dans l'image.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) enum Slot {
    /// Tout ce qui suit la caisse.
    Body,
    /// Vitres de la caisse, dessinées en verre de près.
    Glass,
    /// Roue, qui tourne et braque.
    Wheel(usize),
    /// Étrier ou moyeu, qui braque.
    Hub(usize),
    /// Hélice ou rotor, rang dans [`CarModel::blades`].
    Blades(usize),
    /// Volant ou aiguille.
    Turning(Detail),
    /// Écran ou feu, plus ou moins allumé.
    Glowing(Detail, On),
    /// Pièce qui pend, avec ce qu'elle porte.
    Hanging(Role),
    /// Portière (avant gauche, avant droite, arrière gauche, arrière droite), avec son
    /// rétroviseur ; `glass` : sa vitre.
    Door { index: usize, glass: bool },
    /// Capot (`false`) ou coffre (`true`), avec sa vitre à part.
    Lid { trunk: bool, glass: bool },
    /// Pièce mécanique qui bouge, rang dans [`CarModel::rig`].
    Moving(usize),
    /// Accessoires et pièces internes fixés au moteur.
    Block,
    /// Carters du moteur et de la boîte.
    Casing,
    /// Moteur, boîte ou échappement d'un seul bloc, que la mécanique calculée remplace.
    StandIn,
    /// Pièces fixes du châssis : berceau, échappement, réservoir.
    Frame,
}

/// Ce qui porte un feu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub(super) enum On {
    Body,
    Door(usize),
    Lid(bool),
    Hanging(Role),
}

struct Piece {
    role: Role,
    hub: Option<usize>,
    blades: Option<usize>,
    detail: Option<Detail>,
    mesh: MeshData,
    low: Vec3,
    high: Vec3,
}

/// Roue d'un modèle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Wheel {
    pub(super) center: Vec3,
    pub(super) radius: f32,
}

/// Modèle d'une voiture, découpé.
pub(super) struct CarModel {
    pieces: Vec<Piece>,
    /// Matériaux du fichier, puis les deux de la casse.
    pub(super) data: ModelData,
    dark: usize,
    crack: usize,
    glass: Vec<bool>,
    pub(super) wheels: [Option<Wheel>; 4],
    /// Axes du volant et des aiguilles.
    pub(super) axles: BTreeMap<Detail, Axle>,
    /// D'où part la lumière des feux.
    pub(super) sockets: Sockets,
    /// Le modèle a des surfaces lumineuses à part.
    pub(super) lamps: bool,
    pub(super) low: Vec3,
    pub(super) high: Vec3,
    places: HashMap<Role, Place>,
    /// Pièces lues dans l'en-tête du fichier, avec leurs charnières.
    layout: Layout,
    /// Pièces mécaniques.
    pub(super) rig: Rig,
    /// La lunette est montée sur le coffre : c'est un hayon.
    tailgate: bool,
    /// Rien qu'une caisse, un capot et des roues toutes rondes : au repos, le modèle d'un bloc
    /// donne la même image que ses pièces, que les roues tournent ou non.
    pub(super) plain: bool,
}

/// Faire tourner `mesh` autour de l'axe X par `center` ne change pas son image.
fn revolves(mesh: &MeshData, center: Vec3) -> bool {
    /// Côtés au moins : en dessous, on verrait tourner les coins.
    const SIDES: f32 = 24.0;
    let mut rings: BTreeMap<[i32; 2], Vec<f32>> = BTreeMap::new();
    for v in &mesh.vertices {
        let p = Vec3::from(v.position) - center;
        let radius = p.y.hypot(p.z);
        if radius > 1e-3 {
            let ring = [p.x, radius].map(|c| (c * 500.0).round() as i32);
            rings.entry(ring).or_default().push(p.y.atan2(p.z));
        }
    }
    let widest = std::f32::consts::TAU / SIDES + 1e-3;
    mesh.detail.is_empty()
        && !rings.is_empty()
        && rings.into_values().all(|mut angles| {
            angles.sort_by(f32::total_cmp);
            let turn = |a: f32| a + std::f32::consts::TAU;
            let around = angles.last().zip(angles.first()).map(|(l, f)| turn(*f) - l);
            angles.windows(2).all(|w| w[1] - w[0] <= widest) && around.is_some_and(|a| a <= widest)
        })
}

/// Dégâts tels qu'ils changent la forme.
#[derive(Debug, Clone, PartialEq, Default)]
pub(super) struct Wreck {
    pub(super) dents: Vec<Dent>,
    pub(super) broken: Parts,
    pub(super) loose: Parts,
    pub(super) gone: Parts,
    pub(super) cracks: Vec<Vec3>,
    pub(super) center: Vec3,
}

impl Wreck {
    fn is_gone(&self, role: Role) -> bool {
        self.gone.has(role) || role.carrier().is_some_and(|c| self.gone.has(c))
    }
}

/// Portières, dans l'ordre des places.
pub(super) const DOORS: [Role; 4] = [Role::DoorFl, Role::DoorFr, Role::DoorRl, Role::DoorRr];

fn bounds(vertices: &[Vertex3d]) -> Option<(Vec3, Vec3)> {
    vertices
        .iter()
        .map(|v| Vec3::from(v.position))
        .fold(None, |b: Option<(Vec3, Vec3)>, p| match b {
            Some((l, h)) => Some((l.min(p), h.max(p))),
            None => Some((p, p)),
        })
}

/// Points d'où part la lumière : les feux du modèle, sinon leur place habituelle.
fn sockets(pieces: &[Piece], (low, high): (Vec3, Vec3)) -> Sockets {
    let middle = (low.x + high.x) * 0.5;
    let find = |left: bool, wanted: &dyn Fn(&Piece) -> bool| {
        pieces
            .iter()
            .filter(|p| wanted(p))
            .filter_map(|p| bounds(&p.mesh.vertices))
            .filter(|(l, h)| ((l.x + h.x) * 0.5 < middle) == left)
            .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
    };
    let place = |role: Role, main: Lamp, ahead: bool| {
        let left = matches!(role, Role::HeadlightL | Role::TaillightL);
        let (l, h) = find(left, &|p| p.detail == Some(Detail::Lamp(main)))
            .or_else(|| find(left, &|p| p.role == role))
            .unwrap_or_else(|| {
                let usual = usual_place(role, low, high);
                (usual.low, usual.high)
            });
        let c = (l + h) * 0.5;
        // Juste devant la surface, pour que la tôle ne fasse pas d'ombre à sa propre lampe.
        let z = if ahead { l.z - 0.06 } else { h.z + 0.2 };
        Vec3::new(c.x, c.y, z)
    };
    Sockets {
        front: [Role::HeadlightL, Role::HeadlightR].map(|r| Some(place(r, Lamp::Low, true))),
        rear: [Role::TaillightL, Role::TaillightR].map(|r| Some(place(r, Lamp::Tail, false))),
    }
}

/// Sépare un maillage en morceaux qui ne se touchent pas, puis les regroupe par pièce.
fn split(mesh: &MeshData, which: impl Fn(Vec3) -> Role) -> Vec<(Role, MeshData)> {
    // Les sommets sont doublés aux arêtes vives : on relie par la place.
    let mut same: HashMap<[u32; 3], u32> = HashMap::new();
    let mut root: Vec<u32> = (0..mesh.vertices.len() as u32).collect();
    fn find(root: &mut [u32], mut i: u32) -> u32 {
        while root[i as usize] != i {
            root[i as usize] = root[root[i as usize] as usize];
            i = root[i as usize];
        }
        i
    }
    for (i, v) in (0u32..).zip(&mesh.vertices) {
        let key = v.position.map(|c| (c + 0.0).to_bits());
        let first = *same.entry(key).or_insert(i);
        root[i as usize] = first;
    }
    for t in mesh.indices.as_chunks::<3>().0 {
        let a = find(&mut root, t[0]);
        for &i in &t[1..] {
            let b = find(&mut root, i);
            root[b as usize] = a;
        }
    }
    let mut boxes: HashMap<u32, (Vec3, Vec3)> = HashMap::new();
    for (i, v) in (0u32..).zip(&mesh.vertices) {
        let p = Vec3::from(v.position);
        let b = boxes.entry(find(&mut root, i)).or_insert((p, p));
        *b = (b.0.min(p), b.1.max(p));
    }
    let mut parts: Vec<(Role, MeshData, HashMap<u32, u32>)> = Vec::new();
    for t in mesh.indices.as_chunks::<3>().0 {
        let (low, high) = boxes[&find(&mut root, t[0])];
        let role = which((low + high) * 0.5);
        let k = parts.iter().position(|p| p.0 == role).unwrap_or_else(|| {
            let empty = MeshData {
                vertices: Vec::new(),
                indices: Vec::new(),
                skin: Vec::new(),
                morph_targets: Vec::new(),
                detail: Vec::new(),
                name: mesh.name.clone(),
                material: mesh.material,
            };
            parts.push((role, empty, HashMap::new()));
            parts.len() - 1
        });
        let (_, out, seen) = &mut parts[k];
        for i in t {
            let new = *seen.entry(*i).or_insert_with(|| {
                out.vertices.push(mesh.vertices[*i as usize]);
                out.detail.extend(mesh.detail.get(*i as usize));
                out.vertices.len() as u32 - 1
            });
            out.indices.push(new);
        }
    }
    parts.into_iter().map(|(role, m, _)| (role, m)).collect()
}

impl CarModel {
    /// Découpe `data` ; `None` si aucune pièce n'est nommée et que le modèle ne se plie pas
    /// (squelette, tissu). `axles` : axes lus dans le fichier, complétés d'après la forme des
    /// objets.
    pub(super) fn new(
        mut data: ModelData,
        layout: Layout,
        mut axles: BTreeMap<Detail, Axle>,
    ) -> Option<Self> {
        let animated = |m: &MeshData| !m.skin.is_empty() || !m.morph_targets.is_empty();
        if data.meshes.iter().any(animated) {
            return None;
        }
        let (low, high) = data.bounds()?;
        let mut pieces = Vec::new();
        for mesh in std::mem::take(&mut data.meshes) {
            let sound = mesh
                .indices
                .iter()
                .all(|i| (*i as usize) < mesh.vertices.len());
            let (Some((l, h)), true) = (bounds(&mesh.vertices), sound) else {
                continue;
            };
            let detail = detail(&mesh.name);
            if let Some(detail) = detail.filter(|d| d.turns()) {
                axles.entry(detail).or_insert_with(|| Axle::of_box(l, h));
            }
            let mut push = |role, hub, mesh: MeshData| {
                if let Some((low, high)) = bounds(&mesh.vertices) {
                    pieces.push(Piece {
                        role,
                        hub,
                        blades: (layout.blades.iter()).position(|b| b.name == mesh.name),
                        detail,
                        mesh,
                        low,
                        high,
                    });
                }
            };
            match named(&mesh.name) {
                None => push(Role::Body, None, mesh),
                Some(Named::One(role)) => push(role, None, mesh),
                Some(Named::Hub(i)) => push(Role::Body, Some(i), mesh),
                Some(Named::Several(group)) => {
                    if (h - l).x < 0.45 * (high - low).x {
                        push(group.at((l + h) * 0.5, (low, high)), None, mesh);
                    } else {
                        for (role, part) in split(&mesh, |at| group.at(at, (low, high))) {
                            push(role, None, part);
                        }
                    }
                }
            }
        }
        let mut places: HashMap<Role, Place> = HashMap::new();
        for p in pieces.iter().filter(|p| p.hub.is_none()) {
            let own = Place {
                low: p.low,
                high: p.high,
                pivot: None,
            };
            let place = places.entry(p.role).or_insert(own);
            place.low = place.low.min(p.low);
            place.high = place.high.max(p.high);
        }
        let wheels = Role::WHEELS.map(|role| {
            places.get(&role).map(|p| Wheel {
                center: p.center(),
                radius: ((p.high.y - p.low.y) * 0.5).max(0.05),
            })
        });
        let glass = data
            .materials
            .iter()
            .map(|m| m.base_color[3] < 0.95)
            .collect();
        let lamps = pieces
            .iter()
            .any(|p| matches!(p.detail, Some(Detail::Lamp(_))));
        let dark = data.materials.len();
        data.materials.extend([
            MaterialData {
                name: "casse".to_owned(),
                base_color: [0.012, 0.012, 0.013, 1.0],
                roughness: 0.7,
                ..MaterialData::default()
            },
            MaterialData {
                name: "fissures".to_owned(),
                base_color: [0.62, 0.68, 0.7, 1.0],
                roughness: 0.35,
                ..MaterialData::default()
            },
        ]);
        let tailgate = match (places.get(&Role::Trunk), places.get(&Role::RearWindow)) {
            (Some(trunk), Some(glass)) => trunk.high.y > glass.high.y - 0.03,
            _ => false,
        };
        Some(Self {
            sockets: sockets(&pieces, (low, high)),
            pieces,
            data,
            dark,
            crack: dark + 1,
            glass,
            wheels,
            axles,
            lamps,
            low,
            high,
            places,
            layout,
            rig: Rig::default(),
            tailgate,
            plain: false,
        })
    }

    /// Le même, avec ses pièces mécaniques.
    pub(super) fn with_rig(mut self, rig: Rig) -> Self {
        self.rig = rig;
        let none = Wreck::default();
        self.plain = self.data.images.is_empty()
            && self.pieces.iter().all(|p| match self.slot(p, &none) {
                Some(Slot::Body) => true,
                Some(Slot::Lid { glass, .. }) => !glass,
                Some(Slot::Wheel(i)) => self.wheels[i].is_some_and(|w| revolves(&p.mesh, w.center)),
                _ => false,
            });
        self
    }

    /// Pièce de carrosserie qui emmène `role` avec elle.
    pub(super) fn holder(&self, role: Role) -> Role {
        if role == Role::RearWindow && self.tailgate {
            return Role::Trunk;
        }
        role.carrier().unwrap_or(role)
    }

    /// Pièce mécanique de l'objet `name`, si elle est dessinée à part.
    fn mechanical(&self, name: &str) -> Option<Slot> {
        let index = self.rig.index(name)?;
        match self.rig.items[index].part {
            Part::Screen => None,
            Part::Frame => Some(Slot::Frame),
            Part::Casing if self.rig.has_engine() => Some(Slot::Casing),
            Part::Block if self.rig.has_engine() => Some(Slot::Block),
            part if part.is_still() => None,
            _ => Some(Slot::Moving(index)),
        }
    }

    /// Le modèle a des roues, des hélices ou des rotors à part.
    pub(super) fn moves(&self) -> bool {
        self.wheels.iter().any(Option::is_some) || !self.layout.blades.is_empty()
    }

    /// Hélices et rotors.
    pub(super) fn blades(&self) -> &[Blades] {
        &self.layout.blades
    }

    /// Couleur du verre, s'il y en a : part de lumière qui traverse une vitre.
    pub(super) fn glass_color(&self) -> Option<[f32; 4]> {
        let clear = |i: usize| self.glass.get(i).copied().unwrap_or(false);
        let used = |p: &&Piece| clear(p.mesh.material);
        let panes = self.pieces.iter().filter(|p| p.role.is_glass());
        // Le verre des vitres, pas celui, rouge, d'un feu.
        let first = |list: &mut dyn Iterator<Item = &Piece>| list.map(|p| p.mesh.material).min();
        let i = first(&mut panes.filter(used))
            .or_else(|| first(&mut self.pieces.iter().filter(used)))?;
        let [r, g, b, a] = self.data.materials[i].base_color;
        // Une vitre teintée garde la nuance de sa couleur ; une face laisse √couleur.
        let through = (1.0 - a).clamp(0.05, 0.98);
        let most = r.max(g).max(b).max(1e-3);
        let shade = |c: f32| (through * (0.6 + 0.4 * c / most)).powi(2);
        Some([shade(r), shade(g), shade(b), 1.0])
    }

    /// Place d'une pièce.
    pub(super) fn place(&self, role: Role) -> Option<&Place> {
        self.places.get(&role)
    }

    /// D'où part la lumière des feux encore en état, sur la tôle pliée.
    pub(super) fn lit_sockets(&self, wreck: &Wreck) -> Sockets {
        let left = |points: [Option<Vec3>; 2], roles: [Role; 2]| {
            std::array::from_fn(|i| {
                let whole = !wreck.is_gone(roles[i]) && !wreck.broken.has(roles[i]);
                points[i]
                    .filter(|_| whole)
                    .map(|p| bent(p, &wreck.dents, wreck.center))
            })
        };
        Sockets {
            front: left(self.sockets.front, [Role::HeadlightL, Role::HeadlightR]),
            rear: left(self.sockets.rear, [Role::TaillightL, Role::TaillightR]),
        }
    }

    /// Charnière de `role` : point plié et axe.
    pub(super) fn hinge(&self, role: Role, wreck: &Wreck) -> Option<(Vec3, Vec3)> {
        let named = self.layout.places.get(&role);
        let place = named.or_else(|| self.places.get(&role))?;
        let (point, axis) = hinge(role, place);
        Some((bent(point, &wreck.dents, wreck.center), axis))
    }

    fn slot(&self, p: &Piece, wreck: &Wreck) -> Option<Slot> {
        if let Some(i) = p.blades {
            return Some(Slot::Blades(i));
        }
        if let Some(i) = p.hub {
            return (!wreck.gone.has(Role::WHEELS[i])).then_some(Slot::Hub(i));
        }
        if wreck.is_gone(p.role) {
            return None;
        }
        if p.role.is_glass() && p.role != Role::Windshield && wreck.broken.has(p.role) {
            return None;
        }
        if let Some(i) = p.role.wheel() {
            return Some(Slot::Wheel(i));
        }
        if !self.rig.has_engine() && stand_in(&p.mesh.name) {
            return Some(Slot::StandIn);
        }
        if let Some(slot) = self.mechanical(&p.mesh.name) {
            return Some(slot);
        }
        let holder = self.holder(p.role);
        let hangs = wreck.loose.has(holder);
        let door = DOORS
            .iter()
            .position(|d| p.role == *d || p.role.carrier() == Some(*d))
            .filter(|i| self.places.contains_key(&DOORS[*i]));
        let lid = matches!(holder, Role::Hood | Role::Trunk).then_some(holder == Role::Trunk);
        match p.detail {
            Some(d) if d.turns() => return Some(Slot::Turning(d)),
            // Un feu cassé ne s'allume plus : il suit sa pièce comme le reste.
            Some(d) if !wreck.broken.has(p.role) => {
                let on = match door {
                    _ if hangs => On::Hanging(holder),
                    Some(i) => On::Door(i),
                    None if lid.is_some() => On::Lid(holder == Role::Trunk),
                    None => On::Body,
                };
                return Some(Slot::Glowing(d, on));
            }
            _ => {}
        }
        if hangs {
            return Some(Slot::Hanging(holder));
        }
        let clear = self.glass.get(p.mesh.material).copied().unwrap_or(false);
        if let Some(index) = door {
            return Some(Slot::Door {
                index,
                glass: clear,
            });
        }
        if let Some(trunk) = lid {
            return Some(Slot::Lid {
                trunk,
                glass: clear,
            });
        }
        Some(if clear { Slot::Glass } else { Slot::Body })
    }

    /// Formes de la voiture abîmée, sauf ses roues, ses étriers et ses hélices, qui ne plient pas.
    pub(super) fn wrecked(&self, wreck: &Wreck) -> Vec<(Slot, ModelData)> {
        let mut out: Vec<(Slot, Vec<MeshData>)> = Vec::new();
        for p in &self.pieces {
            let Some(slot) = self.slot(p, wreck) else {
                continue;
            };
            if matches!(slot, Slot::Wheel(_) | Slot::Hub(_) | Slot::Blades(_)) {
                continue;
            }
            // Un volant garde sa forme ; il se déplace avec la tôle.
            let turns = match slot {
                Slot::Turning(_) => true,
                // Une vitre plie avec sa portière.
                Slot::Moving(i) => !matches!(self.rig.items[i].part, Part::Window(_)),
                _ => false,
            };
            let mut mesh = if turns {
                p.mesh.clone()
            } else {
                fold(p, wreck)
            };
            let lamp = matches!(p.detail, Some(Detail::Lamp(_)));
            if (lamp || p.role.is_light()) && wreck.broken.has(p.role) {
                mesh.material = self.dark;
                mesh.detail.clear();
            }
            add(&mut out, slot, mesh);
        }
        if !wreck.cracks.is_empty() && !wreck.is_gone(Role::Windshield) {
            let mesh = self.cracks(wreck);
            if !mesh.indices.is_empty() {
                add(&mut out, Slot::Body, mesh);
            }
        }
        out.into_iter()
            .map(|(slot, meshes)| (slot, self.model(meshes)))
            .collect()
    }

    /// Voiture intacte : caisse, verre, roues, étriers. Seules les images de la première forme
    /// sont envoyées ; les autres donnent leur moyenne aux reflets.
    pub(super) fn whole(&self) -> Vec<(Slot, ModelData)> {
        let wreck = Wreck::default();
        let mut out: Vec<(Slot, Vec<MeshData>)> = vec![(Slot::Body, Vec::new())];
        for p in &self.pieces {
            if let Some(slot) = self.slot(p, &wreck) {
                add(&mut out, slot, p.mesh.clone());
            }
        }
        out.into_iter()
            .map(|(slot, meshes)| (slot, self.model(meshes)))
            .collect()
    }

    /// Pièce tombée, autour de `seat`.
    pub(super) fn fallen(&self, part: Role, wreck: &Wreck, seat: Vec3) -> ModelData {
        let mut meshes: Vec<(Slot, Vec<MeshData>)> = Vec::new();
        for p in &self.pieces {
            let rides = p.role == part || p.role.carrier() == Some(part);
            if !rides || p.hub.is_some() || wreck.gone.has(p.role) {
                continue;
            }
            let mut mesh = if part.wheel().is_some() {
                p.mesh.clone()
            } else {
                fold(p, wreck)
            };
            // Plus de courant : ses feux sont éteints.
            if matches!(p.detail, Some(Detail::Lamp(_))) {
                mesh.material = self.dark;
                mesh.detail.clear();
            }
            for v in &mut mesh.vertices {
                v.position = (Vec3::from(v.position) - seat).to_array();
            }
            add(&mut meshes, Slot::Body, mesh);
        }
        let meshes = meshes.pop().map_or_else(Vec::new, |(_, m)| m);
        self.model(meshes)
    }

    fn model(&self, meshes: Vec<MeshData>) -> ModelData {
        ModelData {
            origin: self.data.origin.clone(),
            meshes,
            materials: self.data.materials.clone(),
            images: self.data.images.clone(),
            notes: Vec::new(),
            lods: Vec::new(),
            skeleton: Skeleton::default(),
        }
    }

    /// Fissures du pare-brise : des branches qui partent de chaque impact et des cercles qui
    /// les relient, posés sur le verre plié.
    fn cracks(&self, wreck: &Wreck) -> MeshData {
        let mut mesh = MeshData {
            name: "fissures".to_owned(),
            vertices: Vec::new(),
            indices: Vec::new(),
            material: self.crack,
            skin: Vec::new(),
            detail: Vec::new(),
            morph_targets: Vec::new(),
        };
        let mut glass: Vec<[Vec3; 3]> = Vec::new();
        for p in self.pieces.iter().filter(|p| p.role == Role::Windshield) {
            for t in p.mesh.indices.as_chunks::<3>().0 {
                let at = |i: u32| Vec3::from(p.mesh.vertices[i as usize].position);
                glass.push([at(t[0]), at(t[1]), at(t[2])]);
            }
        }
        // Normale moyenne, vers l'extérieur ; les deux faces d'un verre épais s'annulent, on
        // compte donc chaque triangle du même côté.
        let out = Vec3::new(0.0, 0.8, -0.6);
        let normal: Vec3 = glass
            .iter()
            .map(|[a, b, c]| {
                let n = (*b - *a).cross(*c - *a);
                n * n.dot(out).signum()
            })
            .sum();
        let n = normal.normalize_or(out);
        let (u, v) = n.any_orthonormal_pair();
        let flat = |p: Vec3| Vec2::new(p.dot(u), p.dot(v));
        // Point du verre à la verticale d'un point du plan : la face du dessus.
        let onto = |q: Vec2| {
            glass
                .iter()
                .filter_map(|t| {
                    let [a, b, c] = t.map(flat);
                    let area = (b - a).perp_dot(c - a);
                    if area.abs() < 1e-9 {
                        return None;
                    }
                    let (s, r) = (
                        (q - a).perp_dot(c - a) / area,
                        (b - a).perp_dot(q - a) / area,
                    );
                    (s >= -1e-3 && r >= -1e-3 && s + r <= 1.001)
                        .then(|| t[0] + (t[1] - t[0]) * s + (t[2] - t[0]) * r)
                })
                .max_by(|a, b| a.dot(n).total_cmp(&b.dot(n)))
        };
        let mut line = |points: &[Vec2]| {
            for w in points.windows(2) {
                let (Some(a), Some(b)) = (onto(w[0]), onto(w[1])) else {
                    break;
                };
                let side = (b - a).cross(n).normalize_or_zero() * CRACK.0 * 0.5;
                let first = mesh.vertices.len() as u32;
                for p in [a - side, a + side, b + side, b - side] {
                    let p = p + n * CRACK.1;
                    let at = bent(p, &wreck.dents, wreck.center);
                    mesh.vertices.push(Vertex3d {
                        position: at.to_array(),
                        normal: bent_normal(p, at, n, &wreck.dents, wreck.center).to_array(),
                        uv: [0.0; 2],
                    });
                }
                // Les deux faces : on les voit aussi de l'intérieur.
                for k in [0, 1, 2, 0, 2, 3, 0, 2, 1, 0, 3, 2] {
                    mesh.indices.push(first + k);
                }
            }
        };
        for (k, crack) in wreck.cracks.iter().enumerate().take(12) {
            let middle = flat(*crack);
            // Même tirage chez tous : il ne dépend que du point d'impact.
            let seed = (crack.x * 1000.0).round() as i32 as u32 ^ (k as u32) << 20;
            let mut dice = seed.wrapping_mul(0x9E37_79B9) | 1;
            let mut roll = || {
                dice ^= dice << 13;
                dice ^= dice >> 17;
                dice ^= dice << 5;
                dice as f32 / u32::MAX as f32
            };
            let branches: Vec<Vec<Vec2>> = (0..13)
                .map(|i| {
                    let mut angle = (i as f32 + 0.6 * roll()) / 13.0 * std::f32::consts::TAU;
                    let steps = 5 + (roll() * roll() * 16.0) as usize;
                    let mut at = middle;
                    let mut points = vec![at];
                    for _ in 0..steps {
                        angle += (roll() - 0.5) * 0.45;
                        at += Vec2::from_angle(angle) * 0.045;
                        points.push(at);
                    }
                    points
                })
                .collect();
            for b in &branches {
                line(b);
            }
            for ring in [1_usize, 2, 4] {
                for i in 0..branches.len() {
                    let (a, b) = (&branches[i], &branches[(i + 1) % branches.len()]);
                    if roll() < 0.8
                        && let (Some(a), Some(b)) = (a.get(ring), b.get(ring))
                    {
                        line(&[*a, *b]);
                    }
                }
            }
        }
        mesh
    }
}

fn add(list: &mut Vec<(Slot, Vec<MeshData>)>, slot: Slot, mesh: MeshData) {
    match list.iter_mut().find(|(s, _)| *s == slot) {
        Some((_, meshes)) => {
            // Un maillage par matériau : autant d'appels de dessin en moins.
            let alike = |m: &&mut MeshData| {
                m.material == mesh.material && m.detail.is_empty() == mesh.detail.is_empty()
            };
            match meshes.iter_mut().find(alike) {
                Some(m) => {
                    let first = m.vertices.len() as u32;
                    m.vertices.extend(mesh.vertices);
                    m.detail.extend(mesh.detail);
                    m.indices.extend(mesh.indices.iter().map(|i| i + first));
                }
                None => meshes.push(mesh),
            }
        }
        None => list.push((slot, vec![mesh])),
    }
}

/// La pièce une fois pliée. La tôle proche d'un choc est d'abord découpée assez fin.
fn fold(piece: &Piece, wreck: &Wreck) -> MeshData {
    let mut mesh = piece.mesh.clone();
    let near: Vec<Dent> = wreck.dents.clone();
    if near.is_empty() {
        return mesh;
    }
    // Un point plie-t-il ? Même réponse des deux côtés d'une arête partagée.
    let bends = |p: Vec3| {
        near.iter()
            .any(|d| d.shift(p, wreck.center) != Vec3::ZERO || p.distance(d.at) < d.depth + 0.15)
    };
    for _ in 0..MAX_CUTS {
        if mesh.indices.len() / 3 > MAX_TRIANGLES || !cut(&mut mesh, &bends) {
            break;
        }
    }
    for (i, v) in mesh.vertices.iter_mut().enumerate() {
        let (p, n) = (Vec3::from(v.position), Vec3::from(v.normal));
        let at = bent(p, &wreck.dents, wreck.center);
        if at != p {
            let turned = bent_normal(p, at, n, &wreck.dents, wreck.center);
            v.position = at.to_array();
            v.normal = turned.to_array();
            // Le relief de la peinture tourne avec la tôle.
            if let Some(d) = mesh.detail.get_mut(i) {
                let (t, sign) = d.tangent();
                let turn = Quat::from_rotation_arc(n.normalize_or(Vec3::Y), turned);
                *d = DetailVertex::new(turn * t, sign, d.color(), d.uv);
            }
        }
    }
    mesh
}

/// Coupe en deux les arêtes trop longues qui vont plier ; `false` : plus rien à couper.
fn cut(mesh: &mut MeshData, bends: &impl Fn(Vec3) -> bool) -> bool {
    let mut middles: HashMap<(u32, u32), Option<u32>> = HashMap::new();
    let mut indices = Vec::with_capacity(mesh.indices.len());
    let mut any = false;
    for t in mesh.indices.as_chunks::<3>().0 {
        let t = [t[0], t[1], t[2]];
        let (vertices, detail) = (&mut mesh.vertices, &mut mesh.detail);
        let mid: [Option<u32>; 3] = std::array::from_fn(|k| {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            *middles.entry((a.min(b), a.max(b))).or_insert_with(|| {
                let (x, y) = (vertices[a as usize], vertices[b as usize]);
                let (p, q) = (Vec3::from(x.position), Vec3::from(y.position));
                let m = (p + q) * 0.5;
                if p.distance_squared(q) <= FINE * FINE || !(bends(m) || bends(p) || bends(q)) {
                    return None;
                }
                let n = Vec3::from(x.normal) + Vec3::from(y.normal);
                vertices.push(Vertex3d {
                    position: m.to_array(),
                    normal: n.normalize_or(Vec3::Y).to_array(),
                    uv: std::array::from_fn(|i| (x.uv[i] + y.uv[i]) * 0.5),
                });
                if let (Some(x), Some(y)) = (detail.get(a as usize), detail.get(b as usize)) {
                    detail.push(between(x, y));
                }
                Some(vertices.len() as u32 - 1)
            })
        });
        let [a, b, c] = t;
        any |= mid.iter().any(Option::is_some);
        match mid {
            [None, None, None] => indices.extend(t),
            [Some(m), None, None] => indices.extend([a, m, c, m, b, c]),
            [None, Some(m), None] => indices.extend([b, m, a, m, c, a]),
            [None, None, Some(m)] => indices.extend([c, m, b, m, a, b]),
            [Some(x), Some(y), None] => indices.extend([x, b, y, a, x, y, a, y, c]),
            [None, Some(x), Some(y)] => indices.extend([x, c, y, b, x, y, b, y, a]),
            [Some(y), None, Some(x)] => indices.extend([x, a, y, c, x, y, c, y, b]),
            [Some(x), Some(y), Some(z)] => {
                indices.extend([a, x, z, x, b, y, z, y, c, x, y, z]);
            }
        }
    }
    mesh.indices = indices;
    any
}

/// Données de cartes au milieu d'une arête.
fn between(a: &DetailVertex, b: &DetailVertex) -> DetailVertex {
    let ((t, sign), (u, _), c, d) = (a.tangent(), b.tangent(), a.color(), b.color());
    DetailVertex::new(
        (t + u).normalize_or(t),
        sign,
        std::array::from_fn(|i| (c[i] + d[i]) * 0.5),
        std::array::from_fn(|i| (a.uv[i] + b.uv[i]) * 0.5),
    )
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn slab(name: &str, low: Vec3, high: Vec3, material: usize) -> MeshData {
        let mut mesh = ModelData::builtin("@cube").unwrap().meshes.remove(0);
        let (l, h) = bounds(&mesh.vertices).unwrap();
        for v in &mut mesh.vertices {
            let t = (Vec3::from(v.position) - l) / (h - l);
            v.position = (low + t * (high - low)).to_array();
        }
        mesh.name = name.to_owned();
        mesh.material = material;
        mesh
    }

    fn car() -> CarModel {
        let mut wheels = slab(
            "roues",
            Vec3::new(-0.9, 0.0, -1.6),
            Vec3::new(-0.7, 0.6, -1.0),
            0,
        );
        for (x, z) in [(1.6, 0.0), (0.0, 2.6), (1.6, 2.6)] {
            let one = slab(
                "roues",
                Vec3::new(-0.9 + x, 0.0, -1.6 + z),
                Vec3::new(-0.7 + x, 0.6, -1.0 + z),
                0,
            );
            let first = wheels.vertices.len() as u32;
            wheels.vertices.extend(one.vertices);
            wheels.indices.extend(one.indices.iter().map(|i| i + first));
        }
        let mut data = ModelData::builtin("@cube").unwrap();
        data.materials = vec![
            MaterialData::default(),
            MaterialData {
                base_color: [0.1, 0.1, 0.1, 0.4],
                ..MaterialData::default()
            },
        ];
        data.meshes = vec![
            slab(
                "body",
                Vec3::new(-0.9, 0.3, -2.0),
                Vec3::new(0.9, 0.9, 2.0),
                0,
            ),
            slab(
                "capot",
                Vec3::new(-0.8, 0.9, -1.9),
                Vec3::new(0.8, 0.95, -0.9),
                0,
            ),
            slab(
                "windshield",
                Vec3::new(-0.7, 0.9, -0.9),
                Vec3::new(0.7, 1.4, -0.8),
                1,
            ),
            slab(
                "phare_g",
                Vec3::new(-0.8, 0.6, -2.05),
                Vec3::new(-0.5, 0.8, -1.95),
                0,
            ),
            wheels,
        ];
        let map = BTreeMap::new();
        CarModel::new(data, Layout::default(), map).unwrap()
    }

    fn hit() -> Wreck {
        Wreck {
            dents: vec![Dent {
                at: Vec3::new(0.0, 0.6, -2.0),
                push: Vec3::Z,
                depth: 0.5,
                width: 0.9,
                height: 0.5,
            }],
            center: Vec3::new(0.0, 0.7, 0.0),
            ..Wreck::default()
        }
    }

    #[test]
    fn four_wheels_in_one_object_become_four() {
        let car = car();
        for (i, wheel) in car.wheels.iter().enumerate() {
            let w = wheel.unwrap();
            assert!((w.radius - 0.3).abs() < 1e-4);
            assert_eq!(w.center.x > 0.0, i % 2 == 1);
            assert_eq!(w.center.z > 0.0, i > 1);
        }
        let slots: Vec<Slot> = car.whole().into_iter().map(|(s, _)| s).collect();
        assert_eq!(slots.len(), 7, "{slots:?}");
        assert!(slots.contains(&Slot::Glass));
        // Le capot s'ouvre : il est dessiné à part de la caisse.
        assert!(slots.contains(&Slot::Lid {
            trunk: false,
            glass: false
        }));
    }

    /// Relief et couleurs de sommets suivent chaque pièce, découpée ou regroupée.
    #[test]
    fn every_piece_keeps_its_map_data() {
        let mut car = car();
        for p in &mut car.pieces {
            let at = p.mesh.vertices.iter().map(|v| {
                let [x, y, _] = v.position;
                se_render::DetailVertex::new(Vec3::X, 1.0, [1.0; 4], [x, y])
            });
            p.mesh.detail = at.collect();
            p.mesh = split(&p.mesh, |_| p.role).remove(0).1;
        }
        let wrecked = car.wrecked(&hit());
        assert!(!wrecked.is_empty());
        for (_, model) in &wrecked {
            for m in &model.meshes {
                assert_eq!(m.detail.len(), m.vertices.len());
            }
        }
        for (_, model) in car.whole() {
            for m in &model.meshes {
                assert_eq!(m.detail.len(), m.vertices.len());
                for (d, v) in m.detail.iter().zip(&m.vertices) {
                    assert_eq!(d.uv, [v.position[0], v.position[1]]);
                }
            }
        }
    }

    #[test]
    fn the_front_folds_without_a_hole() {
        let car = car();
        let wreck = hit();
        let shapes = car.wrecked(&wreck);
        let body = &shapes[0].1;
        let (low, _) = body.bounds().unwrap();
        assert!((low.z + 1.5).abs() < 0.12, "{low}");
        // Chaque arête de la caisse, fermée au départ, reste partagée par deux triangles.
        let folded = fold(&car.pieces[0], &wreck);
        assert!(folded.indices.len() > car.pieces[0].mesh.indices.len() * 8);
        let mut edges: HashMap<([i64; 3], [i64; 3]), i32> = HashMap::new();
        let key = |i: u32| {
            folded.vertices[i as usize]
                .position
                .map(|c| (f64::from(c) * 1e4).round() as i64)
        };
        for t in folded.indices.as_chunks::<3>().0 {
            for k in 0..3 {
                let (a, b) = (key(t[k]), key(t[(k + 1) % 3]));
                *edges.entry((a.min(b), a.max(b))).or_default() += if a < b { 1 } else { -1 };
            }
        }
        let open = edges.values().filter(|n| **n != 0).count();
        assert_eq!(open, 0, "arêtes ouvertes");
    }

    #[test]
    fn what_hangs_falls_and_breaks_changes_place() {
        let car = car();
        let mut wreck = hit();
        wreck.loose.add(Role::Hood);
        wreck.broken.add(Role::HeadlightL);
        wreck.broken.add(Role::Windshield);
        wreck.cracks.push(Vec3::new(0.2, 1.15, -0.85));
        let shapes = car.wrecked(&wreck);
        assert!(shapes.iter().any(|s| s.0 == Slot::Hanging(Role::Hood)));
        let body = &shapes.iter().find(|s| s.0 == Slot::Body).unwrap().1;
        assert!(body.meshes.iter().any(|m| m.material == car.dark));
        assert!(
            body.meshes
                .iter()
                .any(|m| m.material == car.crack && m.indices.len() > 200)
        );
        wreck.loose = Parts::NONE;
        wreck.gone.add(Role::Hood);
        assert!(
            !car.wrecked(&wreck)
                .iter()
                .any(|s| matches!(s.0, Slot::Hanging(_)))
        );
        let hood = car.fallen(Role::Hood, &hit(), Vec3::new(0.0, 0.9, -1.4));
        let (low, high) = hood.bounds().unwrap();
        assert!(low.length() < 1.2 && high.length() < 1.2, "{low} {high}");
    }

    #[test]
    fn lamps_and_needles_are_drawn_apart() {
        let mut data = car().data;
        let at = |x: f32, y: f32, z: f32, half: f32| {
            let c = Vec3::new(x, y, z);
            (c - Vec3::splat(half), c + Vec3::splat(half))
        };
        for (name, (low, high)) in [
            ("wheel_fl", at(-0.8, 0.3, -1.3, 0.3)),
            ("headlight_l.low", at(-0.6, 0.7, -2.0, 0.05)),
            ("headlight_r.low", at(0.6, 0.7, -2.0, 0.05)),
            ("taillight_l.brake", at(-0.6, 0.8, 2.0, 0.05)),
            ("interior.needle_speed_260", at(-0.4, 0.9, -0.5, 0.03)),
            ("body", at(0.0, 0.6, 0.0, 0.8)),
        ] {
            data.meshes.push(slab(name, low, high, 0));
        }
        let car = CarModel::new(data, Layout::default(), BTreeMap::new()).unwrap();
        assert!(car.lamps);
        let slots: Vec<Slot> = car.whole().into_iter().map(|(s, _)| s).collect();
        // Les deux croisements s'allument ensemble : une seule forme.
        assert_eq!(slots.len(), 5, "{slots:?}");
        let front = car.sockets.front.map(Option::unwrap);
        assert!((front[0].x + 0.6).abs() < 1e-4 && (front[1].x - 0.6).abs() < 1e-4);
        assert!(front[0].z < -2.05);
        assert_eq!(car.axles.len(), 1);
    }

    /// Les roues rondes d'une voiture simple n'ont pas besoin de tourner à l'image ; des roues
    /// carrées, si.
    #[test]
    fn a_simple_car_can_be_drawn_whole() {
        let kind = se_vehicle::file::VehicleType::preset("propulsion").unwrap();
        let glb = kind.default_glb();
        let layout = Layout::of_glb(&glb).unwrap();
        let data = ModelData::from_glb_bytes(&glb, "essai").unwrap();
        let count = data.meshes.len();
        let model = CarModel::new(data.clone(), layout, BTreeMap::new()).unwrap();
        assert!(model.with_rig(Rig::of_glb(&glb)).plain);
        // Une matière, un dessin.
        let joined = data.joined();
        let mut used: Vec<usize> = joined.meshes.iter().map(|m| m.material).collect();
        used.sort_unstable();
        used.dedup();
        assert_eq!(joined.meshes.len(), used.len());
        assert!(joined.meshes.len() < count);
        assert!(!car().with_rig(Rig::default()).plain);
    }
}
