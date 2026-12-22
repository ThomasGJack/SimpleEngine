//! Phase 23 : matériaux et effets décrits en texte libre (« métal rouillé », « feu magique
//! bleu »), en français ou en anglais. Analyse par mots-clés, sans IA : le résultat est
//! un composant ordinaire que l'IA (ou l'éditeur) peut ensuite affiner champ par champ.
//!
//! Chaque analyse renvoie aussi les mots reconnus et ignorés, pour que l'appelant sache
//! ce qui a été compris.

use crate::material::{EmitterShape, Material3d, MaterialStyle, ParticleBlend, ParticleEmitter};
use crate::material::{Pattern, Shading};

/// Résultat d'une analyse : la valeur produite, les mots compris et les mots ignorés.
#[derive(Debug, Clone, PartialEq)]
pub struct Parsed<T> {
    pub value: T,
    pub recognized: Vec<String>,
    pub ignored: Vec<String>,
}

/// Minuscules sans accents, découpé en mots.
pub(crate) fn words(text: &str) -> Vec<String> {
    let folded: String = text
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            c if c.is_alphanumeric() => c,
            _ => ' ',
        })
        .collect();
    folded.split_whitespace().map(str::to_owned).collect()
}

/// Mots de liaison sans effet (ni reconnus ni signalés comme ignorés).
pub(crate) const FILLERS: &[&str] = &[
    "un", "une", "de", "du", "des", "le", "la", "les", "en", "et", "avec", "a", "an", "the", "of",
    "with", "and", "in", "l", "d", "effet", "effect", "materiau", "material", "matiere",
];

/// Couleur linéaire nommée (FR/EN, masculin/féminin/pluriel).
pub(crate) fn named_color(word: &str) -> Option<[f32; 3]> {
    let w = word.trim_end_matches('s');
    Some(match w {
        "rouge" | "red" => [0.8, 0.05, 0.04],
        "bleu" | "bleue" | "blue" => [0.05, 0.2, 0.9],
        "vert" | "verte" | "green" => [0.08, 0.6, 0.1],
        "jaune" | "yellow" => [0.9, 0.75, 0.05],
        "orange" => [0.95, 0.35, 0.03],
        "violet" | "violette" | "purple" | "mauve" => [0.4, 0.06, 0.75],
        "rose" | "pink" => [0.9, 0.3, 0.5],
        "blanc" | "blanche" | "white" => [0.9, 0.9, 0.9],
        "noir" | "noire" | "black" => [0.02, 0.02, 0.02],
        "gri" | "grise" | "grey" | "gray" => [0.35, 0.35, 0.35],
        "marron" | "brun" | "brune" | "brown" => [0.3, 0.14, 0.05],
        "cyan" | "turquoise" => [0.05, 0.7, 0.75],
        _ => return None,
    })
}

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

/// Matériau décrit en texte : couleurs, métaux, motifs, finitions, modèles d'éclairage.
pub fn material_from_text(text: &str) -> Parsed<Material3d> {
    let mut m = Material3d::default();
    let (mut recognized, mut ignored) = (Vec::new(), Vec::new());
    let mut tint: Option<[f32; 3]> = None;
    let (mut dark, mut light, mut very, mut glow) = (false, false, false, false);
    for word in words(text) {
        let w = word.as_str();
        let known = if let Some(c) = named_color(w) {
            tint = Some(c);
            true
        } else {
            match w {
                "metal" | "metallique" | "metallic" | "acier" | "steel" | "fer" | "iron"
                | "chrome" | "aluminium" | "aluminum" => {
                    m.metallic = 1.0;
                    m.roughness = 0.35;
                    if tint.is_none() {
                        m.base_color = [0.56, 0.57, 0.58, 1.0];
                    }
                    true
                }
                "or" | "dore" | "doree" | "gold" | "golden" => {
                    m.metallic = 1.0;
                    m.roughness = 0.25;
                    tint = Some([1.0, 0.71, 0.29]);
                    true
                }
                "argent" | "silver" => {
                    m.metallic = 1.0;
                    m.roughness = 0.2;
                    tint = Some([0.95, 0.93, 0.88]);
                    true
                }
                "cuivre" | "copper" => {
                    m.metallic = 1.0;
                    m.roughness = 0.3;
                    tint = Some([0.95, 0.64, 0.54]);
                    true
                }
                "bronze" => {
                    m.metallic = 1.0;
                    m.roughness = 0.4;
                    tint = Some([0.7, 0.45, 0.2]);
                    true
                }
                "rouille" | "rouillee" | "rouilles" | "rust" | "rusty" | "rusted" => {
                    m.pattern = Pattern::Rust;
                    m.pattern_color = [0.35, 0.12, 0.04];
                    m.pattern_amount = 0.55;
                    m.pattern_scale = 3.0;
                    true
                }
                "bois" | "wood" | "wooden" => {
                    m.pattern = Pattern::Wood;
                    m.roughness = 0.7;
                    m.metallic = 0.0;
                    tint.get_or_insert([0.45, 0.25, 0.1]);
                    m.pattern_color = [0.22, 0.1, 0.03];
                    true
                }
                "marbre" | "marble" => {
                    m.pattern = Pattern::Marble;
                    m.roughness = 0.15;
                    tint.get_or_insert([0.85, 0.85, 0.82]);
                    m.pattern_color = [0.25, 0.25, 0.28];
                    true
                }
                "pierre" | "roche" | "stone" | "rock" | "beton" | "concrete" => {
                    m.pattern = Pattern::Noise;
                    m.roughness = 0.9;
                    tint.get_or_insert([0.45, 0.43, 0.4]);
                    m.pattern_color = [0.25, 0.24, 0.22];
                    true
                }
                "lave" | "lava" | "magma" => {
                    m.pattern = Pattern::Noise;
                    m.roughness = 0.8;
                    tint.get_or_insert([0.08, 0.04, 0.03]);
                    m.pattern_color = [1.0, 0.3, 0.02];
                    m.emissive = [3.0, 0.8, 0.05];
                    true
                }
                "verre" | "vitre" | "glass" | "cristal" | "crystal" => {
                    m.shading = Shading::Glass;
                    m.opacity = 0.25;
                    m.roughness = 0.05;
                    true
                }
                "peau" | "skin" | "cire" | "wax" | "jade" => {
                    m.shading = Shading::Subsurface;
                    m.roughness = 0.5;
                    true
                }
                "tissu" | "velours" | "cloth" | "fabric" | "velvet" | "laine" | "wool" => {
                    m.shading = Shading::Cloth;
                    m.roughness = 0.8;
                    true
                }
                "cheveux" | "fourrure" | "poils" | "hair" | "fur" => {
                    m.shading = Shading::Hair;
                    true
                }
                "plastique" | "plastic" => {
                    m.metallic = 0.0;
                    m.roughness = 0.4;
                    true
                }
                "caoutchouc" | "rubber" => {
                    m.metallic = 0.0;
                    m.roughness = 0.95;
                    true
                }
                "brillant" | "brillante" | "poli" | "polie" | "shiny" | "polished" | "glossy" => {
                    m.roughness = 0.08;
                    true
                }
                "mat" | "mate" | "matte" | "rugueux" | "rough" => {
                    m.roughness = 0.9;
                    true
                }
                "raye" | "rayee" | "stripes" | "striped" => {
                    m.pattern = Pattern::Stripes;
                    true
                }
                "damier" | "checker" | "checkered" | "carreaux" => {
                    m.pattern = Pattern::Checker;
                    true
                }
                "use" | "usee" | "abime" | "rayures" | "scratched" | "worn" | "scratches" => {
                    m.pattern = Pattern::Scratches;
                    true
                }
                "lumineux" | "lumineuse" | "emissif" | "glowing" | "glow" | "neon" | "luminous" => {
                    glow = true;
                    true
                }
                "cartoon" | "toon" | "cel" | "manga" | "anime" => {
                    m.style = MaterialStyle::Toon;
                    true
                }
                "hachure" | "hachures" | "hachee" | "hachees" | "crayon" | "croquis"
                | "hatching" | "hatched" | "pencil" | "sketch" => {
                    m.style = MaterialStyle::Hatching;
                    true
                }
                "aquarelle" | "lavis" | "watercolor" | "watercolour" => {
                    m.style = MaterialStyle::Watercolor;
                    true
                }
                "encre" | "ink" | "inked" | "bd" | "comics" => {
                    m.style = MaterialStyle::Ink;
                    if m.outline == 0.0 {
                        m.outline = 0.02;
                    }
                    true
                }
                "ps1" | "retro" | "psx" | "32bits" => {
                    m.style = MaterialStyle::Ps1;
                    true
                }
                "peint" | "peinte" | "peinture" | "painted" | "painterly" | "huile" | "oil" => {
                    m.style = MaterialStyle::Painted;
                    true
                }
                "fin" | "fine" | "fins" | "fines" | "serre" | "serrees" | "dense" => {
                    m.style_scale = 2.0;
                    true
                }
                "epais" | "epaisse" | "large" | "larges" | "gros" | "bold" | "thick" => {
                    m.style_scale = 0.5;
                    true
                }
                "contour" | "outline" | "outlined" => {
                    m.outline = 0.03;
                    true
                }
                "plat" | "unlit" | "flat" => {
                    m.shading = Shading::Unlit;
                    true
                }
                "fonce" | "foncee" | "sombre" | "dark" => {
                    dark = true;
                    true
                }
                "clair" | "claire" | "pale" | "light" => {
                    light = true;
                    true
                }
                "tres" | "very" | "beaucoup" | "heavily" => {
                    very = true;
                    true
                }
                _ => false,
            }
        };
        if known {
            recognized.push(word);
        } else if !FILLERS.contains(&w) {
            ignored.push(word);
        }
    }
    if let Some(mut c) = tint {
        if dark {
            c = c.map(|v| v * 0.35);
        }
        if light {
            c = lerp3(c, [1.0; 3], 0.5);
        }
        m.base_color = [c[0], c[1], c[2], m.base_color[3]];
    }
    if very && m.pattern != Pattern::None {
        m.pattern_amount = (m.pattern_amount + 0.3).min(1.0);
    }
    if glow {
        let c = m.base_color;
        m.emissive = [c[0] * 3.0, c[1] * 3.0, c[2] * 3.0];
    }
    Parsed {
        value: m,
        recognized,
        ignored,
    }
}

/// Effet de particules décrit en texte : nature (feu, fumée, étincelles…), couleur, taille.
pub fn effect_from_text(text: &str) -> Parsed<ParticleEmitter> {
    let mut p = ParticleEmitter::default();
    let (mut recognized, mut ignored) = (Vec::new(), Vec::new());
    let mut tint: Option<[f32; 3]> = None;
    let mut scale = 1.0f32;
    let mut magic = false;
    for word in words(text) {
        let w = word.as_str();
        let known = if let Some(c) = named_color(w) {
            tint = Some(c);
            true
        } else {
            match w {
                "feu" | "flamme" | "flammes" | "fire" | "flame" | "flames" | "torche" | "torch" => {
                    p.shape = EmitterShape::Disk;
                    p.radius = 0.3;
                    p.rate = 300.0;
                    p.lifetime = [0.8, 1.6];
                    p.speed = [0.3, 0.9];
                    p.direction = [0.0, 1.0, 0.0];
                    p.spread = 15.0;
                    p.gravity = [0.0, 1.6, 0.0];
                    p.turbulence = 1.2;
                    p.drag = 0.5;
                    p.size = [0.35, 0.05];
                    p.color_start = [1.0, 0.55, 0.1, 1.0];
                    p.color_end = [0.8, 0.08, 0.02, 0.0];
                    p.intensity = 2.5;
                    p.blend = ParticleBlend::Additive;
                    true
                }
                "fumee" | "smoke" | "vapeur" | "steam" => {
                    p.shape = EmitterShape::Disk;
                    p.radius = 0.4;
                    p.rate = 60.0;
                    p.lifetime = [2.5, 4.0];
                    p.speed = [0.2, 0.5];
                    p.direction = [0.0, 1.0, 0.0];
                    p.gravity = [0.0, 0.5, 0.0];
                    p.turbulence = 0.6;
                    p.drag = 0.3;
                    p.size = [0.4, 1.6];
                    p.color_start = [0.3, 0.3, 0.3, 0.6];
                    p.color_end = [0.5, 0.5, 0.5, 0.0];
                    p.intensity = 1.0;
                    p.blend = ParticleBlend::Alpha;
                    p.lit = true;
                    p.soft = 0.4;
                    true
                }
                "etincelle" | "etincelles" | "sparks" | "spark" => {
                    p.shape = EmitterShape::Point;
                    p.rate = 250.0;
                    p.lifetime = [0.3, 0.8];
                    p.speed = [3.0, 6.0];
                    p.direction = [0.0, 1.0, 0.0];
                    p.spread = 70.0;
                    p.gravity = [0.0, -9.8, 0.0];
                    p.size = [0.06, 0.02];
                    p.color_start = [1.0, 0.8, 0.3, 1.0];
                    p.color_end = [1.0, 0.3, 0.05, 0.0];
                    p.intensity = 3.0;
                    p.blend = ParticleBlend::Additive;
                    p.collide = true;
                    p.bounce = 0.45;
                    p.streak = 0.02;
                    true
                }
                "explosion" | "boom" | "eclat" => {
                    p.shape = EmitterShape::Sphere;
                    p.radius = 0.5;
                    p.rate = 2000.0;
                    p.max_particles = 4000;
                    p.lifetime = [0.4, 1.0];
                    p.speed = [4.0, 9.0];
                    p.spread = 180.0;
                    p.drag = 2.0;
                    p.size = [0.5, 0.1];
                    p.color_start = [1.0, 0.7, 0.2, 1.0];
                    p.color_end = [0.3, 0.05, 0.02, 0.0];
                    p.intensity = 3.0;
                    p.blend = ParticleBlend::Additive;
                    true
                }
                "eau" | "fontaine" | "water" | "fountain" | "jet" => {
                    p.shape = EmitterShape::Point;
                    p.rate = 400.0;
                    p.lifetime = [1.0, 1.6];
                    p.speed = [4.0, 5.0];
                    p.direction = [0.0, 1.0, 0.0];
                    p.spread = 10.0;
                    p.gravity = [0.0, -9.8, 0.0];
                    p.size = [0.08, 0.12];
                    p.color_start = [0.6, 0.8, 1.0, 0.8];
                    p.color_end = [0.8, 0.9, 1.0, 0.0];
                    p.blend = ParticleBlend::Alpha;
                    true
                }
                "poussiere" | "dust" | "sable" | "sand" => {
                    p.shape = EmitterShape::Sphere;
                    p.radius = 1.5;
                    p.rate = 80.0;
                    p.lifetime = [2.0, 4.0];
                    p.speed = [0.05, 0.2];
                    p.turbulence = 0.4;
                    p.size = [0.05, 0.08];
                    p.color_start = [0.6, 0.5, 0.35, 0.5];
                    p.color_end = [0.6, 0.5, 0.35, 0.0];
                    p.blend = ParticleBlend::Alpha;
                    p.lit = true;
                    true
                }
                "neige" | "snow" | "flocons" => {
                    p.shape = EmitterShape::Disk;
                    p.radius = 5.0;
                    p.rate = 200.0;
                    p.lifetime = [3.0, 5.0];
                    p.speed = [0.0, 0.1];
                    p.gravity = [0.0, -0.8, 0.0];
                    p.turbulence = 0.3;
                    p.size = [0.06, 0.06];
                    p.color_start = [1.0, 1.0, 1.0, 0.9];
                    p.color_end = [1.0, 1.0, 1.0, 0.0];
                    p.blend = ParticleBlend::Alpha;
                    p.lit = true;
                    true
                }
                "magique" | "magie" | "magic" | "magical" | "arcane" | "enchante" => {
                    magic = true;
                    true
                }
                "grand" | "grande" | "gros" | "grosse" | "big" | "large" | "huge" | "enorme" => {
                    scale = 2.0;
                    true
                }
                "petit" | "petite" | "small" | "tiny" => {
                    scale = 0.5;
                    true
                }
                _ => false,
            }
        };
        if known {
            recognized.push(word);
        } else if !FILLERS.contains(&w) {
            ignored.push(word);
        }
    }
    if magic {
        p.turbulence = p.turbulence.max(1.5);
        p.intensity = p.intensity.max(2.0);
        p.blend = ParticleBlend::Additive;
        if tint.is_none() {
            tint = Some([0.5, 0.2, 1.0]);
        }
    }
    if let Some(c) = tint {
        // Cœur clair de la couleur demandée, qui s'assombrit vers la couleur pure.
        let core = lerp3(c, [1.0; 3], 0.15);
        p.color_start = [core[0], core[1], core[2], p.color_start[3]];
        p.color_end = [c[0] * 0.6, c[1] * 0.6, c[2] * 0.6, p.color_end[3]];
    }
    if scale != 1.0 {
        p.radius *= scale;
        p.size = p.size.map(|s| s * scale);
        p.rate = (p.rate * scale * scale).min(ParticleEmitter::MAX_PARTICLES as f32);
        p.speed = p.speed.map(|s| s * scale.sqrt());
    }
    // Assez de place pour le débit × la durée de vie maximale.
    let needed = (p.rate * p.lifetime[1] * 1.2).ceil() as u32;
    p.max_particles = p
        .max_particles
        .max(needed)
        .min(ParticleEmitter::MAX_PARTICLES);
    Parsed {
        value: p,
        recognized,
        ignored,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rusty_metal() {
        let r = material_from_text("Métal rouillé");
        assert_eq!(r.value.metallic, 1.0);
        assert_eq!(r.value.pattern, Pattern::Rust);
        assert_eq!(r.recognized, ["metal", "rouille"]);
        assert!(r.ignored.is_empty());
        assert!(r.value.validate().is_ok());
    }

    #[test]
    fn colors_and_finishes() {
        let r = material_from_text("plastique rouge très brillant, licorne");
        assert!(r.value.base_color[0] > 0.5 && r.value.base_color[2] < 0.2);
        assert!(r.value.roughness < 0.1);
        assert_eq!(r.ignored, ["licorne"]);
        let glass = material_from_text("blue glass");
        assert_eq!(glass.value.shading, Shading::Glass);
        assert!(glass.value.base_color[2] > glass.value.base_color[0]);
    }

    #[test]
    fn blue_magic_fire() {
        let r = effect_from_text("feu magique bleu");
        let p = r.value;
        assert_eq!(p.blend, ParticleBlend::Additive);
        assert!(p.gravity[1] > 0.0, "le feu monte");
        assert!(p.color_start[2] > p.color_start[0]);
        assert!(p.intensity >= 2.0);
        assert!(p.validate().is_ok());
        assert_eq!(r.recognized, ["feu", "magique", "bleu"]);
    }

    #[test]
    fn big_smoke_scales() {
        let small = effect_from_text("fumée").value;
        let big = effect_from_text("grosse fumée").value;
        assert!(big.radius > small.radius && big.rate > small.rate);
        assert!(big.max_particles as f32 >= big.rate * big.lifetime[1]);
    }
}
