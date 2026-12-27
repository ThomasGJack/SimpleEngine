//! Mesures d'une bête : celles des animaux intégrés, et celles d'une espèce inventée, écrites
//! dans le nom de son modèle (`@bete:cerf:1.5:1.7:0.5:4:8a4b20`).

use glam::Vec3;

/// Début du nom des modèles d'espèces inventées.
pub const CUSTOM_BEAST: &str = "@bete:";

/// Mesures d'un animal (m) ; il regarde vers −Z.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BeastShape {
    /// Hauteur au garrot.
    pub shoulder: f32,
    /// Longueur du corps.
    pub length: f32,
    /// Épaisseur du corps.
    pub girth: f32,
    /// Longueur du cou, et sa pente (0 à plat, 1 dressé).
    pub neck: (f32, f32),
    /// Longueur de la tête.
    pub head: f32,
    /// Longueur des oreilles.
    pub ears: f32,
    /// Longueur de la queue.
    pub tail: f32,
    /// Bois ou cornes (longueur).
    pub horns: f32,
    /// Couleur de la robe.
    pub coat: [f32; 3],
    /// Couleur du dessous.
    pub belly: [f32; 3],
    /// Pattes : 2, 4, 6 ou 8.
    pub legs: u32,
    /// Souplesse du dos au galop (rad) : grande chez un loup, petite chez une vache.
    pub spine: f32,
    /// Il bondit à toutes les vitesses, comme un lapin.
    pub hops: bool,
}

const DEER: BeastShape = BeastShape {
    shoulder: 1.2,
    length: 1.35,
    girth: 0.42,
    neck: (0.62, 0.8),
    head: 0.36,
    ears: 0.16,
    tail: 0.12,
    horns: 0.7,
    coat: [0.30, 0.15, 0.065],
    belly: [0.52, 0.40, 0.27],
    legs: 4,
    spine: 0.16,
    hops: false,
};

/// Animaux intégrés, par nom de modèle.
pub const BEASTS: [(&str, BeastShape); 6] = [
    ("@cerf", DEER),
    (
        "@mouton",
        BeastShape {
            shoulder: 0.72,
            length: 1.0,
            girth: 0.56,
            neck: (0.25, 0.6),
            head: 0.27,
            ears: 0.11,
            tail: 0.1,
            horns: 0.0,
            coat: [0.70, 0.66, 0.56],
            belly: [0.10, 0.085, 0.07],
            spine: 0.10,
            ..DEER
        },
    ),
    (
        "@vache",
        BeastShape {
            shoulder: 1.42,
            length: 2.0,
            girth: 0.8,
            neck: (0.6, 0.35),
            head: 0.52,
            ears: 0.18,
            tail: 0.7,
            horns: 0.16,
            coat: [0.27, 0.11, 0.05],
            belly: [0.74, 0.69, 0.60],
            spine: 0.05,
            ..DEER
        },
    ),
    (
        "@cheval",
        BeastShape {
            shoulder: 1.55,
            length: 1.75,
            girth: 0.6,
            neck: (0.85, 0.75),
            head: 0.55,
            ears: 0.13,
            tail: 0.75,
            horns: 0.0,
            coat: [0.19, 0.075, 0.03],
            belly: [0.05, 0.03, 0.02],
            spine: 0.06,
            ..DEER
        },
    ),
    (
        "@lapin",
        BeastShape {
            shoulder: 0.19,
            length: 0.3,
            girth: 0.15,
            neck: (0.06, 0.7),
            head: 0.1,
            ears: 0.1,
            tail: 0.04,
            horns: 0.0,
            coat: [0.32, 0.24, 0.16],
            belly: [0.62, 0.57, 0.50],
            spine: 0.32,
            hops: true,
            ..DEER
        },
    ),
    (
        "@loup",
        BeastShape {
            shoulder: 0.8,
            length: 1.05,
            girth: 0.32,
            neck: (0.36, 0.5),
            head: 0.3,
            ears: 0.11,
            tail: 0.42,
            horns: 0.0,
            coat: [0.24, 0.22, 0.20],
            belly: [0.55, 0.51, 0.45],
            spine: 0.26,
            ..DEER
        },
    ),
];

impl BeastShape {
    /// Mesures du modèle nommé `model` ; `None` si ce n'est pas une bête.
    #[must_use]
    pub fn of(model: &str) -> Option<Self> {
        let known = |name: &str| BEASTS.iter().find(|b| b.0 == name).map(|b| b.1);
        let Some(text) = model.strip_prefix(CUSTOM_BEAST) else {
            return known(model);
        };
        let mut parts = text.split(':');
        let base = known(&format!("@{}", parts.next()?))?;
        let mut size = |low: f32, high: f32| {
            let value: f32 = parts.next()?.parse().ok()?;
            (value.is_finite()).then(|| value.clamp(low, high))
        };
        let shoulder = size(0.05, 12.0)?;
        let length = size(0.05, 24.0)?;
        let girth = size(0.02, 8.0)?;
        let legs = parts.next()?.parse::<u32>().ok()?;
        let coat = u32::from_str_radix(parts.next()?, 16).ok()?;
        Some(base.resized(shoulder, length, girth, legs, coat))
    }

    /// Une espèce inventée à partir de celle-ci : garrot, longueur et épaisseur (m), pattes,
    /// robe (`0xRRVVBB`). Le cou, la tête et la queue suivent la hauteur au garrot.
    #[must_use]
    pub fn resized(self, shoulder: f32, length: f32, girth: f32, legs: u32, coat: u32) -> Self {
        let k = shoulder / self.shoulder;
        let part = |shift: u32| (((coat >> shift) & 0xff) as f32 / 255.0).powf(2.2);
        Self {
            shoulder,
            length,
            girth: girth.min(shoulder * 0.9),
            neck: (self.neck.0 * k, self.neck.1),
            head: self.head * k,
            ears: self.ears * k,
            tail: self.tail * k,
            horns: self.horns * k,
            coat: [part(16), part(8), part(0)],
            legs: (legs.clamp(2, 8) / 2) * 2,
            ..self
        }
    }

    /// Demi-épaisseur du corps.
    #[must_use]
    pub fn radius(&self) -> f32 {
        self.girth / 2.0
    }

    /// Hauteur de l'axe du corps.
    #[must_use]
    pub fn back(&self) -> f32 {
        self.shoulder - self.radius()
    }

    /// Départ du cou, sa direction, et sommet du cou.
    #[must_use]
    pub fn neck_line(&self) -> (Vec3, Vec3, Vec3) {
        let slope = self.neck.1 * std::f32::consts::FRAC_PI_2;
        let dir = Vec3::new(0.0, slope.sin(), -slope.cos());
        let from = Vec3::new(
            0.0,
            self.back() + self.radius() * 0.3,
            -self.length * 0.5 * 0.72,
        );
        (from, dir, from + dir * self.neck.0)
    }

    /// Place des paires de pattes le long du corps, de l'avant vers l'arrière, et part de patte
    /// arrière (0 devant, 1 derrière).
    pub fn pairs(&self) -> impl Iterator<Item = (f32, f32)> + use<> {
        let half = self.length / 2.0;
        let pairs = (self.legs / 2).max(1);
        (0..pairs).map(move |i| {
            if pairs == 1 {
                return (half * 0.1, 1.0);
            }
            let t = i as f32 / (pairs - 1) as f32;
            (half * (-0.62 + 1.34 * t), if t > 0.5 { 1.0 } else { 0.0 })
        })
    }

    /// Articulations d'une patte au repos : hanche, genou, jarret, sabot. `z` et `hind` viennent
    /// de [`Self::pairs`], `side` vaut −1 à gauche et 1 à droite.
    #[must_use]
    pub fn leg(&self, z: f32, hind: f32, side: f32) -> [Vec3; 4] {
        let x = side * self.radius() * 0.5;
        let at = |y: f32, dz: f32| Vec3::new(x, y, z + dz * self.shoulder);
        let hip = self.back() - self.radius() * 0.1;
        let hock = self.shoulder * 0.32;
        [
            at(hip, -0.02 * hind),
            at(hock + 0.48 * (hip - hock), -0.02 * hind),
            at(hock, 0.07 * hind),
            at(0.0, 0.015 * hind),
        ]
    }

    /// Longueur d'une patte tendue, de la hanche au sol.
    #[must_use]
    pub fn leg_length(&self) -> f32 {
        self.back() - self.radius() * 0.1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_invented_beast_is_written_in_its_name() {
        let it = BeastShape::of("@bete:cerf:2.4:2.5:0.9:6:ff0000").unwrap_or(DEER);
        assert_eq!((it.shoulder, it.length, it.legs), (2.4, 2.5, 6));
        assert!((it.head - 0.72).abs() < 1e-5 && it.coat == [1.0, 0.0, 0.0]);
        for bad in [
            "@bete:",
            "@bete:lune:1:1:1:4:0",
            "@bete:cerf:x:1:1:4:0",
            "@bete:cerf:1:1:NaN:4:0",
            "@chaise",
        ] {
            assert!(BeastShape::of(bad).is_none(), "{bad}");
        }
        assert_eq!(it.pairs().count(), 3);
    }
}
