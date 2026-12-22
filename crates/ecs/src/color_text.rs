//! Couleurs écrites en toutes lettres dans un composant : `"#3366cc"`, `"#3366cc80"` ou
//! `"bleu"` au lieu de `[0.03, 0.13, 0.6, 1]`. C'est la façon habituelle de donner une couleur ;
//! la valeur gardée par le composant reste la liste de nombres.

use serde_json::{Value, json};

/// Composants dont les couleurs sont gardées telles qu'à l'écran (sRGB) ; les autres les
/// gardent en lumière linéaire.
const SCREEN_COLORS: &[&str] = &["UiLabel", "MapMarker"];

const NAMES: &[(&[&str], u32)] = &[
    (&["blanc", "white"], 0xff_ffff),
    (&["noir", "black"], 0x00_0000),
    (&["gris", "gray", "grey"], 0x80_8080),
    (&["rouge", "red"], 0xe5_3935),
    (&["orange"], 0xfb_8c00),
    (&["jaune", "yellow"], 0xfd_d835),
    (&["vert", "green"], 0x43_a047),
    (&["bleu", "blue"], 0x1e_88e5),
    (&["violet", "purple"], 0x8e_24aa),
    (&["rose", "pink"], 0xec_407a),
    (&["marron", "brun", "brown"], 0x6d_4c41),
];

/// Couleurs à convertir au plus : au-delà, trop de combinaisons à essayer.
const MAX_COLORS: usize = 4;

/// Rouge, vert, bleu, opacité de 0 à 1, tels qu'à l'écran.
fn parse(text: &str) -> Option<[f32; 4]> {
    let text = text.trim().to_lowercase();
    let (rgb, alpha) = if let Some(hex) = text.strip_prefix('#') {
        if !hex.bytes().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let value = u32::from_str_radix(hex, 16).ok()?;
        match hex.len() {
            6 => (value, 0xff),
            8 => (value >> 8, value & 0xff),
            _ => return None,
        }
    } else {
        let (_, rgb) = NAMES
            .iter()
            .find(|(names, _)| names.contains(&text.as_str()))?;
        (*rgb, 0xff)
    };
    let part = |v: u32| (v & 0xff) as f32 / 255.0;
    Some([part(rgb >> 16), part(rgb >> 8), part(rgb), part(alpha)])
}

fn to_linear(c: f32) -> f32 {
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Lectures possibles de `value` avec ses couleurs en nombres, de la plus probable à la moins
/// probable : un composant attend trois nombres (sans opacité) ou quatre. Vide s'il n'y a
/// aucune couleur écrite en toutes lettres.
pub(crate) fn readings(component: &str, value: &Value) -> Vec<Value> {
    let Some(map) = value.as_object() else {
        return Vec::new();
    };
    let colors: Vec<(&String, [f32; 4])> = map
        .iter()
        .filter(|(key, _)| key.contains("color") || *key == "tint" || *key == "emissive")
        .filter_map(|(key, v)| Some((key, parse(v.as_str()?)?)))
        .take(MAX_COLORS)
        .collect();
    if colors.is_empty() {
        return Vec::new();
    }
    let screen = SCREEN_COLORS.contains(&component);
    (0..1_u32 << colors.len())
        .map(|without_alpha| {
            let mut map = map.clone();
            for (i, (key, [r, g, b, a])) in colors.iter().enumerate() {
                let [r, g, b] = [*r, *g, *b].map(|c| if screen { c } else { to_linear(c) });
                let list = if without_alpha & (1 << i) == 0 {
                    json!([r, g, b, a])
                } else {
                    json!([r, g, b])
                };
                map.insert((*key).clone(), list);
            }
            Value::Object(map)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn written_colors_become_numbers() {
        assert_eq!(parse("#ff0000"), Some([1.0, 0.0, 0.0, 1.0]));
        assert_eq!(parse("#00FF0000"), Some([0.0, 1.0, 0.0, 0.0]));
        assert_eq!(parse("Blanc"), Some([1.0; 4]));
        for wrong in ["#12", "#gggggg", "turquoise profond", "", "#+12345"] {
            assert_eq!(parse(wrong), None, "{wrong}");
        }
        assert!(readings("Sprite", &json!({ "image": "#ff0000" })).is_empty());
        let two = json!({ "base_color": "red", "pattern_color": "#ffffff" });
        assert_eq!(readings("Material3d", &two).len(), 4);
        assert_eq!(
            readings("Sprite", &json!({ "color": "white" }))[0],
            json!({ "color": [1.0, 1.0, 1.0, 1.0] })
        );
    }
}
