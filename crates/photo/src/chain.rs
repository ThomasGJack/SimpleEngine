//! Des photos à l'objet : enchaîne la mesure, l'échelle, la texture et les niveaux de détail.

use glam::{DMat3, Vec2, Vec3};
use rayon::prelude::*;

use crate::geom::{Bvh, Camera, Size, Surface};
use crate::shape::fuse;
use crate::shape::ground::{Found, Yardstick, from_above, measure, settle};
use crate::shape::layout::Layout;
use crate::shape::view::View;
use crate::skin::decimate::decimate;
use crate::skin::paint::Paint;
use crate::skin::unwrap::unwrap;
use crate::{PhotoError, Picture, WORK_SIZE};

/// D'où vient la taille réelle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Scale {
    /// Un objet connu posé à côté.
    Beside(Yardstick),
    /// Hauteur donnée, en mètres.
    Height(f64),
    /// Largeur donnée (le deuxième côté au sol), en mètres.
    Width(f64),
    /// Longueur donnée (le plus grand côté au sol), en mètres.
    Length(f64),
    /// Plus grande dimension donnée, en mètres.
    Largest(f64),
    /// Rien n'est donné : la feuille A4 si elle est là, sinon cette plus grande dimension courante.
    Usual(f64),
}

/// Ce qu'on demande.
#[derive(Debug, Clone, Copy)]
pub struct Order {
    /// Taille réelle.
    pub scale: Scale,
    /// Triangles du modèle le plus fin.
    pub triangles: usize,
    /// Côté de sa texture, en texels.
    pub texture: usize,
    /// Niveaux de détail en plus du premier.
    pub lods: usize,
    /// L'objet est un récipient : ses creux ouverts vont jusqu'au fond.
    pub hollow: bool,
}

/// Un niveau de détail.
#[derive(Debug, Clone)]
pub struct Level {
    /// Surface, en mètres, posée sur `z = 0`, centrée, Z vers le haut.
    pub surface: Surface,
    /// Coordonnées de texture, `v` vers le bas.
    pub uv: Vec<[Vec2; 3]>,
    /// Couleurs propres, sans la lumière de la pièce.
    pub paint: Paint,
}

/// Objet mesuré ou deviné.
#[derive(Debug, Clone)]
pub struct Object {
    /// Du plus fin au plus grossier.
    pub levels: Vec<Level>,
    /// Dimensions, en mètres.
    pub size: Size,
    /// Volume de matière, en mètres cubes, sur la forme fine.
    pub volume: f64,
    /// Part de la surface qu'aucune photo ne montre : inventée.
    pub invented: f64,
    /// Épaisseur de paroi, si un creux a été prolongé.
    pub wall: Option<f64>,
    /// Appareil de chaque photo, dans le repère de l'objet ; `None` : photo non placée.
    pub cameras: Vec<Option<Camera>>,
    /// Ce qu'il faut savoir : photos écartées, repère de taille, parties devinées.
    pub notes: Vec<String>,
}

/// Ce qu'on dit quand la taille n'est pas connue.
pub(crate) fn usual(v: f64) -> String {
    format!(
        "taille supposée : {:.0} cm pour le plus grand côté, la taille courante d'un tel objet ; \
         donnez une mesure (« il fait 80 cm de haut ») ou posez une feuille A4 à côté pour la vraie",
        v * 100.0
    )
}

pub(crate) fn factor(scale: Scale, size: &Size) -> f64 {
    let (want, have) = match scale {
        Scale::Height(v) => (v, size.height),
        Scale::Width(v) => (v, size.width),
        Scale::Length(v) => (v, size.length),
        Scale::Largest(v) | Scale::Usual(v) => (v, size.largest()),
        Scale::Beside(_) => (1.0, 1.0),
    };
    want / have.max(1e-9)
}

/// Met la surface à l'échelle, centrée et posée au sol ; rend le déplacement appliqué.
pub(crate) fn stand(s: &mut Surface, k: f64) -> Vec3 {
    let (lo, hi) = s.bounds().unwrap_or((Vec3::ZERO, Vec3::ONE));
    let shift = Vec3::new((lo.x + hi.x) * 0.5, (lo.y + hi.y) * 0.5, lo.z);
    for p in &mut s.points {
        *p = (*p - shift) * k as f32;
    }
    shift
}

/// Les niveaux de détail, chacun avec sa texture tirée du premier.
pub(crate) fn levels(first: Level, count: usize) -> Vec<Level> {
    let mut out = vec![first];
    for n in 1..=count {
        let top = &out[0];
        let budget = (top.surface.faces.len() >> (2 * n)).max(48);
        let side = (top.paint.side >> n).max(128);
        let surface = decimate(&top.surface, budget);
        let (uv, _) = unwrap(&surface, side);
        let mut paint = Paint::blank(&surface, &uv, side);
        paint.copy(&surface, top);
        out.push(Level { surface, uv, paint });
    }
    out
}

/// Couleur linéaire de la feuille blanche, là où elle est bien éclairée.
fn white(pictures: &[Picture], layout: &Layout, found: &Found) -> Option<Vec3> {
    let half = 1.3;
    let side = 400;
    let view = from_above(pictures, layout, half, side);
    let mut all: Vec<Vec3> = view
        .iter()
        .enumerate()
        .filter(|(i, c)| {
            let p = |v: usize| ((v as f64 + 0.5) / side as f64 * 2.0 - 1.0) * half;
            c.x >= 0.0 && found.covers(glam::DVec2::new(p(i % side), p(i / side)))
        })
        .map(|(_, c)| Vec3::from_array((*c / 255.0).to_array().map(crate::to_linear)))
        .collect();
    if all.len() < 20 {
        return None;
    }
    all.sort_by(|a, b| a.element_sum().total_cmp(&b.element_sum()));
    Some(all[all.len() * 3 / 5])
}

/// Mesure un objet à partir de dix à trente photos prises tout autour.
///
/// `masks` : détourage de chaque photo (0 à 255, à sa taille). `kept` : photos qui servent à la
/// forme et à la texture (les autres ne servent qu'à vérifier). `tick` reçoit l'étape et
/// l'avancement (0 à 1), et rend `false` pour arrêter.
///
/// # Errors
/// [`PhotoError`] qui dit quoi refaire : photos sans points communs, table introuvable, feuille
/// ou pièce absente, silhouettes qui ne se recoupent pas.
pub fn measured(
    pictures: &[Picture],
    masks: &[Vec<u8>],
    kept: &[bool],
    order: &Order,
    tick: &mut dyn FnMut(&str, f32) -> bool,
) -> Result<Object, PhotoError> {
    let mut notes = Vec::new();
    let mut layout = Layout::find(pictures, &mut |v| tick("place des photos", v * 0.2))?;
    let placed = layout.placed();
    if placed < pictures.len() {
        let lost: Vec<String> = (0..pictures.len())
            .filter(|i| layout.cameras[*i].is_none())
            .map(|i| (i + 1).to_string())
            .collect();
        notes.push(format!(
            "{placed} photos sur {} ont été placées (écartées : {})",
            pictures.len(),
            lost.join(", ")
        ));
    }
    if placed * 5 < pictures.len() * 2 {
        return Err(PhotoError::Photo(format!(
            "seules {placed} photos sur {} ont pu être placées : posez l'objet sur un support qui a \
             du motif (journal, nappe à dessins, magazine ouvert), avancez par petits pas (15 à 20 \
             degrés), et ne bougez pas l'objet entre les photos",
            pictures.len()
        )));
    }
    settle(&mut layout)?;
    let found = match order.scale {
        Scale::Beside(what) => Some(measure(pictures, &layout, what).ok_or_else(|| {
            PhotoError::Photo(match what {
                Yardstick::Sheet => "la feuille A4 n'a pas été reconnue : posez-la bien à plat à \
                     côté de l'objet, entière dans plusieurs photos, sur un fond plus sombre ; ou \
                     donnez une mesure (« il fait 80 cm de haut »)"
                    .into(),
                Yardstick::Coin(_) => "la pièce n'a pas été reconnue : posez-la à plat à côté de \
                     l'objet, visible dans plusieurs photos ; ou donnez une mesure (« il fait \
                     80 cm de haut »)"
                    .into(),
            })
        })?),
        Scale::Usual(v) => {
            let sheet = measure(pictures, &layout, Yardstick::Sheet);
            if sheet.is_none() {
                notes.push(usual(v));
            }
            sheet
        }
        _ => None,
    };
    if !tick("échelle", 0.25) {
        return Err(PhotoError::Cancelled);
    }
    let light = found.and_then(|f| match order.scale {
        Scale::Beside(Yardstick::Sheet) | Scale::Usual(_) => white(pictures, &layout, &f),
        _ => None,
    });
    let slots: Vec<usize> = (0..pictures.len())
        .filter(|&i| kept[i] && layout.cameras[i].is_some())
        .collect();
    let views: Vec<View> = slots
        .par_iter()
        .filter_map(|&i| {
            let camera = layout.cameras[i].as_ref()?;
            let long = pictures[i].size[0].max(pictures[i].size[1]);
            let scale = (0.5 * f64::from(WORK_SIZE) / f64::from(long)).min(1.0);
            let mut v = View::new(&pictures[i], &masks[i], camera, scale);
            if let Some(found) = &found {
                // Le repère est détouré aussi : on ne sait pas ce qu'il cache.
                v.forget(|v, i| {
                    let px = Vec2::new((i % v.w) as f32 + 0.5, (i / v.w) as f32 + 0.5);
                    let d = v.lift(px, 1.0) - v.eye;
                    let p = v.eye - d * (v.eye.z / d.z);
                    d.z < 0.0 && found.covers(p.truncate().as_dvec2())
                });
            }
            Some(v)
        })
        .collect();
    let shape = fuse::build(&views, 4_000_000, order.hollow, &mut |v| {
        tick("forme", 0.25 + 0.5 * v)
    })?;
    let mut fine = shape.surface;
    let mut low = decimate(&fine, order.triangles);
    if !tick("texture", 0.8) {
        return Err(PhotoError::Cancelled);
    }
    let (uv, _) = unwrap(&low, order.texture);
    let mut paint = Paint::blank(&low, &uv, order.texture);
    let photos: Vec<(&Picture, Camera, &View)> = slots
        .iter()
        .zip(&views)
        .filter_map(|(&i, v)| Some((&pictures[i], layout.cameras[i]?, v)))
        .collect();
    paint.project(&low, &photos);
    let invented = 1.0 - paint.share();
    paint.unlight(&low, light);
    paint.fill();
    if !tick("niveaux de détail", 0.95) {
        return Err(PhotoError::Cancelled);
    }
    let raw = fine
        .size()
        .ok_or_else(|| PhotoError::Photo("forme vide".into()))?;
    let k = found.map_or_else(|| factor(order.scale, &raw), |f| f.scale);
    let shift = stand(&mut fine, k);
    for p in &mut low.points {
        *p = (*p - shift) * k as f32;
    }
    for p in &mut paint.place {
        *p = (*p - shift) * k as f32;
    }
    layout.transform(DMat3::IDENTITY, -shift.as_dvec3() * k, k);
    if invented > 0.02 {
        notes.push(format!(
            "{:.0} % de la surface n'est visible sur aucune photo : sa forme et sa couleur sont \
             devinées",
            invented * 100.0
        ));
    }
    let wall = shape.wall.map(|w| f64::from(w) * k);
    if let Some(w) = wall {
        notes.push(format!(
            "le fond du creux n'est pas mesuré partout : il a été prolongé avec une paroi de \
             {:.1} mm",
            w * 1000.0
        ));
    }
    let size = fine
        .size()
        .ok_or_else(|| PhotoError::Photo("forme vide".into()))?;
    let volume = fine.volume();
    let levels = levels(
        Level {
            surface: low,
            uv,
            paint,
        },
        order.lods,
    );
    tick("terminé", 1.0);
    Ok(Object {
        levels,
        size,
        volume,
        invented,
        wall,
        cameras: layout.cameras,
        notes,
    })
}

impl Paint {
    /// Recopie la texture d'un modèle plus fin : chaque texel prend la couleur du point de `from`
    /// qui lui fait face.
    pub(crate) fn copy(&mut self, s: &Surface, from: &Level) {
        let bvh = Bvh::new(&from.surface);
        let reach = s.bounds().map_or(1.0, |(a, b)| (b - a).length()) * 0.1;
        let top = &from.paint;
        let all: Vec<Option<Vec3>> = (0..self.color.len())
            .into_par_iter()
            .with_min_len(256)
            .map(|i| {
                if self.face[i] == 0 {
                    return None;
                }
                let (p, n) = (self.place[i], self.normal[i]);
                let hit = [n, -n]
                    .into_iter()
                    .filter_map(|d| bvh.cast(p - d * 1e-5 * reach, d, reach))
                    .min_by(|a, b| a.t.total_cmp(&b.t))?;
                let t = from.uv[hit.face as usize];
                let q = t[0] + (t[1] - t[0]) * hit.uv[0] + (t[2] - t[0]) * hit.uv[1];
                // Moyenne d'un petit carreau : la texture d'arrivée est plus grossière.
                let wide = (top.side / self.side).max(1);
                let base = (q * top.side as f32 - wide as f32 * 0.5).max(Vec2::ZERO);
                let (x, y) = (base.x as usize, base.y as usize);
                let (mut sum, mut count) = (Vec3::ZERO, 0f32);
                for k in 0..wide * wide {
                    let (x, y) = (x + k % wide, y + k / wide);
                    if x < top.side && y < top.side {
                        sum += top.color[y * top.side + x];
                        count += 1.0;
                    }
                }
                (count > 0.0).then(|| sum / count)
            })
            .collect();
        for (i, c) in all.into_iter().enumerate() {
            if let Some(c) = c {
                (self.color[i], self.seen[i]) = (c, 1.0);
            }
        }
        self.fill();
    }
}
