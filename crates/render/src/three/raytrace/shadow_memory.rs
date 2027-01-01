//! Mémoire des ombres : chaque pixel garde, d'une image à l'autre, ce que le décor immobile laisse passer
//! vers le soleil et vers ses deux lampes les plus fortes (`shadow_memory.wgsl`). Les rayons ne sont
//! relancés qu'au bord des ombres, sur ce qui vient d'apparaître, et vers ce qui bouge.
//!
//! Le shader des surfaces écrit lui-même sa réponse : il lui faut le test de profondeur avant
//! l'éclairage, que wgpu 30 ne donne qu'avec Vulkan. Ailleurs, tous les rayons sont lancés.

use glam::{Mat4, Vec3};

use super::surface_memory::SURFACE_BYTES;
use crate::GpuContext;
use crate::three::LampShape;
use crate::three::lighting::MAX_POINT_LIGHTS;

pub(crate) const SHADOW_MEMORY_WGSL: &str = include_str!("shadow_memory.wgsl");
pub(crate) const SHADOW_ENTRIES_WGSL: &str = include_str!("shadow_memory_entries.wgsl");

/// Lignes ajoutées à l'uniforme des ombres par rayons.
pub(crate) const MEMORY_ROWS: usize = 8;
/// Octets d'une réponse (`ShadowNote`).
const NOTE: u64 = 8;
/// Numéro d'une lampe qui vient de changer.
const NO_NAME: u8 = 31;
/// Déplacement du soleil (radians) d'une image à l'autre au-delà duquel tout est à refaire : au
/// double de la vitesse d'une journée de dix minutes, l'image reste juste.
const SUN_STEP: f32 = 1e-3;

/// Lampe telle que les rayons la visent.
pub(crate) type Aimed = (Vec3, LampShape);

/// Longueur (m) sur laquelle une ombre s'élargit sans sortir de la marge prise autour de ce qui change
/// dans le décor.
const LONG_SHADOW: f32 = 60.0;

/// Tout ce qui, en changeant, rend les réponses fausses.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Lit {
    /// Lumières lancées en photons ([`super::RayTracer::marked`]).
    pub marked: u64,
    pub sun: Vec3,
    /// Largeur du soleil et rayons par pixel.
    pub cone: f32,
    pub samples: u32,
}

#[derive(Debug, Default)]
pub(crate) struct ShadowMemory {
    notes: Option<wgpu::Buffer>,
    /// Liaison vide tant que la mémoire ne sert pas.
    empty: Option<wgpu::Buffer>,
    size: (u32, u32),
    /// Matrice et scène de la dernière image écrite.
    before: Option<(Mat4, Lit)>,
    second: bool,
    lamps: [Option<(u8, Aimed)>; MAX_POINT_LIGHTS],
    /// Le tampon garde aussi la lumière des surfaces.
    surfaces: bool,
}

impl ShadowMemory {
    /// La carte graphique sait tenir cette mémoire.
    pub(crate) fn possible(device: &wgpu::Device) -> bool {
        device
            .features()
            .contains(wgpu::Features::SHADER_EARLY_DEPTH_TEST)
    }

    /// Prochaine image : rien à relire.
    pub(crate) fn forget(&mut self) {
        self.before = None;
        self.lamps = [None; MAX_POINT_LIGHTS];
    }

    /// Cette image ne s'en sert pas.
    pub(crate) fn rest(&mut self) -> [[f32; 4]; MEMORY_ROWS] {
        self.forget();
        [[0.0; 4]; MEMORY_ROWS]
    }

    /// Prépare l'image et donne ses lignes d'uniforme. `view_proj` : matrice exacte du dessin.
    pub(crate) fn prepare(
        &mut self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        size: (u32, u32),
        (view_proj, lit): (Mat4, Lit),
        (lamps, changed): (&[(Aimed, f32)], Option<(Vec3, Vec3)>),
        surfaces: bool,
    ) -> [[f32; 4]; MEMORY_ROWS] {
        let half = u64::from(size.0) * u64::from(size.1) * NOTE;
        let limits = gpu.device.limits();
        let most = (limits.max_storage_buffer_binding_size).min(limits.max_buffer_size);
        if half == 0 || 2 * half > most {
            self.notes = None;
            return self.rest();
        }
        // La lumière des surfaces suit les deux moitiés des ombres, si elle y tient.
        let whole = half / NOTE * 2 * (NOTE + SURFACE_BYTES);
        let surfaces = surfaces && whole <= most;
        if self.notes.is_none() || self.size != size || self.surfaces != surfaces {
            self.notes = Some(gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("se_render.shadow_memory"),
                size: if surfaces { whole } else { 2 * half },
                usage: wgpu::BufferUsages::STORAGE
                    | wgpu::BufferUsages::COPY_DST
                    | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            }));
            self.size = size;
            self.surfaces = surfaces;
            self.forget();
        }
        self.second = !self.second;
        if let Some(notes) = &self.notes {
            let start = if self.second { half } else { 0 };
            encoder.clear_buffer(notes, start, Some(half));
        }
        let before = (self.before).filter(|(_, old)| still_true(old, &lit));
        self.before = Some((view_proj, lit));
        let changed = changed.map(|(lo, hi)| {
            let margin = 0.2 + lit.cone * LONG_SHADOW;
            (lo - margin, hi + margin)
        });
        if let Some((lo, hi)) = changed {
            // Une lampe dont la portée touche ce qui a changé repart de rien.
            for (aimed, range) in lamps {
                if aimed.0.clamp(lo, hi).distance(aimed.0) < *range {
                    (self.lamps.iter_mut().flatten())
                        .filter(|(_, l)| l == aimed)
                        .for_each(|(_, l)| l.0 = Vec3::NAN);
                }
            }
        }
        let aimed: Vec<Aimed> = lamps.iter().map(|(aimed, _)| *aimed).collect();
        let names = self.name(&aimed);
        let mut rows = [[0.0; 4]; MEMORY_ROWS];
        rows[0] = [
            f32::from(u8::from(before.is_some())),
            size.0 as f32,
            size.1 as f32,
            f32::from(u8::from(self.second)),
        ];
        if let Some((old, _)) = before {
            rows[1..5].copy_from_slice(&old.to_cols_array_2d());
        }
        for (k, four) in names.chunks(4).enumerate() {
            let word = (four.iter().rev()).fold(0, |word, n| word << 5 | u32::from(*n));
            // 20 bits : exact dans un nombre à virgule.
            rows[5][k] = word as f32;
        }
        if let Some((lo, hi)) = changed {
            rows[6] = lo.extend(1.0).to_array();
            rows[7] = hi.extend(0.0).to_array();
        }
        rows
    }

    /// Numéro de chaque lampe : le même tant qu'elle éclaire pareil, `NO_NAME` l'image où elle
    /// change. Deux lampes d'images voisines n'ont jamais le même.
    fn name(&mut self, lamps: &[Aimed]) -> [u8; MAX_POINT_LIGHTS] {
        let old = std::mem::take(&mut self.lamps);
        let mut used: u32 = (old.iter().flatten()).fold(1 << NO_NAME, |used, (n, _)| used | 1 << n);
        std::array::from_fn(|k| {
            let Some(lamp) = lamps.get(k) else {
                return NO_NAME;
            };
            let known = (old.iter().flatten()).find(|(_, l)| l == lamp);
            let twin = known
                .is_some_and(|(n, _)| (self.lamps.iter().flatten()).any(|(taken, _)| taken == n));
            let name = match known.filter(|_| !twin) {
                Some((name, _)) => *name,
                // 16 anciennes et 15 nouvelles au plus : il en reste un, sauf pour la dernière.
                None => match used.trailing_ones() {
                    free @ 0..31 => free as u8,
                    _ => return NO_NAME,
                },
            };
            used |= 1 << name;
            self.lamps[k] = Some((name, *lamp));
            name
        })
    }

    /// Tampon à lier : la mémoire, ou un tampon vide.
    pub(crate) fn binding(&mut self, device: &wgpu::Device) -> &wgpu::Buffer {
        let empty = self.empty.get_or_insert_with(|| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("se_render.shadow_memory_off"),
                size: NOTE,
                usage: wgpu::BufferUsages::STORAGE,
                mapped_at_creation: false,
            })
        });
        self.notes
            .as_ref()
            .filter(|_| self.before.is_some())
            .unwrap_or(empty)
    }

    /// Cette image peut aussi garder la lumière des surfaces.
    pub(crate) fn holds_surfaces(&self) -> bool {
        self.surfaces && self.before.is_some()
    }

    /// La dernière image a écrit ses réponses.
    pub(crate) fn serves(&self) -> bool {
        self.before.is_some()
    }

    /// Réponses de la dernière image : tampon, début et taille en octets.
    pub(crate) fn last(&self) -> Option<(&wgpu::Buffer, u64, u64)> {
        let half = u64::from(self.size.0) * u64::from(self.size.1) * NOTE;
        let notes = self.notes.as_ref().filter(|_| self.before.is_some())?;
        Some((notes, if self.second { half } else { 0 }, half))
    }
}

/// Les réponses de `old` valent encore pour `new`. Un soleil qui glisse lentement ne déplace les
/// ombres que de peu : leurs bords sont refaits à chaque image.
fn still_true(old: &Lit, new: &Lit) -> bool {
    old.sun.distance(new.sun) < SUN_STEP
        && Lit {
            sun: new.sun,
            ..*old
        } == *new
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lamp(x: f32) -> Aimed {
        (Vec3::new(x, 2.0, 0.0), LampShape::default())
    }

    #[test]
    fn a_lamp_keeps_its_name_until_it_moves() {
        let mut memory = ShadowMemory::default();
        let first = memory.name(&[lamp(0.0), lamp(1.0), lamp(2.0)]);
        // Une lampe disparaît, les autres changent de place dans la liste.
        let next = memory.name(&[lamp(2.0), lamp(0.0), lamp(5.0)]);
        assert_eq!((next[0], next[1]), (first[2], first[0]));
        assert!(!first[..3].contains(&next[2]), "{first:?} {next:?}");
        assert_eq!(next[3], NO_NAME);
    }

    #[test]
    fn two_equal_lamps_have_two_names() {
        let mut memory = ShadowMemory::default();
        for _ in 0..3 {
            let names = memory.name(&[lamp(0.0), lamp(0.0)]);
            assert!(names[0] != names[1] && names[0] != NO_NAME, "{names:?}");
        }
    }

    #[test]
    fn sixteen_lamps_moving_together_never_take_an_old_name() {
        let mut memory = ShadowMemory::default();
        let mut old = [NO_NAME; MAX_POINT_LIGHTS];
        for image in 0..4 {
            let lamps: Vec<Aimed> = (0..16).map(|k| lamp((image * 100 + k) as f32)).collect();
            let names = memory.name(&lamps);
            for n in names.iter().filter(|n| **n != NO_NAME) {
                assert!(!old.contains(n), "{old:?} {names:?}");
            }
            old = names;
        }
    }

    #[test]
    fn a_slow_sun_keeps_the_answers() {
        let lit = Lit {
            marked: 1,
            sun: Vec3::NEG_Y,
            cone: 0.004,
            samples: 2,
        };
        let turned = |angle: f32| Lit {
            sun: Vec3::new(angle.sin(), -angle.cos(), 0.0),
            ..lit
        };
        assert!(still_true(&lit, &turned(2e-4)));
        assert!(!still_true(&lit, &turned(2e-3)));
        assert!(!still_true(&lit, &Lit { marked: 2, ..lit }));
    }
}
