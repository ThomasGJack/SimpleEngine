//! Widget de carte (phase 144) : minimap ronde ou carrée, carte plein écran.
//!
//! Le widget ne connaît pas le monde : le jeu lui donne chaque image une [`MapView`] (image vue
//! de dessus, centre, cap, repères). Repère d'une carte : X vers la droite, Y vers le haut,
//! en mètres ; pour un monde 3D, le nord est l'axe −Z (`Vec2::new(x, -z)`).

use std::sync::Arc;

use glam::Vec2;

use crate::draw::{Color, DrawCmd, Picture, Rect};
use crate::font::Font;
use crate::theme::Theme;

/// Forme d'un repère.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MapShape {
    /// Point rond.
    #[default]
    Dot,
    /// Carré.
    Square,
    /// Losange (objectif).
    Diamond,
    /// Flèche tournée vers le cap (joueur, véhicule).
    Arrow,
}

/// Un repère sur la carte.
#[derive(Debug, Clone, PartialEq)]
pub struct MapPoint {
    /// Position (m).
    pub position: Vec2,
    /// Cap en radians, 0 = nord, sens horaire (flèches).
    pub heading: f32,
    /// Couleur.
    pub color: Color,
    /// Forme.
    pub shape: MapShape,
    /// Taille en unités virtuelles.
    pub size: f32,
    /// Nom, écrit sous le repère sur une carte (`labels`).
    pub label: String,
    /// Reste collé au bord quand il est hors de la carte (objectif).
    pub edge: bool,
}

/// Image du monde vu de dessus et rectangle qu'elle couvre.
#[derive(Debug, Clone, PartialEq)]
pub struct MapGround {
    /// Pixels, nord en haut.
    pub picture: Arc<Picture>,
    /// Coin sud-ouest (m).
    pub min: Vec2,
    /// Coin nord-est (m).
    pub max: Vec2,
}

/// Ce que montre une carte pendant une image.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MapView {
    /// Fond (absent : couleur unie).
    pub ground: Option<MapGround>,
    /// Point du monde au centre du cadre.
    pub center: Vec2,
    /// Cap placé vers le haut du cadre (0 = nord en haut).
    pub heading: f32,
    /// Distance du centre au bord le plus proche (m).
    pub range: f32,
    /// Repères, du plus loin au plus proche de l'œil.
    pub points: Vec<MapPoint>,
}

impl MapView {
    /// Position dans le cadre, depuis son centre, en fraction de la distance au bord le plus
    /// proche (Y vers le bas).
    #[must_use]
    pub fn project(&self, world: Vec2) -> Vec2 {
        let d = (world - self.center) / self.range.max(0.01);
        let (sin, cos) = self.heading.sin_cos();
        // Le cap se retrouve en haut : rotation anti-horaire de l'angle du cap.
        let x = d.x * cos - d.y * sin;
        let y = d.x * sin + d.y * cos;
        Vec2::new(x, -y)
    }

    /// Point du monde sous un point du cadre (inverse de [`MapView::project`]).
    #[must_use]
    pub fn unproject(&self, local: Vec2) -> Vec2 {
        let (x, y) = (local.x, -local.y);
        let (sin, cos) = self.heading.sin_cos();
        self.center + Vec2::new(x * cos + y * sin, -x * sin + y * cos) * self.range.max(0.01)
    }
}

/// Aspect d'une carte.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MapLook {
    /// Cadre rond (minimap) au lieu d'un rectangle.
    pub round: bool,
    /// Écrit les noms des repères.
    pub labels: bool,
}

/// Dessine une carte dans `rect`.
pub(crate) fn draw(
    out: &mut Vec<DrawCmd>,
    rect: Rect,
    view: &MapView,
    look: MapLook,
    theme: &Theme,
    (font, text_size): (&Font, f32),
) {
    let half = rect.w.min(rect.h) * 0.5;
    if half <= 1.0 {
        return;
    }
    let radius = if look.round {
        half
    } else {
        theme.panel_radius.min(half)
    };
    let border = 2.0;
    let fill = |out: &mut Vec<DrawCmd>, rect: Rect, color: Color, radius: f32| {
        out.push(DrawCmd::RoundRect {
            rect,
            color,
            radius,
        });
    };
    fill(out, rect, theme.border, radius);
    let inner = rect.inset(border);
    let inner_radius = (radius - border).max(0.0);
    fill(out, inner, theme.bg, inner_radius);
    let reach = half - border;
    if let Some(ground) = &view.ground {
        let span = (ground.max - ground.min).max(Vec2::splat(0.01));
        let c = (view.center - ground.min) / span;
        // Demi-taille du cadre, en mètres puis en fraction de l'image.
        let meters = Vec2::new(inner.w, inner.h) * 0.5 / reach * view.range.max(0.01);
        // Une image tournée dans un cadre non carré se déformerait : le rapport reste celui du
        // monde, car l'image couvre un carré du monde.
        let e = meters / span;
        out.push(DrawCmd::Picture {
            rect: inner,
            picture: Arc::clone(&ground.picture),
            uv: [c.x - e.x, 1.0 - c.y - e.y, c.x + e.x, 1.0 - c.y + e.y],
            rotation: view.heading,
            radius: inner_radius,
        });
    }
    let middle = rect.center();
    // Rectangle : le repère de bord suit les côtés ; rond : le cercle.
    let limit = Vec2::new(inner.w, inner.h) * 0.5 / reach;
    for point in &view.points {
        let mut p = view.project(point.position);
        let margin = (point.size * 0.5 + 2.0) / reach;
        let inside = if look.round {
            p.length() <= 1.0 - margin
        } else {
            p.x.abs() <= limit.x - margin && p.y.abs() <= limit.y - margin
        };
        if !inside {
            if !point.edge {
                continue;
            }
            p = if look.round {
                p.normalize_or_zero() * (1.0 - margin)
            } else {
                let k = ((limit.x - margin) / p.x.abs().max(1e-6))
                    .min((limit.y - margin) / p.y.abs().max(1e-6));
                p * k.min(1.0)
            };
        }
        let at = middle + p * reach;
        marker(out, at, point, view.heading, theme);
        if look.labels && !point.label.is_empty() && inside {
            let (w, h) = font.measure(&point.label, text_size);
            let zone = Rect {
                x: at.x - w * 0.5,
                y: at.y + point.size * 0.5 + 2.0,
                w,
                h,
            };
            let back = Rect {
                x: zone.x - 5.0,
                y: zone.y - 1.0,
                w: w + 10.0,
                h: h + 2.0,
            };
            let [r, g, b, _] = theme.bg;
            fill(out, back, [r, g, b, 0.75], 4.0);
            out.push(DrawCmd::Text {
                rect: zone,
                text: point.label.clone(),
                size: text_size,
                color: theme.text,
            });
        }
    }
    if view.heading.abs() > 1e-4 || look.round {
        north(out, middle, reach, limit, view.heading, look.round, theme);
    }
}

/// Petit trait accent vers le nord, sur le bord du cadre.
fn north(
    out: &mut Vec<DrawCmd>,
    middle: Vec2,
    reach: f32,
    limit: Vec2,
    heading: f32,
    round: bool,
    theme: &Theme,
) {
    // Le nord tourne à l'opposé du joueur.
    let direction = Vec2::new(-heading.sin(), -heading.cos());
    let k = if round {
        1.0
    } else {
        (limit.x / direction.x.abs().max(1e-6)).min(limit.y / direction.y.abs().max(1e-6))
    };
    out.push(DrawCmd::Shape {
        center: middle + direction * (reach * k - 5.0),
        size: Vec2::new(4.0, 10.0),
        rotation: -heading,
        color: theme.accent,
    });
}

fn marker(out: &mut Vec<DrawCmd>, at: Vec2, point: &MapPoint, heading: f32, theme: &Theme) {
    let s = point.size;
    let [r, g, b, _] = theme.bg;
    let outline = [r, g, b, 0.9];
    let square = |size: f32| Rect {
        x: at.x - size * 0.5,
        y: at.y - size * 0.5,
        w: size,
        h: size,
    };
    match point.shape {
        MapShape::Dot => {
            for (size, color) in [(s + 3.0, outline), (s, point.color)] {
                out.push(DrawCmd::RoundRect {
                    rect: square(size),
                    color,
                    radius: size * 0.5,
                });
            }
        }
        MapShape::Square => {
            for (size, color) in [(s + 3.0, outline), (s, point.color)] {
                out.push(DrawCmd::RoundRect {
                    rect: square(size),
                    color,
                    radius: 2.0,
                });
            }
        }
        MapShape::Diamond => {
            for (size, color) in [(s + 3.0, outline), (s, point.color)] {
                out.push(DrawCmd::Shape {
                    center: at,
                    size: Vec2::splat(size * 0.75),
                    rotation: std::f32::consts::FRAC_PI_4,
                    color,
                });
            }
        }
        MapShape::Arrow => {
            // Deux traits en chevron, pointe vers le cap.
            let turn = point.heading - heading;
            let (sin, cos) = turn.sin_cos();
            let place = |v: Vec2| at + Vec2::new(v.x * cos - v.y * sin, v.x * sin + v.y * cos);
            for (grow, color) in [(3.0, outline), (0.0, point.color)] {
                for side in [-1.0_f32, 1.0] {
                    out.push(DrawCmd::Shape {
                        center: place(Vec2::new(side * s * 0.21, 0.0)),
                        size: Vec2::new(s * 0.34 + grow, s * 0.95 + grow),
                        rotation: turn - side * 0.42,
                        color,
                    });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::FRAC_PI_2;

    fn close(a: Vec2, b: Vec2) {
        assert!(a.distance(b) < 1e-4, "{a} ≠ {b}");
    }

    #[test]
    fn the_heading_points_up() {
        let mut view = MapView {
            center: Vec2::new(10.0, 5.0),
            range: 50.0,
            ..MapView::default()
        };
        // Nord en haut : 50 m au nord touche le bord haut, l'est est à droite.
        close(view.project(Vec2::new(10.0, 55.0)), Vec2::new(0.0, -1.0));
        close(view.project(Vec2::new(60.0, 5.0)), Vec2::new(1.0, 0.0));
        // Le joueur regarde l'est : l'est passe en haut, le nord à gauche.
        view.heading = FRAC_PI_2;
        close(view.project(Vec2::new(60.0, 5.0)), Vec2::new(0.0, -1.0));
        close(view.project(Vec2::new(10.0, 55.0)), Vec2::new(-1.0, 0.0));
        let p = Vec2::new(23.0, -7.0);
        close(view.unproject(view.project(p)), p);
    }
}
