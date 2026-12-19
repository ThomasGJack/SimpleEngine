//! Outils de dessin : crayon, gomme, ligne, rectangle, cercle/ellipse, remplissage, pipette,
//! symétrie. Le pixel art pose des couleurs franches : un outil remplace les pixels (pas de
//! mélange), la gomme pose du transparent.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::{Canvas, PixelError, Rgba};

/// Symétrie appliquée à chaque pixel posé.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Symmetry {
    /// Miroir gauche ↔ droite (axe vertical au centre de l'image).
    #[serde(default)]
    pub mirror_x: bool,
    /// Miroir haut ↔ bas (axe horizontal au centre de l'image).
    #[serde(default)]
    pub mirror_y: bool,
}

/// Pinceau : pose les pixels avec la symétrie choisie.
pub struct Brush<'a> {
    canvas: &'a mut Canvas,
    color: Rgba,
    symmetry: Symmetry,
    /// Nombre de pixels réellement modifiés.
    pub changed: usize,
}

impl<'a> Brush<'a> {
    /// Pinceau de couleur `color` (transparent = gomme).
    pub fn new(canvas: &'a mut Canvas, color: Rgba, symmetry: Symmetry) -> Self {
        Self {
            canvas,
            color,
            symmetry,
            changed: 0,
        }
    }

    fn mirrors(&self, x: i32, y: i32) -> Vec<(i32, i32)> {
        let (w, h) = (self.canvas.width() as i32, self.canvas.height() as i32);
        let mut points = vec![(x, y)];
        if self.symmetry.mirror_x {
            points.push((w - 1 - x, y));
        }
        if self.symmetry.mirror_y {
            points.extend(points.clone().into_iter().map(|(px, _)| (px, h - 1 - y)));
        }
        points.sort_unstable();
        points.dedup();
        points
    }

    /// Crayon / gomme : un pixel.
    pub fn plot(&mut self, x: i32, y: i32) {
        for (px, py) in self.mirrors(x, y) {
            if self.canvas.set(px, py, self.color) {
                self.changed += 1;
            }
        }
    }

    /// Ligne de Bresenham (extrémités comprises).
    pub fn line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32) {
        let (dx, dy) = ((x1 - x0).abs(), -(y1 - y0).abs());
        let (sx, sy) = (if x0 < x1 { 1 } else { -1 }, if y0 < y1 { 1 } else { -1 });
        let (mut x, mut y, mut err) = (x0, y0, dx + dy);
        loop {
            self.plot(x, y);
            if x == x1 && y == y1 {
                break;
            }
            let e2 = 2 * err;
            if e2 >= dy {
                err += dy;
                x += sx;
            }
            if e2 <= dx {
                err += dx;
                y += sy;
            }
        }
    }

    /// Rectangle de coin haut gauche (x, y), plein ou contour.
    pub fn rect(&mut self, x: i32, y: i32, w: i32, h: i32, filled: bool) {
        if w <= 0 || h <= 0 {
            return;
        }
        let (x1, y1) = (x + w - 1, y + h - 1);
        if filled {
            for py in y..=y1 {
                for px in x..=x1 {
                    self.plot(px, py);
                }
            }
        } else {
            self.line(x, y, x1, y);
            self.line(x, y1, x1, y1);
            self.line(x, y, x, y1);
            self.line(x1, y, x1, y1);
        }
    }

    /// Ellipse de centre (cx, cy) et de rayons (rx, ry) en pixels, pleine ou contour.
    /// Un rayon 0 donne une ligne ; rx = ry donne un cercle.
    pub fn ellipse(&mut self, cx: i32, cy: i32, rx: i32, ry: i32, filled: bool) {
        let (rx, ry) = (rx.max(0), ry.max(0));
        let inside = |x: i32, y: i32| -> bool {
            let fx = f64::from(x - cx) / (f64::from(rx) + 0.5);
            let fy = f64::from(y - cy) / (f64::from(ry) + 0.5);
            fx * fx + fy * fy <= 1.0
        };
        for y in cy - ry..=cy + ry {
            for x in cx - rx..=cx + rx {
                if !inside(x, y) {
                    continue;
                }
                let edge = !inside(x - 1, y)
                    || !inside(x + 1, y)
                    || !inside(x, y - 1)
                    || !inside(x, y + 1);
                if filled || edge {
                    self.plot(x, y);
                }
            }
        }
    }

    /// Pot de peinture : remplace la zone contiguë (4 voisins) de même couleur que (x, y).
    pub fn fill(&mut self, x: i32, y: i32) {
        for (sx, sy) in self.mirrors(x, y) {
            self.fill_one(sx, sy);
        }
    }

    fn fill_one(&mut self, x: i32, y: i32) {
        let Some(target) = self.canvas.get(x, y) else {
            return;
        };
        let color = self.color.normalized();
        if target == color {
            return;
        }
        let mut stack = vec![(x, y)];
        while let Some((px, py)) = stack.pop() {
            if self.canvas.get(px, py) != Some(target) {
                continue;
            }
            self.canvas.set(px, py, color);
            self.changed += 1;
            stack.extend([(px + 1, py), (px - 1, py), (px, py + 1), (px, py - 1)]);
        }
    }
}

/// Pipette : couleur du pixel (x, y).
///
/// # Errors
/// [`PixelError::BadArgument`] hors de l'image.
pub fn pick(canvas: &Canvas, x: i32, y: i32) -> Result<Rgba, PixelError> {
    canvas.get(x, y).ok_or_else(|| {
        PixelError::BadArgument(format!(
            "pixel ({x}, {y}) hors de l'image {}×{}",
            canvas.width(),
            canvas.height()
        ))
    })
}

fn default_true() -> bool {
    true
}

/// Une opération de dessin, telle que l'écrit l'outil MCP `sprite_draw` (JSON).
///
/// Coordonnées en pixels, origine en haut à gauche. `color` absent ou `"transparent"`
/// = gomme.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum DrawOp {
    /// Crayon : liste de pixels `[[x, y], …]`.
    Pixels {
        /// Points.
        points: Vec<[i32; 2]>,
        /// Couleur.
        #[serde(default)]
        color: Option<Rgba>,
    },
    /// Ligne.
    Line {
        /// Départ.
        from: [i32; 2],
        /// Arrivée.
        to: [i32; 2],
        /// Couleur.
        #[serde(default)]
        color: Option<Rgba>,
    },
    /// Rectangle, coin haut gauche + taille.
    Rect {
        /// Gauche.
        x: i32,
        /// Haut.
        y: i32,
        /// Largeur.
        w: i32,
        /// Hauteur.
        h: i32,
        /// Plein (défaut) ou contour.
        #[serde(default = "default_true")]
        filled: bool,
        /// Couleur.
        #[serde(default)]
        color: Option<Rgba>,
    },
    /// Cercle.
    Circle {
        /// Centre.
        center: [i32; 2],
        /// Rayon en pixels.
        radius: i32,
        /// Plein (défaut) ou contour.
        #[serde(default = "default_true")]
        filled: bool,
        /// Couleur.
        #[serde(default)]
        color: Option<Rgba>,
    },
    /// Ellipse.
    Ellipse {
        /// Centre.
        center: [i32; 2],
        /// Rayons horizontal et vertical.
        radii: [i32; 2],
        /// Plein (défaut) ou contour.
        #[serde(default = "default_true")]
        filled: bool,
        /// Couleur.
        #[serde(default)]
        color: Option<Rgba>,
    },
    /// Pot de peinture.
    Fill {
        /// Pixel de départ.
        at: [i32; 2],
        /// Couleur.
        #[serde(default)]
        color: Option<Rgba>,
    },
    /// Effacer tout le calque.
    Clear,
    /// Bloc de pixels écrit en texte : une chaîne par ligne, un caractère par pixel,
    /// `.` = ne pas toucher, sinon la couleur associée dans `colors`.
    /// Ex. `{"op": "rows", "x": 0, "y": 0, "rows": [".11.", "1221"], "colors": {"1": "#000", "2": "#f00"}}`.
    Rows {
        /// Gauche du bloc.
        #[serde(default)]
        x: i32,
        /// Haut du bloc.
        #[serde(default)]
        y: i32,
        /// Lignes du bloc.
        rows: Vec<String>,
        /// Couleur de chaque caractère (« transparent » pour effacer).
        colors: BTreeMap<String, Rgba>,
    },
}

impl DrawOp {
    /// Applique l'opération. Renvoie le nombre de pixels modifiés.
    ///
    /// # Errors
    /// [`PixelError::BadArgument`] (caractère de `rows` sans couleur, rayon négatif…).
    pub fn apply(&self, canvas: &mut Canvas, symmetry: Symmetry) -> Result<usize, PixelError> {
        let color_of = |c: &Option<Rgba>| c.unwrap_or(Rgba::TRANSPARENT);
        let changed = match self {
            Self::Pixels { points, color } => {
                let mut b = Brush::new(canvas, color_of(color), symmetry);
                for [x, y] in points {
                    b.plot(*x, *y);
                }
                b.changed
            }
            Self::Line { from, to, color } => {
                let mut b = Brush::new(canvas, color_of(color), symmetry);
                b.line(from[0], from[1], to[0], to[1]);
                b.changed
            }
            Self::Rect {
                x,
                y,
                w,
                h,
                filled,
                color,
            } => {
                let mut b = Brush::new(canvas, color_of(color), symmetry);
                b.rect(*x, *y, *w, *h, *filled);
                b.changed
            }
            Self::Circle {
                center,
                radius,
                filled,
                color,
            } => {
                if *radius < 0 {
                    return Err(PixelError::BadArgument(format!(
                        "rayon {radius} invalide (≥ 0 attendu)"
                    )));
                }
                let mut b = Brush::new(canvas, color_of(color), symmetry);
                b.ellipse(center[0], center[1], *radius, *radius, *filled);
                b.changed
            }
            Self::Ellipse {
                center,
                radii,
                filled,
                color,
            } => {
                let mut b = Brush::new(canvas, color_of(color), symmetry);
                b.ellipse(center[0], center[1], radii[0], radii[1], *filled);
                b.changed
            }
            Self::Fill { at, color } => {
                let mut b = Brush::new(canvas, color_of(color), symmetry);
                b.fill(at[0], at[1]);
                b.changed
            }
            Self::Clear => {
                let before = canvas.pixels().iter().filter(|p| p.alpha() > 0).count();
                canvas.fill(Rgba::TRANSPARENT);
                before
            }
            Self::Rows { x, y, rows, colors } => {
                let mut map = BTreeMap::new();
                for (key, color) in colors {
                    let mut chars = key.chars();
                    match (chars.next(), chars.next()) {
                        (Some(c), None) if c != '.' => {
                            map.insert(c, *color);
                        }
                        _ => {
                            return Err(PixelError::BadArgument(format!(
                                "rows : clé de couleur « {key} » invalide (un seul caractère, autre que « . »)"
                            )));
                        }
                    }
                }
                let mut changed = 0;
                for (dy, row) in rows.iter().enumerate() {
                    for (dx, ch) in row.chars().enumerate() {
                        if ch == '.' || ch == ' ' {
                            continue;
                        }
                        let Some(color) = map.get(&ch) else {
                            let known: String = map.keys().collect();
                            return Err(PixelError::BadArgument(format!(
                                "rows : ligne {dy}, colonne {dx} : caractère « {ch} » sans couleur ; caractères définis : « {known} » (« . » = ne pas toucher)"
                            )));
                        };
                        let mut b = Brush::new(canvas, *color, symmetry);
                        b.plot(x + dx as i32, y + dy as i32);
                        changed += b.changed;
                    }
                }
                changed
            }
        };
        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: Rgba = Rgba::rgb(255, 0, 0);

    fn count(c: &Canvas, color: Rgba) -> usize {
        c.pixels().iter().filter(|p| **p == color).count()
    }

    #[test]
    fn line_rect_ellipse_fill() {
        let mut c = Canvas::new(16, 16);
        let mut b = Brush::new(&mut c, R, Symmetry::default());
        b.line(0, 0, 15, 15);
        assert_eq!(b.changed, 16);
        b.rect(2, 2, 4, 3, false);
        b.ellipse(8, 8, 3, 3, true);
        let _ = b.changed;
        assert_eq!(c.get(5, 4), Some(R));
        assert_eq!(c.get(8, 5), Some(R));
        assert_eq!(c.get(8, 12), None.or(Some(Rgba::TRANSPARENT)));
        let mut c = Canvas::new(8, 8);
        let mut b = Brush::new(&mut c, R, Symmetry::default());
        b.rect(0, 0, 8, 8, false);
        b.color = Rgba::WHITE;
        b.fill(3, 3);
        let _ = b.changed;
        assert_eq!(count(&c, Rgba::WHITE), 36);
        assert_eq!(count(&c, R), 28);
        assert_eq!(pick(&c, 0, 0).unwrap(), R);
        assert!(pick(&c, 9, 0).is_err());
    }

    #[test]
    fn symmetry_mirrors_points() {
        let mut c = Canvas::new(8, 8);
        let sym = Symmetry {
            mirror_x: true,
            mirror_y: true,
        };
        Brush::new(&mut c, R, sym).plot(1, 2);
        for (x, y) in [(1, 2), (6, 2), (1, 5), (6, 5)] {
            assert_eq!(c.get(x, y), Some(R), "({x}, {y})");
        }
        assert_eq!(count(&c, R), 4);
    }

    #[test]
    fn ops_from_json_and_rows_errors() {
        let ops: Vec<DrawOp> = serde_json::from_str(
            r##"[
              {"op": "rect", "x": 0, "y": 0, "w": 4, "h": 4, "color": "#f00"},
              {"op": "rows", "x": 1, "y": 1, "rows": ["ab", "b."], "colors": {"a": "#fff", "b": "transparent"}},
              {"op": "pixels", "points": [[3, 3]]}
            ]"##,
        )
        .unwrap();
        let mut c = Canvas::new(4, 4);
        for op in &ops {
            op.apply(&mut c, Symmetry::default()).unwrap();
        }
        assert_eq!(c.get(1, 1), Some(Rgba::WHITE));
        assert_eq!(c.get(2, 1), Some(Rgba::TRANSPARENT));
        assert_eq!(c.get(2, 2), Some(R));
        assert_eq!(c.get(3, 3), Some(Rgba::TRANSPARENT));
        let bad: DrawOp =
            serde_json::from_str(r##"{"op": "rows", "rows": ["x"], "colors": {"a": "#fff"}}"##)
                .unwrap();
        let err = bad
            .apply(&mut c, Symmetry::default())
            .unwrap_err()
            .to_string();
        assert!(err.contains("« x »") && err.contains("« a »"), "{err}");
    }
}
