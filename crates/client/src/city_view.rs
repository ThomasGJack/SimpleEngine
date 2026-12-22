//! Ville vivante côté joueur (phase 65) : décor calculé sur place, caméra et aide à l'écran.

use std::f32::consts::FRAC_PI_4;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Context, Result};
use bevy_ecs::entity::Entity;
use glam::{DVec3, Vec2, Vec3};
use se_core::Engine;
use se_ecs::{Camera3d, RenderQuality, RenderSettings, Transform3d, UiLabel};
use se_living_city::{BUY_MESSAGE_KIND, CITY_MESSAGE_KIND, Decor, LivingCity, ShopSpot};
use se_net::{MoveInput, NetClient};

use crate::world_map::MapFocus;

/// Écrans de la ville, livrés avec le moteur : minimap, et carte ouverte avec `M`.
pub const SCREENS: [&str; 2] = [
    include_str!("../screens/ville.seui"),
    include_str!("../screens/ville_carte.seui"),
];
/// Affichage permanent et carte.
pub const HUD_SCREEN: &str = "ville";
/// Voir [`SCREENS`].
pub const MAP_SCREEN: &str = "ville_carte";

/// Durée d'affichage de l'aide au début (s) ; `H` la remontre.
const HELP_SECONDS: f32 = 25.0;
/// Plan lointain : la forêt se voit au-delà des immeubles.
const FAR: f32 = 3500.0;

const HELP: &str = "ZQSD : marcher      A / E : tourner la caméra\n\
                    F : monter dans une voiture ou en descendre\n\
                    Espace : frein à main      1, 2, 3 : acheter devant un commerce\n\
                    Entrée : discuter      M : carte      H : afficher ou masquer l'aide";

/// Ville affichée par une session réseau (inactive tant que le serveur n'en annonce pas).
pub struct CityView {
    assets: PathBuf,
    quality: Option<RenderQuality>,
    settings: Option<LivingCity>,
    decor: Option<Decor>,
    /// Orientation de la caméra à pied, en huitièmes de tour (sens direct vu du dessus).
    heading: i32,
    /// Lacet affiché (rad), qui rejoint l'orientation voulue.
    yaw: f32,
    driving: bool,
    help_left: f32,
}

/// Écart d'angle ramené entre −π et π.
fn wrap(angle: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    (angle + PI).rem_euclid(TAU) - PI
}

/// Tourne une entrée de marche de `eighths` huitièmes de tour (exact : huit directions).
#[must_use]
pub fn rotate_input(input: MoveInput, eighths: i32) -> MoveInput {
    const DIRECTIONS: [(i8, i8); 8] = [
        (1, 0),
        (1, 1),
        (0, 1),
        (-1, 1),
        (-1, 0),
        (-1, -1),
        (0, -1),
        (1, -1),
    ];
    let current = (input.x.signum(), input.y.signum());
    let Some(index) = DIRECTIONS.iter().position(|d| *d == current) else {
        return input;
    };
    let (x, y) = DIRECTIONS[(index as i32 + eighths).rem_euclid(8) as usize];
    MoveInput { x, y, ..input }
}

/// Ouvre ou ferme la carte de la ville, si les écrans de la ville sont là.
pub fn toggle_map(world: &mut bevy_ecs::world::World) {
    let Some(mut flow) = world.get_non_send_mut::<se_ui::UiFlow>() else {
        return;
    };
    if flow.current() == Some(MAP_SCREEN) {
        flow.back();
    } else if flow.current() == Some(HUD_SCREEN)
        && let Err(e) = flow.open(MAP_SCREEN)
    {
        eprintln!("carte : {e}");
    }
}

impl CityView {
    /// Vue inactive ; `assets` reçoit les modèles du kit de ville qui y manquent.
    #[must_use]
    pub fn new(assets: PathBuf, quality: Option<RenderQuality>) -> Self {
        Self {
            assets,
            quality,
            settings: None,
            decor: None,
            heading: 0,
            yaw: 0.0,
            driving: false,
            help_left: HELP_SECONDS,
        }
    }

    /// Décor affiché, si le serveur est une ville.
    #[must_use]
    pub fn decor(&self) -> Option<&Decor> {
        self.decor.as_ref()
    }

    /// Lit les réglages annoncés par le serveur et construit le décor (une seule fois : une
    /// reconnexion à la même ville le garde).
    ///
    /// # Errors
    /// Réglages illisibles, modèles impossibles à écrire.
    pub fn receive(&mut self, net: &mut NetClient, engine: &mut Engine) -> Result<()> {
        let Some(payload) = net.drain_extensions_of(CITY_MESSAGE_KIND).pop() else {
            return Ok(());
        };
        let settings: LivingCity =
            serde_json::from_value(payload).context("réglages de la ville illisibles")?;
        if self.settings.as_ref() == Some(&settings) {
            return Ok(());
        }
        if let Some(old) = self.decor.take() {
            old.remove(&mut engine.world);
        }
        se_living_city::decor::ensure_kit_models(&self.assets)?;
        let decor = Decor::build(&mut engine.world, &engine.registry, &settings)?;
        println!(
            "ville reçue : {} bâtiments, {} commerces, {} objets de décor",
            decor.plan.city.buildings.len(),
            decor.plan.shops.len(),
            decor.objects()
        );
        if let Some(quality) = self.quality {
            engine.world.spawn(RenderSettings {
                quality: Some(quality),
                ..RenderSettings::default()
            });
        }
        crate::world_map::set_ground(
            &mut engine.world,
            crate::world_map::city_ground(&decor.plan),
        );
        self.settings = Some(settings);
        self.decor = Some(decor);
        Ok(())
    }

    /// Entrée du joueur dans le repère de la caméra (à pied ; au volant, elle est déjà
    /// relative au véhicule).
    #[must_use]
    pub fn input(&self, input: MoveInput) -> MoveInput {
        if self.decor.is_none() || self.driving {
            input
        } else {
            rotate_input(input, self.heading)
        }
    }

    /// Tourne la caméra à pied d'un huitième de tour (`1` : vers la gauche).
    pub fn turn(&mut self, eighths: i32) {
        self.heading = (self.heading + eighths).rem_euclid(8);
    }

    /// Affiche ou masque l'aide.
    pub fn toggle_help(&mut self) {
        self.help_left = if self.help_left > 0.0 {
            0.0
        } else {
            f32::INFINITY
        };
    }

    /// Demande au serveur l'article `slot` (0 à 2) du commerce voisin.
    pub fn buy(&self, net: &mut NetClient, slot: usize) {
        if self.decor.is_some() {
            net.send_extension(BUY_MESSAGE_KIND, serde_json::json!({ "slot": slot }));
        }
    }

    /// Avance avions et caméra. `player` : position affichée ; `vehicle_yaw` : lacet (rad) du
    /// véhicule conduit ; `entity` et `facing` : entité du joueur et lacet (rad) de son corps, pour
    /// la minimap. Renvoie la caméra, `None` hors d'une ville.
    pub fn update(
        &mut self,
        engine: &mut Engine,
        dt: Duration,
        server_time: Option<f64>,
        player: DVec3,
        vehicle_yaw: Option<f32>,
        (entity, facing): (Option<Entity>, Option<f32>),
    ) -> Option<(Transform3d, Camera3d)> {
        let decor = self.decor.as_ref()?;
        let dt = dt.as_secs_f32();
        self.help_left = (self.help_left - dt).max(0.0);
        if let Some(time) = server_time {
            decor.update(&mut engine.world, time as f32);
        }
        if self.driving && vehicle_yaw.is_none() {
            // Descente : la caméra garde l'orientation du véhicule, au huitième près.
            self.heading = ((self.yaw / FRAC_PI_4).round() as i32).rem_euclid(8);
        }
        self.driving = vehicle_yaw.is_some();
        let wanted = vehicle_yaw.unwrap_or(self.heading as f32 * FRAC_PI_4);
        let speed = if self.driving { 5.0 } else { 9.0 };
        self.yaw += wrap(wanted - self.yaw) * (1.0 - (-speed * dt).exp());
        let (back, height, look) = if self.driving {
            (8.5, 3.4, 1.3)
        } else {
            (5.5, 2.9, 1.5)
        };
        let forward = Vec3::new(-self.yaw.sin(), 0.0, -self.yaw.cos());
        // Phase 144 : la minimap suit le joueur et regarde comme la caméra.
        let heading = crate::world_map::heading_of(Vec2::new(forward.x, -forward.z));
        crate::world_map::set_focus(
            &mut engine.world,
            Some(MapFocus {
                position: crate::world_map::on_map(player.as_vec3()),
                heading: facing.map_or(heading, |yaw| -yaw),
                view: heading,
                entity,
            }),
        );
        // Tout se mesure depuis le joueur : exact même loin du centre du monde.
        let target = Vec3::Y * look;
        let eye = Vec3::Y * height - forward * back;
        // Un mur entre la caméra et le joueur : elle s'avance.
        let at = player.as_vec3();
        let free = decor.ground.free_fraction(at + target, at + eye).max(0.12);
        let eye = target.lerp(eye, free);
        Some((
            Transform3d {
                rotation: se_ecs::look_rotation(target + forward * 2.0 - eye),
                ..Transform3d::at(player + eye.as_dvec3())
            },
            Camera3d {
                far: FAR,
                fov: 60.0,
                ..Camera3d::default()
            },
        ))
    }

    /// Commerce à portée d'un joueur à pied.
    #[must_use]
    pub fn shop(&self, player: Option<Vec3>) -> Option<&ShopSpot> {
        let at = player.filter(|_| !self.driving)?;
        self.decor.as_ref()?.shop_near(Vec2::new(at.x, at.z))
    }

    /// Textes à afficher : aide et commerce à portée (les réponses du serveur passent par les
    /// notifications, voir [`crate::admin_panel`]).
    #[must_use]
    pub fn labels(&self, player: Option<Vec3>) -> Vec<UiLabel> {
        if self.decor.is_none() {
            return Vec::new();
        }
        let mut out = Vec::new();
        if self.help_left > 0.0 {
            for (i, line) in HELP.lines().enumerate() {
                out.push(label(line, [24.0, 24.0 + 34.0 * i as f32], 17.0, "aide"));
            }
        }
        if let Some(shop) = self.shop(player) {
            let [a, b, c] = shop.items;
            out.push(label(
                &format!("{}      1 : {a}      2 : {b}      3 : {c}", shop.name),
                [24.0, 200.0],
                21.0,
                "commerce",
            ));
        }
        out
    }
}

fn label(text: &str, position: [f32; 2], size: f32, role: &str) -> UiLabel {
    UiLabel {
        position,
        size,
        role: role.to_owned(),
        ..UiLabel::new(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn input_follows_the_camera() {
        let up = MoveInput::new(0, 1);
        // Caméra tournée d'un quart de tour vers la gauche : « avancer » va vers −X.
        assert_eq!(rotate_input(up, 2), MoveInput::new(-1, 0));
        assert_eq!(rotate_input(up, -1), MoveInput::new(1, 1));
        assert_eq!(rotate_input(up, 8), up);
        assert_eq!(rotate_input(MoveInput::default(), 3), MoveInput::default());
        let run = MoveInput::new(1, 0).with_buttons(4);
        assert_eq!(rotate_input(run, 4), MoveInput::new(-1, 0).with_buttons(4));
    }

    #[test]
    fn angles_wrap() {
        assert!((wrap(6.0) - (6.0 - std::f32::consts::TAU)).abs() < 1e-5);
        assert!((wrap(-4.0) - (std::f32::consts::TAU - 4.0)).abs() < 1e-5);
    }
}
