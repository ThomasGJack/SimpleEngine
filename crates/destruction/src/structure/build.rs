//! Créer un poteau, une poutre, une dalle, un mur porteur ou tout un immeuble, le régler, le
//! réparer, le pousser et lire ses efforts : les mêmes demandes servent au MCP, à Luau et à
//! l'éditeur.

use bevy_ecs::entity::Entity;
use bevy_ecs::query::With;
use bevy_ecs::world::World;
use glam::Vec3;
use se_command::{Command, EntityId, entity_by_id};
use se_ecs::{ComponentRegistry, RealMaterial, Transform3d};
use se_matter::Library;
use se_physics::{BodyKind, Collider3d, ColliderShape3d, RigidBody3d};
use serde::Deserialize;
use serde_json::{Value, json};

use super::law::Law;
use super::step::Structures;
use crate::authoring::{Draft, Plan, json_of, library, mend, point, sizes, within};
use crate::components::{Anchors, Breakable, Rubble, StructurePart, StructureWear};
use crate::step::{Fallen, Ruins};

/// Élément porteur tout prêt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StructureKind {
    /// Poteau.
    #[default]
    Post,
    /// Poutre.
    Beam,
    /// Dalle ou plancher.
    Slab,
    /// Mur porteur.
    Wall,
    /// Immeuble : poteaux, poutres et dalles sur plusieurs étages.
    Building,
    /// Constructions des joueurs déjà posées : elles deviennent porteuses.
    Pieces,
}

impl StructureKind {
    /// Nom, tailles (m) et part d'armatures d'un élément en béton.
    fn preset(self) -> (&'static str, Vec3, f32) {
        match self {
            Self::Post => ("Poteau", Vec3::new(0.3, 2.8, 0.3), 0.02),
            Self::Beam => ("Poutre", Vec3::new(5.0, 0.4, 0.3), 0.012),
            Self::Slab => ("Dalle", Vec3::new(5.0, 0.2, 5.0), 0.004),
            Self::Wall => ("Mur porteur", Vec3::new(4.0, 2.8, 0.2), 0.003),
            Self::Building => ("Immeuble", Vec3::ZERO, 0.0),
            Self::Pieces => ("Pièces", Vec3::ZERO, 0.0),
        }
    }
}

/// Élément porteur ou immeuble à créer (`id` absent), à régler ou à réparer.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct StructureRequest {
    /// Objet existant à rendre porteur, à régler ou à réparer.
    pub id: Option<EntityId>,
    /// Élément tout prêt, à la création.
    pub kind: Option<StructureKind>,
    /// Nom affiché dans la hiérarchie.
    pub name: Option<String>,
    /// Milieu du dessous (m), à la création.
    pub position: Option<[f32; 3]>,
    /// Largeur, hauteur, épaisseur (m), à la création.
    pub size: Option<[f32; 3]>,
    /// Rotation autour de la verticale (degrés), à la création.
    pub yaw: Option<f32>,
    /// Matière réelle : béton, bois, acier, brique, pierre…
    pub material: Option<String>,
    /// Finition.
    pub finish: Option<String>,
    /// Armatures, en part de la section (béton armé : 0,005 à 0,03).
    pub rebar: Option<f32>,
    /// Armatures qui passent dans ses liaisons, en part de la section ; absent : toutes.
    pub tie: Option<f32>,
    /// Posé sur ses voisins, sans scellement.
    pub resting: Option<bool>,
    /// Charge répartie en plus du poids (kg).
    pub load: Option<f32>,
    /// Part de la résistance réelle.
    pub strength: Option<f32>,
    /// Résistance des joints de maçonnerie (MPa) ; 0 : sans joint.
    pub joint: Option<f32>,
    /// Épaisseur des parois d'un profilé creux (m) ; 0 : plein.
    pub shell: Option<f32>,
    /// Immeuble : étages.
    pub floors: Option<u32>,
    /// Immeuble : travées en largeur et en profondeur.
    pub bays: Option<[u32; 2]>,
    /// Immeuble : distance entre poteaux (m).
    pub bay: Option<f32>,
    /// Immeuble : hauteur d'un étage (m).
    pub storey: Option<f32>,
    /// Immeuble coulé en place, d'un seul tenant, au lieu d'éléments préfabriqués assemblés.
    pub cast: Option<bool>,
    /// Remet en place : l'élément `id`, ou tous ceux de la scène.
    pub repair: bool,
}

/// Commande prête et éléments créés.
#[derive(Debug, Clone, PartialEq)]
pub struct StructurePlan {
    /// Lot annulable en une fois.
    pub plan: Plan,
    /// Éléments créés ou modifiés, avec leur nom.
    pub parts: Vec<(EntityId, String)>,
}

/// Prépare un élément porteur ou un immeuble : création, réglage ou réparation.
///
/// # Errors
/// Ce qui manque ou ce qui est impossible, avec le remède.
pub fn structure_command(
    world: &mut World,
    registry: &ComponentRegistry,
    request: &StructureRequest,
) -> Result<StructurePlan, String> {
    let library = library(world)?;
    if request.repair {
        return repair(world, registry, request.id);
    }
    let building = request.kind == Some(StructureKind::Building);
    if !building {
        let only = [
            ("floors", request.floors.is_some()),
            ("bays", request.bays.is_some()),
            ("bay", request.bay.is_some()),
            ("storey", request.storey.is_some()),
            ("cast", request.cast.is_some()),
        ];
        if let Some((name, _)) = only.iter().find(|(_, given)| *given) {
            return Err(format!("« {name} » ne sert qu'à « kind: building »"));
        }
    }
    if request.id.is_some() {
        let one = tune(world, registry, &library, request)?;
        let parts = vec![(one.id, one.summary.clone())];
        return Ok(StructurePlan { plan: one, parts });
    }
    if request.kind == Some(StructureKind::Pieces) {
        let misplaced = request.size.is_some() || request.position.is_some();
        if misplaced || request.yaw.is_some() || request.name.is_some() {
            return Err(
                "« kind: pieces » reprend les constructions déjà posées : retirer \
                        « position », « size », « yaw » et « name »"
                    .into(),
            );
        }
        return super::pieces::bear_all(world, registry, &library, request);
    }
    if building {
        return raise(world, registry, &library, request);
    }
    let kind = request.kind.unwrap_or_default();
    let (name, size, rebar) = kind.preset();
    let size = request.size.map_or(Ok(size), sizes)?;
    let base = request
        .position
        .map_or(Ok(Vec3::ZERO), |p| point("position", p))?;
    let piece = Piece {
        name: request.name.clone().unwrap_or_else(|| name.to_owned()),
        center: base + Vec3::Y * size.y * 0.5,
        size,
        yaw: within("yaw", request.yaw.unwrap_or(0.0), -3600.0, 3600.0)?,
        rebar,
        link: Link::Cast,
        load: request.load.unwrap_or(0.0),
    };
    let default = if kind == StructureKind::Wall {
        "brick"
    } else {
        "concrete"
    };
    let plan = create(world, registry, &library, request, &piece, default)?;
    let parts = vec![(plan.id, piece.name)];
    Ok(StructurePlan { plan, parts })
}

/// Liaison clavetée de préfabriqués : part d'aciers, et traction du mortier (MPa).
const KEYED: (f32, f32) = (0.0005, 0.3);

struct Piece {
    name: String,
    center: Vec3,
    size: Vec3,
    yaw: f32,
    rebar: f32,
    link: Link,
    load: f32,
}

/// Liaison d'un élément avec ses voisins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Link {
    /// Coulée d'un seul tenant.
    Cast,
    /// Clavetée : un mortier et peu d'aciers.
    Keyed,
    /// Posée.
    Resting,
}

/// Matière armable : le béton. Les autres n'ont pas d'acier par défaut.
pub(super) fn takes_rebar(library: &Library, material: &str) -> bool {
    library
        .material(material)
        .is_ok_and(|m| m.id.contains("concrete"))
}

fn create(
    world: &mut World,
    registry: &ComponentRegistry,
    library: &Library,
    request: &StructureRequest,
    piece: &Piece,
    default: &str,
) -> Result<Plan, String> {
    let material = request.material.as_deref().unwrap_or(default);
    let mut draft = Draft::open(world, registry, None)?;
    let mut place = Transform3d::from_xyz(piece.center.x, piece.center.y, piece.center.z);
    place.rotation.y = piece.yaw;
    place.scale = piece.size;
    draft.set("Name", json!(piece.name));
    draft.set("Transform3d", json_of(&place)?);
    draft.set("Model3d", json!({ "model": "@cube" }));
    draft.set("Material3d", json!({}));
    let shape = ColliderShape3d::Box {
        half_extents: Vec3::splat(0.5),
    };
    draft.set("Collider3d", json!({ "shape": shape }));
    draft.matter(registry, library, material, request.finish.as_deref())?;
    let masonry = library
        .material(material)
        .is_ok_and(|m| m.id.contains("brick"));
    let mut part = StructurePart {
        rebar: if takes_rebar(library, material) {
            piece.rebar
        } else {
            0.0
        },
        tie: (piece.link == Link::Keyed).then_some(KEYED.0),
        resting: piece.link == Link::Resting,
        load: piece.load,
    };
    let mut breakable = Breakable {
        anchors: Anchors::Bottom,
        joint: match piece.link {
            Link::Keyed => Some(KEYED.1),
            _ => masonry.then_some(0.4),
        },
        seed: u32::try_from(draft.id.0).unwrap_or(1),
        ..Breakable::default()
    };
    adjust(&mut part, &mut breakable, request)?;
    check(library, material, &part, &breakable, piece.size)?;
    draft.set("StructurePart", json_of(&part)?);
    draft.set("Breakable", json_of(&breakable)?);
    let id = draft.id;
    Ok(draft.finish(format!("{} porteur {id} ({material})", piece.name)))
}

pub(super) fn adjust(
    part: &mut StructurePart,
    breakable: &mut Breakable,
    request: &StructureRequest,
) -> Result<(), String> {
    if let Some(rebar) = request.rebar {
        part.rebar = within("rebar", rebar, 0.0, 0.08)?;
    }
    if let Some(tie) = request.tie.filter(|_| part.rebar > 0.0) {
        part.tie = Some(within("tie", tie, 0.0, 0.08)?);
    }
    if let Some(load) = request.load {
        part.load = within("load", load, 0.0, 1e8)?;
    }
    part.resting = request.resting.unwrap_or(part.resting);
    if let Some(strength) = request.strength {
        breakable.strength = within("strength", strength, 0.0, 100.0)?;
    }
    if let Some(joint) = request.joint {
        let joint = within("joint", joint, 0.0, 1000.0)?;
        breakable.joint = (joint > 0.0).then_some(joint);
    }
    if let Some(shell) = request.shell {
        let shell = within("shell", shell, 0.0, 10.0)?;
        breakable.shell = (shell > 0.0).then_some(shell);
    }
    Ok(())
}

pub(super) fn check(
    library: &Library,
    material: &str,
    part: &StructurePart,
    breakable: &Breakable,
    size: Vec3,
) -> Result<(), String> {
    // Une matière sans rigidité ni résistance connues est refusée ici.
    Law::of(library, material)?;
    if part.rebar > 0.0 && !takes_rebar(library, material) {
        return Err(format!(
            "« rebar » ne sert qu'au béton armé, pas à « {material} » : le retirer, ou choisir \
             « concrete »"
        ));
    }
    if let Some(shell) = breakable.shell
        && 2.0 * shell >= size.min_element()
    {
        return Err(format!(
            "« shell » de {shell} m : les parois se touchent, l'élément ne fait que {} m d'épaisseur",
            size.min_element()
        ));
    }
    Ok(())
}

fn tune(
    world: &mut World,
    registry: &ComponentRegistry,
    library: &Library,
    request: &StructureRequest,
) -> Result<Plan, String> {
    let misplaced = [
        ("size", request.size.is_some()),
        ("position", request.position.is_some()),
        ("yaw", request.yaw.is_some()),
        ("kind", request.kind.is_some()),
    ];
    if let Some((name, _)) = misplaced.iter().find(|(_, given)| *given) {
        return Err(format!(
            "« {name} » ne sert qu'à la création : pour un objet existant, régler « Transform3d » \
             avec set_component"
        ));
    }
    let mut draft = Draft::open(world, registry, request.id)?;
    let (id, Some(entity)) = (draft.id, draft.entity) else {
        return Err("« id » manquant".to_owned());
    };
    if let Some(mut rubble) = world.get::<Rubble>(entity).cloned() {
        let Some(strength) = request.strength else {
            return Err(format!(
                "l'entité {id} est déjà brisée : « repair: true » la remet entière, « strength » \
                 affaiblit ce qui tient encore"
            ));
        };
        rubble.strength = within("strength", strength, 0.0, 100.0)?;
        draft.set("Rubble", json_of(&rubble)?);
        return Ok(draft.finish(format!("élément brisé {id} : résistance {strength}")));
    }
    let bent = world
        .get::<StructureWear>(entity)
        .and_then(|w| w.straight.as_ref())
        .map(|s| s.half * 2.0);
    let scale = world
        .get::<Transform3d>(entity)
        .map_or(Vec3::ONE, |t| t.scale);
    let size = match (bent, world.get::<Collider3d>(entity).map(|c| &c.shape)) {
        (Some(size), _) => size,
        (None, Some(ColliderShape3d::Box { half_extents })) => 2.0 * *half_extents * scale.abs(),
        _ => {
            return Err(format!(
                "l'entité {id} n'a pas de « Collider3d » en forme de boîte : un élément porteur \
                 est un poteau, une poutre, une dalle ou un mur"
            ));
        }
    };
    if world
        .get::<RigidBody3d>(entity)
        .is_some_and(|b| b.kind != BodyKind::Fixed)
    {
        return Err(format!(
            "l'entité {id} bouge (« RigidBody3d ») : un élément porteur est fixe, retirer ce \
             composant"
        ));
    }
    if request.material.is_some() || world.get::<RealMaterial>(entity).is_none() {
        let material = request.material.as_deref().unwrap_or("concrete");
        draft.matter(registry, library, material, request.finish.as_deref())?;
    }
    if let Some(name) = &request.name {
        draft.set("Name", json!(name));
    }
    let mut part = world
        .get::<StructurePart>(entity)
        .cloned()
        .unwrap_or_default();
    let mut breakable = world
        .get::<Breakable>(entity)
        .cloned()
        .unwrap_or_else(|| Breakable {
            seed: u32::try_from(id.0).unwrap_or(1),
            ..Breakable::default()
        });
    adjust(&mut part, &mut breakable, request)?;
    let material = draft
        .after
        .get("RealMaterial")
        .and_then(|m| m.get("material")?.as_str())
        .unwrap_or("concrete")
        .to_owned();
    check(library, &material, &part, &breakable, size)?;
    draft.set("StructurePart", json_of(&part)?);
    draft.set("Breakable", json_of(&breakable)?);
    Ok(draft.finish(format!("objet {id} porteur ({material})")))
}

/// Lettre d'une file de poteaux : A, B… Z, puis A1, B1…
fn letter(i: u32) -> String {
    let c = char::from(b'A' + (i % 26) as u8);
    if i < 26 {
        c.to_string()
    } else {
        format!("{c}{}", i / 26)
    }
}

/// Immeuble à poteaux, poutres et dalles.
fn raise(
    world: &mut World,
    registry: &ComponentRegistry,
    library: &Library,
    request: &StructureRequest,
) -> Result<StructurePlan, String> {
    if request.size.is_some() {
        return Err("un immeuble se règle avec « floors », « bays », « bay » et « storey »".into());
    }
    let floors = request.floors.unwrap_or(5);
    let [nx, nz] = request.bays.unwrap_or([3, 2]);
    within("floors", floors as f32, 1.0, 40.0)?;
    within("bays", nx as f32, 1.0, 20.0)?;
    within("bays", nz as f32, 1.0, 20.0)?;
    let count = floors * ((nx + 1) * (nz + 1) + nx * (nz + 1) + (nx + 1) * nz + nx * nz);
    if count > 1500 {
        return Err(format!(
            "{count} éléments : 1500 au plus, réduire « floors » ou « bays »"
        ));
    }
    let bay = within("bay", request.bay.unwrap_or(5.0), 1.5, 15.0)?;
    let storey = within("storey", request.storey.unwrap_or(3.0), 2.0, 10.0)?;
    let base = request
        .position
        .map_or(Ok(Vec3::ZERO), |p| point("position", p))?;
    let yaw = within("yaw", request.yaw.unwrap_or(0.0), -3600.0, 3600.0)?;
    // Prédimensionnement courant : dalle au vingt-cinquième de sa portée, poutre au
    // douzième, poteau qui grossit avec la charge des étages.
    let thick = (bay / 25.0).max(0.12);
    let deep = (bay / 12.0).max(0.25);
    let post = (0.033 * bay * (floors as f32).sqrt()).clamp(0.25, 1.5);
    // Coulé en place, les aciers passent d'un élément à l'autre. Préfabriqué, les liaisons
    // n'en ont que peu : ce qui perd son appui se détache au lieu de tirer le reste.
    let cast = request.cast.unwrap_or(false);
    let clear = bay - post;
    let name = request.name.as_deref().unwrap_or("Immeuble");
    let turn = glam::Quat::from_rotation_y(yaw.to_radians());
    let at = |x: f32, y: f32, z: f32| {
        base + turn * Vec3::new(x - 0.5 * bay * nx as f32, y, z - 0.5 * bay * nz as f32)
    };
    let mut pieces = Vec::new();
    for floor in 0..floors {
        let low = floor as f32 * storey;
        let top = low + storey;
        let mut add =
            |what: String, at: Vec3, size: Vec3, (rebar, link): (f32, Link), load: f32| {
                pieces.push(Piece {
                    name: format!("{name} {what}"),
                    center: at,
                    size,
                    yaw,
                    rebar,
                    link: if cast { Link::Cast } else { link },
                    load,
                });
            };
        for i in 0..=nx {
            for j in 0..=nz {
                let (x, z) = (i as f32 * bay, j as f32 * bay);
                let place = format!("{}{}", letter(i), j + 1);
                // Poteaux forts, poutres faibles : une poutre arrachée n'emporte pas le poteau
                // qui reste (règle parasismique, Eurocode 8).
                add(
                    format!("poteau {place} étage {floor}"),
                    at(x, low + 0.5 * storey, z),
                    Vec3::new(post, storey, post),
                    // Les poteaux se continuent d'un étage à l'autre.
                    (0.025, Link::Cast),
                    0.0,
                );
                if i < nx {
                    add(
                        format!("poutre {place} étage {}", floor + 1),
                        at(x + 0.5 * bay, top - thick - 0.5 * deep, z),
                        Vec3::new(clear, deep, post),
                        (if cast { 0.006 } else { 0.012 }, Link::Keyed),
                        0.0,
                    );
                }
                if j < nz {
                    // Chaînage entre les files, au nu du plancher.
                    let deep = 0.6 * deep + thick;
                    add(
                        format!("chaînage {place} étage {}", floor + 1),
                        at(x, top - 0.5 * deep, z + 0.5 * bay),
                        Vec3::new(post, deep, clear),
                        (if cast { 0.004 } else { 0.006 }, Link::Keyed),
                        0.0,
                    );
                }
                if i < nx && j < nz {
                    // Un joint de 3 cm la sépare des chaînages : elle ne s'y coince pas en tombant.
                    // La dalle pose sur la moitié de chaque poutre, jusqu'au bord en rive.
                    let lo = if j == 0 { 0.5 * post } else { 0.0 };
                    let hi = if j + 1 == nz { 0.5 * post } else { 0.0 };
                    let deep = bay + lo + hi;
                    let wide = if cast { clear } else { clear - 0.06 };
                    add(
                        format!("dalle {place} étage {}", floor + 1),
                        at(x + 0.5 * bay, top - 0.5 * thick, z + 0.5 * (bay + hi - lo)),
                        Vec3::new(wide, thick, deep),
                        (if cast { 0.004 } else { 0.006 }, Link::Resting),
                        // 150 kg/m² : meubles et habitants.
                        request.load.unwrap_or(150.0) * wide * deep,
                    );
                }
            }
        }
    }
    // La charge est donnée au mètre carré, déjà répartie ci-dessus.
    let request = StructureRequest {
        load: None,
        ..request.clone()
    };
    let mut commands = Vec::with_capacity(pieces.len());
    let mut parts = Vec::with_capacity(pieces.len());
    for piece in pieces {
        let plan = create(world, registry, library, &request, &piece, "concrete")?;
        commands.push(plan.command);
        parts.push((plan.id, piece.name));
    }
    let summary = format!(
        "{name} : {floors} étage(s), {} éléments porteurs",
        parts.len()
    );
    let id = parts.first().map(|p| p.0).ok_or("immeuble vide")?;
    Ok(StructurePlan {
        plan: Plan {
            command: Command::Batch {
                label: summary.clone(),
                commands,
            },
            id,
            summary,
        },
        parts,
    })
}

/// Remet en place les éléments tombés, brisés, fissurés ou pliés.
fn repair(
    world: &mut World,
    registry: &ComponentRegistry,
    only: Option<EntityId>,
) -> Result<StructurePlan, String> {
    let mut query = world.query_filtered::<(
        Entity,
        &EntityId,
        Option<&Rubble>,
        Option<&StructureWear>,
        Option<&Fallen>,
    ), With<StructurePart>>();
    let mut hurt: Vec<(EntityId, Entity)> = query
        .iter(world)
        .filter(|(_, id, r, w, f)| match only {
            Some(only) => **id == only,
            None => r.is_some() || w.is_some() || f.is_some(),
        })
        .map(|(e, id, ..)| (*id, e))
        .collect();
    hurt.sort_unstable();
    if let (Some(id), true) = (only, hurt.is_empty()) {
        entity_by_id(world, id).map_err(|e| e.to_string())?;
        return Err(format!(
            "l'entité {id} n'est pas un élément porteur : destruction_object répare les autres \
             objets"
        ));
    }
    let mut commands = Vec::new();
    let mut parts = Vec::new();
    for (id, entity) in hurt {
        let mut draft = Draft::open(world, registry, Some(id))?;
        let place = world
            .get::<Transform3d>(entity)
            .copied()
            .unwrap_or_default();
        let fallen = world.get::<Fallen>(entity).cloned();
        let mut density = None;
        if let Some(mut rubble) = world.get::<Rubble>(entity).cloned() {
            rubble.movable = false;
            let mut whole = mend(&mut draft, &rubble, place.scale)?;
            whole.pieces = None;
            if whole.anchors == Anchors::None {
                whole.anchors = Anchors::Bottom;
            }
            draft.set("Breakable", json_of(&whole)?);
        }
        if let Some(f) = &fallen {
            draft.set("Transform3d", json_of(&f.place)?);
            density = Some((json!(f.shape), json!([0, 0, 0]), f.density));
        }
        if let Some(s) = world
            .get::<StructureWear>(entity)
            .and_then(|w| w.straight.clone())
        {
            let undo = place.scale.abs().max(Vec3::splat(1e-6));
            let shape = ColliderShape3d::Box {
                half_extents: s.half / undo,
            };
            let solid = world.get::<Collider3d>(entity).map_or(0.0, |c| c.density);
            density = Some((json!(shape), json!((s.offset / undo).to_array()), solid));
            if let Some(model) = &s.model {
                draft.set("Model3d", json!({ "model": model, "tint": s.tint }));
            }
        }
        if let Some((shape, offset, density)) = density {
            let mut collider = draft
                .after
                .get("Collider3d")
                .cloned()
                .unwrap_or_else(|| json!({}));
            collider["shape"] = shape;
            if fallen.is_none() {
                collider["offset"] = offset;
            }
            collider["density"] = json!(density);
            draft.set("Collider3d", collider);
        }
        draft.drop(&["StructureWear", "Fallen", "RigidBody3d"]);
        let plan = draft.finish(format!("élément {id} remis en place"));
        commands.push(plan.command);
        parts.push((id, plan.summary));
    }
    let summary = format!("{} élément(s) porteur(s) remis en place", parts.len());
    Ok(StructurePlan {
        plan: Plan {
            command: Command::Batch {
                label: summary.clone(),
                commands,
            },
            id: parts.first().map_or(EntityId(0), |p| p.0),
            summary,
        },
        parts,
    })
}

/// Poussée sur un élément porteur.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct PushRequest {
    /// Élément poussé.
    pub id: Option<EntityId>,
    /// Point (monde, m) ; absent : son milieu.
    pub point: Option<[f32; 3]>,
    /// Force (N).
    pub force: Option<[f32; 3]>,
    /// Durée (s) ; un tick par défaut.
    pub seconds: Option<f32>,
}

/// Pousse un élément porteur.
///
/// # Errors
/// Élément introuvable ou qui ne porte rien.
pub fn push(world: &mut World, request: &PushRequest) -> Result<Value, String> {
    let id = request.id.ok_or("« id » manquant : l'élément à pousser")?;
    let entity = entity_by_id(world, id).map_err(|e| e.to_string())?;
    if !super::step::bearing(world, entity) {
        return Err(format!(
            "l'entité {id} n'est pas un élément porteur en place : structure_object avec « id » \
             la rend porteuse"
        ));
    }
    let force = point(
        "force",
        request.force.ok_or("« force » manquante, en newtons")?,
    )?;
    let at = match request.point {
        Some(p) => point("point", p)?,
        None => world
            .get::<Transform3d>(entity)
            .map_or(Vec3::ZERO, |t| t.translation),
    };
    let seconds = within("seconds", request.seconds.unwrap_or(0.0), 0.0, 60.0)?;
    let mut all = world
        .get_resource_mut::<Structures>()
        .ok_or("la destruction n'est pas installée dans cette scène")?;
    all.push(entity, at, force, (seconds * 20.0).ceil().max(1.0) as u32);
    Ok(json!({
        "id": id,
        "force_newtons": force.length(),
        "next": "avancer (step) puis structure_state : « used » dit la part de résistance employée",
    }))
}

/// Explosion.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct BlastRequest {
    /// Centre (m).
    pub position: Option<[f32; 3]>,
    /// Masse équivalente de TNT (kg).
    pub tnt: Option<f32>,
}

/// Souffle une explosion sur les structures.
///
/// # Errors
/// Position absente ou charge hors limites.
pub fn blast(world: &mut World, request: &BlastRequest) -> Result<Value, String> {
    let at = point(
        "position",
        request.position.ok_or("« position » manquante")?,
    )?;
    let tnt = within("tnt", request.tnt.unwrap_or(10.0), 0.001, 100_000.0)?;
    world
        .get_resource_mut::<Structures>()
        .ok_or("la destruction n'est pas installée dans cette scène")?
        .explode(at, f64::from(tnt));
    let near = super::blast::Wave::of_tnt(f64::from(tnt), 5.0);
    Ok(json!({
        "tnt_kg": tnt,
        "overpressure_kpa_at_5_m": near.peak / 1000.0,
        "next": "avancer d'un tick (step) pour voir le résultat, puis structure_state",
    }))
}

/// Débris à retirer.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ClearRequest {
    /// Débris d'un seul objet.
    pub id: Option<EntityId>,
    /// Centre de la zone à déblayer (m).
    pub position: Option<[f32; 3]>,
    /// Rayon de la zone (m).
    pub radius: Option<f32>,
}

/// Déblaie : retire les morceaux détachés et les éléments tombés, sans toucher à ce qui tient.
///
/// # Errors
/// Zone invalide ou objet introuvable.
pub fn clear_command(world: &mut World, request: &ClearRequest) -> Result<(Plan, usize), String> {
    let zone = match (request.position, request.radius) {
        (Some(p), r) => Some((
            point("position", p)?,
            within("radius", r.unwrap_or(5.0), 0.01, 10_000.0)?,
        )),
        (None, Some(_)) => return Err("« radius » demande « position »".into()),
        (None, None) => None,
    };
    let inside = |p: Vec3| zone.is_none_or(|(c, r)| c.distance(p) <= r);
    if let Some(id) = request.id {
        entity_by_id(world, id).map_err(|e| e.to_string())?;
    }
    let mut query = world.query::<(
        &EntityId,
        Entity,
        &Transform3d,
        Option<&Rubble>,
        Option<&crate::components::RubbleShards>,
        Option<&Fallen>,
    )>();
    let mut commands = Vec::new();
    let mut count = 0;
    let mut row: Vec<_> = query
        .iter(world)
        .filter(|(id, ..)| request.id.is_none_or(|only| only == **id))
        .collect();
    row.sort_by_key(|(id, ..)| **id);
    for (id, entity, place, rubble, shards, fallen) in row {
        if let (Some(rubble), Some(shards)) = (rubble, shards) {
            let mut left = shards.clone();
            left.loose.retain(|s| !inside(s.position));
            let away = shards.loose.len() - left.loose.len();
            if away == 0 {
                continue;
            }
            count += away;
            let pieces = world
                .get_resource::<Ruins>()
                .and_then(|r| r.pattern(entity))
                .map_or(usize::from(rubble.pieces), |p| p.shards.len());
            let kept: Vec<u16> = left.loose.iter().map(|s| s.shard).collect();
            left.gone.extend(
                shards
                    .loose
                    .iter()
                    .map(|s| s.shard)
                    .filter(|s| !kept.contains(s)),
            );
            left.gone.sort_unstable();
            if left.gone.len() >= pieces {
                commands.push(Command::DeleteEntity { id: *id });
            } else {
                commands.push(Command::SetComponent {
                    id: *id,
                    name: "RubbleShards".to_owned(),
                    value: json_of(&left)?,
                });
            }
        } else if fallen.is_some() && inside(place.translation) {
            count += 1;
            commands.push(Command::DeleteEntity { id: *id });
        }
    }
    let summary = format!("{count} débris déblayé(s)");
    Ok((
        Plan {
            command: Command::Batch {
                label: summary.clone(),
                commands,
            },
            id: request.id.unwrap_or(EntityId(0)),
            summary,
        },
        count,
    ))
}

/// Efforts, résistances et ruptures des structures.
pub fn describe_structures(world: &mut World, only: Option<EntityId>) -> Value {
    let mut query = world.query_filtered::<(Entity, &EntityId), With<StructurePart>>();
    let mut ids: Vec<(EntityId, Entity)> = query.iter(world).map(|(e, id)| (*id, e)).collect();
    ids.sort_unstable();
    let Some(all) = world.get_resource::<Structures>() else {
        return json!({ "problem": "la destruction n'est pas installée dans cette scène" });
    };
    let named = |e: Entity| {
        world
            .get::<se_ecs::Name>(e)
            .map_or_else(String::new, |n| n.0.clone())
    };
    let mut parts = Vec::new();
    let (mut fallen, mut broken) = (Vec::new(), Vec::new());
    for (id, e) in &ids {
        if world.get::<Fallen>(*e).is_some() {
            fallen.push(*id);
        }
        if world.get::<Rubble>(*e).is_some() {
            broken.push(*id);
        }
        if only.is_some_and(|only| only != *id) {
            continue;
        }
        let Some(state) = all.state(*e) else { continue };
        let mut line = json!({
            "id": id,
            "name": named(*e),
            "material": world.get::<RealMaterial>(*e).map(|m| m.material.clone()),
        });
        if let (Some(line), Ok(Value::Object(state))) =
            (line.as_object_mut(), serde_json::to_value(&state))
        {
            line.extend(state);
        }
        parts.push((state.used, line));
    }
    // Les plus chargés d'abord ; au-delà, le nombre suffit.
    parts.sort_by(|a, b| b.0.total_cmp(&a.0));
    let shown: Vec<Value> = parts.into_iter().take(40).map(|p| p.1).collect();
    let id_of = |e: Entity| world.get::<EntityId>(e).copied();
    let problems: Vec<Value> = all
        .problems()
        .map(|(e, text)| json!({ "id": id_of(e), "problem": text }))
        .collect();
    let breaks: Vec<&crate::step::BreakReport> = world
        .get_resource::<Ruins>()
        .into_iter()
        .flat_map(Ruins::history)
        .filter(|b| {
            b.id.is_some_and(|id| ids.binary_search_by_key(&id, |i| i.0).is_ok())
                && only.is_none_or(|only| b.id == Some(only))
        })
        .collect();
    json!({
        "totals": all.stats(),
        "most_loaded": shown,
        "fallen": fallen,
        "broken": broken,
        "breaks": breaks,
        "problems": problems,
    })
}
