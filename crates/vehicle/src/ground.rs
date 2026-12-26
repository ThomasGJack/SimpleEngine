//! Sol vu par les véhicules : hauteur, normale, eau.
//!
//! Le trait [`Ground`] est volontairement minimal pour être branché plus tard sur le terrain
//! de la phase 26 (`se_terrain` : heightmap, rivières) et sur le streaming de monde de la
//! phase 27, sans que ce crate en dépende. [`SimpleGround`] (plat ou collines, avec des
//! lacs rectangulaires) sert aux tests, aux bots et au serveur tant que le terrain n'existe pas.
//!
//! **Déterminisme** : serveur et clients doivent utiliser le même sol, et une implémentation
//! doit être une fonction pure de (x, z) — c'est elle que la prédiction rejoue.

use std::sync::Arc;

use glam::{DVec3, Vec2, Vec3};
use se_ecs::resource::Resource;
use serde::{Deserialize, Serialize};

use crate::damage::CrashLog;
use crate::hull::Placed;
use crate::land::dig::Earth;
use crate::land::rail::Rail;
use crate::surface::Surface;

/// Mur dans lequel un véhicule s'est enfoncé, vu de dessus (x, z).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wall {
    /// Chemin le plus court pour en sortir (m).
    pub push: Vec2,
    /// Milieu de la surface touchée.
    pub at: Vec2,
}

/// Écart entre deux points essayés le long d'une caisse (m).
const PROBE_GAP: f32 = 0.2;

/// Sol interrogé par la physique des véhicules (coordonnées monde, Y vers le haut).
pub trait Ground: Send + Sync {
    /// Point du monde d'où ce sol mesure ses coordonnées (phase 113) : loin du centre, la
    /// physique calcule sur de petits nombres. Le centre du monde par défaut.
    fn origin(&self) -> DVec3 {
        DVec3::ZERO
    }

    /// Hauteur du sol (fond de l'eau compris) en (x, z).
    fn height(&self, x: f32, z: f32) -> f32;

    /// Normale unitaire du sol en (x, z). Par défaut : différences finies sur 0,5 m.
    fn normal(&self, x: f32, z: f32) -> Vec3 {
        let e = 0.5;
        let dx = self.height(x + e, z) - self.height(x - e, z);
        let dz = self.height(x, z + e) - self.height(x, z - e);
        Vec3::new(-dx, 2.0 * e, -dz).normalize_or(Vec3::Y)
    }

    /// Niveau de la surface de l'eau en (x, z), `None` s'il n'y a pas d'eau. L'eau est
    /// profonde de `niveau - height(x, z)` (rien si négatif).
    fn water_level(&self, x: f32, z: f32) -> Option<f32>;

    /// Le même niveau sous plusieurs points (x, z) proches de `centre`, comme ceux d'une coque.
    fn water_levels(&self, centre: Vec2, points: &[Vec2], out: &mut [Option<f32>]) {
        let _ = centre;
        for (p, out) in points.iter().zip(out) {
            *out = self.water_level(p.x, p.y);
        }
    }

    /// Murs (phase 65) : centre corrigé d'un disque de `radius` m posé en `center` (x, z),
    /// repoussé hors des obstacles verticaux. Par défaut : aucun obstacle. Comme la hauteur,
    /// une fonction pure, rejouée par la prédiction du conducteur.
    fn push_out(&self, center: Vec2, radius: f32) -> Vec2 {
        let _ = radius;
        center
    }

    /// Hauteur du sol sous un véhicule à l'altitude `level` (phase 114) : un pont ou un
    /// plancher au-dessus de lui ne compte pas. Par défaut : [`Ground::height`].
    fn height_from(&self, x: f32, z: f32, level: f32) -> f32 {
        let _ = level;
        self.height(x, z)
    }

    /// Comme [`Ground::push_out`], pour un véhicule à l'altitude `level`.
    fn push_out_from(&self, center: Vec2, radius: f32, level: f32) -> Vec2 {
        let _ = level;
        self.push_out(center, radius)
    }

    /// Vent moyen en `p` (m/s, phase 158). Par défaut : air immobile.
    fn wind(&self, p: Vec3) -> Vec3 {
        let _ = p;
        Vec3::ZERO
    }

    /// Courant de l'eau en `p` (m/s, phase 168). Par défaut : eau immobile.
    fn current(&self, p: Vec3) -> Vec3 {
        let _ = p;
        Vec3::ZERO
    }

    /// Revêtement en (x, z). Par défaut : asphalte.
    fn surface(&self, x: f32, z: f32) -> Surface {
        let _ = (x, z);
        Surface::Asphalt
    }

    /// Comme [`Ground::surface`], pour un véhicule à l'altitude `level`.
    fn surface_from(&self, x: f32, z: f32, level: f32) -> Surface {
        let _ = level;
        self.surface(x, z)
    }

    /// Film et flaque laissés par la pluie sous un point posé au sol (phase 194). Par défaut :
    /// inconnus, l'eau de la route vient alors de la météo.
    fn puddle(&self, at: Vec3) -> Option<se_sky::Puddle> {
        let _ = at;
        None
    }

    /// Sol qu'un engin peut creuser au point `at`, posé sur le sol, et sa hauteur du moment.
    /// Par défaut : aucun.
    fn earth(&self, at: Vec3) -> Option<(&'static Earth, f32)> {
        let _ = at;
        None
    }

    /// Sable, neige ou boue où une roue s'enfonce au point `at`, posé sur le sol (phase 176).
    /// Par défaut : aucun.
    fn soft(&self, at: Vec3) -> Option<se_grains::Footing> {
        let _ = at;
        None
    }

    /// Voies ferrées de la scène (phase 167). Par défaut : aucune.
    fn rails(&self) -> &[Arc<Rail>] {
        &[]
    }

    /// Écart de température de l'air (K) avec l'atmosphère standard, en `at` (phase 169).
    fn warmth(&self, at: Vec3) -> f32 {
        let _ = at;
        0.0
    }

    /// Humidité (0 à 1) qui givre une aile quand il gèle, en `at`. Par défaut : air sec.
    fn icing(&self, at: Vec3) -> f32 {
        let _ = at;
        0.0
    }

    /// Premier mur sur le trajet d'une boule de `radius` m, de `from` à `from + delta` :
    /// part du trajet parcourue et normale du mur. Par défaut : rien.
    fn sweep(&self, from: Vec3, delta: Vec3, radius: f32) -> Option<(f32, Vec3)> {
        let _ = (from, delta, radius);
        None
    }

    /// Mur dans lequel la caisse `body` est enfoncée. Par défaut : tout son contour est
    /// essayé avec [`Ground::push_out_from`].
    fn touch(&self, body: &Placed<'_>) -> Option<Wall> {
        let level = body.position.y;
        let push = |p: Vec2, radius: f32| self.push_out_from(p, radius, level) - p;
        if push(body.flat(), body.hull.reach()) == Vec2::ZERO {
            return None;
        }
        let outline = body.outline();
        let mut found: Vec<Wall> = Vec::new();
        for (i, a) in outline.iter().enumerate() {
            let b = outline[(i + 1) % outline.len()];
            let steps = (a.distance(b) / PROBE_GAP).ceil();
            for k in 0..steps as u32 {
                let at = a.lerp(b, k as f32 / steps);
                let push = push(at, 0.01);
                if push != Vec2::ZERO {
                    found.push(Wall { push, at });
                }
            }
        }
        Wall::merge(&found)
    }

    /// Premier mur sur le trajet `delta` de la caisse `body` : part du trajet parcourue, et le
    /// mur. Par défaut : le trajet est essayé par petits pas.
    fn sweep_body(&self, body: &Placed<'_>, delta: Vec3) -> Option<(f32, Wall)> {
        let length = Vec2::new(delta.x, delta.z).length();
        // Un disque qui couvre tout le trajet : loin des murs, un seul essai.
        let middle = body.moved(delta * 0.5).flat();
        let around = body.hull.reach() + length * 0.5;
        if self.push_out_from(middle, around, body.position.y) == middle {
            return None;
        }
        let steps = (length / PROBE_GAP).ceil().clamp(1.0, 200.0);
        (1..=steps as u32).find_map(|k| {
            let t = k as f32 / steps;
            self.touch(&body.moved(delta * t)).map(|wall| (t, wall))
        })
    }

    /// Où noter les chocs contre les murs, pour plier la tôle. Par défaut : nulle part (le
    /// conducteur qui prédit n'en décide pas).
    fn crash_log(&self) -> Option<&CrashLog> {
        None
    }
}

impl Wall {
    /// Le mur le plus enfoncé de `found`, au milieu des points qui le touchent.
    #[must_use]
    pub fn merge(found: &[Self]) -> Option<Self> {
        let deepest = found.iter().copied().reduce(|a, b| {
            if b.push.length_squared() > a.push.length_squared() {
                b
            } else {
                a
            }
        })?;
        let way = deepest.push.normalize_or_zero();
        // Moins de 20° d'écart : le même mur.
        let wall = || {
            found
                .iter()
                .filter(|w| w.push.dot(way) >= 0.94 * w.push.length())
        };
        let along = |w: &Self| w.at.dot(way.perp());
        let (left, right) = wall()
            .map(along)
            .fold((f32::MAX, f32::MIN), |(l, r), s| (l.min(s), r.max(s)));
        // Milieu entre les deux bouts du contact, plus près du plus enfoncé.
        let end = |s: f32| {
            wall()
                .filter(|w| (along(w) - s).abs() < 0.05)
                .map(|w| (w.push.length(), w.at))
                .reduce(|a, b| if b.0 > a.0 { b } else { a })
        };
        let ((da, a), (db, b)) = (end(left)?, end(right)?);
        Some(Self {
            push: deepest.push,
            at: (a * da + b * db) / (da + db),
        })
    }
}

/// Un sol lu depuis l'altitude d'un véhicule.
pub(crate) struct AtLevel<'a> {
    pub ground: &'a dyn Ground,
    pub level: f32,
}

impl Ground for AtLevel<'_> {
    fn height(&self, x: f32, z: f32) -> f32 {
        self.ground.height_from(x, z, self.level)
    }

    fn water_level(&self, x: f32, z: f32) -> Option<f32> {
        self.ground.water_level(x, z)
    }

    fn wind(&self, p: Vec3) -> Vec3 {
        self.ground.wind(p)
    }

    fn current(&self, p: Vec3) -> Vec3 {
        self.ground.current(p)
    }

    fn push_out(&self, center: Vec2, radius: f32) -> Vec2 {
        self.ground.push_out_from(center, radius, self.level)
    }

    fn surface(&self, x: f32, z: f32) -> Surface {
        self.ground.surface_from(x, z, self.level)
    }

    fn rails(&self) -> &[Arc<Rail>] {
        self.ground.rails()
    }

    fn puddle(&self, at: Vec3) -> Option<se_sky::Puddle> {
        self.ground.puddle(at)
    }

    fn earth(&self, at: Vec3) -> Option<(&'static Earth, f32)> {
        self.ground.earth(at)
    }

    fn soft(&self, at: Vec3) -> Option<se_grains::Footing> {
        self.ground.soft(at)
    }

    fn sweep(&self, from: Vec3, delta: Vec3, radius: f32) -> Option<(f32, Vec3)> {
        self.ground.sweep(from, delta, radius)
    }

    fn touch(&self, body: &Placed<'_>) -> Option<Wall> {
        self.ground.touch(body)
    }

    fn sweep_body(&self, body: &Placed<'_>, delta: Vec3) -> Option<(f32, Wall)> {
        self.ground.sweep_body(body, delta)
    }

    fn warmth(&self, at: Vec3) -> f32 {
        self.ground.warmth(at)
    }

    fn crash_log(&self) -> Option<&CrashLog> {
        self.ground.crash_log()
    }

    fn icing(&self, at: Vec3) -> f32 {
        self.ground.icing(at)
    }
}

/// Lac rectangulaire (aligné sur les axes) : fond plat à `level - depth`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Lake {
    /// Coin minimal (x, z).
    pub min: Vec2,
    /// Coin maximal (x, z).
    pub max: Vec2,
    /// Niveau de l'eau (m).
    pub level: f32,
    /// Profondeur (m).
    pub depth: f32,
}

impl Lake {
    fn contains(&self, x: f32, z: f32) -> bool {
        x >= self.min.x && x <= self.max.x && z >= self.min.y && z <= self.max.y
    }
}

/// Sol de test : plan à `base`, collines sinusoïdales optionnelles, lacs.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct SimpleGround {
    /// Hauteur du plan (m).
    pub base: f32,
    /// Amplitude des collines (m) ; 0 = plat.
    #[serde(default)]
    pub hill_height: f32,
    /// Longueur d'onde des collines (m).
    #[serde(default = "default_wavelength")]
    pub hill_wavelength: f32,
    /// Lacs (prioritaires sur les collines).
    #[serde(default)]
    pub lakes: Vec<Lake>,
    /// Revêtement.
    #[serde(default)]
    pub surface: Surface,
}

fn default_wavelength() -> f32 {
    80.0
}

impl SimpleGround {
    /// Sol plat à la hauteur 0, sans eau.
    #[must_use]
    pub fn flat() -> Self {
        Self {
            hill_wavelength: default_wavelength(),
            ..Self::default()
        }
    }

    /// Ajoute un lac.
    #[must_use]
    pub fn with_lake(mut self, lake: Lake) -> Self {
        self.lakes.push(lake);
        self
    }

    /// Change le revêtement.
    #[must_use]
    pub fn with_surface(mut self, surface: Surface) -> Self {
        self.surface = surface;
        self
    }

    /// Ajoute des collines.
    #[must_use]
    pub fn with_hills(mut self, height: f32, wavelength: f32) -> Self {
        self.hill_height = height;
        self.hill_wavelength = wavelength.max(1.0);
        self
    }

    fn lake_at(&self, x: f32, z: f32) -> Option<&Lake> {
        self.lakes.iter().find(|l| l.contains(x, z))
    }

    fn hills(&self, x: f32, z: f32) -> f32 {
        if self.hill_height == 0.0 {
            return 0.0;
        }
        let k = std::f32::consts::TAU / self.hill_wavelength;
        self.hill_height * (x * k).sin() * (z * k).cos()
    }
}

impl Ground for SimpleGround {
    fn height(&self, x: f32, z: f32) -> f32 {
        match self.lake_at(x, z) {
            Some(lake) => lake.level - lake.depth,
            None => self.base + self.hills(x, z),
        }
    }

    fn water_level(&self, x: f32, z: f32) -> Option<f32> {
        self.lake_at(x, z).map(|l| l.level)
    }

    fn surface(&self, _x: f32, _z: f32) -> Surface {
        self.surface
    }
}

/// Sol partagé du monde (ressource ECS) : le même côté serveur et côté client.
#[derive(Resource, Clone)]
pub struct GroundResource {
    /// Le sol.
    pub ground: Arc<dyn Ground>,
    /// Entité qui l'a apporté (course, ville) : le sol disparaît avec elle.
    pub owner: Option<se_ecs::entity::Entity>,
}

impl GroundResource {
    /// Enveloppe un sol.
    #[must_use]
    pub fn new(ground: impl Ground + 'static) -> Self {
        Self {
            ground: Arc::new(ground),
            owner: None,
        }
    }

    /// Le même sol, qui disparaît avec `owner`.
    #[must_use]
    pub fn owned_by(self, owner: se_ecs::entity::Entity) -> Self {
        Self {
            owner: Some(owner),
            ..self
        }
    }

    /// Sol de repli de `world`. Plat par défaut, et quand l'entité qui l'avait apporté n'est
    /// plus là : une scène vidée ne garde pas le relief de la course d'avant.
    #[must_use]
    pub fn of(world: &se_ecs::world::World) -> Self {
        world
            .get_resource::<Self>()
            .filter(|g| g.owner.is_none_or(|e| world.get_entity(e).is_ok()))
            .cloned()
            .unwrap_or_default()
    }
}

impl Default for GroundResource {
    fn default() -> Self {
        Self::new(SimpleGround::flat())
    }
}

impl std::fmt::Debug for GroundResource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("GroundResource(..)")
    }
}

/// Profondeur d'eau en (x, z) (0 si pas d'eau).
#[must_use]
pub fn water_depth(ground: &dyn Ground, x: f32, z: f32) -> f32 {
    ground
        .water_level(x, z)
        .map_or(0.0, |level| (level - ground.height(x, z)).max(0.0))
}

/// Lit une carte en `f32` à un endroit que `f32` ne sait plus écrire : interpole entre les
/// nombres voisins, sinon le sol bougerait par marches loin du centre du monde.
pub(crate) fn read_between(x: f64, z: f64, map: impl Fn(f32, f32) -> f32) -> f32 {
    let around = |v: f64| {
        let near = v as f32;
        let gap = v - f64::from(near);
        if gap == 0.0 {
            return (near, near, 0.0);
        }
        let next = if gap > 0.0 {
            near.next_up()
        } else {
            near.next_down()
        };
        (
            near,
            next,
            (gap / (f64::from(next) - f64::from(near))) as f32,
        )
    };
    let ((x0, x1, u), (z0, z1, w)) = (around(x), around(z));
    let row = |z: f32| {
        let a = map(x0, z);
        if u == 0.0 {
            a
        } else {
            a + (map(x1, z) - a) * u
        }
    };
    let a = row(z0);
    if w == 0.0 { a } else { a + (row(z1) - a) * w }
}

/// Le terrain de la phase 26 sert directement de sol aux véhicules (bateaux compris).
impl Ground for se_terrain::Terrain {
    fn height(&self, x: f32, z: f32) -> f32 {
        self.height_at(x, z)
    }

    fn normal(&self, x: f32, z: f32) -> Vec3 {
        self.normal_at(x, z)
    }

    fn water_level(&self, x: f32, z: f32) -> Option<f32> {
        self.water_surface_at(x, z)
    }

    fn surface(&self, x: f32, z: f32) -> Surface {
        Surface::of_material(self.layers.dominant_at(&self.heights, x, z)).unwrap_or_default()
    }
}

/// Le relief volumique de la phase 83 : le véhicule met `reference_y` à son altitude et
/// roule sur le sol du passage sous les arches, surplombs et dans les tunnels.
impl Ground for se_terrain::ReliefView {
    fn height(&self, x: f32, z: f32) -> f32 {
        se_terrain::ReliefView::height(self, x, z)
    }

    fn normal(&self, x: f32, z: f32) -> Vec3 {
        se_terrain::ReliefView::normal(self, x, z)
    }

    fn water_level(&self, _x: f32, _z: f32) -> Option<f32> {
        self.relief.water_level
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relief_view_drives_under_an_arch() {
        let mut r = se_terrain::Relief::flat(
            "r",
            Vec3::new(-32.0, -8.0, -32.0),
            Vec3::new(32.0, 24.0, 32.0),
            1.0,
            16,
            0.0,
        )
        .expect("relief");
        r.sculpt(se_terrain::SculptOp {
            mode: se_terrain::SculptMode::Add,
            shape: se_terrain::Shape::Arch {
                center: [0.0, 0.0, 0.0],
                span: 8.0,
                height: 5.0,
                thickness: 2.0,
                width: 4.0,
                yaw_degrees: 0.0,
            },
            smooth: 0.0,
        })
        .expect("arche");
        let ground = GroundResource::new(se_terrain::ReliefView::new(std::sync::Arc::new(r), 0.0));
        assert!(
            ground.ground.height(0.0, 0.0).abs() < 0.1,
            "route sous l'arche"
        );
        assert_eq!(water_depth(ground.ground.as_ref(), 0.0, 0.0), 0.0);
    }

    #[test]
    fn lake_and_hills() {
        let g = SimpleGround::flat().with_hills(2.0, 40.0).with_lake(Lake {
            min: Vec2::new(100.0, 100.0),
            max: Vec2::new(200.0, 200.0),
            level: 0.0,
            depth: 3.0,
        });
        assert_eq!(g.height(150.0, 150.0), -3.0);
        assert_eq!(g.water_level(150.0, 150.0), Some(0.0));
        assert!((water_depth(&g, 150.0, 150.0) - 3.0).abs() < 1e-6);
        assert_eq!(g.water_level(0.0, 0.0), None);
        assert!(g.height(10.0, 0.0).abs() > 1.0, "colline");
        let n = SimpleGround::flat().normal(3.0, 4.0);
        assert!((n - Vec3::Y).length() < 1e-6);
        let tilted = g.normal(0.0, 0.0);
        assert!(tilted.x < -0.1, "pente montante vers +X : {tilted}");
    }

    #[test]
    fn terrain_is_vehicle_ground() {
        let mut t = se_terrain::Terrain::flat("t", Vec2::splat(64.0), 1.0, 3.0).expect("terrain");
        assert!((Ground::height(&t, 1.0, 2.0) - 3.0).abs() < 1e-4);
        assert_eq!(t.water_level(0.0, 0.0), None);
        t.water_level = 4.5;
        assert_eq!(Ground::water_level(&t, 0.0, 0.0), Some(4.5));
    }
}
