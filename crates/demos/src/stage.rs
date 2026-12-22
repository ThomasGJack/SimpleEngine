//! Ce qu'une démo sait faire, et sa caméra.

use std::collections::BTreeSet;

use glam::{Vec2, Vec3};
use se_core::Engine;
use se_ecs::{Camera3d, Material3d, Model3d, Transform3d};
use se_physics::{Collider3d, ColliderShape3d, Physics3d, QueryFilter3d, RayHit3d, RayQuery3d};

/// Erreur lisible par le visiteur.
pub type Result<T> = std::result::Result<T, String>;

/// Fréquence de la simulation (Hz).
pub const TICKS: f64 = 30.0;

/// Rayon qui part de l'œil et passe par le doigt ou la souris.
#[derive(Debug, Clone, Copy)]
pub struct Ray {
    pub origin: Vec3,
    pub dir: Vec3,
}

impl Ray {
    /// Point du plan horizontal `y` visé par le rayon.
    #[must_use]
    pub fn on_floor(&self, y: f32) -> Option<Vec3> {
        let t = (y - self.origin.y) / self.dir.y;
        (t.is_finite() && t > 0.0).then(|| self.origin + self.dir * t)
    }

    /// Premier objet touché.
    #[must_use]
    pub fn hit(&self, engine: &Engine) -> Option<RayHit3d> {
        engine.world.get_resource::<Physics3d>()?.cast_ray(
            &RayQuery3d {
                origin: self.origin,
                dir: self.dir,
                max_distance: 200.0,
            },
            &QueryFilter3d::default(),
        )
    }
}

/// Caméra qui tourne autour d'un point : glisser pour tourner, pincer ou rouler pour approcher.
#[derive(Debug, Clone, Copy)]
pub struct Rig {
    pub target: Vec3,
    /// Angles (rad) et distance (m).
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    /// Distances permises (m).
    pub reach: [f32; 2],
    /// Champ vertical (degrés) sur un écran large.
    pub fov: f32,
    /// Largeur / hauteur de l'image.
    pub aspect: f32,
}

impl Rig {
    #[must_use]
    pub fn new(target: Vec3, yaw: f32, pitch: f32, distance: f32) -> Self {
        Self {
            target,
            yaw,
            pitch,
            distance,
            reach: [distance * 0.45, distance * 1.7],
            fov: 45.0,
            aspect: 16.0 / 9.0,
        }
    }

    /// Champ vertical, élargi sur un téléphone tenu debout pour garder la scène dans l'image.
    #[must_use]
    pub fn fov_y(&self) -> f32 {
        let half = (self.fov.to_radians() * 0.5).tan() * (1.35 / self.aspect).clamp(1.0, 1.75);
        half.atan() * 2.0
    }

    #[must_use]
    pub fn eye(&self) -> Vec3 {
        let (sin, cos) = self.pitch.sin_cos();
        self.target + Vec3::new(self.yaw.sin() * cos, sin, self.yaw.cos() * cos) * self.distance
    }

    /// `delta` : glissement, en hauteurs d'image.
    pub fn turn(&mut self, delta: Vec2) {
        self.yaw -= delta.x * 2.6;
        self.pitch = (self.pitch + delta.y * 1.8).clamp(0.06, 1.35);
    }

    pub fn zoom(&mut self, factor: f32) {
        self.distance = (self.distance * factor).clamp(self.reach[0], self.reach[1]);
    }

    /// Rayon du point `at` de l'image (−1 à 1, Y vers le haut).
    #[must_use]
    pub fn ray(&self, at: Vec2) -> Ray {
        let origin = self.eye();
        let forward = (self.target - origin).normalize_or(Vec3::NEG_Z);
        let right = forward.cross(Vec3::Y).normalize_or(Vec3::X);
        let up = right.cross(forward);
        let half = (self.fov_y() * 0.5).tan();
        let dir = forward + right * (at.x * half * self.aspect) + up * (at.y * half);
        Ray {
            origin,
            dir: dir.normalize_or(forward),
        }
    }

    /// Composants de l'entité caméra.
    #[must_use]
    pub fn camera(&self) -> (Transform3d, Camera3d) {
        let eye = self.eye();
        (
            Transform3d {
                translation: eye,
                ..Transform3d::default()
            },
            Camera3d {
                fov: self.fov_y().to_degrees(),
                near: 0.1,
                far: 600.0,
                target: Some(self.target),
            },
        )
    }
}

/// Une démo.
pub trait Stage {
    fn engine(&mut self) -> &mut Engine;

    /// Caméra 3D ; `None` pour un jeu 2D.
    fn rig(&mut self) -> Option<&mut Rig> {
        None
    }

    /// Largeur et hauteur du monde visibles en 2D (m).
    fn view_2d(&self) -> Vec2 {
        Vec2::ZERO
    }

    /// Le joueur touche l'image sans glisser.
    fn tap(&mut self, _ray: Ray) {}

    /// Doigt ou souris : point du monde 2D (m), à chaque mouvement.
    fn point(&mut self, _at: Vec2) {}

    /// Rayon tenu : la visée suit le doigt tant qu'il est posé ; `None` quand il se lève.
    fn hold(&mut self, _ray: Option<Ray>) {}

    /// `true` : glisser agit sur la scène au lieu de tourner la caméra.
    fn grabs(&self) -> bool {
        false
    }

    /// Touches enfoncées (`KeyboardEvent.code`).
    fn keys(&mut self, _keys: &BTreeSet<String>) {}

    /// Bouton ou réglage de la page.
    fn set(&mut self, _name: &str, _value: f32) {}

    /// Un tick de jeu.
    fn tick(&mut self);

    /// Durée d'un tick (s).
    fn step(&self) -> f32 {
        (1.0 / TICKS) as f32
    }

    /// Vitesse du temps (1 : réelle).
    fn pace(&self) -> f32 {
        1.0
    }

    /// Chiffres affichés : nom et valeur.
    fn figures(&mut self) -> Vec<(&'static str, String)>;

    /// Message au centre de l'image (fin de partie…).
    fn banner(&self) -> Option<String> {
        None
    }

    /// Personnages animés, dessinés par le rendu de foule.
    fn crowd(&mut self, _alpha: f32) -> Vec<Walker> {
        Vec::new()
    }
}

/// Personnage d'une foule.
#[derive(Debug, Clone, Copy)]
pub struct Walker {
    pub key: u64,
    pub place: Vec3,
    pub yaw: f32,
    pub height: f32,
    pub walking: bool,
    /// Temps dans le clip (s).
    pub time: f32,
    /// Peau, haut, bas, cheveux (sRGB).
    pub colors: [[f32; 3]; 4],
}

/// Noms des démos, dans l'ordre du site.
pub const NAMES: [&str; 5] = ["demolition", "incendie", "tempete", "foule", "briques"];

/// Ouvre une démo.
///
/// # Errors
/// Nom inconnu, ou scène refusée par le moteur.
pub fn open(name: &str) -> Result<Box<dyn Stage>> {
    Ok(match name {
        "demolition" => Box::new(crate::demolition::Demolition::new()?),
        "incendie" => Box::new(crate::fire::Blaze::new()?),
        "tempete" => Box::new(crate::wind::Storm::new()?),
        "foule" => Box::new(crate::crowd::Crowd::new()?),
        "briques" => Box::new(crate::bricks::Bricks::new()?),
        other => {
            return Err(format!(
                "démo « {other} » inconnue ; démos : {}",
                NAMES.join(", ")
            ));
        }
    })
}

/// Exécute une commande du moteur (les mêmes que l'éditeur et le MCP).
pub(crate) fn run(engine: &mut Engine, command: se_command::Command) -> Result<()> {
    command
        .apply(&mut engine.world, &engine.registry)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

pub(crate) fn cuboid(size: Vec3) -> Collider3d {
    Collider3d::new(ColliderShape3d::Box {
        half_extents: size * 0.5,
    })
}

pub(crate) fn at(center: Vec3) -> Transform3d {
    Transform3d {
        translation: center,
        ..Transform3d::default()
    }
}

pub(crate) fn turned(center: Vec3, yaw: f32, scale: Vec3) -> Transform3d {
    Transform3d {
        translation: center,
        rotation: Vec3::Y * yaw.to_degrees(),
        scale,
        ..Transform3d::default()
    }
}

/// Modèle intégré au moteur, dont la couleur vient de sa matière.
pub(crate) fn model(name: &str) -> Model3d {
    Model3d::new(name)
}

pub(crate) fn paint(color: [f32; 3], roughness: f32) -> Material3d {
    Material3d {
        base_color: [color[0], color[1], color[2], 1.0],
        roughness,
        ..Material3d::default()
    }
}

/// Bloc fixe et solide. Un damier s'y compte en cases par côté, en nombre impair : pair, la face du
/// dessus tombe sur le bord d'une case et scintille.
pub(crate) fn block(engine: &mut Engine, center: Vec3, size: Vec3, material: Material3d) {
    engine.world.spawn((
        Transform3d {
            scale: size,
            ..at(center)
        },
        model("@cube"),
        cuboid(Vec3::ONE),
        material,
    ));
}

/// Hasard reproductible : une valeur de 0 à 1 par numéro.
pub(crate) fn chance(n: u32) -> f32 {
    let mut x = n.wrapping_mul(0x9E37_79B9) ^ 0x5bd1_e995;
    x ^= x >> 15;
    x = x.wrapping_mul(0x85eb_ca6b);
    x ^= x >> 13;
    (x % 10_000) as f32 / 10_000.0
}

/// Rotation (rad) autour de la verticale qui regarde vers `dir`.
pub(crate) fn heading(dir: Vec2) -> f32 {
    dir.x.atan2(dir.y)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ray_through_the_middle_hits_the_target() {
        let rig = Rig::new(Vec3::new(1.0, 0.0, 2.0), 0.4, 0.5, 12.0);
        let hit = rig.ray(Vec2::ZERO).on_floor(0.0).unwrap_or_default();
        assert!(hit.distance(rig.target) < 1e-3, "{hit}");
    }

    #[test]
    fn an_unknown_demo_lists_the_others() {
        let error = open("rien").err().unwrap_or_default();
        assert!(error.contains("demolition"), "{error}");
    }
}
