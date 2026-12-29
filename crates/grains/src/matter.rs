//! Ce qu'il faut savoir d'une matière en grains, en unités réelles, et comment elle cède.
//!
//! La contrainte d'un grain est gardée en deux morceaux : la dilatation élastique, qui donne la
//! pression, et le déviateur, qui donne le cisaillement. À chaque pas elle suit le mouvement
//! (dérivée de Jaumann), puis revient sur la limite que la matière supporte.

use glam::Vec3;

/// Masse volumique d'un grain de quartz (kg/m³).
const STONE: f32 = 2650.0;
/// Nombre d'inertie où le frottement a gagné la moitié de ce qu'il peut (Jop et al., 2006).
const INERTIA: f32 = 0.279;

/// Traction qu'une pâte supporte avant de se déchirer, en part de son seuil : un filet qui s'étire
/// cède à √3 fois le seuil, et une pâte collée tient un peu plus (fiche 13).
const STICKY: f32 = 3.0;

/// Façon de céder.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Nature {
    /// Grains secs : ne tiennent que par le frottement (Drucker-Prager).
    Dry {
        /// Tangente de l'angle de frottement interne.
        slope: f32,
        /// Ce que le frottement gagne au plus quand les grains filent vite les uns sur les
        /// autres (loi μ(I), Jop, Forterre et Pouliquen, 2006).
        rush: f32,
        /// Diamètre d'un vrai grain (m).
        size: f32,
    },
    /// Neige : se tasse, garde sa forme et se casse (Cam-Clay modifié avec cohésion).
    Snow {
        /// Pente de l'état critique.
        critical: f32,
        /// Pression où la neige neuve commence à se tasser (Pa).
        crush: f32,
        /// La pression de tassement croît comme `exp(harden × tassement)`.
        harden: f32,
        /// Traction que la neige intacte supporte (Pa).
        tension: f32,
        /// Dilatation qui lui fait perdre sa cohésion.
        tear: f32,
    },
    /// Pâte : ne coule qu'au-delà d'un seuil (Herschel-Bulkley), atteint par le cisaillement le plus
    /// fort (Tresca), comme une argile gorgée d'eau.
    Paste {
        /// Seuil d'écoulement (Pa).
        yield_stress: f32,
        /// Consistance (Pa·sⁿ) ; avec `index` = 1, la viscosité plastique de Bingham.
        consistency: f32,
        /// Exposant.
        index: f32,
    },
}

/// Une matière en grains.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Matter {
    /// Masse volumique au départ (kg/m³).
    pub density: f32,
    /// Module de compression (Pa). Plus bas que le vrai : il fixe la durée d'un pas.
    pub bulk: f32,
    /// Module de cisaillement (Pa).
    pub shear: f32,
    /// Façon de céder.
    pub nature: Nature,
}

/// Contrainte et histoire d'un grain.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Strain {
    /// Déviateur (Pa) : xx, yy, zz, xy, yz, zx.
    pub shear: [f32; 6],
    /// Logarithme de la dilatation élastique : négatif quand le grain est comprimé.
    pub swell: f32,
    /// Neige : logarithme du tassement acquis. Autres : 0.
    pub packed: f32,
}

impl Strain {
    /// Volume du grain, rapporté à son volume de départ.
    #[must_use]
    pub fn volume(&self) -> f32 {
        (self.swell - self.packed).exp()
    }

    /// Racine du second invariant du déviateur (Pa) : le cisaillement ressenti.
    #[must_use]
    pub fn sheared(&self) -> f32 {
        let [xx, yy, zz, xy, yz, zx] = self.shear;
        (0.5 * (xx * xx + yy * yy + zz * zz) + xy * xy + yz * yz + zx * zx).sqrt()
    }

    /// Cisaillement le plus fort, toutes directions prises (Pa) : la moitié de l'écart entre la
    /// plus grande et la plus petite contrainte.
    #[must_use]
    pub fn steepest(&self) -> f32 {
        let [xx, yy, zz, xy, yz, zx] = self.shear;
        let felt = self.sheared();
        if felt <= 0.0 {
            return 0.0;
        }
        let whole = xx * (yy * zz - yz * yz) - xy * (xy * zz - yz * zx) + zx * (xy * yz - yy * zx);
        // Angle de Lode : 0 en cisaillement simple, 30° en traction ou en compression.
        let lode = (1.5 * 3.0f32.sqrt() * whole / felt.powi(3)).clamp(-1.0, 1.0);
        felt * (lode.asin() / 3.0).cos()
    }
}

impl Matter {
    /// Sable sec (grains de 0,5 mm) qui se met en tas à 34°.
    #[must_use]
    pub fn sand() -> Self {
        Self {
            density: 1700.0,
            bulk: 1.0e6,
            shear: 0.375e6,
            nature: Nature::Dry {
                slope: 34f32.to_radians().tan(),
                rush: 0.26,
                size: 0.0005,
            },
        }
        .with_sound(20.0)
    }

    /// Neige posée depuis peu, à 200 kg/m³. Tassement calé sur les pressions d'Abele et Gow (1975).
    #[must_use]
    pub fn snow() -> Self {
        Self {
            density: 200.0,
            bulk: 1.8e6 / 1.8,
            shear: 1.8e6 / 2.4,
            nature: Nature::Snow {
                critical: 1.5,
                crush: 1900.0,
                harden: 6.6,
                tension: 3000.0,
                tear: 0.01,
            },
        }
    }

    /// Boue d'argile fluide (Bingham, 38 Pa et 2,1 Pa·s).
    #[must_use]
    pub fn mud() -> Self {
        Self {
            density: 1601.0,
            bulk: 1.0e5,
            shear: 0.3e5,
            nature: Nature::Paste {
                yield_stress: 38.0,
                consistency: 2.1,
                index: 1.0,
            },
        }
        .with_sound(6.0)
    }

    /// Vitesse du son dans la matière (m/s) : elle borne la durée d'un pas.
    #[must_use]
    pub fn sound(&self) -> f32 {
        ((self.bulk + 4.0 / 3.0 * self.shear) / self.density).sqrt()
    }

    /// Même matière, avec un son à `speed` m/s et le même coefficient de Poisson.
    #[must_use]
    pub fn with_sound(self, speed: f32) -> Self {
        let ratio = (speed / self.sound()).powi(2);
        Self {
            bulk: self.bulk * ratio,
            shear: self.shear * ratio,
            ..self
        }
    }

    /// Pression (Pa) d'un grain, positive quand il est comprimé.
    #[must_use]
    pub fn pressure(&self, s: &Strain) -> f32 {
        let p = -self.bulk * s.swell;
        match self.nature {
            Nature::Snow { .. } => p,
            // Des grains écartés ne se tirent pas.
            Nature::Dry { .. } => p.max(0.0),
            // Une pâte se tient, jusqu'à ce qu'elle se déchire.
            Nature::Paste { yield_stress, .. } if p < -STICKY * yield_stress => 0.0,
            Nature::Paste { .. } => p,
        }
    }

    /// Dilatation élastique au-delà de laquelle un grain ne tient plus à ses voisins.
    #[must_use]
    pub fn parting(&self) -> f32 {
        match self.nature {
            Nature::Paste { yield_stress, .. } => STICKY * yield_stress / self.bulk,
            Nature::Dry { .. } | Nature::Snow { .. } => 0.0,
        }
    }

    /// Fait suivre à `s` le mouvement `spin` (gradient de vitesse, une ligne par composante)
    /// pendant `dt`, puis le ramène à ce que la matière supporte. Rend, pour une pâte, la vitesse à
    /// laquelle elle coule (1/s) : nulle sous son seuil, où elle n'est qu'élastique.
    #[inline]
    pub fn follow(&self, s: &mut Strain, spin: &[Vec3; 3], dt: f32) -> f32 {
        let [r0, r1, r2] = *spin;
        let trace = r0.x + r1.y + r2.z;
        // Rotation (demi-différences) et déformation.
        let wz = 0.5 * (r0.y - r1.x) * dt;
        let wx = 0.5 * (r1.z - r2.y) * dt;
        let wy = 0.5 * (r2.x - r0.z) * dt;
        let [xx, yy, zz, xy, yz, zx] = s.shear;
        let g = 2.0 * self.shear * dt;
        let third = trace / 3.0;
        s.shear = [
            xx + 2.0 * (wz * xy - wy * zx) + g * (r0.x - third),
            yy + 2.0 * (wx * yz - wz * xy) + g * (r1.y - third),
            zz + 2.0 * (wy * zx - wx * yz) + g * (r2.z - third),
            xy + wz * (yy - xx) + wx * zx - wy * yz + g * 0.5 * (r0.y + r1.x),
            yz + wx * (zz - yy) + wy * xy - wz * zx + g * 0.5 * (r1.z + r2.y),
            zx + wy * (xx - zz) + wz * yz - wx * xy + g * 0.5 * (r2.x + r0.z),
        ];
        s.swell += trace * dt;
        self.give_way(s, shear_rate(spin), dt)
    }

    /// Ramène `s` sur la limite de la matière.
    #[inline]
    fn give_way(&self, s: &mut Strain, rate: f32, dt: f32) -> f32 {
        let ease = |s: &mut Strain, to: f32| s.shear.iter_mut().for_each(|v| *v *= to);
        match self.nature {
            Nature::Dry { slope, rush, size } => {
                let p = self.pressure(s);
                if p <= 0.0 {
                    // Grains écartés : ils ne se portent plus.
                    s.shear = [0.0; 6];
                    return 0.0;
                }
                // Nombre d'inertie : vitesse de cisaillement, face au temps qu'un grain met à
                // retomber dans le creux suivant.
                let inertia = rate * size * (STONE / p).sqrt();
                let most = p * (slope + rush * inertia / (INERTIA + inertia));
                let felt = s.sheared();
                if felt > most {
                    ease(s, most / felt);
                }
            }
            Nature::Snow {
                critical,
                crush,
                harden,
                tension,
                tear,
            } => {
                let crush = crush * (harden * s.packed).exp();
                // Perdue avec la dilatation, la cohésion ne revient qu'en se tassant.
                let hold = tension * (1.0 + s.packed.min(0.0) / tear).max(0.0);
                let half = 0.5 * (crush + hold);
                let middle = 0.5 * (crush - hold);
                let p = self.pressure(s) - middle;
                // √3 : du second invariant à la contrainte équivalente.
                let q = 3.0f32.sqrt() * s.sheared() / critical;
                let far = (p * p + q * q).sqrt();
                if far > half {
                    let back = half / far;
                    ease(s, back);
                    let held = middle + p * back;
                    let swell = -held / self.bulk;
                    s.packed -= s.swell - swell;
                    s.swell = swell;
                }
            }
            Nature::Paste {
                yield_stress,
                consistency,
                index,
            } => {
                if s.swell > self.parting() {
                    s.shear = [0.0; 6];
                    return 0.0;
                }
                let felt = s.steepest();
                if felt <= yield_stress {
                    return 0.0;
                }
                // τ essai − τ = G dt γ̇, avec τ = seuil + consistance γ̇ⁿ.
                let give = self.shear * dt;
                let over = felt - yield_stress;
                let mut rate = over / (give + consistency);
                if index != 1.0 {
                    for _ in 0..6 {
                        let r = rate.max(1e-6);
                        let thick = consistency * r.powf(index);
                        let gap = thick + give * r - over;
                        rate = (r - gap / (index * thick / r + give)).max(0.1 * r);
                    }
                }
                ease(s, (felt - give * rate).max(yield_stress) / felt);
                return rate;
            }
        }
        0.0
    }
}

/// Vitesse de cisaillement (1/s) d'un gradient de vitesse, une ligne par composante.
#[inline]
pub(crate) fn shear_rate(spin: &[Vec3; 3]) -> f32 {
    let [r0, r1, r2] = *spin;
    let third = (r0.x + r1.y + r2.z) / 3.0;
    let slip = |a: f32, b: f32| (a + b) * (a + b);
    let stretch = |a: f32| (a - third) * (a - third);
    (2.0 * (stretch(r0.x) + stretch(r1.y) + stretch(r2.z))
        + slip(r0.y, r1.x)
        + slip(r1.z, r2.y)
        + slip(r2.x, r0.z))
    .sqrt()
}
