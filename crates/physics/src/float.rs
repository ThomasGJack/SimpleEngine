//! Un corps humain dans l'eau (phase 202) : il flotte ou coule selon ses poumons, ce qu'il porte
//! et ce qu'il a sur le dos ; ses membres le poussent, l'eau le freine.
//!
//! Donoghue et Minnigerode (1977) ont pesé 98 hommes dans l'eau : poumons pleins, tous flottent
//! en eau douce ; au repos (capacité résiduelle), 7 % ; poumons vidés, aucun. Le corps moyen a
//! donc 985 kg/m³ poumons à moitié pleins, et environ 1 015 kg/m³ une fois l'air soufflé.

/// Densité (kg/m³) d'un corps, poumons à moitié pleins.
pub const DENSITY: f32 = 985.0;
/// Densité du corps au repos après avoir soufflé.
pub const BREATHED_OUT: f32 = 1015.0;
/// Air des poumons à moitié pleins (litres par kg de corps).
const LUNGS: f32 = 0.05;
/// Poussée la plus forte des membres vers le haut ou le bas (N), battements de jambes.
pub const KICK: f32 = 130.0;
/// Traînée d'un corps vertical qui monte ou descend : coefficient × surface (m²).
const DRAG_AREA: f32 = 0.12;
/// Part de la taille sous l'eau, tête dehors.
pub const CHIN: f32 = 0.87;
/// Vitesse d'une plongée (m/s).
pub const DIVE: f32 = 0.8;

/// Volume du corps, des pieds au sommet du crâne : part de la taille, part du volume. Segments de
/// Dempster (jambes, cuisses, tronc et bras, cou et tête).
const SHAPE: [(f32, f32); 6] = [
    (0.0, 0.0),
    (0.285, 0.12),
    (0.53, 0.34),
    (0.82, 0.905),
    (0.87, 0.925),
    (1.0, 1.0),
];

/// Part du volume d'un corps debout sous la hauteur `part` de sa taille (0 à 1).
#[must_use]
pub fn volume_below(part: f32) -> f32 {
    let part = part.clamp(0.0, 1.0);
    for w in SHAPE.windows(2) {
        let ((h0, v0), (h1, v1)) = (w[0], w[1]);
        if part <= h1 {
            return v0 + (v1 - v0) * (part - h0) / (h1 - h0);
        }
    }
    1.0
}

/// Corps plongé, avec ce qu'il porte.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Floater {
    /// Masse du corps (kg).
    pub mass: f32,
    /// Masse portée (kg).
    pub load: f32,
    /// Volume de la charge (litres) : une caisse de bois porte, une enclume coule.
    pub load_volume: f32,
    /// Flottaison des habits (litres) : un gilet de sauvetage en ajoute, une armure en retire.
    pub clothes: f32,
    /// Il a soufflé tout son air.
    pub breathed_out: bool,
}

impl Floater {
    /// Volume du corps (m³) à `depth` mètres sous la surface : l'air des poumons s'y comprime.
    #[must_use]
    pub fn volume(&self, depth: f32) -> f32 {
        let density = if self.breathed_out {
            BREATHED_OUT
        } else {
            DENSITY
        };
        let air = if self.breathed_out {
            0.0
        } else {
            LUNGS * self.mass * 1e-3
        };
        let squeezed = air * (1.0 - 1.0 / (1.0 + depth.max(0.0) / 10.3));
        self.mass / density - squeezed + self.clothes * 1e-3
    }

    /// Force (N) vers le haut quand la part `part` de sa taille est sous l'eau : poussée
    /// d'Archimède moins le poids.
    #[must_use]
    pub fn force(&self, part: f32, depth: f32, density: f32, gravity: f32) -> f32 {
        // La charge, tenue contre la poitrine, plonge avec elle.
        let held = ((part - 0.55) / 0.27).clamp(0.0, 1.0) * self.load_volume * 1e-3;
        let sunk = volume_below(part) * self.volume(depth) + held;
        gravity * (density * sunk - self.mass - self.load)
    }

    /// Part de la taille sous l'eau, à l'équilibre, sans nager ; 1 : il coule.
    #[must_use]
    pub fn rest(&self, density: f32) -> f32 {
        if self.force(1.0, 0.0, density, 1.0) <= 0.0 {
            return 1.0;
        }
        let (mut low, mut high) = (0.0f32, 1.0f32);
        for _ in 0..24 {
            let middle = 0.5 * (low + high);
            if self.force(middle, 0.0, density, 1.0) < 0.0 {
                low = middle;
            } else {
                high = middle;
            }
        }
        0.5 * (low + high)
    }

    /// Vitesse verticale après `dt` secondes sous la force `force` (N), freinée par l'eau.
    #[must_use]
    pub fn rise(&self, speed: f32, force: f32, part: f32, density: f32, dt: f32) -> f32 {
        // L'eau déplacée doit bouger aussi : un cinquième de masse en plus.
        let inertia = 1.2 * (self.mass + self.load);
        let pushed = speed + force / inertia * dt;
        let drag = 0.5 * density * DRAG_AREA * part / inertia;
        // v' = v / (1 + (k |v| + c) dt) : stable quel que soit le pas. Le terme linéaire est
        // celui des vagues que fait un corps à la surface.
        let waves = if part < 1.0 { 1.5 } else { 0.1 };
        pushed / (1.0 + (drag * pushed.abs() + waves) * dt)
    }
}

/// Vitesse (m/s) la plus grande d'un nageur dans l'eau : crawl, ou brasse s'il est chargé.
#[must_use]
pub fn swim_speed(load: f32, load_volume: f32, winded: bool) -> f32 {
    // Seuil ventilatoire de huit nageurs entraînés : 1,18 m/s en crawl, 0,91 m/s en brasse. Un
    // sprint va un peu plus vite.
    let free = 1.3;
    let speed = if load > 2.0 {
        // Même poussée, plus de traînée : la charge ajoute la sienne.
        0.91 / (1.0 + load_volume.max(load) / 60.0).sqrt()
    } else {
        free
    };
    if winded { speed * 0.6 } else { speed }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAN: Floater = Floater {
        mass: 75.0,
        load: 0.0,
        load_volume: 0.0,
        clothes: 0.0,
        breathed_out: false,
    };

    #[test]
    fn the_part_under_water_is_the_ratio_of_densities() {
        for density in [1000.0, 1025.0, 1240.0] {
            let sunk = volume_below(MAN.rest(density));
            assert!((sunk - DENSITY / density).abs() < 0.002, "{density} {sunk}");
        }
    }

    #[test]
    fn lungs_clothes_and_loads_decide() {
        let out = Floater {
            breathed_out: true,
            ..MAN
        };
        assert_eq!(
            out.rest(1000.0),
            1.0,
            "poumons vides, il coule en eau douce"
        );
        assert!(out.rest(1025.0) < 1.0, "et flotte à peine en mer");
        let jacket = Floater {
            clothes: 15.0,
            ..out
        };
        assert!(jacket.rest(1000.0) < CHIN, "un gilet tient la tête dehors");
        let anvil = Floater {
            load: 20.0,
            load_volume: 2.5,
            ..MAN
        };
        assert_eq!(anvil.rest(1000.0), 1.0);
        let crate_of_pine = Floater {
            load: 10.0,
            load_volume: 20.0,
            ..MAN
        };
        assert!(crate_of_pine.rest(1000.0) < MAN.rest(1000.0));
        // À dix mètres, les poumons ont perdu la moitié de leur air : on coule.
        assert!(MAN.force(1.0, 0.0, 1000.0, 9.81) > 0.0);
        assert!(MAN.force(1.0, 10.0, 1000.0, 9.81) < 0.0);
    }
}
