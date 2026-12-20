//! Composants 2D avancés (phase 25) : lumières et ombres 2D, normal maps, tilemaps,
//! parallax, météo 2D, options pixel art et sprites dans un monde 3D (2.5D).
//!
//! Données uniquement : le rendu vit dans `se_render2d`, la logique des tilemaps
//! (auto-tiling, import `.tmx`) dans `se_tilemap`. Tous les champs ont une valeur par
//! défaut, pour qu'une IA puisse écrire `{"Light2d": {"radius": 6}}` sans tout préciser.

use std::collections::BTreeMap;

use bevy_ecs::component::Component;
use serde::{Deserialize, Serialize};

/// Réglages d'éclairage 2D de la scène (à poser sur une seule entité).
///
/// Sans ce composant, la scène 2D est affichée sans éclairage (comme avant la phase 25).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Lighting2d {
    /// Lumière ambiante RGB linéaire (0 = nuit noire, 1 = plein jour sans ombre).
    pub ambient: [f32; 3],
    /// Active l'éclairage (pratique pour comparer avec / sans).
    pub enabled: bool,
    /// Ombres portées par les [`Occluder2d`].
    pub shadows: bool,
}

impl Default for Lighting2d {
    fn default() -> Self {
        Self {
            ambient: [0.25, 0.25, 0.32],
            enabled: true,
            shadows: true,
        }
    }
}

/// Forme d'une lumière 2D.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Light2dKind {
    /// Rayonne dans toutes les directions.
    #[default]
    Point,
    /// Cône orienté par `direction` et `angle`.
    Spot,
}

/// Lumière 2D placée au `Transform` de l'entité.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Light2d {
    /// Forme.
    pub kind: Light2dKind,
    /// Couleur RGB linéaire.
    pub color: [f32; 3],
    /// Intensité (1 = normale).
    pub intensity: f32,
    /// Portée en mètres (l'éclairage tombe à 0 à cette distance).
    pub radius: f32,
    /// Hauteur fictive au-dessus du plan, en mètres : relief des normal maps.
    pub height: f32,
    /// Direction du cône en degrés (0 = vers +X, sens anti-horaire). Spot seulement.
    pub direction: f32,
    /// Ouverture totale du cône en degrés. Spot seulement.
    pub angle: f32,
    /// Projette des ombres derrière les [`Occluder2d`].
    pub shadows: bool,
}

impl Default for Light2d {
    fn default() -> Self {
        Self {
            kind: Light2dKind::Point,
            color: [1.0, 0.9, 0.7],
            intensity: 1.0,
            radius: 5.0,
            height: 1.0,
            direction: 0.0,
            angle: 60.0,
            shadows: true,
        }
    }
}

/// Rectangle qui bloque la lumière 2D (mur, caisse, arbre…), centré sur le `Transform`.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Occluder2d {
    /// Taille en mètres (avant l'échelle du `Transform`).
    pub size: [f32; 2],
}

impl Default for Occluder2d {
    fn default() -> Self {
        Self { size: [1.0, 1.0] }
    }
}

/// Normal map du sprite de la même entité (relief éclairé par les [`Light2d`]).
#[derive(Component, Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SpriteNormal {
    /// Image PNG de la normal map (même cadrage que l'image du sprite), relative aux assets.
    pub image: String,
}

/// Couche de parallax : le sprite de l'entité suit la caméra en partie (décor lointain).
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ParallaxLayer {
    /// Vitesse relative à la caméra : 1 = premier plan normal, 0 = fixe à l'écran
    /// (ciel lointain), 0.5 = défile deux fois moins vite.
    pub factor: [f32; 2],
    /// Répète le sprite horizontalement pour couvrir tout l'écran.
    pub repeat_x: bool,
    /// Répète le sprite verticalement.
    pub repeat_y: bool,
}

impl Default for ParallaxLayer {
    fn default() -> Self {
        Self {
            factor: [0.5, 0.5],
            repeat_x: true,
            repeat_y: false,
        }
    }
}

/// Type de météo 2D.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Weather2dKind {
    /// Ciel dégagé.
    #[default]
    Clear,
    /// Pluie (traits rapides).
    Rain,
    /// Neige (flocons lents qui ondulent).
    Snow,
    /// Brouillard (voile coloré).
    Fog,
}

/// Météo 2D de la scène (une seule entité), dessinée devant le décor.
///
/// Les particules sont calculées à partir du temps et de `seed` : deux clients qui
/// partagent l'heure du serveur voient exactement la même pluie.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Weather2d {
    /// Type.
    pub kind: Weather2dKind,
    /// Intensité de 0 (rien) à 1 (tempête).
    pub intensity: f32,
    /// Vent horizontal en m/s (incline la pluie, pousse la neige).
    pub wind: f32,
    /// Graine des particules.
    pub seed: u32,
}

impl Default for Weather2d {
    fn default() -> Self {
        Self {
            kind: Weather2dKind::Rain,
            intensity: 0.5,
            wind: 1.0,
            seed: 1,
        }
    }
}

/// Options pixel art appliquées à l'image du sprite de la même entité.
#[derive(Component, Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PixelStyle {
    /// Rotation RotSprite : la rotation du `Transform` est appliquée aux pixels (sans flou
    /// ni pixels baveux) au lieu de tourner le quad.
    pub rotsprite: bool,
    /// Échange de couleurs `"#rrggbb" → "#rrggbb"` (palette swap : équipe rouge / bleue…).
    pub palette_swap: BTreeMap<String, String>,
    /// Contour d'un pixel autour du sprite, couleur `"#rrggbb"` ou `"#rrggbbaa"`.
    pub outline: Option<String>,
}

/// Forme de la grille d'une tilemap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TileShape {
    /// Grille carrée classique.
    #[default]
    Square,
    /// Isométrique en losange (Tiled « isometric »).
    Isometric,
    /// Hexagones pointe en haut, lignes impaires décalées (Tiled « hexagonal », axe Y).
    HexPointy,
    /// Hexagones à plat, colonnes impaires décalées (Tiled « hexagonal », axe X).
    HexFlat,
}

/// Règle d'auto-tiling : la tuile choisie dépend des voisins de même terrain.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AutoTileRule {
    /// Numéro de terrain (1..=255) peint dans [`Tilemap::terrain`].
    pub terrain: u8,
    /// Disposition des variantes dans le tileset (voir `se_tilemap::AutoTileLayout`) :
    /// `"simple16"` (4 voisins, 16 tuiles) ou `"blob47"` (8 voisins, 47 tuiles).
    #[serde(default = "AutoTileRule::default_layout")]
    pub layout: String,
    /// Index (dans le tileset) de la première variante ; les suivantes sont consécutives.
    pub first_tile: u32,
}

impl AutoTileRule {
    fn default_layout() -> String {
        "simple16".to_owned()
    }
}

/// Carte de tuiles 2D posée au `Transform` de l'entité (coin bas gauche de la cellule 0,0).
///
/// `tiles` contient `width × height` valeurs, ligne par ligne, **de bas en haut** (Y vers
/// le haut) : 0 = vide, `n` = tuile `n - 1` du tileset. Les 3 bits de poids fort sont les
/// retournements de Tiled (horizontal, vertical, diagonal).
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Tilemap {
    /// Forme de la grille.
    pub shape: TileShape,
    /// Nombre de colonnes.
    pub width: u32,
    /// Nombre de lignes.
    pub height: u32,
    /// Taille d'une cellule en mètres (largeur, hauteur du losange / de l'hexagone).
    pub cell_size: [f32; 2],
    /// Image du tileset, relative aux assets.
    pub tileset: String,
    /// Taille d'une tuile du tileset en pixels.
    pub tile_px: [u32; 2],
    /// Nombre de tuiles par ligne du tileset.
    pub columns: u32,
    /// Tuiles (voir la doc du type).
    pub tiles: Vec<u32>,
    /// Terrains peints pour l'auto-tiling (même taille que `tiles`, vide = pas d'auto-tiling).
    pub terrain: Vec<u8>,
    /// Règles d'auto-tiling, par terrain.
    pub autotile: Vec<AutoTileRule>,
    /// Les tuiles non vides bloquent la lumière 2D (murs d'un donjon).
    pub occludes_light: bool,
}

impl Default for Tilemap {
    fn default() -> Self {
        Self {
            shape: TileShape::Square,
            width: 0,
            height: 0,
            cell_size: [1.0, 1.0],
            tileset: String::new(),
            tile_px: [16, 16],
            columns: 1,
            tiles: Vec::new(),
            terrain: Vec::new(),
            autotile: Vec::new(),
            occludes_light: false,
        }
    }
}

/// Bits de retournement d'une tuile (mêmes valeurs que Tiled).
pub const TILE_FLIP_H: u32 = 0x8000_0000;
/// Retournement vertical.
pub const TILE_FLIP_V: u32 = 0x4000_0000;
/// Retournement diagonal (échange X/Y).
pub const TILE_FLIP_D: u32 = 0x2000_0000;
/// Masque de l'identifiant de tuile, sans les retournements.
pub const TILE_ID_MASK: u32 = 0x1FFF_FFFF;

/// Orientation d'un sprite 2.5D face à la caméra.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BillboardMode {
    /// Tourne seulement autour de Y (personnages, arbres : restent debout).
    #[default]
    Cylindrical,
    /// Fait toujours face à la caméra (particules, icônes).
    Spherical,
    /// Garde la rotation du `Transform3d` (panneau, décor plat).
    Fixed,
}

/// Sprite dans un monde 3D éclairé (2.5D), placé au `Transform3d` de l'entité.
///
/// Éclairé par la `DirectionalLight` (soleil) comme un modèle 3D ; le bas du sprite est
/// posé sur la position.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Billboard {
    /// Image PNG, relative aux assets.
    pub image: String,
    /// Taille en mètres (largeur, hauteur).
    pub size: [f32; 2],
    /// Orientation.
    pub mode: BillboardMode,
    /// Teinte RGBA linéaire.
    pub color: [f32; 4],
}

impl Default for Billboard {
    fn default() -> Self {
        Self {
            image: String::new(),
            size: [1.0, 1.0],
            mode: BillboardMode::Cylindrical,
            color: [1.0; 4],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_json_uses_defaults() {
        let light: Light2d = serde_json::from_str(r#"{"radius": 6}"#).unwrap();
        assert!((light.radius - 6.0).abs() < f32::EPSILON);
        assert_eq!(light.kind, Light2dKind::Point);
        let map: Tilemap = serde_json::from_str(r#"{"shape": "hex_pointy"}"#).unwrap();
        assert_eq!(map.shape, TileShape::HexPointy);
        let w: Weather2d = serde_json::from_str(r#"{"kind": "snow"}"#).unwrap();
        assert_eq!(w.kind, Weather2dKind::Snow);
        assert!(serde_json::from_str::<Light2d>(r#"{"radiu": 6}"#).is_err());
    }
}
