//! Creuser : godets et lames prennent la terre du terrain, la portent et la reposent.
//!
//! L'effort de coupe suit l'équation des terrassements (Reece ; McKyes, 1985) :
//! `F = (ρ g d² Nγ + c d Nc) w`, où `d` est la profondeur, `w` la largeur, `c` la cohésion.
//! Les dents s'enfoncent quand elles dépassent la portance du sol (Terzaghi). La terre prise
//! au terrain est dans le godet, celle qui quitte le godet est au sol : rien n'est créé ni
//! perdu. Seul le serveur modifie le terrain ; le conducteur prédit sa charge.

use std::collections::BTreeSet;

use glam::{Quat, Vec3};
use se_ecs::SoilKind;
use se_ecs::entity::Entity;
use se_ecs::prelude::Resource;
use se_ecs::world::World;
use se_grains::GroundBed;
use se_terrain::{TerrainSolids, TerrainWear, WearKey};

use super::arm::{Arm, ArmState};
use crate::physics::GRAVITY;

/// Masse d'un mètre cube de terre dans le godet (kg), la même pour tous les sols : ce qui est
/// pris et ce qui est reposé ont ainsi le même volume.
pub const EARTH: f32 = 1650.0;
/// Angle de coupe des dents et des lames (rad).
const RAKE: f32 = 1.05;
/// Épaisseur des dents (m).
const TEETH: f32 = 0.05;
/// Hauteur sous une lame où la terre poussée comble encore un creux (m).
const SPREAD: f32 = 0.5;
/// Talus naturel d'un tas (hauteur sur longueur) : 35°.
const LOOSE: f32 = 0.7;
/// Ticks entre deux glissements des talus creusés.
const SLIDE_TICKS: u32 = 5;

/// Sol qu'un engin peut creuser.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Earth {
    /// Couche peinte du terrain.
    pub name: &'static str,
    /// Masse volumique en place (kg/m³).
    pub density: f32,
    /// Cohésion (Pa).
    pub cohesion: f32,
    /// Angle de frottement interne (rad).
    pub friction: f32,
    /// Pente (hauteur sur longueur) où il s'éboule.
    pub slope: f32,
}

const DIRT: Earth = Earth {
    name: "dirt",
    density: 1700.0,
    cohesion: 10_000.0,
    friction: 0.52,
    slope: 1.2,
};

const EARTHS: [Earth; 6] = [
    DIRT,
    Earth {
        name: "grass",
        cohesion: 15_000.0,
        slope: 1.7,
        ..DIRT
    },
    Earth {
        name: "sand",
        density: 1600.0,
        cohesion: 0.0,
        friction: 0.58,
        slope: 0.65,
    },
    Earth {
        name: "gravel",
        density: 1800.0,
        cohesion: 0.0,
        friction: 0.66,
        slope: 0.8,
    },
    Earth {
        name: "clay",
        density: 1900.0,
        cohesion: 40_000.0,
        friction: 0.17,
        slope: 1.7,
    },
    Earth {
        name: "snow",
        density: 350.0,
        cohesion: 1500.0,
        friction: 0.35,
        slope: 1.2,
    },
];

/// Boue gorgée d'eau : presque rien ne la tient.
const MUD: Earth = Earth {
    name: "mud",
    density: 1700.0,
    cohesion: 500.0,
    friction: 0.1,
    slope: 0.05,
};

/// Ce qu'un godet trouve dans un sol meuble en volume.
pub(crate) fn loose(kind: SoilKind) -> &'static Earth {
    match kind {
        SoilKind::Sand => earth("sand").unwrap_or(&DIRT),
        SoilKind::Snow => earth("snow").unwrap_or(&DIRT),
        SoilKind::Mud => &MUD,
    }
}

/// Sol de la couche `layer` ; `None` si aucun engin ne l'entame (roche, route). Une couche
/// inconnue est de la terre.
#[must_use]
pub fn earth(layer: &str) -> Option<&'static Earth> {
    const HARD: [&str; 8] = [
        "rock", "stone", "road", "asphalt", "concrete", "cobble", "ice", "lava",
    ];
    if HARD.iter().any(|h| layer.contains(h)) {
        return None;
    }
    EARTHS.iter().find(|e| e.name == layer).or(Some(&EARTHS[0]))
}

/// Forme de l'outil.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolShape {
    /// Godet ouvert vers la cabine : pelle.
    Back,
    /// Godet ouvert vers l'avant : chargeuse.
    Front,
    /// Lame : pousse sans soulever.
    Blade,
}

/// Outil au bout du bras.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Digger {
    /// Forme.
    pub shape: ToolShape,
    /// Largeur (m).
    pub width: f32,
    /// Hauteur de l'ouverture (m).
    pub height: f32,
    /// Volume plein (m³).
    pub capacity: f32,
}

impl Digger {
    /// Charge pleine (kg).
    #[must_use]
    pub fn full(&self) -> f32 {
        self.capacity * EARTH
    }

    /// Effort (N) pour trancher `soil` à `depth` mètres de profondeur.
    #[must_use]
    pub fn cut_force(&self, soil: &Earth, depth: f32) -> f32 {
        let cot = |a: f32| 1.0 / a.tan();
        let wedge = std::f32::consts::FRAC_PI_4 - 0.5 * soil.friction;
        let lean = RAKE + soil.friction * 2.0 / 3.0;
        let under = lean.cos() + lean.sin() * cot(wedge + soil.friction);
        let weight = (cot(RAKE) + cot(wedge)) / (2.0 * under);
        let hold = (1.0 + cot(wedge) * cot(wedge + soil.friction)) / under;
        let d = depth.max(0.0);
        self.width * (soil.density * GRAVITY * d * d * weight + soil.cohesion * d * hold)
    }

    /// Effort (N) pour enfoncer les dents à `depth` mètres.
    #[must_use]
    pub fn bearing(&self, soil: &Earth, depth: f32) -> f32 {
        let swell = (std::f32::consts::FRAC_PI_4 + 0.5 * soil.friction).tan();
        let deep = (std::f32::consts::PI * soil.friction.tan()).exp() * swell * swell;
        let hold = (deep - 1.0) / soil.friction.tan();
        self.width
            * TEETH
            * (soil.cohesion * hold + soil.density * GRAVITY * depth.max(0.0) * deep).max(2000.0)
    }

    /// Part de la charge que garde un godet dont le bord est relevé de `lip` (rad) au-dessus
    /// du fond. La terre glisse quand le fond dépasse son talus.
    fn kept(lip: f32) -> f32 {
        let (full, empty) = (-20.0f32.to_radians(), -50.0f32.to_radians());
        if lip > 1.9 {
            // Retourné.
            return 0.0;
        }
        ((lip - empty) / (full - empty)).clamp(0.0, 1.0)
    }
}

/// Position d'un véhicule et de son bras.
#[derive(Clone, Copy)]
pub struct Pose<'a> {
    /// Position (origine du plan).
    pub at: Vec3,
    /// Orientation.
    pub rotation: Quat,
    /// Bras.
    pub arm: &'a ArmState,
}

impl Arm {
    /// Sens où l'outil se remplit, à plat dans le repère du véhicule.
    #[must_use]
    pub fn bite(&self, s: &ArmState) -> Vec3 {
        let ahead = self
            .turret
            .map_or(Vec3::NEG_Z, |_| Quat::from_rotation_y(s.slew) * Vec3::NEG_Z);
        match self.digger {
            Some(d) if d.shape == ToolShape::Back => -ahead,
            _ => ahead,
        }
    }

    /// Place du tas de terre et son orientation (repère du véhicule), s'il y a un outil.
    #[must_use]
    pub fn heap(&self, s: &ArmState) -> Option<(Vec3, Quat)> {
        let tool = self.digger?;
        let link = self.links.last()?;
        let (cab, frames) = self.frames(s);
        let frame = frames.last()?;
        let middle = 0.5 * (link.pivot + link.tip);
        // Du bord vers le fond du godet, au repos.
        let along = (link.tip - link.pivot).normalize_or(Vec3::NEG_Z);
        let inside = match tool.shape {
            ToolShape::Back => Vec3::X.cross(along) * 0.3 * tool.height,
            ToolShape::Front => Vec3::X.cross(along) * 0.34 * tool.height - along * 0.1,
            ToolShape::Blade => {
                let size = self.heap_size(s);
                let ahead = Vec3::new(0.0, size.y * 0.12, -0.42 * size.z);
                return Some((frame.point(link.tip) + ahead, Quat::IDENTITY));
            }
        };
        Some((frame.point(middle + inside), cab.rotation))
    }

    /// Dimensions du tas (m).
    #[must_use]
    pub fn heap_size(&self, s: &ArmState) -> Vec3 {
        let Some(tool) = self.digger else {
            return Vec3::ZERO;
        };
        let part = (s.soil / tool.full()).clamp(0.0, 1.0);
        let thick = match tool.shape {
            ToolShape::Blade => Vec3::new(tool.width, 1.1 * tool.height, 1.8 * tool.height),
            shape => {
                let long = self.links.last().map_or(1.0, |l| l.tip.distance(l.pivot));
                let tall = if shape == ToolShape::Back { 0.8 } else { 0.6 };
                Vec3::new(0.94 * tool.width, tall * tool.height, 0.9 * long)
            }
        };
        // Il s'élargit d'abord, puis monte.
        let k = part.cbrt().max(1e-3);
        Vec3::new(thick.x * k.sqrt(), thick.y * k, thick.z * k)
    }

    /// Terre portée (kg) après un pas : `top` est la hauteur du sol sous le bord de l'outil
    /// au début du pas, `soil` ce dont il est fait.
    #[must_use]
    pub fn haul(
        &self,
        from: Pose<'_>,
        to: Pose<'_>,
        top: f32,
        soil: Option<&Earth>,
        dt: f32,
    ) -> f32 {
        let load = to.arm.soil;
        let Some(tool) = self.digger else { return load };
        let edge = |p: &Pose<'_>| p.at + p.rotation * self.tip(p.arm).unwrap_or_default();
        let (a, b) = (edge(&from), edge(&to));
        let bite = (to.rotation * self.bite(to.arm))
            .with_y(0.0)
            .normalize_or(Vec3::NEG_Z);
        let run = (b - a).dot(bite);
        let depth = top - 0.5 * (a.y + b.y);
        let mut load = load;
        if soil.is_some() && depth > 0.0 && run > 0.0 {
            let cut = tool.width * depth.min(tool.height) * run * EARTH;
            load += cut.min((tool.full() - load).max(0.0));
        }
        if tool.shape == ToolShape::Blade {
            let gap = -depth;
            if gap > SPREAD {
                load -= load * (4.0 * dt).min(1.0);
            } else if run < 0.0 {
                // En reculant, le tas reste sur place.
                load -= load * (-run / 0.4).min(1.0);
            } else if gap > 0.0 {
                load -= (tool.width * gap * run * EARTH).min(load);
            }
        } else if depth <= 0.0 {
            let along = to.rotation * self.reach(to.arm);
            let level = if tool.shape == ToolShape::Back {
                along.dot(bite)
            } else {
                along.with_y(0.0).dot(bite)
            };
            let most = tool.full() * Digger::kept(along.y.atan2(level));
            load -= (load - most).max(0.0) * (4.0 * dt).min(1.0);
        }
        if load < 2.0 { 0.0 } else { load }
    }
}

/// Terre à prendre au terrain ou à y remettre.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Spadeful {
    at: Vec3,
    width: f32,
    /// Volume déposé (m³), négatif s'il est pris.
    volume: f64,
}

/// Terre déplacée depuis le dernier tick, et talus qui glissent encore.
#[derive(Resource, Debug, Default)]
pub struct Diggings {
    moved: Vec<Spadeful>,
    /// Matière déjà au godet qu'un sol meuble trop mince n'a pas pu donner (m³) : rendue en moins
    /// à la prochaine décharge, pour que rien ne soit créé.
    owed: f64,
    loose: BTreeSet<(Entity, WearKey)>,
    clock: u32,
}

/// Note la terre prise ou déposée par un véhicule entre deux états de son bras.
pub(crate) fn note(world: &mut World, arm: &Arm, was: f32, now: Pose<'_>) {
    let Some(tool) = arm.digger else { return };
    if was == now.arm.soil {
        return;
    }
    let at = now.at + now.rotation * arm.tip(now.arm).unwrap_or_default();
    world
        .get_resource_or_insert_with(Diggings::default)
        .moved
        .push(Spadeful {
            at,
            width: tool.width,
            volume: f64::from(was - now.arm.soil) / f64::from(EARTH),
        });
}

/// Sable, neige et boue en volume (phase 176) : le godet prend et repose dans le sol meuble
/// d'abord ; ce qui lui manque vient du terrain dessous.
fn dig_loose(world: &mut World, dig: &mut Diggings) {
    if dig.moved.is_empty() || !crate::solid::any::<GroundBed>(world) {
        return;
    }
    let mut found = world.query::<&mut GroundBed>();
    for mut ground in found.iter_mut(world) {
        for s in &mut dig.moved {
            let at = s.at.as_dvec3();
            let Some(top) = ground.height(at) else {
                continue;
            };
            let (here, radius) = (ground.local(at), 0.5 * s.width);
            let deep = ground.bed.footing(here).map_or(0.0, |f| f.deep);
            // Un étage plus bas n'est pas ce sol.
            let below = at.y < top - f64::from(deep) - 1.0;
            if below || (s.volume <= 0.0 && deep < 5e-3) {
                continue;
            }
            if s.volume > 0.0 {
                let paid = dig.owed.min(s.volume);
                dig.owed -= paid;
                ground.bed.pour(here, radius, (s.volume - paid) as f32);
                s.volume = 0.0;
                continue;
            }
            let edge = (at.y - ground.corner.y) as f32;
            for (radius, bottom) in [(radius, edge), (radius, f32::MIN), (2.0 * radius, f32::MIN)] {
                if s.volume < 0.0 {
                    let got = ground.bed.dig(here, radius, bottom, -s.volume as f32);
                    s.volume = (s.volume + f64::from(got)).min(0.0);
                }
            }
        }
    }
    if world.get_resource::<TerrainSolids>().is_none() {
        dig.owed -= dig.moved.iter().map(|s| s.volume.min(0.0)).sum::<f64>();
    }
    dig.moved.retain(|s| s.volume != 0.0);
}

/// Reporte sur le terrain la terre déplacée pendant le tick, et fait glisser les talus.
pub(crate) fn settle(world: &mut World) {
    let Some(mut dig) = world.remove_resource::<Diggings>() else {
        return;
    };
    dig_loose(world, &mut dig);
    let Some(solids) = world.remove_resource::<TerrainSolids>() else {
        dig.moved.clear();
        world.insert_resource(dig);
        return;
    };
    for s in std::mem::take(&mut dig.moved) {
        let Some(land) = solids.terrain_at(s.at.x, s.at.z) else {
            continue;
        };
        let worn = world.entity_mut(land).take::<TerrainWear>();
        let Some(mut wear) = worn.or_else(|| solids.blank_wear(land)) else {
            continue;
        };
        let before = wear.revision();
        wear.pile(s.at.x, s.at.z, 0.5 * s.width, s.volume);
        dig.loose.extend(
            wear.tiles()
                .filter(|(_, t)| t.revision > before)
                .map(|(key, _)| (land, key)),
        );
        world.entity_mut(land).insert(wear);
    }
    dig.clock = dig.clock.wrapping_add(1);
    if dig.clock.is_multiple_of(SLIDE_TICKS) && !dig.loose.is_empty() {
        let loose = std::mem::take(&mut dig.loose);
        let lands: BTreeSet<Entity> = loose.iter().map(|(land, _)| *land).collect();
        for land in lands {
            let keys: Vec<WearKey> = loose
                .iter()
                .filter(|(l, _)| *l == land)
                .map(|(_, key)| *key)
                .collect();
            let Some(mut wear) = world
                .get_entity_mut(land)
                .ok()
                .and_then(|mut e| e.take::<TerrainWear>())
            else {
                continue;
            };
            let (first, step) = (wear.origin(), wear.spacing());
            let before = wear.clone();
            let place = |i: i32, j: i32| (first.x + i as f32 * step, first.y + j as f32 * step);
            let slid = wear.slump(
                &keys,
                |i, j| {
                    let (x, z) = place(i, j);
                    solids.first_height(land, x, z)
                },
                |i, j| {
                    let (x, z) = place(i, j);
                    // Une terre remuée n'a plus ni racines ni cohésion.
                    if before.point(i, j) > 0.02 {
                        return Some(LOOSE);
                    }
                    earth(solids.layer_of(land, x, z).unwrap_or("dirt")).map(|e| e.slope)
                },
            );
            dig.loose.extend(slid.into_iter().map(|key| (land, key)));
            world.entity_mut(land).insert(wear);
        }
    }
    world.insert_resource(solids);
    world.insert_resource(dig);
}

#[cfg(test)]
mod tests {
    use super::*;

    const BUCKET: Digger = Digger {
        shape: ToolShape::Back,
        width: 1.2,
        height: 1.0,
        capacity: 1.0,
    };

    #[test]
    fn digging_costs_what_soil_mechanics_says() {
        // Sable sec : seul le poids compte, donc le carré de la profondeur.
        let sand = earth("sand").unwrap();
        let ratio = BUCKET.cut_force(sand, 0.6) / BUCKET.cut_force(sand, 0.3);
        assert!((ratio - 4.0).abs() < 1e-3, "{ratio}");
        // Terre à 50 cm : quelques dizaines de kN, le tiers de ce que tire une pelle de 20 t.
        let force = BUCKET.cut_force(earth("dirt").unwrap(), 0.5);
        assert!((15_000.0..60_000.0).contains(&force), "{force}");
        let clay = BUCKET.cut_force(earth("clay").unwrap(), 0.5);
        assert!(clay > 1.5 * force, "{clay} contre {force}");
        assert!(earth("rock").is_none() && earth("road").is_none());
        assert_eq!(earth("moon").unwrap().name, "dirt");
    }

    #[test]
    fn a_tilted_bucket_empties() {
        assert_eq!(Digger::kept(0.2), 1.0);
        assert_eq!(Digger::kept(-1.0), 0.0);
        assert_eq!(Digger::kept(2.5), 0.0);
        let half = Digger::kept(-35.0f32.to_radians());
        assert!((half - 0.5).abs() < 0.01, "{half}");
    }
}
