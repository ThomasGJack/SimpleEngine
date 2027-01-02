//! Ce que fait le moteur à cet instant : régime, charge, rapport, pneus.

use std::sync::Arc;

use se_ecs::component::Component;

use super::design::EngineSound;
use super::tyres::{TYRES, TyreNoise};

/// Vitesse à laquelle un moteur sans charge monte et descend, en régimes maximaux par seconde.
const FREE_REV: f32 = 2.2;
/// Accélération (m/s²) d'une voiture qui file à pleine charge, à basse vitesse.
const FULL_PULL: f32 = 5.0;

/// Sol sous les pneus, pour leur bruit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TyreGround {
    /// Enrobé : la gomme crisse.
    #[default]
    Asphalt,
    /// Béton lisse : crissement plus haut et plus pur.
    Concrete,
    /// Pavés, pierre : crissement haché par les joints.
    Cobbles,
    /// Gravier : cailloux qui tapent.
    Gravel,
    /// Terre.
    Dirt,
    /// Herbe : frottement sourd.
    Grass,
    /// Sable.
    Sand,
    /// Neige tassée.
    Snow,
    /// Glace.
    Ice,
    /// Planches.
    Wood,
    /// Tôle.
    Metal,
}

impl TyreGround {
    /// Tous les sols, et leur nom.
    pub const ALL: [(&'static str, Self); 11] = [
        ("enrobe", Self::Asphalt),
        ("beton", Self::Concrete),
        ("paves", Self::Cobbles),
        ("gravier", Self::Gravel),
        ("terre", Self::Dirt),
        ("herbe", Self::Grass),
        ("sable", Self::Sand),
        ("neige", Self::Snow),
        ("glace", Self::Ice),
        ("bois", Self::Wood),
        ("metal", Self::Metal),
    ];

    /// `true` si la gomme peut y crisser.
    #[must_use]
    pub fn squeals(self) -> bool {
        self.looseness() == 0.0 && self != Self::Ice
    }

    /// Terre, cailloux ou neige qui bougent sous le pneu (0 à 1).
    #[must_use]
    pub fn looseness(self) -> f32 {
        match self {
            Self::Gravel | Self::Dirt => 1.0,
            Self::Sand => 0.8,
            Self::Grass | Self::Snow => 0.6,
            _ => 0.0,
        }
    }
}

/// Pannes qui s'entendent.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MotorFaults {
    /// Cylindres qui n'allument plus : bit 0 pour le premier dans l'ordre d'allumage.
    pub dead: u16,
    /// Courroie d'accessoires cassée : alternateur, pompe et ventilateur se taisent.
    pub belt: bool,
    /// Support mort : chaque explosion cogne dans la caisse.
    pub mount: bool,
    /// Coups par seconde d'une dent cassée ; 0 : aucune.
    pub chip_hz: f32,
}

/// Ce que le véhicule fait entendre. Posé à chaque pas par le jeu ; jamais enregistré.
#[derive(Component, Debug, Clone, PartialEq)]
pub struct EngineDrive {
    /// Caractère du moteur.
    pub design: Arc<EngineSound>,
    /// Le moteur tourne.
    pub running: bool,
    /// Régime (tr/min).
    pub rpm: f32,
    /// Accélérateur ouvert (0 à 1). Pendant un passage de rapport, 0.
    pub load: f32,
    /// Rapport engagé (−1 : marche arrière).
    pub gear: i8,
    /// Vitesse du véhicule (m/s).
    pub speed: f32,
    /// Glissement des pneus (0 : ils accrochent, 1 : ils hurlent).
    pub slip: f32,
    /// Ce que fait chaque pneu.
    pub tyres: [TyreNoise; TYRES],
    /// Volume des pneus qui glissent (0 à 2).
    pub tyre_volume: f32,
    /// Sol sous la voiture.
    pub ground: TyreGround,
    /// Eau sur la route (0 à 1).
    pub wet: f32,
    /// Part des roues qui touchent le sol.
    pub contact: f32,
    /// Pannes de la mécanique.
    pub faults: MotorFaults,
    /// Température du moteur (0 : froid, 1 : chaud).
    pub warmth: f32,
    /// Demi-longueur, demi-largeur et demi-hauteur de l'habitacle (m) : dedans, le son change.
    pub cabin: glam::Vec3,
}

impl EngineDrive {
    /// Moteur au ralenti.
    #[must_use]
    pub fn idle(design: Arc<EngineSound>) -> Self {
        let rpm = design.idle_rpm;
        Self {
            design,
            running: true,
            rpm,
            load: 0.0,
            gear: 1,
            speed: 0.0,
            slip: 0.0,
            tyres: [TyreNoise::default(); TYRES],
            tyre_volume: 1.0,
            ground: TyreGround::Asphalt,
            wet: 0.0,
            contact: 1.0,
            faults: MotorFaults::default(),
            warmth: 1.0,
            cabin: glam::Vec3::new(0.8, 0.7, 1.2),
        }
    }
}

/// Boîte de vitesses pour l'oreille : donne un régime et une charge crédibles à un véhicule dont
/// la physique ne connaît que la vitesse (conduite facile, voiture d'un autre joueur).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EarGearbox {
    /// Rapport engagé (1 = premier).
    pub gear: u32,
    /// Régime (tr/min).
    pub rpm: f32,
    /// Charge (0 à 1).
    pub load: f32,
    /// Temps restant du passage de rapport (s).
    pub shift: f32,
    speed: f32,
    pull: f32,
    since: f32,
}

impl Default for EarGearbox {
    fn default() -> Self {
        Self {
            gear: 1,
            rpm: 0.0,
            load: 0.0,
            shift: 0.0,
            speed: 0.0,
            pull: 0.0,
            since: 1.0,
        }
    }
}

impl EarGearbox {
    /// Vitesse (m/s) atteinte au régime maximal sur le rapport `gear`.
    #[must_use]
    pub fn gear_speed(design: &EngineSound, gear: u32, top_speed: f32) -> f32 {
        let gears = design.gears.max(1);
        if gears == 1 {
            return top_speed.max(1.0);
        }
        // Rapports de plus en plus serrés vers le haut, comme dans une vraie boîte.
        let first = 0.24_f32;
        let x = (gear.clamp(1, gears) - 1) as f32 / (gears - 1) as f32;
        top_speed.max(1.0) * 1.04 * (first.ln() * (1.0 - x).powf(1.25)).exp()
    }

    /// Avance de `dt` secondes. `throttle` : pédale si elle est connue, sinon la charge est
    /// déduite de l'accélération. `held` : voiture retenue sur la grille, embrayage ouvert.
    pub fn step(
        &mut self,
        design: &EngineSound,
        speed: f32,
        top_speed: f32,
        throttle: Option<f32>,
        held: bool,
        dt: f32,
    ) {
        let dt = dt.clamp(1e-4, 0.25);
        let speed = speed.abs();
        let pull = (speed - self.speed) / dt;
        self.speed = speed;
        self.pull += (pull - self.pull) * (1.0 - (-dt / 0.12).exp());
        self.since += dt;
        let top = top_speed.max(5.0);
        let share = (speed / top).min(1.2);
        let guessed = (self.pull / (FULL_PULL * (1.1 - share).max(0.15)) + 0.35 * share + 0.05)
            .clamp(0.0, 1.0);
        let wanted = throttle.unwrap_or(guessed).clamp(0.0, 1.0);
        self.shift = (self.shift - dt).max(0.0);
        let pedal = if self.shift > 0.0 { 0.0 } else { wanted };
        let rate = if pedal > self.load { 14.0 } else { 18.0 };
        self.load += (pedal - self.load).clamp(-rate * dt, rate * dt);

        let (idle, redline) = (design.idle_rpm, design.redline_rpm);
        if design.electric() {
            self.gear = 1;
            self.rpm = redline * share.min(1.0);
            return;
        }
        let at = |gear: u32| speed / Self::gear_speed(design, gear, top) * redline;
        if self.shift <= 0.0 && self.since > 0.35 {
            // Pied au plancher : jusqu'au bout du compte-tours ; doucement : tôt.
            let up = redline * (0.42 + 0.53 * wanted);
            if self.gear < design.gears && at(self.gear) > up {
                self.gear += 1;
                self.start_shift(0.13);
            } else if self.gear > 1 && at(self.gear - 1) < 0.72 * up {
                self.gear -= 1;
                self.start_shift(0.09);
            }
        }
        let target = if held || speed < 0.5 {
            // Embrayage ouvert : le moteur suit la pédale.
            idle + (redline * 0.78 - idle) * wanted
        } else {
            // En première, l'embrayage patine : le régime ne tombe pas sous l'appel de gaz.
            let slipping = idle + (redline * 0.42 - idle) * wanted;
            if self.gear == 1 {
                at(1).max(slipping)
            } else {
                at(self.gear).max(idle)
            }
        }
        .max(idle)
        .min(redline);
        if self.rpm <= 0.0 {
            self.rpm = idle;
        }
        let most = redline * if held || speed < 0.5 { FREE_REV } else { 7.0 } * dt;
        self.rpm += (target - self.rpm).clamp(-most, most);
    }

    fn start_shift(&mut self, seconds: f32) {
        self.shift = seconds;
        self.since = 0.0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_throttle_climbs_through_the_gears() {
        let design = EngineSound::preset("sportive").unwrap();
        let mut g = EarGearbox::default();
        let (mut shifts, mut last, mut highest) = (0, 1, 0.0_f32);
        for i in 0..400 {
            let speed = 60.0 * (1.0 - (-(i as f32) * 0.05 / 7.0).exp());
            g.step(&design, speed, 60.0, None, false, 0.05);
            assert!(
                (design.idle_rpm..=design.redline_rpm).contains(&g.rpm),
                "{g:?}"
            );
            if g.gear != last {
                assert!(g.gear > last, "rétrograde en accélérant : {g:?}");
                shifts += 1;
                last = g.gear;
            }
            highest = highest.max(g.rpm);
        }
        assert!(
            shifts >= 4 && highest > 0.8 * design.redline_rpm,
            "{shifts} {highest}"
        );
        // Lever de pied : la charge tombe, puis la boîte redescend.
        let gear = g.gear;
        for i in 0..200 {
            g.step(
                &design,
                (59.0 - i as f32 * 0.3).max(0.0),
                60.0,
                None,
                false,
                0.05,
            );
            if i == 10 {
                assert!(g.load < 0.1, "{g:?}");
            }
        }
        assert!(g.gear < gear && g.gear == 1, "{g:?}");
        assert!((g.rpm - design.idle_rpm).abs() < 400.0, "{g:?}");
    }

    #[test]
    fn a_car_held_on_the_grid_revs_with_the_pedal() {
        let design = EngineSound::default();
        let mut g = EarGearbox::default();
        for _ in 0..40 {
            g.step(&design, 0.0, 50.0, Some(1.0), true, 0.05);
        }
        assert!(g.rpm > 0.7 * design.redline_rpm && g.gear == 1, "{g:?}");
        for _ in 0..40 {
            g.step(&design, 0.0, 50.0, Some(0.0), true, 0.05);
        }
        assert_eq!(g.rpm, design.idle_rpm);
    }
}
