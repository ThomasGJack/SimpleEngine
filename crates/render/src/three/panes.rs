//! Soleil renvoyé par les vitres plates, en « ultra » : un miroir donne la même image sans lancer de
//! photon. `trace.wgsl` (`pane_seen`) lit ces vitres pour chaque surface qu'il éclaire.

use glam::{Mat4, Vec3};

use super::cull::Frustum;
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

/// Faisceau de soleil qu'une vitre renvoie, pour écarter d'un coup d'œil les points qu'il n'éclaire
/// pas (`pane_reaches`, `shadow_rt.wgsl`). Chaque ligne s'applique à un point mesuré depuis la caméra.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct PaneBeam {
    /// Où le rayon renvoyé quitte la vitre : de -1 à 1 sur sa largeur, puis sur sa hauteur.
    across: [f32; 4],
    along: [f32; 4],
    /// Distance à la face éclairée.
    gap: [f32; 4],
    /// Ce que la taille du soleil ajoute aux deux premières, par mètre de `gap`.
    slack: [f32; 4],
}

impl PaneRaw {
    /// Faisceau renvoyé quand le soleil est vers `sun`, avec un disque de tangente `cone`, vu de `eye`.
    /// `None` : il passe hors de `view`.
    pub(crate) fn beam(&self, sun: Vec3, cone: f32, eye: Vec3, view: &Frustum) -> Option<PaneBeam> {
        // La marge couvre les arrondis du calcul exact.
        let spread = cone + 1e-4;
        let [center, u, v] = [self.center, self.u, self.v].map(|r| Vec3::from_slice(&r));
        let n = u.cross(v).normalize_or_zero();
        let n = if n.dot(sun) < 0.0 { -n } else { n };
        let falls = n.dot(sun);
        if falls <= 2.0 * spread {
            // Soleil rasant : le calcul exact décide partout.
            let nothing = [0.0; 4];
            return Some(PaneBeam {
                across: nothing,
                along: nothing,
                gap: [0.0, 0.0, 0.0, 1.0],
                slack: nothing,
            });
        }
        let sent = 2.0 * falls * n - sun;
        let corners = [u + v, u - v, v - u, -u - v].map(|c| center + c);
        if view.misses_beam(&corners, sent, 2.0 * spread) {
            return None;
        }
        let from = center - eye;
        let mut slack = 0.0_f32;
        let mut row = |side: Vec3| {
            let part = side / side.length_squared();
            let slope = sun.dot(part) / falls;
            let wide = spread * (part.length() + slope.abs()) / (falls - spread);
            slack = slack.max(wide);
            let across = part + n * slope;
            across
                .extend(-across.dot(from) - self.center[3] * slope)
                .to_array()
        };
        Some(PaneBeam {
            across: row(u),
            along: row(v),
            gap: n.extend(-n.dot(from) - self.center[3]).to_array(),
            slack: [slack, 0.0, 0.0, 0.0],
        })
    }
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

    /// Un point que la vitre éclaire vraiment n'est jamais écarté ; la plupart des autres le sont.
    #[test]
    fn a_beam_never_misses_a_lit_point() {
        let eye = Vec3::new(3.0, 1.6, 9.0);
        let turn = glam::Mat3::from_rotation_y(0.4) * glam::Mat3::from_rotation_x(0.2);
        let [u, v] = [Vec3::X * 1.2, Vec3::Y * 0.7].map(|a| turn * a);
        let center = Vec3::new(-2.0, 2.0, -1.0);
        let pane = PaneRaw {
            center: center.extend(0.004).to_array(),
            u: u.extend(1.0).to_array(),
            v: v.extend(1.5).to_array(),
            glass: [1.0; 4],
        };
        let n = turn * Vec3::Z;
        let sun = Vec3::new(0.3, 0.8, 0.5).normalize();
        let cone = 0.005;
        let all = Frustum::from_view_proj(Mat4::ZERO);
        let beam = pane.beam(sun, cone, eye, &all).unwrap();
        let at = |row: [f32; 4], p: Vec3| Vec3::from_slice(&row).dot(p - eye) + row[3];
        let (mut lit, mut kept) = (0, 0);
        let steps = 120;
        for k in 0..steps * steps {
            let p = Vec3::new(
                (k % steps) as f32 * 0.1 - 8.0,
                -1.0,
                (k / steps) as f32 * 0.1 - 3.0,
            );
            // Le calcul de `pane_sun`, aux bords du disque du soleil.
            let exact = [Vec3::X, -Vec3::X, Vec3::Z, -Vec3::Z].iter().any(|side| {
                let l = (sun + side.cross(sun) * cone).normalize();
                let falls = l.dot(n);
                let gap = (p - center).dot(n) - 0.004;
                let q = p + (l - 2.0 * falls * n) * (gap / falls) - center;
                gap > 0.0
                    && q.dot(u).abs() <= u.length_squared()
                    && q.dot(v).abs() <= v.length_squared()
            });
            let gap = at(beam.gap, p);
            let reach = 1.01 + beam.slack[0] * gap;
            let seen = gap > -0.001
                && at(beam.across, p).abs() <= reach
                && at(beam.along, p).abs() <= reach;
            assert!(seen || !exact, "point éclairé écarté : {p}");
            lit += u32::from(exact);
            kept += u32::from(seen);
        }
        assert!(
            lit > 100 && kept < lit * 13 / 10,
            "{lit} éclairés, {kept} gardés"
        );
        // Le faisceau descend vers +Z : au-dessus de la vitre, une caméra tournée vers le ciel ne le
        // voit pas.
        let looks = |from: Vec3, to: Vec3| {
            let camera = crate::Camera3d::look_at(from, from + to);
            let view = camera.projection(1.5) * camera.view();
            pane.beam(sun, cone, eye, &Frustum::from_view_proj(view))
        };
        assert!(looks(center + n * 0.5, Vec3::new(0.0, -1.0, 1.0)).is_some());
        assert!(looks(center + Vec3::Y * 2.0, Vec3::new(0.0, 1.0, 0.1)).is_none());
    }
}
