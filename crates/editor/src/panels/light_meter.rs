//! Luxmètre de la vue 3D (phase 186) : allumé par le menu Affichage, un clic donne la lumière
//! reçue à cet endroit. Même mesure que l'outil MCP `light_measure`. Éteint, rien ne tourne.

use egui::{Align2, CornerRadius, FontId, Rect, Stroke, Vec2};
use glam::Vec3;
use se_ecs::{LightProbeRequest, LightReading};

use super::Viewer;
use crate::theme::color;

/// Relevés gardés à l'écran ; le plus ancien s'efface.
const SHOWN: usize = 6;

/// Luxmètre : allumé ou non, et derniers relevés.
#[derive(Default)]
pub struct LightMeterTool {
    on: bool,
    readings: Vec<LightReading>,
    message: String,
}

impl LightMeterTool {
    pub(super) fn toggle(&mut self) {
        *self = Self {
            on: !self.on,
            ..Self::default()
        };
    }

    pub(super) fn on(&self) -> bool {
        self.on
    }
}

/// Texte d'un relevé : l'éclairement, ses deux parts et la luminance.
fn lines(r: &LightReading) -> [String; 2] {
    let number = |v: f32| {
        if v < 10.0 {
            format!("{v:.1}")
        } else {
            format!("{v:.0}")
        }
    };
    [
        format!("{} lux · {} cd/m²", number(r.lux), number(r.luminance)),
        format!(
            "{} directs, {} par rebonds",
            number(r.direct_lux),
            number(r.bounce_lux)
        ),
    ]
}

impl Viewer<'_> {
    pub(super) fn measure_click(&mut self, response: &egui::Response, rect: Rect) {
        let Some(pos) = response
            .interact_pointer_pos()
            .filter(|_| response.clicked())
        else {
            return;
        };
        let (from, toward) = self.viewport.ray(rect, pos);
        let world = |p: Vec3| (p.as_dvec3() + self.viewport.origin).as_vec3().to_array();
        let request = LightProbeRequest {
            at: world(from + toward.normalize_or(Vec3::NEG_Z)),
            eye: Some(world(from)),
            ..LightProbeRequest::default()
        };
        let tool = &mut self.ui_state.light_meter;
        match self.state.measure_light(request) {
            Ok(reading) => {
                tool.message.clear();
                if tool.readings.len() >= SHOWN {
                    tool.readings.remove(0);
                }
                tool.readings.push(reading);
            }
            Err(e) => tool.message = e,
        }
    }

    pub(super) fn draw_light_meter(&self, painter: &egui::Painter, rect: Rect) {
        let tool = &self.ui_state.light_meter;
        if !tool.on {
            return;
        }
        let label = |at: egui::Pos2, anchor: Align2, text: String| {
            let galley = painter.layout_no_wrap(text, FontId::proportional(13.0), color::text());
            let area = anchor.anchor_size(at, galley.size() + Vec2::splat(12.0));
            painter.rect_filled(area, CornerRadius::same(6), color::app_bg());
            painter.galley(area.min + Vec2::splat(6.0), galley, color::text());
        };
        for r in &tool.readings {
            let near = (Vec3::from(r.position).as_dvec3() - self.viewport.origin).as_vec3();
            if let Some(p) = self.viewport.project(rect, near) {
                painter.circle(p, 5.0, color::accent(), Stroke::new(1.5, color::text()));
                let at = p + Vec2::new(10.0, 0.0);
                label(at, Align2::LEFT_CENTER, lines(r).join("\n"));
            }
        }
        let help = if tool.message.is_empty() {
            "Luxmètre : cliquer un endroit à mesurer"
        } else {
            &tool.message
        };
        let at = rect.center_top() + Vec2::new(0.0, 12.0);
        label(at, Align2::CENTER_TOP, help.to_owned());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reading_keeps_a_digit_only_when_it_is_small() {
        let r = LightReading {
            lux: 1756.4,
            direct_lux: 666.0,
            bounce_lux: 1090.4,
            luminance: 0.32,
            ..LightReading::default()
        };
        assert_eq!(lines(&r)[0], "1756 lux · 0.3 cd/m²");
        assert_eq!(lines(&r)[1], "666 directs, 1090 par rebonds");
    }
}
