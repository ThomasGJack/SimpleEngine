//! Lumière précalculée du décor fixe, lancée par le menu Affichage. Même calcul que l'outil MCP
//! `light_bake`, par tranches courtes : l'éditeur reste utilisable. Éteint, rien ne tourne.

use egui::{Align2, CornerRadius, FontId, Rect, Vec2};
use se_ecs::{LightBake, LightBakeOrder, LightBakeQuality, LightBakeState};

use super::Viewer;
use crate::state::{EditorState, PlayMode, Severity};
use crate::theme::color;

/// Calcul entre deux images de l'éditeur (s).
const SLICE: f32 = 0.5;

/// Calcul en cours.
pub(crate) struct LightBakeJob {
    order: LightBakeOrder,
    done: f32,
}

/// Bilan d'un calcul fini, pour la console.
fn summary(state: &LightBakeState) -> String {
    let left_out = match state.left_out {
        0 => String::new(),
        1 => " ; 1 objet mobile laissé de côté".to_owned(),
        n => format!(" ; {n} objets mobiles laissés de côté"),
    };
    format!(
        "Lumière du décor précalculée en {:.0} s : {} objets, {:.1} Mo, fichier « {} »{left_out}",
        state.seconds, state.still, state.megabytes, state.file
    )
}

impl EditorState {
    /// Lance le calcul, ou l'arrête s'il tourne.
    pub fn toggle_light_bake(&mut self) {
        if self.light_bake.take().is_some() {
            self.say(Severity::Info, "Calcul de la lumière arrêté");
            return;
        }
        if self.mode() != PlayMode::Edit {
            self.say(
                Severity::Warn,
                "Arrête la partie avant de précalculer la lumière",
            );
            return;
        }
        let file = se_mcp::light_file(&mut self.engine, &self.assets_root);
        self.light_bake = Some(LightBakeJob {
            order: LightBakeOrder {
                file,
                quality: LightBakeQuality::Normal,
                max_megabytes: se_mcp::LIGHT_MEGABYTES,
                seconds: SLICE,
                ..LightBakeOrder::default()
            },
            done: 0.0,
        });
    }

    /// Avancement du calcul, de 0 à 1 ; `None` si rien ne tourne.
    #[must_use]
    pub fn light_bake_progress(&self) -> Option<f32> {
        self.light_bake.as_ref().map(|job| job.done)
    }

    /// Une tranche de calcul.
    pub(crate) fn light_bake_step(&mut self) {
        let Some(mut job) = self.light_bake.take() else {
            return;
        };
        if self.mode() != PlayMode::Edit {
            self.say(
                Severity::Info,
                "Calcul de la lumière arrêté par le lancement de la partie",
            );
            return;
        }
        match self.bake_slice(job.order.clone()) {
            Ok(state) if state.finished => {
                if let Some(command) = se_mcp::light_command(&mut self.engine, &state.file) {
                    self.execute(command);
                }
                self.say(Severity::Info, summary(&state));
            }
            Ok(state) => {
                job.done = state.done;
                self.light_bake = Some(job);
            }
            Err(e) => self.say(Severity::Error, e),
        }
    }

    fn bake_slice(&mut self, order: LightBakeOrder) -> Result<LightBakeState, String> {
        self.engine.world.insert_resource(LightBake {
            order: Some(order),
            answer: None,
        });
        self.capture_light();
        self.engine
            .world
            .remove_resource::<LightBake>()
            .and_then(|bake| bake.answer)
            .unwrap_or_else(|| Err("le calcul de la lumière n'a rien répondu".to_owned()))
    }
}

impl Viewer<'_> {
    pub(super) fn draw_light_bake(&self, painter: &egui::Painter, rect: Rect) {
        let Some(done) = self.state.light_bake_progress() else {
            return;
        };
        painter.ctx().request_repaint();
        let text = format!("Lumière du décor : {:.0} %", done * 100.0);
        let galley = painter.layout_no_wrap(text, FontId::proportional(13.0), color::text());
        let at = rect.center_bottom() - Vec2::new(0.0, 16.0);
        let area = Align2::CENTER_BOTTOM.anchor_size(at, galley.size() + Vec2::new(24.0, 18.0));
        painter.rect_filled(area, CornerRadius::same(6), color::app_bg());
        painter.galley(area.min + Vec2::new(12.0, 6.0), galley, color::text());
        let mut bar = area.shrink2(Vec2::new(12.0, 0.0));
        bar.min.y = area.max.y - 7.0;
        bar.max.y = area.max.y - 4.0;
        painter.rect_filled(bar, CornerRadius::same(1), color::border());
        bar.max.x = bar.min.x + bar.width() * done.clamp(0.0, 1.0);
        painter.rect_filled(bar, CornerRadius::same(1), color::accent());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_summary_says_what_was_left_out() {
        let mut state = LightBakeState {
            file: "lumiere/decor.selight".to_owned(),
            still: 12,
            seconds: 31.4,
            megabytes: 2.04,
            ..LightBakeState::default()
        };
        assert!(summary(&state).ends_with("12 objets, 2.0 Mo, fichier « lumiere/decor.selight »"));
        state.left_out = 3;
        assert!(summary(&state).ends_with("3 objets mobiles laissés de côté"));
    }
}
