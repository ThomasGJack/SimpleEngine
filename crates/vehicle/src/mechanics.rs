//! Mécanique visible d'une voiture : quel moteur, quelle vue, quelles pièces démontées, quelles
//! pannes.
//!
//! [`VehicleMechanics`] se règle depuis un script, l'éditeur ou MCP. Les vues ne changent que
//! l'image ; les pannes et les pièces démontées changent aussi le bruit et la conduite
//! ([`Health`], que le serveur recopie dans l'état de la voiture à chaque pas).

pub mod tools;

use std::collections::BTreeMap;

use glam::Vec3;
use se_audio::{EngineLayout, EngineSound, MotorFaults};
use se_ecs::component::Component;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::components::Vehicle;
use crate::equipment::share;
use crate::mechanism::works::plan::{MOST_CYLINDERS, MOST_IN_LINE, lengthwise, sized};
use crate::mechanism::works::{EnginePlan, GearPlan, Group, Place};
use crate::real::RealCarParams;
use crate::real::engine::gear_count;

/// Pièces démontées ou remplacées au plus.
pub const MAX_PARTS: usize = 64;

/// Pannes qui se voient, s'entendent et se conduisent.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Faults {
    /// Cylindres qui n'allument plus, à partir de 1.
    pub dead_cylinders: Vec<u8>,
    /// Courroie d'accessoires cassée : alternateur, pompe à eau et direction assistée s'arrêtent.
    pub belt: bool,
    /// Chaîne ou courroie de distribution cassée : le moteur s'arrête.
    pub timing: bool,
    /// Silentbloc mort : le moteur se balance.
    pub mount: bool,
    /// Rapport dont des dents manquent : −1 marche arrière, 1 à 8 ; 0 : aucun.
    pub gear: i8,
}

/// Mécanique d'une voiture. Répliquée ; absente : le moteur de la voiture, sans vue ni panne.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VehicleMechanics {
    /// Cylindres du moteur visible et entendu : 1 à 16 (12 en ligne) ; 0 : ceux de la voiture.
    pub cylinders: u8,
    /// Disposition ; `None` : celle de la voiture.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub layout: Option<EngineLayout>,
    /// Vue en coupe : les carters du côté de l'œil s'ouvrent.
    pub section: bool,
    /// Vue éclatée : 0 monté, 1 toutes les pièces écartées.
    pub exploded: f32,
    /// Groupe montré seul, sans la voiture.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub focus: Option<Group>,
    /// Noms des pièces à l'écran, dans la langue du joueur.
    pub labels: bool,
    /// Trajet du couple allumé, et temps de chaque cylindre en couleur.
    pub flow: bool,
    /// Pièces démontées, par leur nom (`engine.piston_2`).
    pub removed: Vec<String>,
    /// Pièces remplacées par un modèle : nom, puis chemin du `.glb`.
    pub replaced: BTreeMap<String, String>,
    /// Pannes.
    pub faults: Faults,
    /// Au banc : le moteur tourne sans conducteur et, à l'arrêt, les roues motrices tournent
    /// dans le vide au rapport engagé, comme sur un pont élévateur.
    pub bench: bool,
}

impl Default for VehicleMechanics {
    fn default() -> Self {
        Self {
            cylinders: 0,
            layout: None,
            section: false,
            exploded: 0.0,
            focus: None,
            labels: false,
            flow: false,
            removed: Vec::new(),
            replaced: BTreeMap::new(),
            faults: Faults::default(),
            bench: false,
        }
    }
}

/// Ce que les pannes et les pièces démontées font à la conduite. Tient dans l'état de la voiture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Health {
    /// Part du couple perdue, en 1/255.
    pub lost: u8,
    /// Le moteur ne peut pas tourner (1), plus de direction assistée (2), transmission ouverte (4), support
    /// du moteur mort (8).
    pub flags: u8,
    /// Rapports démontés : bit 0 pour le premier, bit 7 pour le huitième.
    pub missing: u8,
    /// Rapport aux dents cassées : −1, 1 à 8 ; 0 : aucun.
    pub chipped: i8,
}

/// [`Health::flags`] : le moteur ne peut pas tourner.
pub const STOPPED: u8 = 1;
/// [`Health::flags`] : direction sans assistance.
pub const HEAVY_STEERING: u8 = 2;
/// [`Health::flags`] : rien ne va plus du moteur aux roues.
pub const OPEN_DRIVELINE: u8 = 4;
/// [`Health::flags`] : un support du moteur ne tient plus.
pub const LOOSE_MOUNT: u8 = 8;
/// Part du couple que passe un pignon ébréché.
pub const CHIPPED_SHARE: f32 = 0.55;

impl Health {
    /// Part du couple qui reste au moteur.
    #[must_use]
    pub fn power(self) -> f32 {
        1.0 - f32::from(self.lost) / 255.0
    }

    /// Une de ces marques est là.
    #[must_use]
    pub fn has(self, flag: u8) -> bool {
        self.flags & flag != 0
    }

    /// Le rapport `gear` est démonté.
    #[must_use]
    pub fn is_missing(self, gear: i8) -> bool {
        gear > 0 && self.missing >> (gear - 1).min(7) & 1 != 0
    }

    /// Couple passé par le rapport `gear` (0 à 1).
    #[must_use]
    pub fn through(self, gear: i8) -> f32 {
        if self.has(OPEN_DRIVELINE) || self.is_missing(gear) {
            0.0
        } else if gear != 0 && gear == self.chipped {
            CHIPPED_SHARE
        } else {
            1.0
        }
    }

    pub(crate) fn bytes(self) -> [u8; 4] {
        [
            self.lost,
            self.flags,
            self.missing,
            self.chipped.to_le_bytes()[0],
        ]
    }

    pub(crate) fn of_bytes(b: [u8; 4]) -> Self {
        Self {
            lost: b[0],
            flags: b[1],
            missing: b[2],
            chipped: i8::from_le_bytes([b[3]]),
        }
    }
}

/// Nombre à la fin d'un nom de pièce, à partir de 1 : `engine.valve_in_2` donne 2.
fn number(name: &str) -> Option<u8> {
    name.rsplit('_').next()?.parse().ok()
}

impl VehicleMechanics {
    /// Le même, avec des valeurs saines.
    ///
    /// # Errors
    /// Cylindres, rapport ou nombre de pièces hors limites.
    pub fn checked(mut self) -> Result<Self, String> {
        let most = MOST_CYLINDERS as u8;
        if self.cylinders > most {
            return Err(format!(
                "{} cylindres : de 1 à {most} (0 : ceux de la voiture)",
                self.cylinders
            ));
        }
        if self.layout == Some(EngineLayout::Electrique) && self.cylinders > 0 {
            return Err("un moteur électrique n'a pas de cylindres : laisser cylinders à 0".into());
        }
        if !(-1..=8).contains(&self.faults.gear) {
            return Err(format!(
                "rapport {} inconnu : -1 marche arrière, 1 à 8, 0 : aucune panne",
                self.faults.gear
            ));
        }
        let dead = &mut self.faults.dead_cylinders;
        dead.sort_unstable();
        dead.dedup();
        if dead.iter().any(|c| !(1..=most).contains(c)) {
            return Err(format!("cylindres morts : numéros de 1 à {most}"));
        }
        self.removed.sort();
        self.removed.dedup();
        if self.removed.len() > MAX_PARTS || self.replaced.len() > MAX_PARTS {
            return Err(format!(
                "{MAX_PARTS} pièces démontées ou remplacées au plus"
            ));
        }
        self.exploded = share(self.exploded);
        Ok(self)
    }

    /// Une vue montre l'intérieur de la mécanique.
    #[must_use]
    pub fn opens(&self) -> bool {
        self.section || self.exploded > 0.0 || self.focus.is_some()
    }

    /// Capot fermé, rien de ces réglages ne se voit.
    #[must_use]
    pub fn is_hidden(&self) -> bool {
        !(self.opens() || self.flow || self.labels || self.bench)
    }

    /// Une panne ou une pièce démontée change peut-être la conduite ou le bruit.
    #[must_use]
    pub fn touches(&self) -> bool {
        self.faults != Faults::default() || !self.removed.is_empty()
    }

    /// La pièce `name` est démontée.
    #[must_use]
    pub fn lacks(&self, name: &str) -> bool {
        self.removed
            .binary_search_by(|n| n.as_str().cmp(name))
            .is_ok()
    }

    /// Le cylindre `index` (à partir de 0) n'allume plus : en panne, ou il lui manque une pièce.
    #[must_use]
    pub fn is_dead(&self, index: usize) -> bool {
        let n = index as u8 + 1;
        self.faults.dead_cylinders.contains(&n)
            || self.removed.iter().any(|name| {
                let own = ["engine.piston_", "engine.rod_", "engine.valve_"];
                own.iter().any(|p| name.starts_with(p)) && number(name) == Some(n)
            })
    }

    /// Bruit du moteur choisi : `base` est celui de la voiture.
    #[must_use]
    pub fn sound(&self, base: EngineSound) -> EngineSound {
        let chosen = self.cylinders > 0 || self.layout.is_some();
        if !chosen {
            return base;
        }
        let cylinders = match self.cylinders {
            0 => base.cylinders,
            n => u32::from(n),
        };
        let layout = self.layout.unwrap_or(match base.layout {
            EngineLayout::Electrique => EngineLayout::EnLigne,
            own => own,
        });
        // Treize cylindres en ligne ne tiennent dans aucune voiture : deux rangées.
        let layout = match layout {
            EngineLayout::EnLigne if cylinders > MOST_IN_LINE => EngineLayout::V,
            own => own,
        };
        EngineSound {
            cylinders,
            layout,
            cross_plane: layout == EngineLayout::V && cylinders == 8 && base.redline_rpm < 7500.0,
            ..base
        }
    }

    /// Effet sur la conduite d'un moteur de `cylinders` cylindres.
    #[must_use]
    pub fn health(&self, cylinders: usize) -> Health {
        let mut out = Health {
            chipped: self.faults.gear,
            ..Health::default()
        };
        let dead = (0..cylinders).filter(|i| self.is_dead(*i)).count();
        if cylinders > 0 {
            // Les cylindres morts freinent aussi un peu les autres.
            let lost = dead as f32 / cylinders as f32 * 1.08;
            out.lost = (lost.min(1.0) * 255.0).round() as u8;
        }
        let gone = |names: &[&str]| names.iter().any(|n| self.lacks(n));
        if self.faults.timing
            || cylinders > 0 && dead == cylinders
            || gone(&[
                "engine.crankshaft",
                "engine.flywheel",
                "engine.timing_chain",
                "engine.camshaft_in",
                "engine.camshaft_ex",
                "engine.sprocket_1",
            ])
        {
            out.flags |= STOPPED;
        }
        if self.faults.belt || gone(&["engine.belt", "engine.pulley_crank"]) {
            out.flags |= HEAVY_STEERING;
        }
        if self.faults.mount {
            out.flags |= LOOSE_MOUNT;
        }
        if gone(&[
            "engine.shaft_in",
            "engine.shaft_out",
            "engine.shaft_counter",
            "engine.differential",
            "chassis.differential",
            "chassis.propshaft_drive",
            "chassis.pinion_drive",
        ]) {
            out.flags |= OPEN_DRIVELINE;
        }
        for name in &self.removed {
            if name.starts_with("engine.gear_")
                && let Some(n) = number(name).filter(|n| (1..=8).contains(n))
            {
                out.missing |= 1 << (n - 1);
            }
        }
        out
    }
}

/// Rapport engagé et pédale d'une voiture, pour les joueurs qui ne la conduisent pas : ils voient
/// la même vitesse passée et entendent les mêmes coups de gaz. Écrit par le serveur, en petites
/// marches : rien ne part tant que rien ne change.
#[derive(Component, Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct VehicleGears {
    /// Rapport engagé : −1, 0 ou 1 à 8.
    pub gear: i8,
    /// Accélérateur, en huitièmes.
    pub gas: u8,
    /// Régime au point mort, en quarantaines de tours par minute ; 0 embrayé : il se déduit des
    /// roues.
    pub revs: u8,
}

impl VehicleGears {
    fn of(car: &crate::CarState) -> Self {
        Self {
            gear: car.gear,
            gas: (car.gas.clamp(0.0, 1.0) * 8.0).round() as u8,
            revs: if car.gear == 0 {
                (car.rpm / 40.0).round().clamp(1.0, 255.0) as u8
            } else {
                0
            },
        }
    }

    /// Accélérateur (0 à 1).
    #[must_use]
    pub fn gas(&self) -> f32 {
        f32::from(self.gas) / 8.0
    }

    /// Régime envoyé (tr/min) ; 0 : à déduire des roues.
    #[must_use]
    pub fn rpm(&self) -> f32 {
        f32::from(self.revs) * 40.0
    }
}

/// Tient [`VehicleGears`] à jour pour une voiture dont on règle la boîte ou dont on voit la
/// mécanique : les autres se devinent assez bien à leur vitesse.
pub(crate) fn tell(world: &mut World, vehicle: Entity) {
    let Ok(e) = world.get_entity(vehicle) else {
        return;
    };
    // Un bloc moteur posé : chaque joueur doit entendre le même régime.
    let fitted = (e.get::<EngineSound>()).is_some_and(|s| s.exhaust.is_some());
    let watched = fitted
        || e.contains::<VehicleMechanics>()
        || e.get::<crate::VehicleEquipment>()
            .is_some_and(|q| q.gearbox == crate::Gearbox::Manual || q.cutaway || q.hood > 0.0);
    let real = e
        .get::<Vehicle>()
        .is_some_and(|v| v.params.real_car().is_some());
    let old = e.get::<VehicleGears>().copied();
    let new = (watched && real)
        .then(|| {
            e.get::<crate::VehicleState>()
                .map(|s| VehicleGears::of(&s.car))
        })
        .flatten();
    if new != old {
        let mut e = world.entity_mut(vehicle);
        match new {
            Some(new) => e.insert(new),
            None => e.remove::<VehicleGears>(),
        };
    }
}

/// Réglages réalistes d'une voiture, même quand elle n'en a pas : sa mécanique visible en découle.
#[must_use]
pub fn car_params(vehicle: &Vehicle) -> Option<RealCarParams> {
    if vehicle.kind() != crate::VehicleKind::Car {
        return None;
    }
    Some(vehicle.params.real_car().copied().unwrap_or_default())
}

/// Bruit du moteur de la voiture `entity`, avant ce qu'en change [`VehicleMechanics`] : le
/// composant `EngineSound` s'il est là, sinon celui que ses réglages laissent deviner. L'image,
/// le bruit et les pannes partent tous de là.
#[must_use]
pub fn base_sound(world: &World, entity: Entity) -> Option<EngineSound> {
    let vehicle = world.get::<Vehicle>(entity)?;
    match world.get::<EngineSound>(entity) {
        Some(own) => Some(own.safe()),
        None => crate::sound::engine_sound_of(vehicle),
    }
}

/// Effet sur la conduite des pannes et des pièces démontées de `entity`.
#[must_use]
pub fn health_of(world: &World, entity: Entity) -> Health {
    let Some(own) = world.get::<VehicleMechanics>(entity) else {
        return Health::default();
    };
    if !own.touches() {
        return Health::default();
    }
    let cylinders = base_sound(world, entity).map_or(0, |s| match own.sound(s) {
        s if s.electric() => 0,
        s => s.cylinders as usize,
    });
    own.health(cylinders)
}

/// Moteur et boîte de `vehicle`, dont le bruit de base est `sound`. `None` : ce n'est pas une
/// voiture. Le moteur manque en électrique.
#[must_use]
pub fn plans(
    vehicle: &Vehicle,
    sound: EngineSound,
    own: Option<&VehicleMechanics>,
) -> Option<(Option<EnginePlan>, GearPlan)> {
    let p = car_params(vehicle)?;
    let sound = match own {
        Some(own) => own.sound(sound),
        None => sound,
    };
    Some((EnginePlan::of_sound(&sized(&sound, &p)), GearPlan::of(&p)))
}

/// Vitesse (rad/s) de chaque roue d'une voiture arrêtée au banc : les roues motrices suivent le
/// moteur à travers la boîte et le pont.
#[must_use]
pub fn bench_wheels(p: &RealCarParams, gear: i8, rpm: f32) -> [f32; 4] {
    let ratio = crate::real::engine::total_ratio(p, gear);
    if ratio == 0.0 {
        return [0.0; 4];
    }
    let spin = rpm / 60.0 * std::f32::consts::TAU / ratio;
    let front = if p.front_drive > 0.0 { spin } else { 0.0 };
    let rear = if p.front_drive < 1.0 { spin } else { 0.0 };
    [front, front, rear, rear]
}

/// Ce que les pannes de `own` font entendre d'un moteur `design`, au régime `rpm` et au rapport
/// `gear`.
#[must_use]
pub fn heard_faults(
    own: &VehicleMechanics,
    design: &EngineSound,
    p: Option<&RealCarParams>,
    (rpm, gear): (f32, i8),
) -> MotorFaults {
    let mut out = MotorFaults {
        belt: own.faults.belt || own.lacks("engine.belt"),
        mount: own.faults.mount,
        ..MotorFaults::default()
    };
    if let Some(plan) = EnginePlan::of_sound(design) {
        for (rank, (at, _)) in design.firing().iter().enumerate().take(16) {
            let dead = (plan.cylinders.iter().enumerate())
                .any(|(i, c)| (c.fire - at).abs() < 0.01 && own.is_dead(i));
            out.dead |= u16::from(dead) << rank;
        }
    }
    if let Some(p) = p
        && gear != 0
        && gear == own.faults.gear
    {
        // La dent cassée passe une fois par tour de l'arbre de sortie.
        let ratio = crate::real::engine::total_ratio(p, gear) / p.final_drive;
        out.chip_hz = (rpm / 60.0 / ratio.abs().max(0.1)).abs();
    }
    out
}

/// Place de la mécanique dans la voiture. `wheels` : centres des roues du modèle, s'il en a.
#[must_use]
pub fn place(p: &RealCarParams, wheels: [Option<(Vec3, f32)>; 4], hood: Option<f32>) -> Place {
    let floor = -p.ride_height;
    let usual = |i: usize| {
        let x = p.track * 0.5 * if i.is_multiple_of(2) { -1.0 } else { 1.0 };
        let z = p.wheelbase * 0.5 * if i < 2 { -1.0 } else { 1.0 };
        Vec3::new(x, floor + p.wheel_radius, z)
    };
    let wheels = std::array::from_fn(|i| wheels[i].map_or_else(|| usual(i), |w| w.0));
    Place {
        wheels,
        radius: p.wheel_radius,
        floor: wheels[0].y - p.wheel_radius,
        hood: hood.unwrap_or(floor + p.height * 0.58),
        rear: p.length * 0.5,
        lengthwise: lengthwise(p),
        driven: [p.front_drive > 0.01, p.front_drive < 0.99],
    }
}

/// Rapport accepté par la boîte de `p` : dans ses limites et non démonté.
#[must_use]
pub fn usable(p: &RealCarParams, health: Health, gear: i8) -> i8 {
    let gear = gear.clamp(-1, gear_count(p));
    if health.is_missing(gear) { 0 } else { gear }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fault_changes_the_drive() {
        let mut m = VehicleMechanics::default();
        assert_eq!(m.health(4), Health::default());
        m.faults.dead_cylinders = vec![2];
        let h = m.health(4);
        assert!((h.power() - 0.73).abs() < 0.01 && !h.has(STOPPED));
        m.faults.timing = true;
        assert!(m.health(4).has(STOPPED));
        m = VehicleMechanics {
            removed: vec!["engine.gear_3".into(), "engine.piston_1".into()],
            ..VehicleMechanics::default()
        };
        let h = m.health(4);
        assert!(h.is_missing(3) && !h.is_missing(2) && h.through(3) == 0.0);
        assert!(m.is_dead(0) && !m.is_dead(1));
        assert_eq!(Health::of_bytes(h.bytes()), h);
    }

    #[test]
    fn the_chosen_engine_is_the_one_heard() {
        let m = VehicleMechanics {
            cylinders: 12,
            layout: Some(EngineLayout::V),
            ..VehicleMechanics::default()
        };
        let sound = m.sound(EngineSound::default());
        assert_eq!((sound.cylinders, sound.layout), (12, EngineLayout::V));
        let plan = EnginePlan::of_sound(&sound).unwrap();
        assert_eq!(plan.cylinders.len(), sound.firing().len());
        assert!(VehicleMechanics { cylinders: 17, ..m }.checked().is_err());
    }
}

#[cfg(test)]
mod sound_tests {
    #![allow(clippy::unwrap_used)]

    use se_audio::motor::{MotorState, Synth, spectrum_peak};

    use super::*;
    use crate::VehicleKind;

    fn play(design: &EngineSound, state: MotorState) -> Vec<f32> {
        let mut synth = Synth::new(design);
        synth.set(state);
        let mut out = vec![0.0; 48_000 * 3];
        synth.render(&mut out);
        out.split_off(48_000)
    }

    fn loud(samples: &[f32]) -> f32 {
        (samples.iter().map(|v| v * v).sum::<f32>() / samples.len() as f32).sqrt()
    }

    /// Voiture de référence et son moteur.
    fn reference() -> (EngineSound, EnginePlan, RealCarParams) {
        let p = RealCarParams::preset("propulsion").unwrap();
        let mut vehicle = Vehicle::new(VehicleKind::Car);
        vehicle.params = crate::VehicleParams::RealCar(p);
        let sound = crate::sound::engine_sound_of(&vehicle).unwrap();
        let (plan, _) = plans(&vehicle, sound.clone(), None).unwrap();
        (sound, plan.unwrap(), p)
    }

    #[test]
    fn the_ear_and_the_pistons_agree_on_the_combustions() {
        let (sound, plan, _) = reference();
        for rpm in [861.0, 3000.0, 5890.0] {
            // Une explosion par cylindre tous les deux tours du vilebrequin dessiné.
            let shown = rpm / 60.0 * plan.cylinders.len() as f32 / 2.0;
            let state = MotorState {
                rpm,
                load: 0.8,
                ..MotorState::default()
            };
            let peak = spectrum_peak(&play(&sound, state), 48_000, shown * 0.85, shown * 1.15);
            assert!((peak.hz / shown - 1.0).abs() < 0.01, "{rpm} : {peak:?}");
        }
    }

    #[test]
    fn a_lifted_foot_is_clearly_quieter_at_the_same_revs() {
        let (sound, ..) = reference();
        let at = |load| {
            let state = MotorState {
                rpm: 4000.0,
                load,
                ..MotorState::default()
            };
            loud(&play(&sound, state))
        };
        // Moitié moins fort : 6 dB.
        assert!(at(0.0) < 0.5 * at(1.0), "{} {}", at(0.0), at(1.0));
    }

    #[test]
    fn a_dead_cylinder_limps_at_the_cycle_rate() {
        let (sound, plan, p) = reference();
        let own = VehicleMechanics {
            faults: Faults {
                dead_cylinders: vec![3],
                gear: 2,
                ..Faults::default()
            },
            ..VehicleMechanics::default()
        };
        let faults = heard_faults(&own, &sound, Some(&p), (3000.0, 2));
        // Le cylindre 3 est le deuxième à allumer (1-3-4-2).
        assert_eq!((faults.dead, plan.firing_order()[1]), (0b10, 3));
        assert!((faults.chip_hz - 25.0).abs() < 0.3, "{}", faults.chip_hz);
        let cycle = 3000.0 / 120.0;
        let peak = |faults| {
            let state = MotorState {
                rpm: 3000.0,
                load: 0.8,
                faults,
                ..MotorState::default()
            };
            spectrum_peak(&play(&sound, state), 48_000, cycle * 0.9, cycle * 1.1)
        };
        let faults = MotorFaults {
            chip_hz: 0.0,
            ..faults
        };
        let (sick, well) = (peak(faults), peak(MotorFaults::default()));
        assert!((sick.hz / cycle - 1.0).abs() < 0.02, "{sick:?}");
        assert!(sick.db > well.db + 6.0, "{sick:?} {well:?}");
    }
}
