//! Cadran rond (`gauge`) : arc rempli selon la valeur, graduations, zone rouge, aiguille.

use glam::Vec2;

use crate::draw::{Color, DrawCmd, Rect};
use crate::font::Font;
use crate::theme::Theme;

/// Graduations d'un cadran, au plus : un pas trop fin s'élargit.
const MAX_TICKS: f64 = 60.0;

/// Aspect d'un cadran.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GaugeLook {
    /// Départ de l'arc, en degrés depuis le haut, sens horaire.
    pub start: f32,
    /// Ouverture de l'arc, en degrés.
    pub sweep: f32,
    /// Épaisseur de l'arc (unités virtuelles).
    pub thickness: f32,
    /// Couleur de la partie remplie et de l'aiguille.
    pub color: Color,
    /// Couleur du reste de l'arc.
    pub track: Color,
    /// Écart entre deux graduations, dans l'unité de la valeur ; 0 : aucune.
    pub step: f64,
    /// Nombre écrit à chaque graduation = valeur / `unit` ; 0 : pas de nombre.
    pub unit: f64,
    /// Début de la zone rouge ; `None` : aucune.
    pub red: Option<f64>,
    /// Aiguille au lieu d'un arc rempli.
    pub needle: bool,
}

/// Part du cadran occupée par `value`, de 0 à 1.
fn part(value: f64, max: f64) -> f32 {
    if max > 0.0 && value.is_finite() {
        (value / max).clamp(0.0, 1.0) as f32
    } else {
        0.0
    }
}

/// Valeurs des graduations de 0 à `max`.
fn ticks(max: f64, step: f64) -> Vec<f64> {
    if !(step > 0.0 && max > 0.0 && max.is_finite()) {
        return Vec::new();
    }
    let step = step * (max / step / MAX_TICKS).ceil().max(1.0);
    let count = (max / step + 1e-6).floor() as u32;
    (0..=count).map(|i| f64::from(i) * step).collect()
}

/// Dessine un cadran dans `rect`.
pub(crate) fn draw(
    out: &mut Vec<DrawCmd>,
    rect: Rect,
    (value, max): (f64, f64),
    look: &GaugeLook,
    theme: &Theme,
    (font, text_size): (&Font, f32),
) {
    let radius = rect.w.min(rect.h) * 0.5;
    if radius <= 2.0 {
        return;
    }
    let center = rect.center();
    let (start, sweep) = (look.start.to_radians(), look.sweep.to_radians());
    let width = look.thickness.clamp(1.0, radius);
    let arc = |out: &mut Vec<DrawCmd>, r: f32, w: f32, from: f32, to: f32, color: Color| {
        if to > from {
            out.push(DrawCmd::Arc {
                center,
                radius: r,
                width: w,
                start: start + sweep * from,
                sweep: sweep * (to - from),
                color,
            });
        }
    };
    let now = part(value, max);
    let red = look.red.map(|r| part(r, max)).filter(|r| *r < 1.0);
    let hot = red.is_some_and(|r| now >= r && now > 0.0);
    arc(out, radius, width, 0.0, red.unwrap_or(1.0), look.track);
    if let Some(red) = red {
        let [r, g, b, _] = theme.error;
        arc(out, radius, width, red, 1.0, [r, g, b, 0.75]);
    }
    let color = if hot { theme.error } else { look.color };
    if !look.needle {
        arc(out, radius, width, 0.0, now, color);
    }
    for value in ticks(max, look.step) {
        let at = part(value, max);
        let in_red = red.is_some_and(|r| at >= r - 1e-4);
        let mark = if in_red { theme.error } else { theme.text };
        let (r, length) = (radius - width - 2.0, (radius * 0.09).max(3.0));
        // Deux unités de large, quel que soit le rayon.
        let half = 1.0 / (r.max(1.0) * sweep.max(0.01));
        arc(out, r, length, at - half, at + half, mark);
        if look.unit > 0.0 {
            let number = value / look.unit;
            let text = format!("{}", (number * 10.0).round() / 10.0);
            let (w, h) = font.measure(&text, text_size);
            let angle = start + sweep * at;
            let middle =
                center + Vec2::new(angle.sin(), -angle.cos()) * (r - length - w.max(h) * 0.5 - 3.0);
            out.push(DrawCmd::Text {
                rect: Rect {
                    x: middle.x - w * 0.5,
                    y: middle.y - h * 0.5,
                    w,
                    h,
                },
                text,
                size: text_size,
                color: mark,
            });
        }
    }
    if look.needle {
        let angle = start + sweep * now;
        let direction = Vec2::new(angle.sin(), -angle.cos());
        let length = radius - width * 0.5;
        out.push(DrawCmd::Shape {
            center: center + direction * length * 0.42,
            size: Vec2::new((radius * 0.035).max(2.5), length * 1.16),
            rotation: angle,
            color,
        });
        let hub = radius * 0.09;
        out.push(DrawCmd::RoundRect {
            rect: Rect {
                x: center.x - hub,
                y: center.y - hub,
                w: hub * 2.0,
                h: hub * 2.0,
            },
            color: theme.text,
            radius: hub,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn graduations_stay_readable() {
        assert_eq!(ticks(4000.0, 1000.0), [0.0, 1000.0, 2000.0, 3000.0, 4000.0]);
        assert_eq!(ticks(250.0, 100.0), [0.0, 100.0, 200.0]);
        assert!(ticks(0.0, 10.0).is_empty() && ticks(100.0, 0.0).is_empty());
        assert!(ticks(1.0e9, 1.0).len() <= 61);
    }

    #[test]
    fn a_strange_value_stays_on_the_dial() {
        assert_eq!(part(50.0, 100.0), 0.5);
        assert_eq!(part(-3.0, 100.0), 0.0);
        assert_eq!(part(300.0, 100.0), 1.0);
        assert_eq!(part(f64::NAN, 100.0), 0.0);
        assert_eq!(part(1.0, 0.0), 0.0);
    }
}
