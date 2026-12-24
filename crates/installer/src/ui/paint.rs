//! Peintre logiciel : `tiny-skia` pour les formes, `ab_glyph` pour le texte.
//! Toutes les coordonnées sont **logiques** ; l'échelle de l'écran est appliquée ici.
//! [`Painter::alpha`] et [`Painter::offset`] s'appliquent à tout ce qui est dessiné ensuite : un
//! groupe entier apparaît ou glisse sans que ses éléments le sachent.

use std::cell::RefCell;
use std::collections::HashMap;

use ab_glyph::{Font as _, FontVec, PxScale, ScaleFont, VariableFont};
use tiny_skia::{
    Color, FillRule, GradientStop, LineCap, LineJoin, Paint, PathBuilder, Pixmap, PixmapPaint,
    Point, RadialGradient, Rect, SpreadMode, Stroke, Transform,
};

use crate::error::{Result, SetupError};

/// Rectangle logique.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct R {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl R {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn contains(&self, p: (f32, f32)) -> bool {
        p.0 >= self.x && p.0 < self.x + self.w && p.1 >= self.y && p.1 < self.y + self.h
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn cx(&self) -> f32 {
        self.x + self.w / 2.0
    }
    pub fn cy(&self) -> f32 {
        self.y + self.h / 2.0
    }
    pub fn inset(&self, d: f32) -> Self {
        Self::new(self.x + d, self.y + d, self.w - 2.0 * d, self.h - 2.0 * d)
    }
}

/// Graisse de police.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Weight {
    Regular,
    Medium,
    SemiBold,
    Bold,
    ExtraBold,
    /// JetBrains Mono (chemins, tailles, journal).
    Mono,
    /// Chakra Petch Bold : la police du logo « SimpleEngine ».
    Brand,
}

/// Les polices embarquées (Manrope variable + JetBrains Mono, licence OFL).
pub struct Fonts {
    manrope: Vec<FontVec>,
    mono: FontVec,
    brand: FontVec,
    /// Icône officielle (tuile SE) en 256 et 64 px.
    logo: [Pixmap; 2],
    /// Lettres déjà dessinées : une animation réécrit les mêmes à chaque image.
    glyphs: RefCell<HashMap<GlyphKey, Glyph>>,
}

/// Graisse, lettre, taille, position dans le pixel (quarts, en x et en y).
type GlyphKey = (Weight, u16, u32, u8, u8);

/// Lettre dessinée : décalage depuis la plume, taille et couverture de chaque pixel.
struct Glyph {
    x: i32,
    y: i32,
    w: usize,
    cover: Vec<u8>,
}

/// Au-delà, le cache repart de zéro (l'écran a changé d'échelle plusieurs fois).
const MAX_GLYPHS: usize = 4000;

fn draw_glyph(font: &FontVec, id: ab_glyph::GlyphId, px: f32, dx: f32, dy: f32) -> Glyph {
    let glyph = id.with_scale_and_position(PxScale::from(px), ab_glyph::point(dx, dy));
    let Some(outline) = font.outline_glyph(glyph) else {
        return Glyph {
            x: 0,
            y: 0,
            w: 0,
            cover: Vec::new(),
        };
    };
    let b = outline.px_bounds();
    let (w, h) = (b.width() as usize, b.height() as usize);
    let mut cover = vec![0; w * h];
    outline.draw(|x, y, c| {
        if let Some(d) = cover.get_mut(y as usize * w + x as usize) {
            *d = (c.clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    });
    Glyph {
        x: b.min.x as i32,
        y: b.min.y as i32,
        w,
        cover,
    }
}

const MANROPE: &[u8] = include_bytes!("../../../../assets/fonts/Manrope.ttf");
const MONO: &[u8] = include_bytes!("../../assets/JetBrainsMono-Regular.ttf");
const BRAND: &[u8] = include_bytes!("../../../../assets/branding/police/ChakraPetch-Bold.ttf");
const LOGO_64: &[u8] =
    include_bytes!("../../../../assets/branding/png/icone_tuile/icone_tuile_64.png");

impl Fonts {
    /// Charge les polices embarquées.
    pub fn load() -> Result<Self> {
        let mut manrope = Vec::new();
        for w in [400.0, 500.0, 600.0, 700.0, 800.0] {
            let mut f = FontVec::try_from_vec(MANROPE.to_vec())
                .map_err(|e| SetupError::System(format!("police Manrope illisible : {e}")))?;
            f.set_variation(b"wght", w);
            manrope.push(f);
        }
        let mono = FontVec::try_from_vec(MONO.to_vec())
            .map_err(|e| SetupError::System(format!("police JetBrains Mono illisible : {e}")))?;
        let brand = FontVec::try_from_vec(BRAND.to_vec())
            .map_err(|e| SetupError::System(format!("police Chakra Petch illisible : {e}")))?;
        let logo = [decode_image(crate::ICON_PNG)?, decode_image(LOGO_64)?];
        Ok(Self {
            manrope,
            mono,
            brand,
            logo,
            glyphs: RefCell::default(),
        })
    }

    fn get(&self, w: Weight) -> &FontVec {
        let i = match w {
            Weight::Regular => 0,
            Weight::Medium => 1,
            Weight::SemiBold => 2,
            Weight::Bold => 3,
            Weight::ExtraBold => 4,
            Weight::Mono => return &self.mono,
            Weight::Brand => return &self.brand,
        };
        &self.manrope[i]
    }
}

/// Le peintre : une image en pixels physiques et l'échelle logique → physique.
pub struct Painter<'f> {
    pub pixmap: Pixmap,
    pub scale: f32,
    /// Opacité de ce qui est dessiné ensuite (0 à 1).
    pub alpha: f32,
    /// Décalage de ce qui est dessiné ensuite.
    pub offset: (f32, f32),
    fonts: &'f Fonts,
}

fn rrect_path(r: R, rad: f32) -> Option<tiny_skia::Path> {
    let rad = rad.min(r.w / 2.0).min(r.h / 2.0).max(0.0);
    let k = 0.552_284_8 * rad;
    let (x, y, w, h) = (r.x, r.y, r.w, r.h);
    let mut pb = PathBuilder::new();
    pb.move_to(x + rad, y);
    pb.line_to(x + w - rad, y);
    pb.cubic_to(x + w - rad + k, y, x + w, y + rad - k, x + w, y + rad);
    pb.line_to(x + w, y + h - rad);
    pb.cubic_to(
        x + w,
        y + h - rad + k,
        x + w - rad + k,
        y + h,
        x + w - rad,
        y + h,
    );
    pb.line_to(x + rad, y + h);
    pb.cubic_to(x + rad - k, y + h, x, y + h - rad + k, x, y + h - rad);
    pb.line_to(x, y + rad);
    pb.cubic_to(x, y + rad - k, x + rad - k, y, x + rad, y);
    pb.close();
    pb.finish()
}

impl<'f> Painter<'f> {
    /// Nouveau peintre de `w`×`h` pixels logiques à l'échelle `scale`.
    pub fn new(w: f32, h: f32, scale: f32, fonts: &'f Fonts) -> Result<Self> {
        let pw = (w * scale).round().max(1.0) as u32;
        let ph = (h * scale).round().max(1.0) as u32;
        let pixmap = Pixmap::new(pw, ph)
            .ok_or_else(|| SetupError::System(format!("image {pw}×{ph} impossible à créer")))?;
        Ok(Self::on(pixmap, scale, fonts))
    }

    /// Peintre sur une image existante, dont le contenu reste.
    pub fn on(pixmap: Pixmap, scale: f32, fonts: &'f Fonts) -> Self {
        Self {
            pixmap,
            scale,
            alpha: 1.0,
            offset: (0.0, 0.0),
            fonts,
        }
    }

    fn tf(&self) -> Transform {
        let s = self.scale;
        Transform::from_row(s, 0.0, 0.0, s, self.offset.0 * s, self.offset.1 * s)
    }

    fn faded(&self, mut c: Color) -> Color {
        if self.alpha < 1.0 {
            c.set_alpha(c.alpha() * self.alpha.max(0.0));
        }
        c
    }

    fn paint_of(&self, c: Color) -> Paint<'static> {
        let mut p = Paint::default();
        p.set_color(self.faded(c));
        p.anti_alias = true;
        p
    }

    /// Remplit toute l'image.
    pub fn clear(&mut self, c: Color) {
        self.pixmap.fill(c);
    }

    /// Rectangle arrondi plein.
    pub fn fill_rrect(&mut self, r: R, rad: f32, c: Color) {
        if let Some(p) = rrect_path(r, rad) {
            let tf = self.tf();
            let paint = self.paint_of(c);
            self.pixmap
                .fill_path(&p, &paint, FillRule::Winding, tf, None);
        }
    }

    /// Contour d'un rectangle arrondi (trait centré sur un bord intérieur net).
    pub fn stroke_rrect(&mut self, r: R, rad: f32, width: f32, c: Color) {
        let r = r.inset(width / 2.0);
        if let Some(p) = rrect_path(r, rad - width / 2.0) {
            let tf = self.tf();
            let stroke = Stroke {
                width,
                ..Stroke::default()
            };
            let paint = self.paint_of(c);
            self.pixmap.stroke_path(&p, &paint, &stroke, tf, None);
        }
    }

    /// Rectangle arrondi plein avec bordure (les panneaux du thème).
    pub fn panel(&mut self, r: R, rad: f32, fill: Color, border: Color) {
        self.fill_rrect(r, rad, border);
        self.fill_rrect(r.inset(1.0), rad - 1.0, fill);
    }

    /// Rectangle plein.
    pub fn fill_rect(&mut self, r: R, c: Color) {
        if let Some(rect) = Rect::from_xywh(r.x, r.y, r.w.max(0.0), r.h.max(0.0)) {
            let tf = self.tf();
            let paint = self.paint_of(c);
            self.pixmap.fill_rect(rect, &paint, tf, None);
        }
    }

    /// Dégradé vertical (haut → bas) dans un rectangle.
    pub fn vgradient(&mut self, r: R, top: Color, bottom: Color) {
        let Some(rect) = Rect::from_xywh(r.x, r.y, r.w, r.h) else {
            return;
        };
        let Some(shader) = tiny_skia::LinearGradient::new(
            Point::from_xy(0.0, r.y),
            Point::from_xy(0.0, r.bottom()),
            vec![
                GradientStop::new(0.0, self.faded(top)),
                GradientStop::new(1.0, self.faded(bottom)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        ) else {
            return;
        };
        let paint = Paint {
            shader,
            anti_alias: true,
            ..Paint::default()
        };
        let tf = self.tf();
        self.pixmap.fill_rect(rect, &paint, tf, None);
    }

    /// Halo radial (couleur au centre, transparent au bord).
    pub fn glow(&mut self, cx: f32, cy: f32, radius: f32, c: Color) {
        let c = self.faded(c);
        let mut edge = c;
        edge.set_alpha(0.0);
        let mut mid = c;
        mid.set_alpha(c.alpha() * 0.45);
        let Some(shader) = RadialGradient::new(
            Point::from_xy(cx, cy),
            Point::from_xy(cx, cy),
            radius,
            vec![
                GradientStop::new(0.0, c),
                GradientStop::new(0.5, mid),
                GradientStop::new(1.0, edge),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        ) else {
            return;
        };
        let paint = Paint {
            shader,
            anti_alias: true,
            ..Paint::default()
        };
        if let Some(rect) = Rect::from_xywh(cx - radius, cy - radius, radius * 2.0, radius * 2.0) {
            let tf = self.tf();
            self.pixmap.fill_rect(rect, &paint, tf, None);
        }
    }

    /// Ombre douce sous un rectangle arrondi (plusieurs couches translucides).
    pub fn shadow(&mut self, r: R, rad: f32, spread: f32, c: Color) {
        let layers = 8;
        for i in (1..=layers).rev() {
            let d = spread * i as f32 / layers as f32;
            let mut col = c;
            col.set_alpha(c.alpha() / layers as f32);
            self.fill_rrect(
                R::new(r.x - d, r.y - d * 0.4, r.w + 2.0 * d, r.h + 2.0 * d),
                rad + d,
                col,
            );
        }
    }

    /// Disque plein.
    pub fn fill_circle(&mut self, cx: f32, cy: f32, rad: f32, c: Color) {
        if let Some(p) = PathBuilder::from_circle(cx, cy, rad) {
            let tf = self.tf();
            let paint = self.paint_of(c);
            self.pixmap
                .fill_path(&p, &paint, FillRule::Winding, tf, None);
        }
    }

    /// Cercle (contour).
    pub fn stroke_circle(&mut self, cx: f32, cy: f32, rad: f32, width: f32, c: Color) {
        if let Some(p) = PathBuilder::from_circle(cx, cy, rad) {
            let tf = self.tf();
            let stroke = Stroke {
                width,
                ..Stroke::default()
            };
            let paint = self.paint_of(c);
            self.pixmap.stroke_path(&p, &paint, &stroke, tf, None);
        }
    }

    /// Arc de cercle (angles en radians, 0 = droite, sens horaire à l'écran).
    pub fn arc(
        &mut self,
        cx: f32,
        cy: f32,
        rad: f32,
        (from, to): (f32, f32),
        width: f32,
        c: Color,
    ) {
        let steps = 32;
        let mut pb = PathBuilder::new();
        for i in 0..=steps {
            let a = from + (to - from) * i as f32 / steps as f32;
            let (x, y) = (cx + rad * a.cos(), cy + rad * a.sin());
            if i == 0 {
                pb.move_to(x, y);
            } else {
                pb.line_to(x, y);
            }
        }
        if let Some(p) = pb.finish() {
            self.stroke_path(&p, width, c);
        }
    }

    /// Trace un chemin (coordonnées logiques), bouts et jointures arrondis.
    pub fn stroke_path(&mut self, path: &tiny_skia::Path, width: f32, c: Color) {
        let tf = self.tf();
        let stroke = Stroke {
            width,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        let paint = self.paint_of(c);
        self.pixmap.stroke_path(path, &paint, &stroke, tf, None);
    }

    /// Remplit un chemin (coordonnées logiques).
    pub fn fill_path(&mut self, path: &tiny_skia::Path, c: Color) {
        let tf = self.tf();
        let paint = self.paint_of(c);
        self.pixmap
            .fill_path(path, &paint, FillRule::Winding, tf, None);
    }

    /// Ligne polygonale `pts` (coordonnées logiques).
    pub fn polyline(&mut self, pts: &[(f32, f32)], width: f32, c: Color) {
        let mut pb = PathBuilder::new();
        for (i, (x, y)) in pts.iter().enumerate() {
            if i == 0 {
                pb.move_to(*x, *y);
            } else {
                pb.line_to(*x, *y);
            }
        }
        if let Some(p) = pb.finish() {
            self.stroke_path(&p, width, c);
        }
    }

    /// Dessine une image dans un rectangle (étirée), avec une opacité.
    pub fn image(&mut self, img: &Pixmap, r: R, opacity: f32) {
        let sx = r.w * self.scale / img.width() as f32;
        let sy = r.h * self.scale / img.height() as f32;
        let tf = Transform::from_row(
            sx,
            0.0,
            0.0,
            sy,
            (r.x + self.offset.0) * self.scale,
            (r.y + self.offset.1) * self.scale,
        );
        let paint = PixmapPaint {
            opacity: (opacity * self.alpha).clamp(0.0, 1.0),
            quality: tiny_skia::FilterQuality::Bicubic,
            ..PixmapPaint::default()
        };
        self.pixmap
            .draw_pixmap(0, 0, img.as_ref(), &paint, tf, None);
    }

    /// Dessine l'icône officielle SimpleEngine dans le carré `(x, y, size)`.
    pub fn logo(&mut self, x: f32, y: f32, size: f32) {
        let i = usize::from(size * self.scale <= 96.0);
        let img = self.fonts.logo[i].clone();
        self.image(&img, R::new(x, y, size, size), 1.0);
    }

    /// Largeur d'un texte en pixels logiques.
    pub fn measure(&self, text: &str, weight: Weight, size: f32) -> f32 {
        let font = self.fonts.get(weight);
        let sf = font.as_scaled(PxScale::from(size));
        let mut w = 0.0;
        let mut prev = None;
        for ch in text.chars() {
            let id = sf.glyph_id(ch);
            if let Some(p) = prev {
                w += sf.kern(p, id);
            }
            w += sf.h_advance(id);
            prev = Some(id);
        }
        w
    }

    /// Écrit un texte. `(x, y)` = coin haut gauche de la ligne. Renvoie la largeur.
    pub fn text(&mut self, x: f32, y: f32, text: &str, weight: Weight, size: f32, c: Color) -> f32 {
        let fonts = self.fonts;
        let font = fonts.get(weight);
        let px = size * self.scale;
        let sf = font.as_scaled(PxScale::from(px));
        let line_h = sf.ascent() - sf.descent();
        // Centre la ligne dans une boîte de hauteur `size * 1.25` (comme le CSS).
        let box_h = size * 1.25 * self.scale;
        let top = (y + self.offset.1) * self.scale;
        let baseline = top + (box_h - line_h) / 2.0 + sf.ascent();
        let start = (x + self.offset.0) * self.scale;
        let mut pen = start;
        let mut prev = None;
        let (pw, ph) = (self.pixmap.width() as i32, self.pixmap.height() as i32);
        let c = self.faded(c);
        let ink = [c.red(), c.green(), c.blue()].map(|v| (v * 255.0).round() as u32);
        let opacity = (c.alpha() * 256.0).round() as u32;
        // Plume au quart de pixel : même netteté, et une lettre se redessine sans être recalculée.
        let split = |v: f32| {
            let q = (v * 4.0).round() as i32;
            (q.div_euclid(4), q.rem_euclid(4) as u8)
        };
        let (by, qy) = split(baseline);
        let mut glyphs = fonts.glyphs.borrow_mut();
        if glyphs.len() > MAX_GLYPHS {
            glyphs.clear();
        }
        let pixels = self.pixmap.data_mut();
        for ch in text.chars() {
            let id = sf.glyph_id(ch);
            if let Some(p) = prev {
                pen += sf.kern(p, id);
            }
            let (bx, qx) = split(pen);
            pen += sf.h_advance(id);
            prev = Some(id);
            let g = glyphs
                .entry((weight, id.0, px.to_bits(), qx, qy))
                .or_insert_with(|| {
                    draw_glyph(font, id, px, f32::from(qx) / 4.0, f32::from(qy) / 4.0)
                });
            if g.w == 0 {
                continue;
            }
            for (row, line) in g.cover.chunks_exact(g.w).enumerate() {
                let y = by + g.y + row as i32;
                if y < 0 || y >= ph {
                    continue;
                }
                for (col, cover) in line.iter().enumerate() {
                    let x = bx + g.x + col as i32;
                    if *cover == 0 || x < 0 || x >= pw {
                        continue;
                    }
                    let a = (u32::from(*cover) * opacity + 128) / 256;
                    let i = (y * pw + x) as usize * 4;
                    for (d, s) in pixels[i..i + 4]
                        .iter_mut()
                        .zip([ink[0], ink[1], ink[2], 255])
                    {
                        *d = ((s * a + u32::from(*d) * (255 - a) + 127) / 255) as u8;
                    }
                }
            }
        }
        (pen - start) / self.scale
    }

    /// Texte centré horizontalement sur `cx`.
    pub fn text_centered(
        &mut self,
        cx: f32,
        y: f32,
        text: &str,
        weight: Weight,
        size: f32,
        c: Color,
    ) {
        let w = self.measure(text, weight, size);
        self.text(cx - w / 2.0, y, text, weight, size, c);
    }

    /// Texte aligné à droite sur `right`.
    pub fn text_right(
        &mut self,
        right: f32,
        y: f32,
        text: &str,
        weight: Weight,
        size: f32,
        c: Color,
    ) {
        let w = self.measure(text, weight, size);
        self.text(right - w, y, text, weight, size, c);
    }

    /// Coupe un texte trop long avec « … » pour tenir dans `max_w`.
    pub fn ellipsize(&self, text: &str, weight: Weight, size: f32, max_w: f32) -> String {
        if self.measure(text, weight, size) <= max_w {
            return text.to_string();
        }
        let chars: Vec<char> = text.chars().collect();
        // Garde le début et la fin (utile pour les chemins).
        for cut in 1..chars.len() {
            let keep = chars.len() - cut;
            let head = keep / 3;
            let tail = keep - head;
            let s: String = chars[..head]
                .iter()
                .chain(['…'].iter())
                .chain(chars[chars.len() - tail..].iter())
                .collect();
            if self.measure(&s, weight, size) <= max_w {
                return s;
            }
        }
        "…".into()
    }

    /// Lumière ajoutée à l'image : ovale de rayons `rx`, `ry`, de couleur `rgb` au centre. Le bruit
    /// ajouté évite les anneaux visibles d'un dégradé sombre sur 256 niveaux.
    pub fn light(&mut self, (cx, cy): (f32, f32), (rx, ry): (f32, f32), rgb: [f32; 3], power: f32) {
        let power = power * self.alpha;
        if power <= 0.004 || rx <= 0.0 || ry <= 0.0 {
            return;
        }
        let s = self.scale;
        let (cx, cy) = ((cx + self.offset.0) * s, (cy + self.offset.1) * s);
        let (rx, ry) = (rx * s, ry * s);
        let (w, h) = (self.pixmap.width() as usize, self.pixmap.height() as usize);
        let clip = |v: f32, max: usize| v.clamp(0.0, max as f32) as usize;
        let (y0, y1) = (clip(cy - ry, h), clip(cy + ry + 1.0, h));
        let gain = rgb.map(|c| c * power * 255.0 * 65536.0);
        let data = self.pixmap.data_mut();
        for y in y0..y1 {
            let dy = (y as f32 + 0.5 - cy) / ry;
            let rest = 1.0 - dy * dy;
            if rest <= 0.0 {
                continue;
            }
            let half = rx * rest.sqrt();
            let (x0, x1) = (clip(cx - half, w), clip(cx + half + 1.0, w));
            let mut noise = (y as u32).wrapping_mul(0x9e37_79b9) ^ 0x5bd1_e995;
            for (i, px) in data[(y * w + x0) * 4..(y * w + x1) * 4]
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .enumerate()
            {
                let dx = ((x0 + i) as f32 + 0.5 - cx) / rx;
                let t = (rest - dx * dx).max(0.0);
                let k = t * t * t;
                noise ^= noise << 13;
                noise ^= noise >> 17;
                noise ^= noise << 5;
                let dither = noise & 0xffff;
                for (d, g) in px.iter_mut().zip(gain) {
                    *d = d.saturating_add((((k * g) as u32 + dither) >> 16).min(255) as u8);
                }
            }
        }
    }

    /// Reflet : bande claire en biais qui traverse le rectangle arrondi `r`. `at` va de 0 (à
    /// gauche, dehors) à 1 (à droite, dehors).
    pub fn sheen(&mut self, r: R, rad: f32, at: f32, power: f32) {
        if !(0.0..1.0).contains(&at) {
            return;
        }
        let band = 0.22 * r.w + 30.0;
        let x = r.x - band + (r.w + 2.0 * band) * at;
        let mut clear = Color::WHITE;
        clear.set_alpha(0.0);
        let mut bright = Color::WHITE;
        bright.set_alpha(power);
        let Some(shader) = tiny_skia::LinearGradient::new(
            Point::from_xy(x - band / 2.0, r.y),
            Point::from_xy(x + band / 2.0, r.y + band * 0.35),
            vec![
                GradientStop::new(0.0, clear),
                GradientStop::new(0.5, self.faded(bright)),
                GradientStop::new(1.0, clear),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        ) else {
            return;
        };
        self.fill_shader(r, rad, shader);
    }

    /// Rectangle arrondi au dégradé horizontal.
    pub fn hgradient(&mut self, r: R, rad: f32, stops: &[(f32, Color)]) {
        let stops = stops
            .iter()
            .map(|(at, c)| GradientStop::new(*at, self.faded(*c)))
            .collect();
        if let Some(shader) = tiny_skia::LinearGradient::new(
            Point::from_xy(r.x, 0.0),
            Point::from_xy(r.right(), 0.0),
            stops,
            SpreadMode::Pad,
            Transform::identity(),
        ) {
            self.fill_shader(r, rad, shader);
        }
    }

    fn fill_shader(&mut self, r: R, rad: f32, shader: tiny_skia::Shader<'_>) {
        let paint = Paint {
            shader,
            anti_alias: true,
            ..Paint::default()
        };
        if let Some(path) = rrect_path(r, rad) {
            let tf = self.tf();
            self.pixmap
                .fill_path(&path, &paint, FillRule::Winding, tf, None);
        }
    }

    /// Image qui couvre tout `r`, agrandie de `zoom` (1 et plus) et décalée de `pan` (0 à 1 dans la
    /// marge). Réservé aux images opaques : bien plus rapide que [`Self::image`], à refaire à
    /// chaque pas d'un lent mouvement de caméra.
    pub fn cover(&mut self, img: &Pixmap, r: R, zoom: f32, pan: (f32, f32), opacity: f32) {
        let s = self.scale;
        let (iw, ih) = (img.width() as usize, img.height() as usize);
        if iw < 2 || ih < 2 {
            return;
        }
        let fit = (r.w / iw as f32).max(r.h / ih as f32) * zoom.max(1.0) * s;
        let step = 65536.0 / fit;
        let ox = (iw as f32 - r.w * s / fit).max(0.0) * pan.0 * 65536.0;
        let oy = (ih as f32 - r.h * s / fit).max(0.0) * pan.1 * 65536.0;
        let (w, h) = (self.pixmap.width() as usize, self.pixmap.height() as usize);
        let x0 = ((r.x * s).round().max(0.0) as usize).min(w);
        let y0 = ((r.y * s).round().max(0.0) as usize).min(h);
        let x1 = ((r.right() * s).round().max(0.0) as usize).min(w);
        let y1 = ((r.bottom() * s).round().max(0.0) as usize).min(h);
        let a = (opacity * self.alpha * 256.0).clamp(0.0, 256.0) as u32;
        let src = img.data();
        let dst = self.pixmap.data_mut();
        for y in y0..y1 {
            let v = (oy + (y - y0) as f32 * step) as usize;
            let (sy, fy) = ((v >> 16).min(ih - 2), ((v >> 8) & 255) as u32);
            let (top, low) = (&src[sy * iw * 4..], &src[(sy + 1) * iw * 4..]);
            for (i, px) in dst[(y * w + x0) * 4..(y * w + x1) * 4]
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .enumerate()
            {
                let u = (ox + i as f32 * step) as usize;
                let (sx, fx) = ((u >> 16).min(iw - 2) * 4, ((u >> 8) & 255) as u32);
                for (c, d) in px.iter_mut().take(3).enumerate() {
                    let mix = |line: &[u8]| {
                        u32::from(line[sx + c]) * (256 - fx) + u32::from(line[sx + 4 + c]) * fx
                    };
                    let v = (mix(top) * (256 - fy) + mix(low) * fy) >> 16;
                    *d = ((v * a + u32::from(*d) * (256 - a)) >> 8) as u8;
                }
            }
        }
    }

    /// Recouvre l'image par `old` (même taille), à l'opacité `opacity` : fondu entre deux écrans.
    pub fn veil(&mut self, old: &Pixmap, opacity: f32) {
        let a = (opacity.clamp(0.0, 1.0) * 256.0) as u32;
        if a == 0 || (old.width(), old.height()) != (self.pixmap.width(), self.pixmap.height()) {
            return;
        }
        for (d, s) in self.pixmap.data_mut().iter_mut().zip(old.data()) {
            *d = ((u32::from(*s) * a + u32::from(*d) * (256 - a)) >> 8) as u8;
        }
    }

    /// L'icône officielle, chauffée : `heat` 1 = métal à blanc, 0 = couleurs normales. `sheen` fait
    /// passer un reflet (de 0 à 1, rien en dehors).
    pub fn forged_logo(&mut self, x: f32, y: f32, size: f32, heat: f32, sheen: f32) {
        self.logo(x, y, size);
        let shining = (0.0..1.0).contains(&sheen);
        if heat <= 0.01 && !shining {
            return;
        }
        let side = (size * self.scale).round().max(1.0) as u32;
        let Some(mut own) = Pixmap::new(side, side) else {
            return;
        };
        // Même dessin à part : son alpha limite la lueur aux contours de la tuile.
        let img = &self.fonts.logo[usize::from(side <= 96)];
        let k = side as f32 / img.width() as f32;
        own.draw_pixmap(
            0,
            0,
            img.as_ref(),
            &PixmapPaint {
                quality: tiny_skia::FilterQuality::Bilinear,
                ..PixmapPaint::default()
            },
            Transform::from_scale(k, k),
            None,
        );
        let px = ((x + self.offset.0) * self.scale).round() as i32;
        let py = ((y + self.offset.1) * self.scale).round() as i32;
        let (w, h) = (self.pixmap.width() as i32, self.pixmap.height() as i32);
        let dst = self.pixmap.data_mut();
        for (i, s) in own.data().as_chunks::<4>().0.iter().enumerate() {
            let (ix, iy) = ((i as u32 % side) as i32, (i as u32 / side) as i32);
            let (dx, dy) = (px + ix, py + iy);
            if s[3] == 0 || dx < 0 || dy < 0 || dx >= w || dy >= h {
                continue;
            }
            // Le bas de la pièce refroidit en dernier, et ses parties claires brillent plus.
            let level = f32::from(s[0].max(s[1])) / 255.0;
            let low = iy as f32 / side as f32;
            let hot = (heat * 1.35 - 0.35 * (1.0 - low)).clamp(0.0, 1.0) * (0.35 + 0.65 * level);
            let shine = if shining {
                let across = (ix as f32 + (side as i32 - iy) as f32 * 0.4) / (side as f32 * 1.4);
                let d = (across - (sheen * 1.5 - 0.25)) / 0.13;
                (1.0 - d * d).max(0.0) * (0.12 + 0.5 * level)
            } else {
                0.0
            };
            let a = f32::from(s[3]) * self.alpha;
            let add = [
                hot * 1.3 + shine,
                hot * hot * 0.95 + shine * 0.92,
                hot * hot * hot * 0.75 + shine * 0.8,
            ];
            let o = (dy * w + dx) as usize * 4;
            for (d, v) in dst[o..o + 3].iter_mut().zip(add) {
                *d = d.saturating_add((v * a).min(255.0) as u8);
            }
        }
    }

    /// Image RGBA (non prémultipliée) du rendu.
    pub fn to_rgba(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.pixmap.data().len());
        for p in self.pixmap.pixels() {
            let c = p.demultiply();
            out.extend_from_slice(&[c.red(), c.green(), c.blue(), c.alpha()]);
        }
        out
    }
}

/// Décode une image JPEG/PNG embarquée en `Pixmap` (alpha prémultiplié).
pub fn decode_image(bytes: &[u8]) -> Result<Pixmap> {
    let img = image::load_from_memory(bytes)
        .map_err(|e| SetupError::System(format!("image embarquée illisible : {e}")))?
        .to_rgba8();
    let (w, h) = img.dimensions();
    let mut pm = Pixmap::new(w, h)
        .ok_or_else(|| SetupError::System(format!("image {w}×{h} impossible à créer")))?;
    for (dst, src) in pm.pixels_mut().iter_mut().zip(img.pixels()) {
        let [r, g, b, a] = src.0;
        *dst = tiny_skia::ColorU8::from_rgba(r, g, b, a).premultiply();
    }
    Ok(pm)
}
