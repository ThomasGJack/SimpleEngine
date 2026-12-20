//! Effets pixel art appliqués à une image (phase 25) : rotation RotSprite, échange de
//! palette, contour d'un pixel, et [`apply_pixel_style`] qui enchaîne le tout d'après le
//! composant [`se_ecs::PixelStyle`].
//!
//! Les pixels d'alpha nul sont tous considérés comme « transparent », quelle que soit leur
//! couleur RGB.

use image::{Rgba as Px, RgbaImage};

use crate::{PixelError, Rgba};

const CLEAR: Px<u8> = Px([0, 0, 0, 0]);

/// Lit `#rrggbb`, `#rrggbbaa` (ou `#rgb`, `transparent`) en `[r, g, b, a]`.
///
/// # Errors
/// [`PixelError::BadColor`].
pub fn parse_hex_color(text: &str) -> Result<[u8; 4], PixelError> {
    Rgba::parse(text).map(|c| c.0)
}

fn norm(p: Px<u8>) -> Px<u8> {
    if p.0[3] == 0 { CLEAR } else { p }
}

fn get_clamped(img: &RgbaImage, x: i64, y: i64) -> Px<u8> {
    let (w, h) = (i64::from(img.width()), i64::from(img.height()));
    let cx = u32::try_from(x.clamp(0, w - 1)).unwrap_or(0);
    let cy = u32::try_from(y.clamp(0, h - 1)).unwrap_or(0);
    norm(*img.get_pixel(cx, cy))
}

/// Agrandissement ×2 par l'algorithme Scale2x (EPX) : garde les contours nets.
#[must_use]
pub fn scale2x(img: &RgbaImage) -> RgbaImage {
    let (w, h) = img.dimensions();
    let mut out = RgbaImage::new(w * 2, h * 2);
    if w == 0 || h == 0 {
        return out;
    }
    for y in 0..h {
        for x in 0..w {
            let (xi, yi) = (i64::from(x), i64::from(y));
            let p = get_clamped(img, xi, yi);
            let a = get_clamped(img, xi, yi - 1);
            let b = get_clamped(img, xi + 1, yi);
            let c = get_clamped(img, xi - 1, yi);
            let d = get_clamped(img, xi, yi + 1);
            let mut e = [p; 4];
            if c == a && c != d && a != b {
                e[0] = a;
            }
            if a == b && a != c && b != d {
                e[1] = b;
            }
            if d == c && d != b && c != a {
                e[2] = c;
            }
            if b == d && b != a && d != c {
                e[3] = d;
            }
            out.put_pixel(2 * x, 2 * y, e[0]);
            out.put_pixel(2 * x + 1, 2 * y, e[1]);
            out.put_pixel(2 * x, 2 * y + 1, e[2]);
            out.put_pixel(2 * x + 1, 2 * y + 1, e[3]);
        }
    }
    out
}

/// Rotation sans perte d'une image d'un quart de tour (`quarter` = 1, 2, 3 : 90°, 180°,
/// 270° dans le sens anti-horaire).
fn rotate_quarter(img: &RgbaImage, quarter: u32) -> RgbaImage {
    let (w, h) = img.dimensions();
    match quarter % 4 {
        1 => RgbaImage::from_fn(h, w, |x, y| *img.get_pixel(w - 1 - y, x)),
        2 => RgbaImage::from_fn(w, h, |x, y| *img.get_pixel(w - 1 - x, h - 1 - y)),
        3 => RgbaImage::from_fn(h, w, |x, y| *img.get_pixel(y, h - 1 - x)),
        _ => img.clone(),
    }
}

/// Rotation RotSprite : agrandissement ×8 (Scale2x trois fois), rotation au plus proche
/// voisin, puis réduction ×8 par échantillonnage au plus proche (au centre de chaque bloc).
///
/// - `angle_degrees` positif = sens **anti-horaire** à l'écran (même sens que la rotation
///   d'un `Transform` 2D, Y vers le haut).
/// - L'image de sortie est agrandie pour contenir tout le sprite tourné, sprite centré ;
///   le reste est transparent.
/// - Les multiples de 90° sont exacts (aucun pixel modifié).
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]
pub fn rotsprite(img: &RgbaImage, angle_degrees: f32) -> RgbaImage {
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 || !angle_degrees.is_finite() {
        return img.clone();
    }
    let a = angle_degrees.rem_euclid(360.0);
    let quarter = (a / 90.0).round();
    if (a - quarter * 90.0).abs() < 1.0e-3 {
        return rotate_quarter(img, quarter as u32);
    }
    let big = scale2x(&scale2x(&scale2x(img)));
    let (bw, bh) = (i64::from(big.width()), i64::from(big.height()));
    let rad = a.to_radians();
    let (sin, cos) = rad.sin_cos();
    let (wf, hf) = (w as f32, h as f32);
    let out_w = ((wf * cos.abs() + hf * sin.abs()) - 1.0e-3).ceil().max(1.0) as u32;
    let out_h = ((wf * sin.abs() + hf * cos.abs()) - 1.0e-3).ceil().max(1.0) as u32;
    let (ocx, ocy) = (out_w as f32 * 0.5, out_h as f32 * 0.5);
    let (scx, scy) = (wf * 0.5, hf * 0.5);
    RgbaImage::from_fn(out_w, out_h, |ox, oy| {
        // Centre du pixel de sortie, repère centré (y vers le bas).
        let dx = ox as f32 + 0.5 - ocx;
        let dy = oy as f32 + 0.5 - ocy;
        // Rotation inverse d'une rotation anti-horaire à l'écran (y vers le bas).
        let sx = dx * cos - dy * sin + scx;
        let sy = dx * sin + dy * cos + scy;
        let bx = (sx * 8.0).floor() as i64;
        let by = (sy * 8.0).floor() as i64;
        if bx < 0 || by < 0 || bx >= bw || by >= bh {
            CLEAR
        } else {
            norm(*big.get_pixel(bx as u32, by as u32))
        }
    })
}

/// Échange de palette exact.
///
/// Pour chaque couple `(from, to)`, les pixels **non transparents** dont le RGB vaut celui
/// de `from` prennent le RGB de `to`. **L'alpha de `from` est ignoré** et l'alpha du pixel
/// est conservé, multiplié par celui de `to` (`to` opaque = alpha inchangé). Les pixels
/// transparents ne sont jamais modifiés. Le premier couple qui correspond gagne (pas
/// d'enchaînement `a → b → c`).
#[must_use]
pub fn palette_swap(img: &RgbaImage, pairs: &[([u8; 4], [u8; 4])]) -> RgbaImage {
    let mut out = img.clone();
    if pairs.is_empty() {
        return out;
    }
    for p in out.pixels_mut() {
        let [r, g, b, alpha] = p.0;
        if alpha == 0 {
            continue;
        }
        if let Some((_, to)) = pairs
            .iter()
            .find(|(from, _)| from[0] == r && from[1] == g && from[2] == b)
        {
            let a = u16::from(alpha) * u16::from(to[3]) / 255;
            p.0 = [to[0], to[1], to[2], u8::try_from(a).unwrap_or(u8::MAX)];
        }
    }
    out
}

/// Contour d'un pixel (4-voisinage) de couleur `color` autour des pixels non transparents.
/// L'image de sortie fait 1 pixel de plus de chaque côté (`w + 2 × h + 2`).
#[must_use]
pub fn outline(img: &RgbaImage, color: [u8; 4]) -> RgbaImage {
    let (w, h) = img.dimensions();
    let opaque = |x: i64, y: i64| -> bool {
        x >= 0
            && y >= 0
            && x < i64::from(w)
            && y < i64::from(h)
            && img
                .get_pixel(u32::try_from(x).unwrap_or(0), u32::try_from(y).unwrap_or(0))
                .0[3]
                != 0
    };
    RgbaImage::from_fn(w + 2, h + 2, |ox, oy| {
        let (sx, sy) = (i64::from(ox) - 1, i64::from(oy) - 1);
        if opaque(sx, sy) {
            return *img.get_pixel(ox - 1, oy - 1);
        }
        let touches =
            opaque(sx - 1, sy) || opaque(sx + 1, sy) || opaque(sx, sy - 1) || opaque(sx, sy + 1);
        if touches { Px(color) } else { CLEAR }
    })
}

/// Applique un [`se_ecs::PixelStyle`] : échange de palette → RotSprite (si `rotsprite` et
/// rotation non nulle ; `rotation_radians` dans le sens anti-horaire) → contour.
///
/// # Errors
/// [`PixelError::BadColor`] si une couleur de `palette_swap` ou `outline` est mal écrite
/// (le message cite la valeur fautive).
pub fn apply_pixel_style(
    img: &RgbaImage,
    style: &se_ecs::PixelStyle,
    rotation_radians: f32,
) -> Result<RgbaImage, PixelError> {
    let pairs = style
        .palette_swap
        .iter()
        .map(|(from, to)| Ok((parse_hex_color(from)?, parse_hex_color(to)?)))
        .collect::<Result<Vec<_>, PixelError>>()?;
    let outline_color = style.outline.as_deref().map(parse_hex_color).transpose()?;
    let mut out = palette_swap(img, &pairs);
    if style.rotsprite && rotation_radians != 0.0 && rotation_radians.is_finite() {
        out = rotsprite(&out, rotation_radians.to_degrees());
    }
    if let Some(color) = outline_color {
        out = outline(&out, color);
    }
    Ok(out)
}

/// Normal map tirée de la luminosité d'une image (les zones claires sont « en relief »),
/// pour l'éclairage 2D. `strength` : 1 = relief normal, 4 = très marqué. Encodage
/// habituel : rouge = droite, vert = haut, bleu = vers l'écran ; les pixels transparents
/// gardent une normale plate (alpha conservé).
#[must_use]
pub fn normal_map(source: &RgbaImage, strength: f32) -> RgbaImage {
    let (w, h) = source.dimensions();
    let height_at = |x: i64, y: i64| -> f32 {
        let x = x.clamp(0, i64::from(w) - 1) as u32;
        let y = y.clamp(0, i64::from(h) - 1) as u32;
        let p = source.get_pixel(x, y).0;
        let l =
            (0.299 * f32::from(p[0]) + 0.587 * f32::from(p[1]) + 0.114 * f32::from(p[2])) / 255.0;
        l * f32::from(p[3]) / 255.0
    };
    RgbaImage::from_fn(w, h, |x, y| {
        let alpha = source.get_pixel(x, y).0[3];
        if alpha == 0 {
            return image::Rgba([128, 128, 255, 0]);
        }
        let (x, y) = (i64::from(x), i64::from(y));
        // Sobel ; l'image a y vers le bas, la normale a vert = haut.
        let dx = (height_at(x + 1, y - 1) + 2.0 * height_at(x + 1, y) + height_at(x + 1, y + 1))
            - (height_at(x - 1, y - 1) + 2.0 * height_at(x - 1, y) + height_at(x - 1, y + 1));
        let dy = (height_at(x - 1, y + 1) + 2.0 * height_at(x, y + 1) + height_at(x + 1, y + 1))
            - (height_at(x - 1, y - 1) + 2.0 * height_at(x, y - 1) + height_at(x + 1, y - 1));
        let (nx, ny, nz) = (-dx * strength, dy * strength, 1.0f32);
        let len = (nx * nx + ny * ny + nz * nz).sqrt();
        let enc = |v: f32| ((v / len * 0.5 + 0.5) * 255.0).round().clamp(0.0, 255.0) as u8;
        image::Rgba([enc(nx), enc(ny), enc(nz), alpha])
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn normal_map_is_flat_on_uniform_image_and_leans_to_light_side() {
        let flat = RgbaImage::from_pixel(3, 3, image::Rgba([200, 200, 200, 200]));
        assert_eq!(
            super::normal_map(&flat, 2.0).get_pixel(1, 1).0,
            [128, 128, 255, 200]
        );
        // Colonne de droite plus claire : la normale penche vers la gauche (rouge < 128).
        let img = RgbaImage::from_fn(3, 3, |x, _| {
            if x == 2 {
                image::Rgba([255; 4])
            } else {
                image::Rgba([0, 0, 0, 255])
            }
        });
        assert!(super::normal_map(&img, 1.0).get_pixel(1, 1).0[0] < 128);
    }

    use super::*;

    const RED: [u8; 4] = [255, 0, 0, 255];
    const BLUE: [u8; 4] = [0, 0, 255, 255];

    /// Barre horizontale rouge de 4×1 au milieu d'une image 6×3.
    fn bar() -> RgbaImage {
        let mut img = RgbaImage::new(6, 3);
        for x in 1..5 {
            img.put_pixel(x, 1, Px(RED));
        }
        img
    }

    fn opaque_count(img: &RgbaImage) -> usize {
        img.pixels().filter(|p| p.0[3] != 0).count()
    }

    #[test]
    fn hex_color() {
        assert_eq!(parse_hex_color("#ff0000").unwrap(), RED);
        assert_eq!(parse_hex_color("#00000080").unwrap(), [0, 0, 0, 128]);
        assert!(parse_hex_color("#zz").is_err());
    }

    #[test]
    fn scale2x_keeps_flat_colors_and_doubles() {
        let img = bar();
        let big = scale2x(&img);
        assert_eq!(big.dimensions(), (12, 6));
        assert_eq!(opaque_count(&big), 4 * opaque_count(&img));
    }

    #[test]
    fn rotsprite_quarter_turns_are_exact() {
        let img = bar();
        assert_eq!(rotsprite(&img, 0.0), img);
        assert_eq!(rotsprite(&img, 360.0), img);
        let r = rotsprite(&img, 90.0);
        assert_eq!(r.dimensions(), (3, 6));
        // Anti-horaire : la ligne du milieu devient la colonne du milieu ; le pixel de
        // droite (x = 4) monte en haut (y = 1).
        let mut marked = img.clone();
        marked.put_pixel(4, 1, Px(BLUE));
        let r = rotsprite(&marked, 90.0);
        assert_eq!(r.get_pixel(1, 1).0, BLUE);
        assert_eq!(rotsprite(&rotsprite(&marked, 90.0), -90.0), marked);
        assert_eq!(rotsprite(&marked, 180.0).get_pixel(1, 1).0, BLUE);
    }

    #[test]
    fn rotsprite_45_grows_and_keeps_colors() {
        let mut img = RgbaImage::new(8, 8);
        for y in 2..6 {
            for x in 2..6 {
                img.put_pixel(x, y, Px(RED));
            }
        }
        let r = rotsprite(&img, 45.0);
        assert_eq!(r.dimensions(), (12, 12));
        // Uniquement des pixels rouges ou transparents (pas de mélange de couleurs).
        assert!(r.pixels().all(|p| p.0 == RED || p.0[3] == 0));
        let n = opaque_count(&r);
        assert!((12..=20).contains(&n), "{n} pixels opaques");
        // Sens anti-horaire : le quart haut droit du carré (2×2) part vers le haut.
        let mut m = img.clone();
        for (x, y) in [(4, 2), (5, 2), (4, 3), (5, 3)] {
            m.put_pixel(x, y, Px(BLUE));
        }
        let r = rotsprite(&m, 45.0);
        let blue: Vec<(u32, u32)> = r
            .enumerate_pixels()
            .filter(|(_, _, p)| p.0 == BLUE)
            .map(|(x, y, _)| (x, y))
            .collect();
        assert!(!blue.is_empty());
        assert!(
            blue.iter().all(|&(x, y)| y < 6 && (4..=7).contains(&x)),
            "{blue:?}"
        );
    }

    #[test]
    fn palette_swap_exact_and_keeps_alpha() {
        let mut img = bar();
        img.put_pixel(0, 0, Px([255, 0, 0, 128]));
        img.put_pixel(5, 0, Px([255, 0, 0, 0]));
        let out = palette_swap(&img, &[([255, 0, 0, 0], BLUE)]);
        assert_eq!(out.get_pixel(1, 1).0, BLUE);
        assert_eq!(out.get_pixel(0, 0).0, [0, 0, 255, 128]);
        assert_eq!(out.get_pixel(5, 0).0, [255, 0, 0, 0]);
        // Pas d'enchaînement.
        let out = palette_swap(&img, &[(RED, BLUE), (BLUE, [0, 255, 0, 255])]);
        assert_eq!(out.get_pixel(1, 1).0, BLUE);
    }

    #[test]
    fn outline_four_neighbors() {
        let mut img = RgbaImage::new(1, 1);
        img.put_pixel(0, 0, Px(RED));
        let out = outline(&img, BLUE);
        assert_eq!(out.dimensions(), (3, 3));
        assert_eq!(out.get_pixel(1, 1).0, RED);
        assert_eq!(out.get_pixel(1, 0).0, BLUE);
        assert_eq!(out.get_pixel(0, 1).0, BLUE);
        assert_eq!(out.get_pixel(0, 0).0, [0, 0, 0, 0]);
        assert_eq!(opaque_count(&out), 5);
    }

    #[test]
    fn pixel_style_chain_and_errors() {
        let mut style = se_ecs::PixelStyle::default();
        style
            .palette_swap
            .insert("#ff0000".to_owned(), "#0000ff".to_owned());
        style.outline = Some("#000000".to_owned());
        style.rotsprite = true;
        let out = apply_pixel_style(&bar(), &style, std::f32::consts::FRAC_PI_2).unwrap();
        assert_eq!(out.dimensions(), (5, 8));
        assert_eq!(out.get_pixel(2, 2).0, BLUE);
        assert!(
            out.pixels()
                .all(|p| p.0 == BLUE || p.0 == [0, 0, 0, 255] || p.0[3] == 0)
        );
        style.outline = Some("noir".to_owned());
        let err = apply_pixel_style(&bar(), &style, 0.0)
            .unwrap_err()
            .to_string();
        assert!(err.contains("noir"), "{err}");
    }
}
