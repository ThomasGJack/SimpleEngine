//! Génération de niveau 2D vu de dessus (1 unité = 1 m, Y vers le haut) : sol, routes,
//! un bâtiment par lieu, place centrale (point d'apparition), décor selon le cadre.

use se_core::{SCENE_VERSION, SceneEntity, SceneFile};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::spec::Setting;

/// Un lieu du niveau.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Zone {
    /// Nom (`commissariat`, `port`…).
    pub name: String,
    /// Centre du bâtiment.
    pub center: [f32; 2],
    /// Taille du bâtiment (m).
    pub size: [f32; 2],
    /// Devant la porte, côté route : là où se tient le PNJ.
    pub door: [f32; 2],
}

/// Niveau généré.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Level {
    /// Scène (`.sescene`).
    pub scene: SceneFile,
    /// Lieux.
    pub zones: Vec<Zone>,
    /// Point d'apparition des joueurs.
    pub spawn: [f32; 2],
    /// Demi-taille du terrain (m).
    pub half_extent: [f32; 2],
}

impl Level {
    /// Lieu `name`.
    #[must_use]
    pub fn zone(&self, name: &str) -> Option<&Zone> {
        self.zones.iter().find(|z| z.name == name)
    }
}

/// Couleur (sRGB) d'un bâtiment selon le lieu.
fn zone_color(name: &str) -> [f32; 4] {
    match name {
        "commissariat" | "caserne" => [0.35, 0.45, 0.75, 1.0],
        "hôpital" => [0.92, 0.92, 0.95, 1.0],
        "marché" | "boulangerie" | "restaurant" | "auberge" => [0.85, 0.6, 0.35, 1.0],
        "port" => [0.55, 0.42, 0.3, 1.0],
        "ferme" | "scierie" => [0.7, 0.5, 0.3, 1.0],
        "mairie" => [0.8, 0.75, 0.6, 1.0],
        "forge" | "garage" | "mine" => [0.45, 0.45, 0.5, 1.0],
        _ => [0.75, 0.7, 0.65, 1.0],
    }
}

fn sprite(name: &str, image: &str, pos: [f32; 2], size: [f32; 2], color: [f32; 4]) -> SceneEntity {
    entity(json!({
        "Name": name,
        "Transform": { "translation": pos },
        "Sprite": { "image": image, "size": size, "color": color }
    }))
}

fn entity(components: Value) -> SceneEntity {
    let map = match components {
        Value::Object(m) => m.into_iter().collect(),
        _ => Default::default(),
    };
    SceneEntity {
        components: map,
        ..SceneEntity::default()
    }
}

/// Petit générateur déterministe.
fn next(seed: &mut u64) -> f32 {
    *seed = seed
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    ((*seed >> 40) as f32) / (1u64 << 24) as f32
}

/// Emplacements des bâtiments : de part et d'autre des deux routes, du centre vers le bord.
const SLOTS: [[f32; 2]; 12] = [
    [-9.0, 7.0],
    [9.0, 7.0],
    [-9.0, -7.0],
    [9.0, -7.0],
    [-21.0, 7.0],
    [21.0, 7.0],
    [-21.0, -7.0],
    [21.0, -7.0],
    [-33.0, 7.0],
    [33.0, 7.0],
    [-33.0, -7.0],
    [33.0, -7.0],
];

/// Génère un niveau avec un bâtiment par lieu de `zones` (12 au plus).
#[must_use]
pub fn generate_level(zones: &[String], setting: Setting, seed: u64) -> Level {
    let half = [40.0f32, 24.0];
    let mut entities = Vec::new();
    let ground = match setting {
        Setting::Desert => [0.86, 0.76, 0.52, 1.0],
        Setting::Foret => [0.3, 0.5, 0.25, 1.0],
        _ => [0.45, 0.65, 0.35, 1.0],
    };
    entities.push(sprite(
        "sol",
        "test/box_16.png",
        [0.0, 0.0],
        [half[0] * 2.0, half[1] * 2.0],
        ground,
    ));
    if setting == Setting::Cote {
        entities.push(sprite(
            "mer",
            "test/box_16.png",
            [0.0, half[1] - 4.0],
            [half[0] * 2.0, 8.0],
            [0.25, 0.5, 0.8, 1.0],
        ));
        entities.push(sprite(
            "quai",
            "test/box_16.png",
            [0.0, half[1] - 8.5],
            [half[0] * 2.0, 1.0],
            [0.55, 0.42, 0.3, 1.0],
        ));
    }
    let road = [0.55, 0.53, 0.5, 1.0];
    entities.push(sprite(
        "route_est_ouest",
        "test/box_16.png",
        [0.0, 0.0],
        [half[0] * 2.0, 4.0],
        road,
    ));
    entities.push(sprite(
        "route_nord_sud",
        "test/box_16.png",
        [0.0, 0.0],
        [
            4.0,
            half[1] * 2.0 - if setting == Setting::Cote { 16.0 } else { 0.0 },
        ],
        road,
    ));
    entities.push(sprite(
        "place",
        "test/circle_32.png",
        [0.0, 0.0],
        [9.0, 9.0],
        [0.75, 0.72, 0.65, 1.0],
    ));

    let mut out_zones = Vec::new();
    for (i, z) in zones.iter().take(SLOTS.len()).enumerate() {
        let slot = SLOTS[i];
        let size = [8.0, 6.0];
        let door = [slot[0], slot[1] - slot[1].signum() * (size[1] / 2.0 + 1.0)];
        entities.push(sprite(
            &format!("batiment_{z}"),
            "test/box_16.png",
            slot,
            size,
            zone_color(z),
        ));
        entities.push(entity(json!({
            "Name": format!("enseigne_{z}"),
            "Transform": { "translation": [slot[0], slot[1] + size[1] / 2.0 - 0.6] },
            "Sprite": { "image": "test/box_16.png", "size": [3.0, 0.8], "color": [0.2, 0.15, 0.1, 1.0] },
            "Data": { "lieu": z }
        })));
        out_zones.push(Zone {
            name: z.clone(),
            center: slot,
            size,
            door,
        });
    }

    // Décor : arbres et rochers hors des routes, des bâtiments et de l'eau.
    let mut s = seed ^ 0x5EED;
    let trees = match setting {
        Setting::Foret => 70,
        Setting::Desert => 8,
        _ => 30,
    };
    let mut placed = 0;
    let mut tries = 0;
    while placed < trees && tries < trees * 20 {
        tries += 1;
        let p = [
            (next(&mut s) * 2.0 - 1.0) * (half[0] - 2.0),
            (next(&mut s) * 2.0 - 1.0) * (half[1] - 2.0),
        ];
        let on_road = p[0].abs() < 4.0 || p[1].abs() < 4.0;
        let in_water = setting == Setting::Cote && p[1] > half[1] - 11.0;
        let in_zone = out_zones.iter().any(|z| {
            (p[0] - z.center[0]).abs() < z.size[0] / 2.0 + 2.0
                && (p[1] - z.center[1]).abs() < z.size[1] / 2.0 + 2.5
        });
        if on_road || in_water || in_zone {
            continue;
        }
        let (name, color, size) = if setting == Setting::Desert || placed % 5 == 4 {
            ("rocher", [0.6, 0.58, 0.55, 1.0], 1.2)
        } else {
            (
                "arbre",
                [0.2, 0.5 + next(&mut s) * 0.15, 0.22, 1.0],
                2.0 + next(&mut s),
            )
        };
        entities.push(sprite(
            &format!("{name}_{placed:03}"),
            "test/circle_32.png",
            p,
            [size, size],
            color,
        ));
        placed += 1;
    }
    Level {
        scene: SceneFile {
            version: SCENE_VERSION,
            entities,
        },
        zones: out_zones,
        spawn: [0.0, 0.0],
        half_extent: half,
    }
}
