//! `SmokeFire` et objets chauds (`Heat`) → volumes de feu et de fumée du moteur de rendu
//! (phases 123 et 154).

use std::collections::{BTreeMap, HashMap};

use glam::Vec3;
use se_ecs::{Heat, SmokeFire, Transform3d, VegetationFire};
use se_render::{VolumeParams, VolumeSystem};

/// Hauteur au-dessus du foyer où se lit le vent d'un feu (m).
pub const FIRE_WIND_HEIGHT: f32 = 2.0;
/// Rugosité du sol autour d'un feu (m) : herbe rase, celle du vent par défaut.
const WIND_ROUGHNESS: f32 = 0.05;
/// Plus grand feu calculé (kW, ou kg d'une explosion). Au-delà, la taille de sa flamme déborde et
/// le rendu demanderait une grille vide à la carte graphique.
const LARGEST: f32 = 1e9;

/// Volume du rendu pour `fire` ; `None` s'il n'émet rien ou n'a jamais été allumé. `start` :
/// instant du départ (s) ; `burned` : durée du feu s'il est éteint ; `wind` : vent du lieu (m/s) à
/// [`FIRE_WIND_HEIGHT`] du sol.
#[must_use]
pub fn volume_system(
    (key, position): (u64, Vec3),
    fire: &SmokeFire,
    (start, burned): (f32, Option<f32>),
    wind: Vec3,
) -> Option<VolumeSystem> {
    let positive = |v: f32| {
        if v.is_finite() {
            v.clamp(0.0, LARGEST)
        } else {
            0.0
        }
    };
    let (heat_kw, burst_kg) = (positive(fire.power), positive(fire.burst));
    let smoke_rate = positive(fire.smoke);
    if heat_kw + burst_kg + smoke_rate <= 0.0 || burned == Some(0.0) {
        return None;
    }
    let prewarm = fire.effective_prewarm(start);
    let duration = match burned.map(|b| b + prewarm) {
        Some(burned) if fire.duration > 0.0 => fire.duration.min(burned),
        Some(burned) => burned,
        None => positive(fire.duration),
    };
    Some(VolumeSystem {
        key,
        position,
        params: VolumeParams {
            size: Vec3::from(fire.effective_size()),
            resolution: 0,
            radius: fire.effective_radius(),
            heat_kw,
            burst_kg,
            soot_yield: fire.soot,
            smoke_rate,
            smoke_temperature: fire.smoke_temperature,
            albedo: Vec3::from(fire.smoke_color),
            wind: fire.wind.map_or(wind, Vec3::from),
            // Le vent tombe à presque rien au ras du sol : le pied des flammes se couche moins que
            // leur pointe. En l'air, pas de sol pour le freiner.
            detail: 1.0,
            wind_height: if fire.on_ground {
                FIRE_WIND_HEIGHT
            } else {
                0.0
            },
            roughness: WIND_ROUGHNESS,
            turbulence: fire.turbulence,
            brightness: fire.brightness,
            ground: fire.on_ground,
            light: fire.light,
            light_shadows: fire.shadows,
            start,
            prewarm,
            duration,
            // Éteint : plus de répétition.
            repeat: if burned.is_some() {
                0.0
            } else {
                positive(fire.repeat)
            },
            seed: fire.seed,
        },
    })
}

/// Énergie (kJ) d'un gramme du combustible simulé par le rendu.
const FUEL_KJ_PER_GRAM: f32 = se_render::FUEL_HEAT * 1e-6;

/// Durée d'affichage de la fumée d'un feu éteint (s).
const LAST_SMOKE: f32 = 30.0;

/// Foyer de la simulation de chaleur (phase 154).
#[derive(Debug, Clone, Copy)]
pub struct Hearth {
    key: u64,
    position: Vec3,
    /// Rayon de la partie en flammes (m).
    radius: f32,
    /// Puissance (kW).
    power: f32,
    /// Suie et vapeur (g/s).
    soot: f32,
    steam: f32,
    /// Front d'un incendie de végétation : chaque foyer garde sa place le long du front.
    plants: bool,
}

/// Volumes au plus pour un incendie : le rendu en simule douze à la fois.
const FRONT: usize = 6;

impl Hearth {
    /// Foyer d'un objet chaud ; `None` s'il ne brûle pas et ne donne pas de vapeur. `key` :
    /// numéro stable de l'objet.
    #[must_use]
    pub fn of(key: u64, heat: &Heat, t: &Transform3d) -> Option<Self> {
        let steam = if heat.burning() {
            0.0
        } else {
            heat.steam * 1e3
        };
        if !(heat.burning() || steam > 0.05) || !t.translation.is_finite() {
            return None;
        }
        let turn = glam::Mat3::from_quat(t.quat());
        // Boîte de la partie en flammes dans le monde.
        let half = turn.x_axis.abs() * heat.extent[0]
            + turn.y_axis.abs() * heat.extent[1]
            + turn.z_axis.abs() * heat.extent[2];
        let center = t.translation + turn * Vec3::from(heat.seat);
        // À plat, les flammes partent du dessus ; sinon, du bas de la partie en feu.
        let up = if half.y < 0.5 * half.x.min(half.z) {
            half.y + 0.02
        } else {
            -0.7 * half.y
        };
        Some(Self {
            key,
            position: center + Vec3::Y * up,
            radius: (4.0 * half.x * half.z / std::f32::consts::PI).sqrt(),
            power: heat.power * 1e-3,
            soot: heat.soot * 1e3,
            steam,
            plants: false,
        })
    }

    fn of_front(key: u64, fire: &VegetationFire) -> Self {
        Self {
            key,
            position: Vec3::from(fire.at) + Vec3::Y * 0.1,
            radius: fire.radius,
            power: fire.power,
            // 15 g de suie par kg d'herbe ou d'aiguilles brûlées (18 600 kJ/kg).
            soot: fire.power / 18_600.0 * 15.0,
            steam: 0.0,
            plants: true,
        }
    }

    /// Foyers affichés de l'incendie qui parcourt la plantation numéro `key` : quelques-uns au
    /// plus, car un long front est découpé en tronçons de plus en plus grands, toujours aux
    /// mêmes places du monde.
    #[must_use]
    pub fn of_plants(key: u64, fires: &[VegetationFire]) -> Vec<Self> {
        let mut side = 12.0f32;
        loop {
            let mut parts: BTreeMap<(i32, i32), Self> = BTreeMap::new();
            for f in fires {
                let place = |v: f32| (v / side).floor() as i32;
                let one = Self::of_front(key, f);
                parts
                    .entry((place(f.at[0]), place(f.at[2])))
                    .and_modify(|h| h.merge(&one))
                    .or_insert(one);
            }
            if parts.len() <= FRONT || side > 10_000.0 {
                return parts
                    .into_iter()
                    .map(|((i, k), h)| Self {
                        // Le bit de poids fort sépare ces clés de celles des objets.
                        key: (key.rotate_left(40) ^ u64::from(side.to_bits()))
                            .wrapping_mul(0x9e37_79b9_7f4a_7c15)
                            .wrapping_add(u64::from(i as u32) << 32 | u64::from(k as u32))
                            | 1 << 63,
                        ..h
                    })
                    .collect();
            }
            side *= 2.0;
        }
    }

    fn joins(&self, other: &Self) -> bool {
        !(self.plants && other.plants)
            && (self.power > 0.0) == (other.power > 0.0)
            && self.position.distance(other.position) < self.radius + other.radius + 0.4
    }

    /// Deux foyers voisins font un seul feu.
    fn merge(&mut self, other: &Self) {
        let share = |h: &Self| h.power + h.steam;
        let part = share(other) / (share(self) + share(other)).max(1e-6);
        let apart = self.position.distance(other.position);
        self.position = self.position.lerp(other.position, part);
        self.radius = self.radius.hypot(other.radius).max(apart / 2.0);
        self.power += other.power;
        self.soot += other.soot;
        self.steam += other.steam;
    }

    fn effect(&self) -> SmokeFire {
        let mut fire = SmokeFire {
            power: self.power,
            smoke: self.steam,
            // Une vapeur est blanche ; la suie d'un feu, elle, est calculée.
            smoke_color: [0.92; 3],
            smoke_temperature: 100.0,
            prewarm: Some(0.0),
            ..SmokeFire::default()
        };
        if self.power > 0.0 {
            fire.soot = (self.soot * FUEL_KJ_PER_GRAM / self.power).clamp(0.0, 0.4);
            fire.smoke_color = SmokeFire::default().smoke_color;
        }
        fire.radius = Some(self.radius.max(0.6 * fire.effective_radius()));
        fire
    }
}

/// Feux des objets chauds, gardés d'une image à l'autre. Changer le rayon ou la zone relance le
/// gaz, alors qu'un feu réel change de puissance sans cesse : on garde les volumes d'avant, avec
/// l'instant où le feu s'est éteint.
#[derive(Debug, Default)]
pub struct HeatFires {
    shown: HashMap<u64, (VolumeSystem, Option<f32>)>,
}

impl HeatFires {
    /// Flammes, fumée et vapeur des foyers `hearths` à l'instant `time`. Les foyers voisins sont
    /// réunis : le rendu ne simule que quelques volumes à la fois. `wind_at` : vent moyen (m/s)
    /// d'un lieu.
    pub fn volumes(
        &mut self,
        mut hearths: Vec<Hearth>,
        time: f32,
        wind_at: impl Fn(Vec3) -> Vec3,
    ) -> Vec<VolumeSystem> {
        hearths.sort_by(|a, b| b.power.total_cmp(&a.power).then(a.key.cmp(&b.key)));
        let shown = &mut self.shown;
        let mut fires: Vec<Hearth> = Vec::new();
        for h in hearths {
            match fires.iter_mut().find(|f| f.joins(&h)) {
                Some(fire) => {
                    fire.merge(&h);
                    // Un feu déjà affiché garde sa fumée quand un voisin prend plus fort que lui.
                    if !shown.contains_key(&fire.key) && shown.contains_key(&h.key) {
                        fire.key = h.key;
                    }
                }
                None => fires.push(h),
            }
        }
        // Un feu éteint garde sa fumée le temps qu'elle se dissipe.
        shown.retain(|key, (system, stop)| {
            if fires.iter().any(|f| f.key == *key) {
                return true;
            }
            let stop = *stop.get_or_insert(time);
            system.params.duration = stop.max(0.05);
            (stop..stop + LAST_SMOKE).contains(&time)
        });
        for f in &fires {
            let mut fire = f.effect();
            let (radius, size) = (fire.effective_radius(), fire.effective_size());
            let fits = |kept: f32, need: f32| need <= kept && need > 0.15 * kept;
            let kept = shown
                .get(&f.key)
                .map(|(v, _)| (v.params.radius, v.params.size.to_array()))
                .filter(|(r, s)| fits(*r, radius) && fits(s[1], size[1]) && fits(s[0], size[0]));
            // De la marge pour grandir.
            let (radius, size) = kept.unwrap_or((radius * 1.2, size.map(|s| s * 1.3)));
            // Le vent du lieu : une flamme à l'abri d'un mur monte droit.
            let wind = wind_at(f.position + Vec3::Y * FIRE_WIND_HEIGHT);
            (fire.radius, fire.size) = (Some(radius), Some(size));
            if let Some(system) = volume_system((f.key, f.position), &fire, (0.0, None), wind) {
                shown.insert(f.key, (system, None));
            }
        }
        let mut volumes: Vec<VolumeSystem> = shown.values().map(|(v, _)| *v).collect();
        volumes.sort_by_key(|v| v.key);
        volumes
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_long_front_is_shown_as_a_few_fires_with_all_its_power() {
        let fires: Vec<VegetationFire> = (0..40u32)
            .map(|i| VegetationFire {
                block: i,
                at: [i as f32 * 12.0, 0.0, 3.0],
                radius: 5.0,
                power: 1000.0,
            })
            .collect();
        let shown = Hearth::of_plants(7, &fires);
        assert!((2..=FRONT).contains(&shown.len()), "{}", shown.len());
        let power: f32 = shown.iter().map(|h| h.power).sum();
        assert!((power - 40_000.0).abs() < 1.0);
        let volumes = HeatFires::default().volumes(shown.clone(), 1.0, |_| Vec3::ZERO);
        assert_eq!(volumes.len(), shown.len());
    }

    #[test]
    fn a_fire_put_out_keeps_its_smoke_a_while() {
        let fire = SmokeFire::fire(100.0);
        let at = (1, Vec3::ZERO);
        let on = volume_system(at, &fire, (0.0, None), Vec3::X).unwrap();
        assert_eq!((on.params.duration, on.params.wind), (0.0, Vec3::X));
        // Allumé à 10 s, éteint 6 s plus tard : la source s'arrête à cet âge.
        let off = volume_system(at, &fire, (10.0, Some(6.0)), Vec3::ZERO).unwrap();
        assert_eq!((off.params.duration, off.params.prewarm), (6.0, 0.0));
        assert!(volume_system(at, &fire, (0.0, Some(0.0)), Vec3::ZERO).is_none());
        assert!(volume_system(at, &SmokeFire::default(), (0.0, None), Vec3::ZERO).is_none());
    }
}
