//! Soleil renvoyé par les vitres plates, en « ultra » : un miroir donne la même image sans lancer de
//! photon. `trace.wgsl` (`pane_seen`) lit ces vitres pour chaque surface qu'il éclaire.

use glam::{Mat4, Vec3};

use super::maps::Bend;
use super::material::{MaterialOverride, ShadingModel};

/// `pane_sun` : ce qu'une vitre renvoie en un point.
pub(crate) const PANES_WGSL: &str = include_str!("panes.wgsl");
/// Vitres suivies à la fois.
pub(crate) const MOST_PANES: usize = 16;
/// Taille à l'écran (rayon par distance) sous laquelle le reflet d'une vitre ne se voit plus ; il
/// s'éteint peu à peu jusque-là, et n'est entier qu'au double.
const SMALLEST: f32 = 0.01;
/// Au-delà, le verre est dépoli : son reflet s'étale au lieu de garder la forme de la vitre.
const SMOOTH: f32 = 0.15;

/// Vitre, comme la lit `pane_seen`.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct PaneRaw {
    /// Milieu, et demi-épaisseur.
    center: [f32; 4],
    /// Demi-largeur, et part du reflet montrée.
    u: [f32; 4],
    /// Demi-hauteur, et indice du verre.
    v: [f32; 4],
    /// Ce qui reste de la lumière après un aller et retour dans le verre.
    glass: [f32; 4],
}

/// Choix des vitres d'une image : les plus grandes, vues de la caméra.
pub(crate) struct PaneChoice {
    eye: Vec3,
    found: Vec<(f32, PaneRaw)>,
}

impl PaneChoice {
    pub(crate) fn new(eye: Vec3) -> Self {
        Self {
            eye,
            found: Vec::new(),
        }
    }

    /// Retient un objet de forme `shape`, posé par `place` et teinté, s'il est une vitre plate et
    /// rectangulaire.
    pub(crate) fn add(
        &mut self,
        shape: &Bend,
        m: &MaterialOverride,
        (place, tint): (Mat4, [f32; 4]),
    ) {
        if m.shading != ShadingModel::Glass || m.opacity >= 0.5 || m.roughness > SMOOTH {
            return;
        }
        let Some(axes) = shape.plate(place.to_scale_rotation_translation().0) else {
            return;
        };
        let [u, v, thin] = axes.map(|a| place.transform_vector3(a));
        let center = place.transform_point3(shape.center);
        let radius = u.length().hypot(v.length());
        let size = radius / (self.eye.distance(center) - radius).max(0.1);
        if !(center + u + v + thin).is_finite() || size <= SMALLEST {
            return;
        }
        let clear = (1.0 - m.opacity).max(0.0).powi(2);
        let glass = std::array::from_fn(|c| {
            m.base_color.get(c).map_or(0.0, |b| {
                (b * tint[c]).clamp(0.0, 1.0) * clear * f32::from(u8::from(c < 3))
            })
        });
        self.found.push((
            size,
            PaneRaw {
                center: center.extend(thin.length()).to_array(),
                u: u.extend(1.0).to_array(),
                v: v.extend(m.ior).to_array(),
                glass,
            },
        ));
    }

    /// Les plus grandes, chacune avec la part de son reflet à montrer : aucune n'apparaît d'un coup.
    pub(crate) fn rows(mut self) -> Vec<PaneRaw> {
        self.found.sort_by(|(a, _), (b, _)| b.total_cmp(a));
        let next = self.found.get(MOST_PANES).map_or(0.0, |(size, _)| *size);
        let limit = next.max(SMALLEST);
        self.found.truncate(MOST_PANES);
        (self.found.into_iter())
            .map(|(size, mut pane)| {
                pane.u[3] = (size / limit - 1.0).clamp(0.0, 1.0);
                pane
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_largest_panes_are_kept_and_none_pops_up() {
        let pane: PaneRaw = bytemuck::Zeroable::zeroed();
        let choice = |sizes: &[f32]| PaneChoice {
            eye: Vec3::ZERO,
            found: sizes.iter().map(|s| (*s, pane)).collect(),
        };
        let rows = choice(&[0.011, 0.5]).rows();
        assert_eq!(rows[0].u[3], 1.0);
        assert!(rows[1].u[3] > 0.05 && rows[1].u[3] < 0.15);
        // La dernière gardée vaut la première laissée : son reflet est déjà éteint.
        let rows = choice(&[0.2; MOST_PANES + 1]).rows();
        assert_eq!(rows.len(), MOST_PANES);
        assert!(rows.iter().all(|p| p.u[3] == 0.0));
        assert_eq!(std::mem::size_of::<PaneRaw>(), 64);
    }
}
