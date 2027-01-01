//! Mémoire des surfaces : une surface immobile garde la lumière des lampes et du décor d'une image à
//! l'autre, sans sa matière (`surface_memory.wgsl`). Elle vit dans le tampon de la mémoire des ombres et
//! s'éteint avec elle. Ici : ce qui a changé autour de chaque lampe, et où la lumière est à refaire.

use glam::Vec3;

use super::shadow_memory::Aimed;
use crate::three::lamp::LampKind;

pub(crate) const SURFACE_MEMORY_WGSL: &str = include_str!("surface_memory.wgsl");

/// Endroits à refaire suivis un par un ; au-delà, l'image entière est refaite.
const MOST_ZONES: usize = 24;
/// Lignes ajoutées à l'uniforme des ombres par rayons, après celles de la mémoire des ombres.
pub(crate) const SURFACE_ROWS: usize = 2 + 2 * MOST_ZONES;
/// Octets par pixel et par image.
pub(crate) const SURFACE_BYTES: u64 = 16;
/// Marge (m) prise autour de ce qui bouge.
const MARGIN: f32 = 0.1;

/// Boîte de ce qui bouge ou a changé.
pub(crate) type Box3 = (Vec3, Vec3);

/// Une lampe et tout ce qui change sa lumière.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SurfaceLamp {
    pub aimed: Aimed,
    pub range: f32,
    pub light: Vec3,
    /// Elle a une carte d'ombre, donc cette mémoire la compte.
    pub mapped: bool,
}

/// Ce qui a bougé (centre, rayon), et la lampe dont il coupe la lumière (centre, portée).
type Zone = [[f32; 4]; 2];

impl SurfaceLamp {
    fn place(&self) -> Vec3 {
        self.aimed.0
    }

    fn touches(&self, (lo, hi): &Box3) -> bool {
        let p = self.place();
        // Un NaN compte comme touché.
        !(p.clamp(*lo, *hi).distance_squared(p) >= self.range * self.range)
    }

    /// Toute la portée de la lampe.
    fn whole(&self) -> Zone {
        let all = self.place().extend(self.range.max(0.0) + MARGIN).to_array();
        [all, all]
    }

    /// Ombre possible de `moved`, d'un seul tenant.
    fn behind(&self, moved: &[Box3]) -> Option<Zone> {
        let p = self.place();
        let reach = Vec3::splat(self.range);
        let (lo, hi) = (moved.iter().filter(|b| self.touches(b)))
            .map(|(lo, hi)| (lo.max(p - reach), hi.min(p + reach)))
            .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))?;
        let shape = self.aimed.1;
        let size = match shape.kind {
            LampKind::Panel | LampKind::Tube => shape.side.length() + shape.half_height,
            _ => 0.0,
        };
        let radius = 0.5 * lo.distance(hi) + size + shape.radius + MARGIN;
        Some([
            (0.5 * (lo + hi)).extend(radius).to_array(),
            p.extend(self.range).to_array(),
        ])
    }
}

#[derive(Debug, Default)]
pub(crate) struct SurfaceMemory {
    lamps: Vec<SurfaceLamp>,
    eye: Option<Vec3>,
    jitter: [f32; 2],
    /// Boîtes des corps animés de l'image d'avant.
    posed: Vec<Box3>,
}

impl SurfaceMemory {
    /// Cette image ne s'en sert pas.
    pub(crate) fn rest(&mut self) -> [[f32; 4]; SURFACE_ROWS] {
        *self = Self::default();
        [[0.0; 4]; SURFACE_ROWS]
    }

    /// Lignes d'uniforme de l'image. `stirred` : places quittées et
    /// rejointes par ce qui a bougé ; `posed` : corps animés ; `changed` : ce que le décor vient de
    /// gagner ou de perdre ; `jitter` : décalage du TAA, en pixels.
    pub(crate) fn prepare(
        &mut self,
        (eye, jitter): (Vec3, [f32; 2]),
        lamps: Vec<SurfaceLamp>,
        ([stirred, posed], changed): ([&[Box3]; 2], &[Box3]),
    ) -> [[f32; 4]; SURFACE_ROWS] {
        let mut rows = [[0.0; 4]; SURFACE_ROWS];
        let moving = [stirred, posed, &self.posed].concat();
        let zones = zones(&self.lamps, &lamps, &moving, changed);
        self.posed = posed.to_vec();
        let before = self.eye.replace(eye);
        let old = std::mem::replace(&mut self.jitter, jitter);
        self.lamps = lamps;
        if zones.len() > MOST_ZONES && trial() == 0.0 {
            // Trop de changements : la lumière est recalculée partout, et rien n'est gardé.
            return self.rest();
        }
        rows[0] = [
            // 2 : l'image d'avant a écrit sa lumière, elle peut être relue.
            match (std::env::var("SE_SURFACE").as_deref(), before) {
                (Ok("non"), _) => 0.0,
                (_, Some(_)) => 2.0,
                (_, None) => 1.0,
            },
            zones.len() as f32,
            jitter[0] - old[0],
            jitter[1] - old[1],
        ];
        rows[1] = before.unwrap_or(eye).extend(trial()).to_array();
        for (two, zone) in rows[2..].chunks_mut(2).zip(zones.iter().take(MOST_ZONES)) {
            two.copy_from_slice(zone);
        }
        rows
    }
}

/// ESSAI : `SE_SURFACE` = `non`, `lumiere`, `soleil` ou `tout`.
fn trial() -> f32 {
    match std::env::var("SE_SURFACE").as_deref() {
        Ok("lumiere") => 1.0,
        Ok("soleil") => 2.0,
        Ok("tout") => 3.0,
        _ => 0.0,
    }
}

/// Endroits dont la lumière a pu changer depuis l'image d'avant.
fn zones(old: &[SurfaceLamp], new: &[SurfaceLamp], moving: &[Box3], changed: &[Box3]) -> Vec<Zone> {
    let gone = old.iter().filter(|l| !new.contains(l));
    let mut zones: Vec<Zone> = gone.map(SurfaceLamp::whole).collect();
    for lamp in new {
        if !old.contains(lamp) || changed.iter().any(|b| lamp.touches(b)) {
            zones.push(lamp.whole());
        } else {
            zones.extend(lamp.behind(moving));
        }
    }
    zones
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::three::LampShape;

    fn lamp(x: f32, light: f32) -> SurfaceLamp {
        SurfaceLamp {
            aimed: (Vec3::new(x, 3.0, 0.0), LampShape::default()),
            range: 5.0,
            light: Vec3::splat(light),
            mapped: true,
        }
    }

    fn cube(x: f32) -> Box3 {
        (Vec3::new(x, 0.0, 0.0), Vec3::new(x + 1.0, 1.0, 1.0))
    }

    #[test]
    fn nothing_to_redo_when_nothing_changes() {
        let lamps = [lamp(0.0, 1.0), lamp(20.0, 1.0)];
        assert!(zones(&lamps, &lamps, &[cube(50.0)], &[]).is_empty());
    }

    #[test]
    fn a_lamp_that_flickers_or_leaves_is_redone_over_its_reach() {
        let old = [lamp(0.0, 1.0), lamp(20.0, 1.0)];
        // Plus forte : l'ancienne et la nouvelle, au même endroit.
        assert_eq!(zones(&old, &[lamp(0.0, 2.0), old[1]], &[], &[]).len(), 2);
        let gone = zones(&old, &old[..1], &[], &[]);
        assert_eq!(gone, [old[1].whole()]);
    }

    #[test]
    fn what_moves_only_troubles_the_lamps_near_it() {
        let lamps = [lamp(0.0, 1.0), lamp(20.0, 1.0)];
        let found = zones(&lamps, &lamps, &[cube(1.0), cube(-2.0)], &[]);
        assert_eq!(found.len(), 1);
        let [thing, light] = found[0];
        assert_eq!(light, [0.0, 3.0, 0.0, 5.0]);
        // Les deux cubes tiennent dans la boule.
        assert!(thing[3] > 2.0 && thing[3] < 3.0, "{thing:?}");
    }

    #[test]
    fn a_changed_scenery_redoes_the_lamps_it_touches() {
        let lamps = [lamp(0.0, 1.0), lamp(20.0, 1.0)];
        assert_eq!(
            zones(&lamps, &lamps, &[], &[cube(19.0)]),
            [lamps[1].whole()]
        );
    }

    #[test]
    fn too_many_changes_switch_the_memory_off_for_one_image() {
        let mut memory = SurfaceMemory::default();
        let many = |light| (0..16).map(|k| lamp(k as f32, light)).collect::<Vec<_>>();
        let view = (Vec3::ZERO, [0.0; 2]);
        // La première image, puis celle qui suit une coupure, écrivent sans relire.
        let reads = [1.0, 1.0, 2.0, 2.0, 1.0]
            .map(|light| memory.prepare(view, many(light), ([&[], &[]], &[]))[0][0]);
        assert_eq!(reads, [1.0, 2.0, 0.0, 1.0, 0.0]);
    }
}
