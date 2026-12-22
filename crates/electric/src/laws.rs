//! Lois des appareils : ce qui relie tension, courant, chaleur et temps.

use se_ecs::{BulbKind, Device};

/// Conductance (S) d'un contact ouvert ou d'un isolant : presque rien, jamais zéro.
pub const OPEN: f64 = 1e-10;
/// Résistance (Ω) d'un contact fermé.
pub const CONTACT: f64 = 1e-3;
/// Résistance (Ω) de la prise de terre d'une installation.
pub const EARTH: f64 = 10.0;
/// Rendement d'un moteur à sa puissance prévue ; le reste chauffe ses bobinages.
pub const EFFICIENCY: f64 = 0.85;
/// Température (K au-dessus de l'air) à laquelle un bobinage grille (classe F, 155 °C).
pub const WINDING: f64 = 135.0;
/// Échauffement (K) d'un bobinage à sa puissance prévue.
const WINDING_NOMINAL: f64 = 60.0;
/// Temps (s) d'échauffement d'un bobinage.
const WINDING_TIME: f64 = 600.0;
/// Temps (s) de lancement d'un moteur.
const SPIN_UP: f64 = 0.3;
/// Carré du courant, rapporté au calibre, qui finit par couper un fusible ou un disjoncteur
/// (1,45 fois le calibre).
pub const TRIP: f64 = 1.45 * 1.45;
/// Durée de vie (s) d'une lampe à filament à sa tension prévue : 1000 heures.
const FILAMENT_LIFE: f64 = 3.6e6;

/// Tension et intensité prévues d'un moteur, et ses deux constantes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MotorLaw {
    /// Résistance du bobinage (Ω).
    pub ohms: f64,
    /// Volts par rad/s, ou N·m par ampère.
    pub constant: f64,
    /// Vitesse prévue (rad/s).
    pub speed: f64,
    /// Couple prévu (N·m).
    pub torque: f64,
    /// Inertie (kg·m²).
    pub inertia: f64,
    /// Part de la puissance prévue demandée.
    load: f64,
    blocked: bool,
}

impl MotorLaw {
    /// Moteur à aimants : `U = R·I + k·ω`, couple `k·I`.
    #[must_use]
    pub fn new(volts: f32, watts: f32, rpm: f32, load: f32, blocked: bool) -> Self {
        let (volts, watts) = (f64::from(volts), f64::from(watts));
        let speed = (f64::from(rpm) * std::f64::consts::TAU / 60.0).max(1e-3);
        let amps = watts / volts;
        let ohms = (1.0 - EFFICIENCY) * volts / amps;
        let constant = EFFICIENCY * volts / speed;
        Self {
            ohms,
            constant,
            speed,
            torque: constant * amps,
            inertia: SPIN_UP * constant * constant / ohms,
            load: f64::from(load.max(0.0)),
            blocked,
        }
    }

    /// Vitesse (rad/s) après `dt` secondes sous `volts`. La machine entraînée résiste comme un
    /// ventilateur : selon le carré de la vitesse.
    #[must_use]
    pub fn turn(&self, speed: f64, volts: f64, dt: f64) -> f64 {
        if self.blocked {
            return 0.0;
        }
        let drag = self.load * self.torque * speed.abs() / (self.speed * self.speed);
        let brake = self.constant * self.constant / self.ohms + drag;
        let target = self.constant * volts / self.ohms / brake;
        target + (speed - target) * (-dt * brake / self.inertia).exp()
    }
}

/// Résistance interne (Ω) d'une batterie : 5 % de chute quand elle se vide en une heure, 25 %
/// pour une pile alcaline.
#[must_use]
pub fn battery_ohms(volts: f32, watt_hours: f32, rechargeable: bool) -> f64 {
    let drop = if rechargeable { 0.05 } else { 0.25 };
    drop * f64::from(volts).powi(2) / f64::from(watt_hours.max(1e-3))
}

/// Tension à vide (V) d'une batterie selon sa charge : elle perd 15 % en se vidant.
#[must_use]
pub fn battery_volts(volts: f32, charge: f64) -> f64 {
    f64::from(volts) * (0.85 + 0.15 * charge.clamp(0.0, 1.0))
}

/// Résistance interne (Ω) d'un générateur : 5 % de chute à pleine puissance.
#[must_use]
pub fn generator_ohms(volts: f32, watts: f32) -> f64 {
    0.05 * f64::from(volts).powi(2) / f64::from(watts.max(1e-3))
}

/// Conductance (S) d'un appareil sous `volts` ; `on` : il marchait déjà.
#[must_use]
pub fn load_conductance(device: &Device, volts: f64, on: bool) -> f64 {
    let nominal = |v: f32, w: f32| f64::from(w) / f64::from(v).powi(2);
    match *device {
        Device::Lamp {
            volts: rated,
            watts,
            kind: BulbKind::Filament,
        } => {
            // Courant proportionnel à la tension puissance 0,55 : le filament chaud résiste plus.
            let ratio = (volts.abs() / f64::from(rated)).max(0.02);
            nominal(rated, watts) * ratio.powf(-0.45)
        }
        Device::Lamp {
            volts: rated,
            watts,
            kind: BulbKind::Led,
        }
        | Device::Appliance {
            volts: rated,
            watts,
        } => {
            // Alimentation régulée : même puissance quelle que soit la tension.
            let least = f64::from(rated) * if on { 0.7 } else { 0.85 };
            if volts.abs() < least {
                OPEN
            } else {
                f64::from(watts) / (volts * volts)
            }
        }
        Device::Heater { volts, watts } | Device::Electromagnet { volts, watts, .. } => {
            nominal(volts, watts)
        }
        Device::Resistor { ohms } => 1.0 / f64::from(ohms.max(1e-6)),
        _ => OPEN,
    }
}

/// Lumière d'une lampe rapportée à celle prévue.
#[must_use]
pub fn lamp_light(volts: f64, rated: f32, kind: BulbKind, on: bool) -> f64 {
    match kind {
        BulbKind::Filament => {
            let light = (volts.abs() / f64::from(rated)).powf(3.4);
            if light < 1e-3 { 0.0 } else { light.min(4.0) }
        }
        BulbKind::Led => f64::from(u8::from(on)),
    }
}

/// Part de sa vie qu'une lampe à filament perd par seconde.
#[must_use]
pub fn filament_wear(volts: f64, rated: f32) -> f64 {
    (volts.abs() / f64::from(rated)).powi(13) / FILAMENT_LIFE
}

/// Échauffement d'un bobinage après `dt` secondes, pour des pertes `losses` rapportées à celles
/// prévues.
#[must_use]
pub fn winding_heat(heat: f64, losses: f64, dt: f64) -> f64 {
    let target = losses * WINDING_NOMINAL;
    target + (heat - target) * (-dt / WINDING_TIME).exp()
}

/// Protection : comment elle chauffe et quand elle coupe.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Guard {
    /// Calibre (A).
    pub amps: f64,
    /// Temps d'échauffement (s).
    pub time: f64,
    /// Multiple du calibre qui coupe tout de suite, par un électroaimant.
    pub instant: Option<f64>,
}

impl Guard {
    /// Protection d'un appareil ; `None` s'il ne protège rien.
    #[must_use]
    pub fn of(device: &Device) -> Option<Self> {
        match *device {
            Device::Fuse { amps } => Some(Self {
                amps: f64::from(amps),
                time: 10.0,
                instant: None,
            }),
            Device::Breaker { amps, .. } => Some(Self {
                amps: f64::from(amps),
                time: 60.0,
                // Courbe C : 5 à 10 fois le calibre.
                instant: Some(7.5),
            }),
            Device::Generator { volts, watts, .. } => Some(Self {
                amps: f64::from(watts) / f64::from(volts),
                time: 20.0,
                instant: None,
            }),
            _ => None,
        }
    }

    /// Temps (s) avant la coupure sous `amps`, en partant de l'échauffement `heat`.
    #[must_use]
    pub fn delay(&self, heat: f64, amps: f64) -> f64 {
        let ratio = amps.abs() / self.amps.max(1e-6);
        if self.instant.is_some_and(|most| ratio >= most) {
            return 0.01;
        }
        let target = ratio * ratio;
        if heat >= TRIP {
            0.0
        } else if target <= TRIP {
            f64::INFINITY
        } else {
            self.time * ((target - heat) / (target - TRIP)).ln()
        }
    }

    /// Échauffement après `dt` secondes sous `amps`.
    #[must_use]
    pub fn warm(&self, heat: f64, amps: f64, dt: f64) -> f64 {
        let target = (amps / self.amps.max(1e-6)).powi(2);
        target + (heat - target) * (-dt / self.time).exp()
    }
}

/// Allongement auquel casse un brin de cuivre recuit : 20 % (EN 13602, fil fin recuit).
const ELONGATION: f64 = 0.2;
/// Les brins, torsadés, ne sont pas tous aussi tendus : le premier casse à cette part de
/// [`ELONGATION`], le dernier à la valeur entière.
const FIRST: f64 = 0.5;
/// Loi de Coffin-Manson, exposant ½ : un cycle use comme `(2Δε/ε_f)²`, avec `ε_f` = 1,2 pour le
/// cuivre (striction de 70 %). Rapporté à [`ELONGATION`].
const WEAR: f64 = 4.0 * (ELONGATION / 1.2) * (ELONGATION / 1.2);
/// Cuivre recuit : module d'Young, limite élastique et résistance à la traction (Pa).
const YOUNG: f64 = 117e9;
const YIELD: f64 = 70e6;
const TENSILE: f64 = 220e6;

/// Allongement d'un cordon de `length` mètres tendu sur `distance` mètres (0 : il pend).
#[must_use]
pub fn stretch(distance: f64, length: f64) -> f64 {
    let e = distance / length.max(1e-3) - 1.0;
    if e.is_finite() { e.max(0.0) } else { 0.0 }
}

/// Fatigue ajoutée par une traction d'amplitude `range`, puis relâchée.
#[must_use]
pub fn wear(range: f64) -> f64 {
    // Sous la limite élastique, le cuivre revient comme avant.
    let plastic = (range - 2.0 * YIELD / YOUNG).max(0.0);
    WEAR * plastic * plastic
}

/// Brins cassés, sur `strands`, sous un allongement `pull` après une `fatigue`.
#[must_use]
pub fn broken_strands(strands: u16, pull: f64, fatigue: f64) -> u16 {
    let reached = (pull * pull + fatigue).sqrt() / ELONGATION;
    let part = ((reached - FIRST) / (1.0 - FIRST)).clamp(0.0, 1.0);
    (f64::from(strands) * part + 1e-9) as u16
}

/// Force (N) qui tire sur les bouts d'un cordon dont il reste `section` mm² de cuivre.
#[must_use]
pub fn pull_force(section: f64, pull: f64) -> f64 {
    let hard = YIELD + (TENSILE - YIELD) * (pull / ELONGATION).clamp(0.0, 1.0).sqrt();
    (YOUNG * pull.max(0.0)).min(hard) * section * 1e-6
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_motor_reaches_its_speed_and_draws_its_power() {
        let law = MotorLaw::new(230.0, 1000.0, 1500.0, 1.0, false);
        let mut speed = 0.0;
        for _ in 0..200 {
            speed = law.turn(speed, 230.0, 0.05);
        }
        assert!((speed / law.speed - 1.0).abs() < 1e-3, "{speed}");
        let amps = (230.0 - law.constant * speed) / law.ohms;
        assert!((amps * 230.0 - 1000.0).abs() < 3.0, "{amps}");
        // Bloqué, il prend six à sept fois son courant et grille en moins d'une minute.
        let losses = (230.0 / law.ohms / (1000.0 / 230.0)).powi(2);
        let mut heat = WINDING_NOMINAL;
        let mut seconds = 0.0;
        while heat < WINDING {
            heat = winding_heat(heat, losses, 0.05);
            seconds += 0.05;
        }
        assert!((5.0..60.0).contains(&seconds), "{seconds} s");
    }

    #[test]
    fn a_fuse_holds_its_rating_and_melts_fast_in_a_short() {
        let fuse = Guard::of(&Device::Fuse { amps: 10.0 }).unwrap();
        assert!(fuse.delay(0.0, 10.0).is_infinite());
        assert!(fuse.delay(0.0, 13.0).is_infinite());
        assert!((1.0..60.0).contains(&fuse.delay(1.0, 20.0)));
        assert!(fuse.delay(0.0, 200.0) < 0.1);
        // Le calcul du délai et celui de l'échauffement disent la même chose.
        let delay = fuse.delay(0.3, 30.0);
        assert!((fuse.warm(0.3, 30.0, delay) - TRIP).abs() < 1e-9);
    }

    #[test]
    fn strands_break_one_by_one_and_repeated_pulls_wear_them_out() {
        assert_eq!(broken_strands(50, stretch(0.9, 1.0), 0.0), 0, "il pend");
        assert_eq!(broken_strands(50, 0.09, 0.0), 0, "tendu, mais entier");
        assert_eq!(broken_strands(50, 0.15, 0.0), 25);
        assert_eq!(broken_strands(50, 0.2, 0.0), 50);
        let mut last = 0;
        for i in 0..=1000 {
            let n = broken_strands(50, f64::from(i) * 2e-4, 0.0);
            assert!(n == last || n == last + 1, "{last} puis {n}");
            last = n;
        }
        // Des tractions qui, seules, ne cassent rien.
        let pulls = (1..500)
            .find(|n| broken_strands(50, 0.08, f64::from(*n) * wear(0.08)) > 0)
            .unwrap();
        println!("8 % : premier brin cassé après {pulls} tractions");
        assert!((3..50).contains(&pulls), "{pulls}");
        assert_eq!(wear(0.001), 0.0, "élastique : aucune usure");
        // 2,5 mm² de cuivre recuit cassent vers 550 N.
        assert!((pull_force(2.5, 0.2) - 550.0).abs() < 1.0);
    }
}
