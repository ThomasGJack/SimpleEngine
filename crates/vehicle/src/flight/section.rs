//! Profils d'aile mesurés en soufflerie : ce que la forme du profil change à la loi générale
//! de [`super::foil`]. Une aile sans profil nommé garde la théorie des profils minces.
//!
//! Sources, toutes deux du domaine public :
//! - NACA 0012 : Ladson, *NASA TM 4074* (1988), tableau III, transition libre, Mach 0,15,
//!   nombre de Reynolds 8,92 millions ;
//! - NACA 2412 : Abbott, von Doenhoff et Stivers, *NACA Report 824* (1945), page 136, surface
//!   lisse, nombre de Reynolds 5,7 millions (relevé sur la courbe).

/// Profil d'une aile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Section {
    /// Profil mince quelconque, réglé par la cambrure et l'angle de décrochage de la pièce.
    #[default]
    Thin,
    /// NACA 0012 : symétrique, 12 % d'épaisseur. Empennages, voltige.
    Naca0012,
    /// NACA 2412 : 2 % de cambrure, 12 % d'épaisseur. Avions légers.
    Naca2412,
}

/// Ce que la soufflerie mesure sur un profil.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SectionData {
    /// Pente de portance, rapportée à celle d'une plaque mince (2π par radian).
    pub slope: f32,
    /// Portance à angle nul.
    pub camber: f32,
    /// Portance maximale.
    pub max_lift: f32,
    /// Traînée la plus faible, et portance où elle est atteinte.
    pub drag: (f32, f32),
    /// Traînée qui croît comme le carré de la portance : couche limite qui s'épaissit.
    pub rise: f32,
    /// Traînée ajoutée au décrochage, et raideur de cette montée.
    pub late: (f32, i32),
}

impl Section {
    /// Profil d'après ses chiffres : 12 pour le 0012, 2412 pour le 2412, sinon quelconque.
    #[must_use]
    pub fn of_code(code: f32) -> Self {
        match code.round() as i32 {
            12 => Self::Naca0012,
            2412 => Self::Naca2412,
            _ => Self::Thin,
        }
    }

    /// Nom affiché.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Thin => "profil mince",
            Self::Naca0012 => "NACA 0012",
            Self::Naca2412 => "NACA 2412",
        }
    }

    /// Mesures, pour un profil essayé en soufflerie. Chaque valeur est ajustée sur les points de
    /// [`Self::tunnel`] ; l'écart le plus fort est de 3 % en portance et de 8 % en traînée.
    #[must_use]
    pub const fn data(self) -> Option<SectionData> {
        match self {
            Self::Thin => None,
            Self::Naca0012 => Some(SectionData {
                slope: 1.021,
                camber: 0.0,
                max_lift: 1.54,
                drag: (0.006_6, 0.0),
                rise: 0.003_2,
                late: (0.006, 20),
            }),
            Self::Naca2412 => Some(SectionData {
                slope: 0.93,
                camber: 0.22,
                max_lift: 1.6,
                drag: (0.006_2, 0.1),
                rise: 0.002_8,
                late: (0.006, 4),
            }),
        }
    }

    /// Points mesurés avant le décrochage : angle (degrés), portance, traînée ; et angle du
    /// décrochage (degrés). Aile infinie.
    #[must_use]
    pub const fn tunnel(self) -> (&'static [[f32; 3]], f32) {
        match self {
            Self::Thin => (&[], 0.0),
            Self::Naca0012 => (
                &[
                    [-4.01, -0.449_3, 0.006_96],
                    [-2.02, -0.232_7, 0.006_38],
                    [1.93, 0.211_6, 0.007_28],
                    [4.13, 0.462_5, 0.007_44],
                    [6.07, 0.680_1, 0.007_78],
                    [8.09, 0.908_1, 0.008_74],
                    [10.12, 1.125_8, 0.010_06],
                    [11.20, 1.235_2, 0.011_65],
                    [12.15, 1.328_5, 0.012_18],
                    [13.14, 1.418_8, 0.014_12],
                    [14.14, 1.500_2, 0.016_46],
                    [15.28, 1.572_4, 0.020_61],
                ],
                16.13,
            ),
            // Le maximum est plat de 15,5 à 17,5° : son milieu.
            Self::Naca2412 => (
                &[
                    [0.0, 0.215, 0.006_45],
                    [2.0, 0.435, 0.006_2],
                    [4.0, 0.64, 0.007_4],
                    [6.0, 0.84, 0.007_9],
                    [8.0, 1.045, 0.009_8],
                    [10.0, 1.24, 0.011_9],
                    [12.0, 1.40, 0.014_6],
                    [14.0, 1.567, 0.018_2],
                ],
                16.5,
            ),
        }
    }
}

impl SectionData {
    /// Traînée du profil à la portance `lift`.
    #[must_use]
    pub fn drag_at(&self, lift: f32) -> f32 {
        let (least, at) = self.drag;
        let off = lift - at;
        let share = (off / (self.max_lift - at)).abs().min(1.0);
        least + self.rise * off * off + self.late.0 * share.powi(self.late.1)
    }
}

#[cfg(test)]
mod tests {
    use super::super::foil::{Foil, FoilSetting};
    use super::*;

    /// Critère de la phase 208 : 5 % en portance, 15 % en traînée, 1° au décrochage.
    #[test]
    fn known_sections_follow_the_wind_tunnel() {
        for section in [Section::Naca0012, Section::Naca2412] {
            let foil = Foil::of(section).unwrap();
            let endless = FoilSetting {
                aspect: 1e6,
                ..FoilSetting::default()
            };
            let (points, stall) = section.tunnel();
            for [angle, lift, drag] in points {
                let c = foil.coefficients(angle.to_radians(), &endless);
                println!(
                    "{section:?} {angle} {lift} {drag} moteur {} {}",
                    c.lift, c.drag
                );
                assert!(
                    (c.lift / lift - 1.0).abs() < 0.05,
                    "{section:?} {angle} {c:?}"
                );
                assert!(
                    (c.drag / drag - 1.0).abs() < 0.15,
                    "{section:?} {angle} {c:?}"
                );
            }
            let found = foil.stall_angle(&endless).to_degrees();
            assert!((found - stall).abs() < 1.0, "{section:?} {found}");
        }
    }
}
