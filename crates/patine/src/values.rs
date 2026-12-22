//! Réglages composés : dégradés, courbes, polygones, splines, petites images.

use std::fmt::Write as _;

use serde_json::{Value, json};

use crate::shader::{Uniform, UniformKind};

/// Couleur (rouge, vert, bleu, opacité), de 0 à 1.
pub type Color = [f32; 4];

#[allow(clippy::cast_possible_truncation)]
fn number(value: &Value, key: &str, default: f32) -> f32 {
    value
        .get(key)
        .and_then(Value::as_f64)
        .map_or(default, |v| v as f32)
}

/// Lit une couleur `{r, g, b, a}` ou `"#rrggbb"`.
#[must_use]
pub fn color(value: &Value) -> Option<Color> {
    if let Some(text) = value.as_str() {
        let hex = text.strip_prefix('#')?;
        let byte = |i: usize| {
            hex.get(i..i + 2)
                .and_then(|t| u8::from_str_radix(t, 16).ok())
                .map(|v| f32::from(v) / 255.0)
        };
        return Some([byte(0)?, byte(2)?, byte(4)?, byte(6).unwrap_or(1.0)]);
    }
    value.get("r")?;
    Some([
        number(value, "r", 0.0),
        number(value, "g", 0.0),
        number(value, "b", 0.0),
        number(value, "a", 1.0),
    ])
}

/// Écrit une couleur comme Material Maker.
#[must_use]
pub fn color_value(c: Color) -> Value {
    json!({ "type": "Color", "r": c[0], "g": c[1], "b": c[2], "a": c[3] })
}

/// Façon de passer d'une couleur à la suivante.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Interpolation {
    /// Couleur constante jusqu'à la suivante.
    Constant,
    /// Mélange régulier.
    Linear,
    /// Mélange doux.
    Smooth,
    /// Courbe douce entre toutes les couleurs.
    Cubic,
}

/// Dégradé.
#[derive(Debug, Clone, PartialEq)]
pub struct Gradient {
    /// Façon de mélanger.
    pub interpolation: Interpolation,
    /// Couleurs et leur position (0 à 1), triées.
    pub points: Vec<(f32, Color)>,
}

impl Gradient {
    /// Dégradé régulier.
    #[must_use]
    pub fn linear(points: Vec<(f32, Color)>) -> Self {
        let mut out = Self {
            interpolation: Interpolation::Linear,
            points,
        };
        out.sort();
        out
    }

    /// Lit un dégradé (forme actuelle, ou ancienne liste de points).
    #[must_use]
    pub fn read(value: &Value) -> Option<Self> {
        let points = value.get("points").unwrap_or(value).as_array()?;
        let points: Vec<(f32, Color)> = points
            .iter()
            .filter_map(|p| Some((number(p, "pos", 0.0), color(p.get("color").unwrap_or(p))?)))
            .collect();
        if points.is_empty() {
            return None;
        }
        let interpolation = match value.get("interpolation") {
            Some(Value::String(s)) => match s.as_str() {
                "constant" => Interpolation::Constant,
                "smooth" => Interpolation::Smooth,
                "cubic" => Interpolation::Cubic,
                _ => Interpolation::Linear,
            },
            #[allow(clippy::cast_possible_truncation)]
            other => match other.and_then(Value::as_f64).unwrap_or(1.0) as i64 {
                0 => Interpolation::Constant,
                2 => Interpolation::Smooth,
                3 => Interpolation::Cubic,
                _ => Interpolation::Linear,
            },
        };
        let mut out = Self {
            interpolation,
            points,
        };
        if interpolation == Interpolation::Constant {
            out.merge_constant();
        }
        out.sort();
        Some(out)
    }

    /// Les paliers sont écrits par paires de points très proches : on les ramène à un point.
    fn merge_constant(&mut self) {
        for i in (1..self.points.len()).rev() {
            if self.points[i].1 == self.points[i - 1].1 {
                self.points.remove(i);
            } else {
                self.points[i].0 = 0.5 * (self.points[i - 1].0 + self.points[i].0);
            }
        }
        self.points[0].0 = 0.0;
    }

    fn sort(&mut self) {
        self.points.sort_by(|a, b| a.0.total_cmp(&b.0));
        for i in 1..self.points.len() {
            if self.points[i - 1].0 + 0.000_000_5 >= self.points[i].0 {
                self.points[i].0 = self.points[i - 1].0 + 0.000_001;
            }
        }
    }

    /// Écrit le dégradé comme Material Maker.
    #[must_use]
    pub fn write(&self) -> Value {
        let mut points = Vec::new();
        let mut push = |pos: f32, c: Color| {
            points.push(json!({ "pos": pos, "r": c[0], "g": c[1], "b": c[2], "a": c[3] }));
        };
        if self.interpolation == Interpolation::Constant {
            push(0.0, self.points[0].1);
            for pair in self.points.windows(2) {
                push(pair[1].0 - 0.000_01, pair[0].1);
                push(pair[1].0 + 0.000_01, pair[1].1);
            }
        } else {
            for (pos, c) in &self.points {
                push(*pos, *c);
            }
        }
        json!({ "type": "Gradient", "interpolation": self.interpolation as u8, "points": points })
    }

    /// Réglages envoyés au shader.
    #[must_use]
    pub fn uniforms(&self, name: &str) -> [Uniform; 2] {
        let count = Some(self.points.len());
        let positions: Vec<f32> = self.points.iter().map(|p| p.0).collect();
        let colors: Vec<f32> = self.points.iter().flat_map(|p| p.1).collect();
        [
            Uniform::list(
                format!("p_{name}_pos"),
                UniformKind::Float,
                count,
                &positions,
            ),
            Uniform::list(format!("p_{name}_col"), UniformKind::Vec4, count, &colors),
        ]
    }

    /// Fonction GLSL `nom_gradient_fct(x)`.
    #[must_use]
    pub fn glsl(&self, name: &str) -> String {
        let pos = |i: usize| format!("p_{name}_pos[{i}]");
        let col = |i: usize| format!("p_{name}_col[{i}]");
        let part = |i: usize| format!("(x-{0})/({1}-{0})", pos(i), pos(i + 1));
        let mix = |i: usize| format!("mix({}, {}, {})", col(i), col(i + 1), part(i));
        let last = self.points.len() - 1;
        let mut out = format!("vec4 {name}_gradient_fct(float x) {{\n");
        if self.interpolation == Interpolation::Constant {
            for i in 0..last {
                let _ = writeln!(out, "  if (x < {}) return {};", pos(i + 1), col(i));
            }
        } else {
            let _ = writeln!(out, "  if (x < {}) return {};", pos(0), col(0));
            for i in 0..last {
                let value = match self.interpolation {
                    Interpolation::Smooth => format!(
                        "mix({}, {}, 0.5-0.5*cos(3.14159265359*{}))",
                        col(i),
                        col(i + 1),
                        part(i)
                    ),
                    Interpolation::Cubic => {
                        let (dx, b) = (part(i), mix(i));
                        match (i > 0, i + 1 < last) {
                            (true, true) => format!(
                                "0.5*({b} + mix({}, {}, 0.5-0.5*cos(3.14159265359*{dx})))",
                                mix(i - 1),
                                mix(i + 1)
                            ),
                            (true, false) => format!("mix({}, {b}, 0.5+0.5*{dx})", mix(i - 1)),
                            (false, true) => {
                                format!("mix({}, {b}, 1.0-0.5*{dx})", mix(i + 1))
                            }
                            (false, false) => b,
                        }
                    }
                    _ => mix(i),
                };
                let _ = writeln!(out, "  if (x < {}) return {value};", pos(i + 1));
            }
        }
        let _ = write!(out, "  return {};\n}}\n", col(last));
        out
    }
}

/// Courbe : points et pentes à gauche et à droite.
#[derive(Debug, Clone, PartialEq)]
pub struct Curve(pub Vec<[f32; 4]>);

impl Curve {
    /// Lit une courbe ; sans deux points, une droite.
    #[must_use]
    pub fn read(value: &Value) -> Self {
        let points: Vec<[f32; 4]> = value
            .get("points")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|p| {
                [
                    number(p, "x", 0.0),
                    number(p, "y", 0.0),
                    number(p, "ls", 0.0),
                    number(p, "rs", 0.0),
                ]
            })
            .collect();
        if points.len() < 2 {
            return Self(vec![[0.0, 0.0, 0.0, 1.0], [1.0, 1.0, 1.0, 0.0]]);
        }
        Self(points)
    }

    /// Réglages envoyés au shader.
    #[must_use]
    pub fn uniforms(&self, name: &str) -> Uniform {
        let values: Vec<f32> = self.0.iter().flatten().copied().collect();
        Uniform::list(
            format!("p_{name}_pts"),
            UniformKind::Vec4,
            Some(self.0.len()),
            &values,
        )
    }

    /// Fonction GLSL `nom_curve_fct(x)`.
    #[must_use]
    pub fn glsl(&self, name: &str) -> String {
        let mut out = format!("float {name}_curve_fct(float x) {{\n");
        let last = self.0.len() - 1;
        for i in 0..last {
            let (a, b) = (
                format!("p_{name}_pts[{i}]"),
                format!("p_{name}_pts[{}]", i + 1),
            );
            if i + 1 < last {
                let _ = write!(out, "  if (x <= {b}.x) ");
            }
            let _ = write!(
                out,
                "{{\n    float d = {b}.x - {a}.x;\n    float t = (x - {a}.x)/d;\n    float o = 1.0 - t;\n    d /= 3.0;\n    return {a}.y*o*o*o + ({a}.y + d*{a}.w)*o*o*t*3.0 + ({b}.y - d*{b}.z)*o*t*t*3.0 + {b}.y*t*t*t;\n  }}\n"
            );
        }
        out.push_str("  return 0.0;\n}\n");
        out
    }
}

/// Liste de points (polygone, ligne, treillis).
#[must_use]
pub fn points(value: &Value) -> Vec<f32> {
    let out: Vec<f32> = value
        .get("points")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .flat_map(|p| [number(p, "x", 0.0), number(p, "y", 0.0)])
        .collect();
    if out.is_empty() { vec![0.0; 2] } else { out }
}

/// Splines : quatre points de contrôle de quatre nombres.
#[must_use]
#[allow(clippy::cast_possible_truncation)]
pub fn splines(value: &Value) -> Vec<f32> {
    let mut out: Vec<f32> = value
        .get("values")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_f64)
        .map(|v| v as f32)
        .collect();
    out.truncate(out.len() / 16 * 16);
    if out.is_empty() { vec![0.0; 4] } else { out }
}

/// Petite image à palette (pixel art).
#[derive(Debug, Clone, PartialEq)]
pub struct Pixels {
    /// Largeur et hauteur.
    pub size: [u32; 2],
    /// Bits par pixel.
    pub bits: u32,
    /// Couleurs.
    pub palette: Vec<Color>,
    /// Pixels rangés par mots de 32 bits.
    pub words: Vec<u32>,
}

impl Pixels {
    /// Lit l'image.
    #[must_use]
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn read(value: &Value) -> Self {
        let int = |key: &str, default: u32| {
            value
                .get(key)
                .and_then(Value::as_f64)
                .map_or(default, |v| v as u32)
        };
        let bits = int("bpp", 1).clamp(1, 8);
        let size = [int("w", 8).clamp(1, 1024), int("h", 8).clamp(1, 1024)];
        let mut palette: Vec<Color> = value
            .get("pl")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(color)
            .collect();
        palette.resize(1 << bits, [0.0, 0.0, 0.0, 1.0]);
        let mut words: Vec<u32> = value
            .get("px")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .map(|v| v.as_f64().unwrap_or(0.0) as i64 as u32)
            .collect();
        words.resize((size[0] * size[1]).div_ceil(32 / bits) as usize, 0);
        Self {
            size,
            bits,
            palette,
            words,
        }
    }

    /// Réglages envoyés au shader.
    #[must_use]
    pub fn uniforms(&self, name: &str) -> [Uniform; 2] {
        let colors: Vec<f32> = self.palette.iter().flatten().copied().collect();
        [
            Uniform::list(
                format!("p_{name}_palette"),
                UniformKind::Vec4,
                Some(self.palette.len()),
                &colors,
            ),
            Uniform {
                name: format!("p_{name}_pixels"),
                kind: UniformKind::Int,
                count: Some(self.words.len()),
                data: self.words.clone(),
            },
        ]
    }

    /// Fonction GLSL `nom_pixels_fct(position)`.
    #[must_use]
    pub fn glsl(&self, name: &str) -> String {
        let [w, h] = self.size;
        let (mask, per_word, bits) = ((1 << self.bits) - 1, 32 / self.bits, self.bits);
        format!(
            "const ivec2 {name}_size = ivec2({w}, {h});\nvec4 {name}_pixels_fct(ivec2 v) {{\n  if (v.x < 0 || v.x >= {w} || v.y < 0 || v.y >= {h}) return p_{name}_palette[0];\n  int i = v.x+{w}*v.y;\n  int c = {mask} & (p_{name}_pixels[i/{per_word}] >> uint({bits}*(i%{per_word})));\n  return p_{name}_palette[c];\n}}\n"
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constant_gradients_survive_a_round_trip() {
        let steps = Gradient {
            interpolation: Interpolation::Constant,
            points: vec![
                (0.0, [0.0, 0.0, 0.0, 1.0]),
                (0.25, [1.0, 0.0, 0.0, 1.0]),
                (0.75, [0.0, 1.0, 0.0, 1.0]),
            ],
        };
        let back = Gradient::read(&steps.write()).expect("dégradé");
        assert_eq!(back.points.len(), 3);
        for (a, b) in back.points.iter().zip(&steps.points) {
            assert!((a.0 - b.0).abs() < 1e-4);
            assert_eq!(a.1, b.1);
        }
    }

    #[test]
    fn colors_are_read_from_hex_or_fields() {
        assert_eq!(color(&json!("#ff0000")), Some([1.0, 0.0, 0.0, 1.0]));
        assert_eq!(
            color(&json!({"r":0,"g":1,"b":0})),
            Some([0.0, 1.0, 0.0, 1.0])
        );
        assert_eq!(color(&json!("rouge")), None);
    }
}
