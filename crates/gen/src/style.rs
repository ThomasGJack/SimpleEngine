//! Guide de style (`style.toml`) : palette par rôle de matériau, rugosité, budget de
//! triangles, images de référence. Tout ce qui est généré passe par lui, et
//! [`StyleGuide::score`] vérifie qu'un modèle le respecte.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::{GenError, Material, Model};

/// Version du format `style.toml`.
pub const STYLE_VERSION: u32 = 1;

/// Rôles de matériau connus (une couleur de palette chacun).
pub const MATERIAL_ROLES: [&str; 10] = [
    "bois",
    "feuillage",
    "pierre",
    "toit",
    "metal",
    "tissu",
    "peau",
    "eau",
    "terre",
    "lumiere",
];

/// Guide de style d'un projet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StyleGuide {
    /// Version du format.
    pub version: u32,
    /// Nom (« village chaleureux »…).
    pub name: String,
    /// Couleur `#rrggbb` (sRGB) par rôle de matériau.
    pub palette: BTreeMap<String, String>,
    /// Rugosité des matériaux non métalliques.
    #[serde(default = "default_roughness")]
    pub roughness: f32,
    /// Variation de teinte autorisée (0 = couleurs exactes de la palette).
    #[serde(default = "default_jitter")]
    pub jitter: f32,
    /// Triangles au plus par objet (style low poly).
    #[serde(default = "default_max_triangles")]
    pub max_triangles: usize,
    /// Côtés des formes rondes (6 = très facetté, 16 = lisse).
    #[serde(default = "default_segments")]
    pub segments: u32,
    /// Images de référence (relatives au projet) dont la palette a été tirée.
    #[serde(default)]
    pub references: Vec<String>,
    /// Consignes libres transmises aux fournisseurs externes.
    #[serde(default)]
    pub notes: String,
}

fn default_roughness() -> f32 {
    0.8
}
fn default_jitter() -> f32 {
    0.06
}
fn default_max_triangles() -> usize {
    3000
}
fn default_segments() -> u32 {
    8
}

impl Default for StyleGuide {
    fn default() -> Self {
        let palette = [
            ("bois", "#8a5a33"),
            ("feuillage", "#5f9e3f"),
            ("pierre", "#9a958c"),
            ("toit", "#b5452f"),
            ("metal", "#6d737a"),
            ("tissu", "#d9b56c"),
            ("peau", "#e0ac84"),
            ("eau", "#4f8fbf"),
            ("terre", "#7a6343"),
            ("lumiere", "#ffd98a"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect();
        Self {
            version: STYLE_VERSION,
            name: "village chaleureux".to_owned(),
            palette,
            roughness: default_roughness(),
            jitter: default_jitter(),
            max_triangles: default_max_triangles(),
            segments: default_segments(),
            references: Vec::new(),
            notes: "low poly, facettes nettes, couleurs chaudes et désaturées".to_owned(),
        }
    }
}

/// `#rrggbb` → RGB sRGB dans [0, 1].
///
/// # Errors
/// Message lisible si le texte n'est pas une couleur.
pub fn parse_hex(hex: &str) -> Result<[f32; 3], String> {
    let h = hex.trim().trim_start_matches('#');
    if h.len() != 6 || !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(format!("couleur « {hex} » invalide (attendu « #rrggbb »)"));
    }
    let c = |i: usize| u8::from_str_radix(&h[i..i + 2], 16).map_or(0.0, |v| f32::from(v) / 255.0);
    Ok([c(0), c(2), c(4)])
}

/// Couleur sRGB → `#rrggbb`.
#[must_use]
pub fn to_hex(rgb: [f32; 3]) -> String {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", b(rgb[0]), b(rgb[1]), b(rgb[2]))
}

/// sRGB → linéaire (glTF stocke les couleurs en linéaire).
#[must_use]
pub fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Linéaire → sRGB.
#[must_use]
pub fn linear_to_srgb(c: f32) -> f32 {
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

fn dist(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

/// Respect du guide par un modèle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StyleScore {
    /// Plus grand écart (sRGB, 0 à √3) entre un matériau et la couleur la plus proche de la
    /// palette.
    pub max_color_distance: f32,
    /// Triangles du modèle.
    pub triangles: usize,
    /// Note de 0 à 100.
    pub score: u32,
    /// Problèmes trouvés (vide = conforme).
    pub issues: Vec<String>,
}

impl StyleScore {
    /// `true` si le modèle respecte le guide.
    #[must_use]
    pub fn is_coherent(&self) -> bool {
        self.issues.is_empty()
    }
}

impl StyleGuide {
    /// Lit un guide TOML.
    ///
    /// # Errors
    /// Message lisible (TOML, version, couleur invalide).
    pub fn from_toml_str(text: &str) -> Result<Self, String> {
        let g: Self = toml::from_str(text).map_err(|e| e.to_string())?;
        if g.version != STYLE_VERSION {
            return Err(format!(
                "version {} non prise en charge (attendue : {STYLE_VERSION})",
                g.version
            ));
        }
        for (role, hex) in &g.palette {
            parse_hex(hex).map_err(|e| format!("palette « {role} » : {e}"))?;
        }
        Ok(g)
    }

    /// Lit un `style.toml`.
    ///
    /// # Errors
    /// [`GenError`] si le fichier est illisible ou invalide.
    pub fn load(path: &Path) -> Result<Self, GenError> {
        let text = std::fs::read_to_string(path).map_err(|e| GenError::io(path, &e))?;
        Self::from_toml_str(&text).map_err(|e| GenError::format(path, e))
    }

    /// Écrit le guide en TOML.
    ///
    /// # Errors
    /// [`GenError`] si l'écriture échoue.
    pub fn save(&self, path: &Path) -> Result<(), GenError> {
        std::fs::write(path, self.to_toml(path)?).map_err(|e| GenError::io(path, &e))
    }

    /// Texte du `style.toml` ; `path` ne sert qu'au message d'erreur.
    ///
    /// # Errors
    /// [`GenError`] si le guide ne peut pas s'écrire en TOML.
    pub fn to_toml(&self, path: &Path) -> Result<String, GenError> {
        toml::to_string_pretty(self).map_err(|e| GenError::format(path, e))
    }

    /// Couleur sRGB du rôle `role` (gris neutre si absent).
    #[must_use]
    pub fn color(&self, role: &str) -> [f32; 3] {
        self.palette
            .get(role)
            .and_then(|h| parse_hex(h).ok())
            .unwrap_or([0.6, 0.6, 0.6])
    }

    /// Matériau du rôle `role`, avec une légère variation tirée de `variation` ∈ [-1, 1].
    #[must_use]
    pub fn material(&self, role: &str, variation: f32) -> Material {
        let c = self.color(role);
        let k = 1.0 + self.jitter * variation.clamp(-1.0, 1.0);
        let lin = |v: f32| srgb_to_linear((v * k).clamp(0.0, 1.0));
        let metal = role == "metal";
        Material {
            name: role.to_owned(),
            base_color: [lin(c[0]), lin(c[1]), lin(c[2]), 1.0],
            roughness: if metal { 0.45 } else { self.roughness },
            metallic: if metal { 0.8 } else { 0.0 },
            emissive: [0.0; 3],
            texture: None,
        }
    }

    /// Remplace la palette par les couleurs dominantes des images de référence (PNG) :
    /// chaque rôle prend la couleur de référence la plus proche de sa couleur actuelle.
    ///
    /// # Errors
    /// [`GenError`] si une image est illisible.
    pub fn adopt_references(&mut self, root: &Path, references: &[String]) -> Result<(), GenError> {
        let mut pixels = Vec::new();
        for r in references {
            let path = root.join(r);
            let img = image::open(&path)
                .map_err(|e| GenError::format(&path, e))?
                .to_rgb8();
            let step = ((img.width() * img.height()) / 4096).max(1) as usize;
            pixels.extend(img.pixels().step_by(step).map(|p| {
                [
                    f32::from(p[0]) / 255.0,
                    f32::from(p[1]) / 255.0,
                    f32::from(p[2]) / 255.0,
                ]
            }));
        }
        if pixels.is_empty() {
            return Err(GenError::Request("aucune image de référence".to_owned()));
        }
        let centers = kmeans(&pixels, 8);
        let roles: Vec<String> = self.palette.keys().cloned().collect();
        for role in roles {
            let current = self.color(&role);
            if let Some(best) = centers
                .iter()
                .min_by(|a, b| dist(**a, current).total_cmp(&dist(**b, current)))
            {
                // Mélange : garde l'intention du rôle, prend la teinte des références.
                let mixed = [
                    0.35 * current[0] + 0.65 * best[0],
                    0.35 * current[1] + 0.65 * best[1],
                    0.35 * current[2] + 0.65 * best[2],
                ];
                self.palette.insert(role, to_hex(mixed));
            }
        }
        self.references = references.to_vec();
        Ok(())
    }

    /// Vérifie qu'un modèle respecte le guide (couleurs de la palette, budget de triangles).
    #[must_use]
    pub fn score(&self, model: &Model) -> StyleScore {
        let palette: Vec<[f32; 3]> = self
            .palette
            .values()
            .filter_map(|h| parse_hex(h).ok())
            .collect();
        let tolerance = 0.12 + self.jitter * 1.8;
        let mut issues = Vec::new();
        let mut max_d = 0.0f32;
        for part in &model.parts {
            let c = part.material.base_color;
            let srgb = [
                linear_to_srgb(c[0]),
                linear_to_srgb(c[1]),
                linear_to_srgb(c[2]),
            ];
            let d = palette
                .iter()
                .map(|p| dist(*p, srgb))
                .fold(f32::MAX, f32::min);
            max_d = max_d.max(d);
            if d > tolerance {
                issues.push(format!(
                    "« {} » : couleur {} hors palette (écart {d:.2} > {tolerance:.2})",
                    part.name,
                    to_hex(srgb)
                ));
            }
        }
        let triangles = model.triangle_count();
        if triangles > self.max_triangles {
            issues.push(format!(
                "{triangles} triangles > budget {}",
                self.max_triangles
            ));
        }
        if triangles == 0 {
            issues.push("modèle vide".to_owned());
        }
        let color_part = (1.0 - (max_d / tolerance.max(1e-3)).min(1.0)) * 70.0;
        let poly_part = if triangles <= self.max_triangles {
            30.0
        } else {
            0.0
        };
        StyleScore {
            max_color_distance: max_d,
            triangles,
            score: (color_part + poly_part).round() as u32,
            issues,
        }
    }
}

/// k-moyennes simple (initialisation déterministe répartie sur la luminance).
fn kmeans(pixels: &[[f32; 3]], k: usize) -> Vec<[f32; 3]> {
    let mut sorted: Vec<[f32; 3]> = pixels.to_vec();
    sorted.sort_by(|a, b| (a[0] + a[1] + a[2]).total_cmp(&(b[0] + b[1] + b[2])));
    let k = k.min(sorted.len()).max(1);
    let mut centers: Vec<[f32; 3]> = (0..k)
        .map(|i| sorted[(i * 2 + 1) * sorted.len() / (2 * k)])
        .collect();
    for _ in 0..12 {
        let mut sums = vec![([0.0f32; 3], 0u32); k];
        for p in pixels {
            let best = (0..k)
                .min_by(|&a, &b| dist(*p, centers[a]).total_cmp(&dist(*p, centers[b])))
                .unwrap_or(0);
            for (acc, v) in sums[best].0.iter_mut().zip(p) {
                *acc += v;
            }
            sums[best].1 += 1;
        }
        for (c, (s, n)) in centers.iter_mut().zip(sums) {
            if n > 0 {
                *c = [s[0] / n as f32, s[1] / n as f32, s[2] / n as f32];
            }
        }
    }
    centers
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guide_round_trip_and_colors() {
        let g = StyleGuide::default();
        let text = toml::to_string_pretty(&g).unwrap();
        assert_eq!(StyleGuide::from_toml_str(&text).unwrap(), g);
        assert_eq!(to_hex(parse_hex("#8a5a33").unwrap()), "#8a5a33");
        assert!(
            StyleGuide::from_toml_str("version = 1\nname = \"x\"\n[palette]\nbois = \"rouge\"")
                .unwrap_err()
                .contains("bois")
        );
        let m = g.material("bois", 0.0);
        assert!((linear_to_srgb(m.base_color[0]) - g.color("bois")[0]).abs() < 1e-3);
    }
}
