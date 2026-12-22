//! Lave et métal fondu qui s'étendent dans la scène (phase 161) : ce qui trempe dedans chauffe
//! au contact, ce qui est à côté reçoit leur rayonnement.

use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use glam::Vec3;
use se_liquid::Basins;
use se_matter::STEFAN_BOLTZMANN;

use crate::fire::Emitter;
use crate::grid::Block;
use crate::solid::Exposure;

/// Distance (m) où le rayonnement est encore compté.
const REACH: f32 = 30.0;
/// Température moyenne (K) de la croûte d'une lave qui coule encore.
const CRUST: f64 = 1000.0;
/// Part du rayonnement d'un corps noir.
const EMISSIVITY: f64 = 0.95;
/// Échange au contact (W/(m².K)). La lave fige contre un objet froid et s'en isole : un à deux
/// centimètres de roche à 1,5 W/(m.K). Un métal fondu mouille l'objet et cède bien plus.
const LAVA_TOUCH: f64 = 100.0;
const METAL_TOUCH: f64 = 1000.0;
/// Assez près (m) pour qu'elle allume les gaz d'un objet qui chauffe.
const PILOT: f32 = 0.5;
/// Rayons envoyés par face pour mesurer la part de lave dans ce qu'elle voit.
const RAYS: usize = 32;

/// Étendues de lave de la scène.
pub struct MoltenPools(Basins);

/// Lave la plus proche d'un objet.
#[derive(Debug, Clone, Copy)]
pub struct Shore {
    /// Point de la surface.
    pub at: Vec3,
    /// Puissance rayonnée par la surface (W/m²).
    flux: f64,
    /// L'objet la touche presque : ses gaz passent sur les fissures à plus de 1 000 °C.
    lights: bool,
}

impl Shore {
    /// Même chose sous la forme d'un foyer, pour savoir si un mur le cache.
    pub fn emitter(&self) -> Emitter {
        let base = self.at + Vec3::Y * 0.1;
        Emitter {
            entity: Entity::PLACEHOLDER,
            base,
            tip: base + Vec3::Y * 0.4,
            radius: 0.1,
            radiated: 0.0,
            convected: 0.0,
            most: 0.0,
            flame: false,
        }
    }
}

impl MoltenPools {
    /// `None` si rien de fondu ne s'étend dans la scène.
    pub fn of(world: &World) -> Option<Self> {
        world
            .get_resource::<Basins>()
            .filter(|b| b.any_molten())
            .map(|b| Self(b.clone()))
    }

    /// Lave la plus proche de l'objet, sous lui ou autour.
    pub fn near(&self, block: &Block) -> Option<Shore> {
        let rings = [0.0, 0.5, 1.0, 2.0, 4.0, 8.0, 16.0];
        rings.into_iter().find_map(|ring: f32| {
            let radius = if ring > 0.0 {
                block.radius() + ring
            } else {
                0.0
            };
            let turns = if ring > 0.0 { 16 } else { 1 };
            (0..turns).find_map(|i| {
                let (s, c) = (std::f32::consts::TAU * i as f32 / turns as f32).sin_cos();
                let p = block.center + Vec3::new(c, 0.0, s) * radius;
                let lava = self.0.molten(p)?;
                let skin = if lava.rocky {
                    lava.kelvin.min(CRUST)
                } else {
                    lava.kelvin
                };
                Some(Shore {
                    at: Vec3::new(p.x, lava.surface, p.z),
                    flux: EMISSIVITY * STEFAN_BOLTZMANN * skin.powi(4),
                    lights: ring <= PILOT
                        && block.center.y - block.half_height() <= lava.surface + PILOT,
                })
            })
        })
    }

    /// Ce que reçoit une face de l'objet ; `seen` : rien ne la cache de la lave.
    pub fn heat(&self, shore: &Shore, seen: bool, point: Vec3, normal: Vec3, out: &mut Exposure) {
        if let Some(lava) = self.0.molten(point)
            && point.y <= lava.surface
        {
            let touch = if lava.rocky { LAVA_TOUCH } else { METAL_TOUCH };
            *out = Exposure {
                gas: (lava.kelvin, touch),
                immersed: true,
                ..Exposure::default()
            };
            return;
        }
        let above = point.y - shore.at.y;
        if !seen || above <= 0.0 {
            return;
        }
        // Rayons répartis comme la lumière reçue (loi du cosinus) : la part qui tombe sur la
        // lave est exactement la part du rayonnement que la face reçoit.
        let side = normal.any_orthonormal_vector();
        let up = normal.cross(side);
        let mut hits = 0;
        for i in 0..RAYS {
            let part = (i as f32 + 0.5) / RAYS as f32;
            // Angle d'or : les directions se répartissent sans former de motif.
            let (s, c) = (i as f32 * 2.399_963).sin_cos();
            let ray = (side * c + up * s) * part.sqrt() + normal * (1.0 - part).sqrt();
            let far = above / -ray.y;
            if ray.y >= -1e-4 || far > REACH {
                continue;
            }
            // Juste au-dessus de la surface, pour retrouver la lave d'une pente douce.
            if self.0.molten(point + ray * far + Vec3::Y * 0.05).is_some() {
                hits += 1;
            }
        }
        out.pilot |= shore.lights && hits > 0;
        out.radiation += shore.flux * f64::from(hits) / RAYS as f64;
    }
}
