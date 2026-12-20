//! Peintre logiciel : `tiny-skia` pour les formes, `ab_glyph` pour le texte.
//! Toutes les coordonnées sont **logiques** ; l'échelle de l'écran est appliquée ici.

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
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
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
    fonts: &'f Fonts,
}

fn paint_of(c: Color) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(c);
    p.anti_alias = true;
    p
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
        Ok(Self {
            pixmap,
            scale,
            fonts,
        })
    }

    fn tf(&self) -> Transform {
        Transform::from_scale(self.scale, self.scale)
    }

    /// Remplit toute l'image.
    pub fn clear(&mut self, c: Color) {
        self.pixmap.fill(c);
    }

    /// Rectangle arrondi plein.
    pub fn fill_rrect(&mut self, r: R, rad: f32, c: Color) {
        if let Some(p) = rrect_path(r, rad) {
            let tf = self.tf();
            self.pixmap
                .fill_path(&p, &paint_of(c), FillRule::Winding, tf, None);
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
            self.pixmap.stroke_path(&p, &paint_of(c), &stroke, tf, None);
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
            self.pixmap.fill_rect(rect, &paint_of(c), tf, None);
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
            vec![GradientStop::new(0.0, top), GradientStop::new(1.0, bottom)],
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
            self.pixmap
                .fill_path(&p, &paint_of(c), FillRule::Winding, tf, None);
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
            self.pixmap.stroke_path(&p, &paint_of(c), &stroke, tf, None);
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
        self.pixmap
            .stroke_path(path, &paint_of(c), &stroke, tf, None);
    }

    /// Remplit un chemin (coordonnées logiques).
    pub fn fill_path(&mut self, path: &tiny_skia::Path, c: Color) {
        let tf = self.tf();
        self.pixmap
            .fill_path(path, &paint_of(c), FillRule::Winding, tf, None);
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
        let tf = Transform::from_row(sx, 0.0, 0.0, sy, r.x * self.scale, r.y * self.scale);
        let paint = PixmapPaint {
            opacity: opacity.clamp(0.0, 1.0),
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
        let font = self.fonts.get(weight);
        let px = size * self.scale;
        let sf = font.as_scaled(PxScale::from(px));
        let line_h = sf.ascent() - sf.descent();
        // Centre la ligne dans une boîte de hauteur `size * 1.25` (comme le CSS).
        let box_h = size * 1.25 * self.scale;
        let baseline = y * self.scale + (box_h - line_h) / 2.0 + sf.ascent();
        let mut pen = x * self.scale;
        let mut prev = None;
        let (pw, ph) = (self.pixmap.width() as i32, self.pixmap.height() as i32);
        let [cr, cg, cb, ca] = [c.red(), c.green(), c.blue(), c.alpha()];
        let pixels = self.pixmap.pixels_mut();
        for ch in text.chars() {
            let id = sf.glyph_id(ch);
            if let Some(p) = prev {
                pen += sf.kern(p, id);
            }
            let glyph =
                id.with_scale_and_position(PxScale::from(px), ab_glyph::point(pen, baseline));
            pen += sf.h_advance(id);
            prev = Some(id);
            let Some(outline) = font.outline_glyph(glyph) else {
                continue;
            };
            let b = outline.px_bounds();
            outline.draw(|gx, gy, cov| {
                let x = b.min.x as i32 + gx as i32;
                let y = b.min.y as i32 + gy as i32;
                if x < 0 || y < 0 || x >= pw || y >= ph {
                    return;
                }
                let a = (cov.clamp(0.0, 1.0) * ca).min(1.0);
                if a <= 0.0 {
                    return;
                }
                let i = (y * pw + x) as usize;
                let d = pixels[i];
                let inv = 1.0 - a;
                let blend = |s: f32, dv: u8| -> u8 {
                    ((s * a * 255.0) + dv as f32 * inv)
                        .round()
                        .clamp(0.0, 255.0) as u8
                };
                let na = ((a * 255.0) + d.alpha() as f32 * inv)
                    .round()
                    .clamp(0.0, 255.0) as u8;
                let (r, g, bl) = (
                    blend(cr, d.red()),
                    blend(cg, d.green()),
                    blend(cb, d.blue()),
                );
                if let Some(px) =
                    tiny_skia::PremultipliedColorU8::from_rgba(r.min(na), g.min(na), bl.min(na), na)
                {
                    pixels[i] = px;
                }
            });
        }
        pen / self.scale - x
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
