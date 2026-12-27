//! Miroir (phase 78) : capture faciale entièrement locale, sans cloud ni modèle téléchargé.
//!
//! - [`FaceTracker`] analyse des images d'un visage (webcam ou vidéo, RGBA en mémoire) :
//!   peau repérée en YCbCr, puis ouverture et largeur de la bouche, dents et paupières mesurées
//!   dans les zones du visage, calibrées sur toute la prise.
//! - [`analyze_voice`] tire la bouche de la voix seule (mode dégradé) : énergie, formants F1 /
//!   F2 estimés par un petit spectre (Goertzel) et bruit des fricatives → visèmes.
//! - [`FaceClip`] est le clip d'animation enregistré (`.seface`, JSON lisible) : canaux de
//!   [`FACE_CHANNELS`] échantillonnés à `fps`. Il s'applique à n'importe quel [`Character`],
//!   donc à n'importe quelle [`Figure`] ([`FaceClip::apply_to_figure`]).
//! - [`FaceCapture`] (composant ECS) joue un clip ou reçoit la capture en direct en jeu ; le
//!   système [`advance_face_capture`] avance le clip, et la vue ajoute ses muscles au visage. Rien de
//!   ce qui est lu sur un visage n'est écrit ailleurs : la capture en direct n'est ni enregistrée ni
//!   envoyée.
//!
//! Le pilote de webcam n'est pas dans ce crate : l'application qui a une caméra pousse ses
//! images RGBA dans [`FaceTracker::push`] (et le poids obtenu dans [`FaceCapture::live`]).

use se_core::FixedStep;
use se_ecs::component::Component;
use se_ecs::system::{Query, Res};
use serde::{Deserialize, Serialize};

use crate::face::Muscle;
use crate::{Catalog, Character, CharacterError, Figure, Viseme};

/// Version du format `.seface`.
pub const FACE_CLIP_VERSION: u32 = 1;
/// Extension des clips de capture faciale.
pub const FACE_CLIP_EXTENSION: &str = "seface";
/// Images par seconde par défaut d'un clip tiré de la voix.
pub const VOICE_FPS: f32 = 50.0;

/// Canaux d'un clip : les 5 blend shapes de la bouche (ordre de [`crate::MOUTH_MORPHS`]), puis
/// sourire, paupières et sourcils. Un ancien clip n'a que les huit premiers.
pub const FACE_CHANNELS: [&str; 17] = [
    "bouche_ouverte",
    "levres_rondes",
    "levres_etirees",
    "levres_fermees",
    "levres_dents",
    "sourire",
    "clignement_g",
    "clignement_d",
    "sourcil_interieur_g",
    "sourcil_interieur_d",
    "sourcil_exterieur_g",
    "sourcil_exterieur_d",
    "sourcil_bas_g",
    "sourcil_bas_d",
    "paupiere_haute_g",
    "paupiere_haute_d",
    "coins_bas",
];

/// Nombre de canaux.
pub const CHANNELS: usize = FACE_CHANNELS.len();

/// Une image d'un visage (RGBA 8 bits, lignes de haut en bas).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VideoFrame {
    /// Largeur (pixels).
    pub width: u32,
    /// Hauteur (pixels).
    pub height: u32,
    /// Pixels RGBA, `width × height × 4` octets.
    pub rgba: Vec<u8>,
}

/// Clip d'animation du visage (contenu d'un `.seface`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FaceClip {
    /// Version du format.
    pub version: u32,
    /// Origine : « video », « voix », « video+voix » ou « webcam ».
    pub source: String,
    /// Images par seconde.
    pub fps: f32,
    /// Noms des canaux (voir [`FACE_CHANNELS`]).
    pub channels: Vec<String>,
    /// Une ligne de poids (0 à 1) par image, dans l'ordre de `channels`.
    pub frames: Vec<Vec<f32>>,
    /// Part des images où un visage a été trouvé (1 pour la voix).
    #[serde(default)]
    pub confidence: f32,
}

impl FaceClip {
    fn new(source: &str, fps: f32, frames: Vec<[f32; CHANNELS]>, confidence: f32) -> Self {
        Self {
            version: FACE_CLIP_VERSION,
            source: source.to_owned(),
            fps,
            channels: FACE_CHANNELS.iter().map(|c| (*c).to_owned()).collect(),
            frames: frames
                .into_iter()
                .map(|f| f.iter().map(|v| (v * 1000.0).round() / 1000.0).collect())
                .collect(),
            confidence,
        }
    }

    /// Lit un `.seface`.
    ///
    /// # Errors
    /// [`CharacterError::File`] si le fichier est absent, son JSON invalide ou ses canaux
    /// inconnus.
    pub fn from_file(path: &std::path::Path) -> Result<Self, CharacterError> {
        let shown = path.display().to_string();
        let fail = |message: String| CharacterError::File {
            path: shown.clone(),
            message,
        };
        let text =
            std::fs::read_to_string(path).map_err(|e| fail(format!("lecture impossible : {e}")))?;
        let clip: Self =
            serde_json::from_str(&text).map_err(|e| fail(format!("JSON invalide : {e}")))?;
        clip.validate().map_err(|e| fail(e.to_string()))?;
        Ok(clip)
    }

    /// JSON indenté (contenu d'un `.seface`).
    #[must_use]
    pub fn to_pretty_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// Vérifie version, fps, canaux et poids.
    ///
    /// # Errors
    /// [`CharacterError::Invalid`] avec ce qui est attendu.
    pub fn validate(&self) -> Result<(), CharacterError> {
        let bad = |m: String| Err(CharacterError::Invalid(m));
        if self.version != FACE_CLIP_VERSION {
            return bad(format!(
                "clip version {} ; version lue : {FACE_CLIP_VERSION}",
                self.version
            ));
        }
        if !(1.0..=240.0).contains(&self.fps) {
            return bad(format!("fps {} hors de 1 à 240", self.fps));
        }
        for c in &self.channels {
            if !FACE_CHANNELS.contains(&c.as_str()) {
                return bad(format!(
                    "canal « {c} » inconnu ; canaux : {}",
                    FACE_CHANNELS.join(", ")
                ));
            }
        }
        if let Some((i, _)) = self
            .frames
            .iter()
            .enumerate()
            .find(|(_, f)| f.len() != self.channels.len())
        {
            return bad(format!(
                "image {i} : {} poids pour {} canaux",
                self.frames[i].len(),
                self.channels.len()
            ));
        }
        Ok(())
    }

    /// Durée (s).
    #[must_use]
    pub fn duration(&self) -> f32 {
        self.frames.len() as f32 / self.fps.max(1.0)
    }

    /// Poids de tous les canaux de [`FACE_CHANNELS`] à l'instant `t` (interpolation linéaire ;
    /// 0 avant le début et après la fin ; un canal absent du clip vaut 0).
    #[must_use]
    pub fn sample(&self, t: f32) -> [f32; CHANNELS] {
        let x = t * self.fps;
        if self.frames.is_empty() || x < 0.0 || x > self.frames.len() as f32 {
            return [0.0; CHANNELS];
        }
        let i = (x.floor() as usize).min(self.frames.len() - 1);
        let j = (i + 1).min(self.frames.len() - 1);
        let s = x - i as f32;
        let mut out = [0.0; CHANNELS];
        for (k, name) in self.channels.iter().enumerate() {
            if let Some(c) = FACE_CHANNELS.iter().position(|n| n == name) {
                let a = self.frames[i][k];
                let b = self.frames[j][k];
                out[c] = a + (b - a) * s;
            }
        }
        out
    }

    /// Bouche seule à l'instant `t`, dans l'ordre de [`crate::MOUTH_MORPHS`].
    #[must_use]
    pub fn mouth_at(&self, t: f32) -> [f32; 5] {
        let w = self.sample(t);
        [w[0], w[1], w[2], w[3], w[4]]
    }

    /// Écrit les poids de l'instant `t` dans les blend shapes du personnage qui les possède
    /// (bouche, sourire, paupières, sourcils).
    pub fn apply_to(&self, character: &mut Character, catalog: &Catalog, t: f32) {
        apply_weights(character, catalog, &self.sample(t));
    }

    /// Personnage de rendu d'une Figure, animé par ce clip à l'instant `t`.
    #[must_use]
    pub fn apply_to_figure(&self, figure: &Figure, catalog: &Catalog, t: f32) -> Character {
        let mut character = figure.to_character(catalog);
        self.apply_to(&mut character, catalog, t);
        character
    }
}

fn apply_weights(character: &mut Character, catalog: &Catalog, w: &[f32; CHANNELS]) {
    let available = character.available_morphs(catalog);
    for (k, name) in FACE_CHANNELS.iter().enumerate() {
        for muscle in Muscle::named(name) {
            let morph = muscle.morph();
            if available.iter().any(|a| a == morph) {
                character
                    .morphs
                    .insert(morph.to_owned(), w[k].clamp(0.0, 1.0));
            }
        }
    }
}

// ---------------------------------------------------------------------------------------
// Vidéo
// ---------------------------------------------------------------------------------------

/// Mesures brutes d'une image (avant calibration).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct RawFace {
    found: bool,
    /// Hauteur de l'intérieur de la bouche / hauteur du visage.
    opening: f32,
    /// Largeur de la bouche (lèvres + intérieur) / largeur du visage.
    width: f32,
    /// Part de pixels de dents dans la bouche.
    teeth: f32,
    /// Coins de la bouche relevés (sourire) : différence de hauteur coins / centre.
    smile: f32,
    /// Part de pixels sombres (iris, cils) dans chaque zone d'œil.
    eye_l: f32,
    eye_r: f32,
    /// Hauteur du sourcil au-dessus de l'œil / hauteur du visage, intérieur puis extérieur ;
    /// 0 : non vu.
    brow_l: [f32; 2],
    brow_r: [f32; 2],
}

/// Analyse d'une suite d'images d'un visage → [`FaceClip`]. Tout est local et déterministe.
#[derive(Debug, Clone, Default)]
pub struct FaceTracker {
    raw: Vec<RawFace>,
}

fn ycbcr(p: &[u8]) -> (f32, f32, f32) {
    let (r, g, b) = (f32::from(p[0]), f32::from(p[1]), f32::from(p[2]));
    let y = 0.299 * r + 0.587 * g + 0.114 * b;
    let cb = 128.0 - 0.168_736 * r - 0.331_264 * g + 0.5 * b;
    let cr = 128.0 + 0.5 * r - 0.418_688 * g - 0.081_312 * b;
    (y, cb, cr)
}

fn is_skin(cb: f32, cr: f32) -> bool {
    // Plage classique de la peau en CbCr (Chai et Ngan), toutes carnations.
    (77.0..=127.0).contains(&cb) && (133.0..=173.0).contains(&cr)
}

impl FaceTracker {
    /// Nouveau suivi, vide.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Images analysées.
    #[must_use]
    pub fn len(&self) -> usize {
        self.raw.len()
    }

    /// `true` si aucune image n'a été analysée.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.raw.is_empty()
    }

    /// Analyse une image et la garde pour [`Self::finish`].
    pub fn push(&mut self, frame: &VideoFrame) {
        self.raw.push(measure(frame));
    }

    /// Poids de la dernière image, calibrés sur les images déjà vues (capture en direct).
    #[must_use]
    pub fn latest(&self) -> [f32; CHANNELS] {
        calibrate(&self.raw)
            .last()
            .copied()
            .unwrap_or([0.0; CHANNELS])
    }

    /// Clip calibré sur toute la prise, à `fps` images par seconde.
    #[must_use]
    pub fn finish(&self, fps: f32) -> FaceClip {
        let found = self.raw.iter().filter(|r| r.found).count();
        let confidence = found as f32 / self.raw.len().max(1) as f32;
        FaceClip::new("video", fps.max(1.0), calibrate(&self.raw), confidence)
    }
}

#[allow(clippy::too_many_lines)]
fn measure(frame: &VideoFrame) -> RawFace {
    let (w, h) = (frame.width as usize, frame.height as usize);
    if w < 8 || h < 8 || frame.rgba.len() < w * h * 4 {
        return RawFace::default();
    }
    let px = |x: usize, y: usize| &frame.rgba[(y * w + x) * 4..(y * w + x) * 4 + 4];
    // 1. Peau : boîte du visage = lignes et colonnes assez riches en peau.
    let mut rows = vec![0usize; h];
    let mut cols = vec![0usize; w];
    let (mut sy, mut scr, mut n) = (0.0f64, 0.0f64, 0usize);
    for (y, row) in rows.iter_mut().enumerate() {
        for (x, col) in cols.iter_mut().enumerate() {
            let (yy, cb, cr) = ycbcr(px(x, y));
            if is_skin(cb, cr) {
                *row += 1;
                *col += 1;
                sy += f64::from(yy);
                scr += f64::from(cr);
                n += 1;
            }
        }
    }
    if n < w * h / 50 {
        return RawFace::default();
    }
    let span = |v: &[usize]| {
        let max = v.iter().copied().max().unwrap_or(0);
        let lim = max / 4;
        let a = v.iter().position(|c| *c > lim).unwrap_or(0);
        let b = v.iter().rposition(|c| *c > lim).unwrap_or(v.len() - 1);
        (a, b.max(a + 1))
    };
    let (top, bottom) = span(&rows);
    let (left, right) = span(&cols);
    let fh = (bottom - top) as f32;
    let fw = (right - left) as f32;
    let skin_y = (sy / n as f64) as f32;
    let skin_cr = (scr / n as f64) as f32;
    let at = |fx: f32, fy: f32| {
        (
            (left as f32 + fx * fw).clamp(0.0, (w - 1) as f32) as usize,
            (top as f32 + fy * fh).clamp(0.0, (h - 1) as f32) as usize,
        )
    };
    // 2. Bouche : intérieur sombre, lèvres plus rouges que la peau, dents claires.
    let (mx0, my0) = at(0.22, 0.6);
    let (mx1, my1) = at(0.78, 0.95);
    let mut inner_rows = 0usize;
    let (mut mxmin, mut mxmax) = (usize::MAX, 0usize);
    let (mut teeth, mut mouth_px) = (0usize, 0usize);
    let mut lip_rows: Vec<(usize, usize, usize)> = Vec::new();
    for y in my0..=my1 {
        let mut inner = 0;
        let (mut lmin, mut lmax) = (usize::MAX, 0usize);
        for x in mx0..=mx1 {
            let p = px(x, y);
            let (yy, cb, cr) = ycbcr(p);
            let dark = yy < skin_y * 0.55;
            let lip = cr > skin_cr + 10.0 && !dark;
            let bright =
                yy > skin_y * 1.12 && (cb - 128.0).abs() < 12.0 && (cr - 128.0).abs() < 12.0;
            if dark || bright {
                inner += usize::from(dark);
                teeth += usize::from(bright);
                mouth_px += 1;
            }
            if dark || lip || bright {
                mxmin = mxmin.min(x);
                mxmax = mxmax.max(x);
                lmin = lmin.min(x);
                lmax = lmax.max(x);
            }
        }
        if inner >= 2 {
            inner_rows += 1;
        }
        if lmax >= lmin && lmin != usize::MAX {
            lip_rows.push((y, lmin, lmax));
        }
    }
    let width = if mxmax >= mxmin && mxmin != usize::MAX {
        (mxmax - mxmin) as f32 / fw
    } else {
        0.0
    };
    // Sourire : les coins (extrémités) plus hauts que le centre de la bouche.
    let smile = if let (Some(first), Some(last)) = (lip_rows.first(), lip_rows.last()) {
        let center_y = (first.0 + last.0) as f32 * 0.5;
        let corner = lip_rows
            .iter()
            .filter(|r| r.1 <= mxmin + 1 || r.2 + 1 >= mxmax)
            .map(|r| r.0 as f32)
            .sum::<f32>()
            / lip_rows
                .iter()
                .filter(|r| r.1 <= mxmin + 1 || r.2 + 1 >= mxmax)
                .count()
                .max(1) as f32;
        (center_y - corner) / fh
    } else {
        0.0
    };
    // 3. Yeux : part de pixels sombres dans chaque zone (paupière fermée = peau).
    let eye = |x0: f32, x1: f32| {
        let (ax, ay) = at(x0, 0.3);
        let (bx, by) = at(x1, 0.5);
        let (mut dark, mut total) = (0usize, 0usize);
        for y in ay..=by {
            for x in ax..=bx {
                let (yy, _, _) = ycbcr(px(x, y));
                dark += usize::from(yy < skin_y * 0.5);
                total += 1;
            }
        }
        dark as f32 / total.max(1) as f32
    };
    // 4. Sourcils : la bande sombre au-dessus de l'œil, séparée de lui et des cheveux par de la peau.
    let brow = |x0: f32, x1: f32| {
        let (ax, ay) = at(x0, 0.14);
        let (bx, by) = at(x1, 0.5);
        let dark_row = |y: usize| {
            let dark = (ax..=bx)
                .filter(|x| ycbcr(px(*x, y)).0 < skin_y * 0.6)
                .count();
            dark * 5 > bx - ax
        };
        // Bandes sombres de bas en haut : l'œil, puis le sourcil.
        let mut bands: Vec<(usize, usize)> = Vec::new();
        for y in (ay..=by).rev().filter(|y| dark_row(*y)) {
            match bands.last_mut() {
                Some(band) if band.0 == y + 1 => band.0 = y,
                _ => bands.push((y, y)),
            }
        }
        match bands.as_slice() {
            [eye, brow, ..] if brow.0 > ay => (eye.1 as f32 - (brow.0 + brow.1) as f32 * 0.5) / fh,
            _ => 0.0,
        }
    };
    RawFace {
        found: true,
        // Une seule rangée sombre est la jointure des lèvres, pas une ouverture.
        opening: inner_rows.saturating_sub(1) as f32 / fh,
        width,
        teeth: teeth as f32 / mouth_px.max(1) as f32,
        smile,
        // Image non retournée : l'œil gauche du sujet est à droite de l'image.
        eye_l: eye(0.55, 0.85),
        eye_r: eye(0.15, 0.45),
        brow_l: [brow(0.58, 0.70), brow(0.70, 0.82)],
        brow_r: [brow(0.30, 0.42), brow(0.18, 0.30)],
    }
}

fn percentile(values: &mut [f32], q: f32) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(f32::total_cmp);
    values[((values.len() - 1) as f32 * q).round() as usize]
}

/// Calibre les mesures sur la prise : l'ouverture maximale (95e centile) devient 1, la
/// largeur médiane de la bouche est la largeur neutre.
fn calibrate(raw: &[RawFace]) -> Vec<[f32; CHANNELS]> {
    let found: Vec<&RawFace> = raw.iter().filter(|r| r.found).collect();
    let pick = |f: fn(&RawFace) -> f32| found.iter().map(|r| f(r)).collect::<Vec<f32>>();
    let open_max = percentile(&mut pick(|r| r.opening), 0.95).max(1e-3);
    let width_mid = percentile(&mut pick(|r| r.width), 0.5).max(1e-3);
    let eye_l_max = percentile(&mut pick(|r| r.eye_l), 0.9).max(1e-3);
    let eye_r_max = percentile(&mut pick(|r| r.eye_r), 0.9).max(1e-3);
    let smile_max = percentile(&mut pick(|r| r.smile), 0.95).max(0.02);
    let down_max = percentile(&mut pick(|r| -r.smile), 0.95).max(0.02);
    // Œil au repos : le milieu des images où il est ouvert.
    let rest = |f: fn(&RawFace) -> f32, max: f32| {
        let mut open: Vec<f32> = (found.iter().map(|r| f(r)))
            .filter(|v| *v > max * 0.5)
            .collect();
        percentile(&mut open, 0.5).max(1e-3)
    };
    let eye_l_mid = rest(|r| r.eye_l, eye_l_max);
    let eye_r_mid = rest(|r| r.eye_r, eye_r_max);
    let brows = {
        let seen: [fn(&RawFace) -> f32; 4] = [
            |r| r.brow_l[0],
            |r| r.brow_r[0],
            |r| r.brow_l[1],
            |r| r.brow_r[1],
        ];
        seen.map(|f| (f, rest(f, 0.0)))
    };
    let mut prev = [0.0f32; CHANNELS];
    raw.iter()
        .map(|r| {
            if !r.found {
                // Visage perdu : on garde la dernière pose, qui retombe vers le repos.
                prev = prev.map(|v| v * 0.8);
                return prev;
            }
            let jaw = (r.opening / open_max).clamp(0.0, 1.0);
            let rel = r.width / width_mid - 1.0;
            let wide = (rel / 0.3).clamp(0.0, 1.0);
            let round = (-rel / 0.25).clamp(0.0, 1.0);
            let closed = if jaw < 0.08 && r.width > 0.0 {
                1.0 - jaw / 0.08
            } else {
                0.0
            };
            let teeth = (r.teeth * 3.0).clamp(0.0, 1.0) * (1.0 - jaw);
            // Course d'un sourcil : à peu près 3 % de la hauteur du visage vers le haut, 2 % vers le
            // bas. Caché (œil fermé), il reste où il était.
            let shift = brows.map(|(height, mid)| match height(r) {
                h if h > 0.0 => Some(h - mid),
                _ => None,
            });
            let up =
                |k: usize| shift[k].map_or(prev[8 + k], |s| ((s - 0.004) / 0.03).clamp(0.0, 1.0));
            let low = |side: usize| match (shift[side], shift[side + 2]) {
                (Some(a), Some(b)) => ((-(a + b) * 0.5 - 0.004) / 0.02).clamp(0.0, 1.0),
                _ => prev[12 + side],
            };
            let out = [
                jaw,
                round,
                wide,
                closed,
                teeth,
                (r.smile / smile_max).clamp(0.0, 1.0) * f32::from(u8::from(smile_max > 0.02)),
                (1.0 - r.eye_l / eye_l_max).clamp(0.0, 1.0),
                (1.0 - r.eye_r / eye_r_max).clamp(0.0, 1.0),
                up(0),
                up(1),
                up(2),
                up(3),
                low(0),
                low(1),
                ((r.eye_l / eye_l_mid - 1.25) * 2.0).clamp(0.0, 1.0),
                ((r.eye_r / eye_r_mid - 1.25) * 2.0).clamp(0.0, 1.0),
                (-r.smile / down_max).clamp(0.0, 1.0) * f32::from(u8::from(down_max > 0.02)),
            ];
            prev = out;
            out
        })
        .collect()
}

// ---------------------------------------------------------------------------------------
// Voix
// ---------------------------------------------------------------------------------------

/// Puissance du signal à la fréquence `f` (algorithme de Goertzel, fenêtre de Hann).
fn goertzel(samples: &[f32], rate: f32, f: f32) -> f32 {
    let n = samples.len();
    let coeff = 2.0 * (std::f32::consts::TAU * f / rate).cos();
    let (mut s1, mut s2) = (0.0f32, 0.0f32);
    for (i, x) in samples.iter().enumerate() {
        let hann = 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / n as f32).cos();
        let s0 = x * hann + coeff * s1 - s2;
        s2 = s1;
        s1 = s0;
    }
    (s1 * s1 + s2 * s2 - coeff * s1 * s2).max(0.0)
}

/// Visème d'une tranche de voix, avec son niveau (0 à 1).
fn classify(window: &[f32], rate: f32, level: f32, voiced: bool) -> Viseme {
    if !voiced {
        return Viseme::Repos;
    }
    // Spectre grossier de 200 à 3000 Hz, lissé sur 3 bandes (enveloppe des formants).
    let freqs: Vec<f32> = (0..57).map(|k| 200.0 + k as f32 * 50.0).collect();
    let power: Vec<f32> = freqs.iter().map(|f| goertzel(window, rate, *f)).collect();
    let smooth: Vec<f32> = (0..power.len())
        .map(|k| {
            let a = power[k.saturating_sub(1)];
            let c = power[(k + 1).min(power.len() - 1)];
            0.25 * a + 0.5 * power[k] + 0.25 * c
        })
        .collect();
    let peak = |lo: f32, hi: f32| {
        freqs
            .iter()
            .zip(&smooth)
            .filter(|(f, _)| (lo..hi).contains(*f))
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map_or((0.0, 0.0), |(f, p)| (*f, *p))
    };
    let (f1, p1) = peak(200.0, 1000.0);
    let (f2, _) = peak(f1 + 250.0, 3000.0);
    let low: f32 = power.iter().sum();
    let high: f32 = [4000.0, 5000.0, 6000.0]
        .iter()
        .map(|f| goertzel(window, rate, *f))
        .sum::<f32>()
        * 19.0;
    if high > low * 1.5 || p1 <= 0.0 {
        return if level > 0.3 { Viseme::Ch } else { Viseme::F };
    }
    if f1 >= 650.0 {
        Viseme::A
    } else if f2 >= 1900.0 {
        if f1 < 420.0 { Viseme::I } else { Viseme::E }
    } else if f2 <= 1150.0 {
        if f1 < 420.0 { Viseme::U } else { Viseme::O }
    } else {
        Viseme::L
    }
}

/// Clip du visage depuis la voix seule (mode dégradé, aussi utilisé avec la vidéo pour
/// renforcer la bouche). `samples` : son mono, `rate` : fréquence d'échantillonnage.
#[must_use]
pub fn analyze_voice(samples: &[f32], rate: u32) -> FaceClip {
    let rate_f = rate.max(8000) as f32;
    let hop = (rate_f / VOICE_FPS) as usize;
    let count = samples.len() / hop.max(1);
    // Fenêtre centrée sur l'image : la mesure n'a ni avance ni retard.
    let slice = |i: usize| {
        &samples
            [(i * hop).saturating_sub(hop).min(samples.len())..(i * hop + hop).min(samples.len())]
    };
    let rms: Vec<f32> = (0..count)
        .map(|i| {
            let s = slice(i);
            (s.iter().map(|x| x * x).sum::<f32>() / s.len().max(1) as f32).sqrt()
        })
        .collect();
    let max = rms.iter().copied().fold(0.0f32, f32::max).max(1e-6);
    let threshold = max * 0.1;
    let mut visemes: Vec<(Viseme, f32)> = (0..count)
        .map(|i| {
            let s = slice(i);
            let level = (rms[i] / max).sqrt();
            (classify(s, rate_f, level, rms[i] > threshold), level)
        })
        .collect();
    // Un silence bref au milieu de la parole = lèvres fermées (m, b, p).
    let mut i = 0;
    while i < visemes.len() {
        if visemes[i].0 == Viseme::Repos {
            let start = i;
            while i < visemes.len() && visemes[i].0 == Viseme::Repos {
                i += 1;
            }
            let short = i - start <= 7;
            if short && start > 0 && i < visemes.len() {
                for v in &mut visemes[start..i] {
                    v.0 = Viseme::M;
                }
            }
        } else {
            i += 1;
        }
    }
    let mut frames: Vec<[f32; CHANNELS]> = visemes
        .iter()
        .map(|(v, level)| {
            let m = v.weights();
            let scale = if *v == Viseme::M {
                1.0
            } else {
                level.clamp(0.3, 1.0)
            };
            let mut target = [0.0f32; CHANNELS];
            for k in 0..5 {
                target[k] = m[k] * if k == 3 { 1.0 } else { scale };
            }
            target
        })
        .collect();
    // Lissage : la bouche ne saute pas d'une forme à l'autre en 20 ms. Dans les deux sens, elle ne
    // prend pas de retard sur la voix.
    let mut smooth = |order: &mut dyn Iterator<Item = usize>| {
        let mut prev = [0.0f32; CHANNELS];
        for i in order {
            for (p, v) in prev.iter_mut().zip(&mut frames[i]) {
                *p += (*v - *p) * 0.6;
                *v = *p;
            }
        }
    };
    smooth(&mut (0..count));
    smooth(&mut (0..count).rev());
    // Lèvres jointes : la bouche n'est pas ouverte.
    for f in &mut frames {
        f[0] *= 1.0 - f[3];
    }
    FaceClip::new("voix", VOICE_FPS, frames, 1.0)
}

/// Combine la vidéo et la voix d'une même prise : la vidéo mène quand le visage est vu, la
/// voix complète (lèvres fermées, arrondi) et prend le relais quand le visage est perdu.
#[must_use]
pub fn combine(video: &FaceClip, voice: &FaceClip) -> FaceClip {
    let n = video.frames.len();
    let fps = video.fps;
    let frames = (0..n)
        .map(|i| {
            let t = i as f32 / fps;
            let a = video.sample(t);
            let b = voice.sample(t);
            let seen = video.frames[i].iter().any(|v| *v > 0.0) || video.confidence > 0.5;
            let wv = if seen { 0.75 } else { 0.0 };
            let mut out = [0.0f32; CHANNELS];
            for k in 0..CHANNELS {
                out[k] = if k >= 5 {
                    a[k]
                } else {
                    wv * a[k] + (1.0 - wv) * b[k]
                };
            }
            out
        })
        .collect();
    FaceClip::new("video+voix", fps, frames, video.confidence)
}

// ---------------------------------------------------------------------------------------
// ECS
// ---------------------------------------------------------------------------------------

/// Capture faciale portée par un personnage : joue un clip ou reçoit la capture en direct.
#[derive(Component, Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FaceCapture {
    /// Clip `.seface` joué (chemin relatif aux assets, information).
    #[serde(default)]
    pub path: String,
    /// Clip joué (vide en direct).
    #[serde(default)]
    pub clip: Option<FaceClip>,
    /// Temps écoulé (s).
    #[serde(default)]
    pub time: f32,
    /// Rejoue le clip en boucle.
    #[serde(default)]
    pub looping: bool,
    /// Poids poussés en direct (webcam en jeu), prioritaires sur le clip. Jamais écrits : ni dans une
    /// scène, ni sur le réseau.
    #[serde(default, skip_serializing)]
    pub live: Option<Vec<f32>>,
}

impl FaceCapture {
    /// Poids courants dans l'ordre de [`FACE_CHANNELS`].
    #[must_use]
    pub fn current(&self) -> [f32; CHANNELS] {
        if let Some(live) = &self.live {
            return std::array::from_fn(|k| live.get(k).copied().unwrap_or(0.0));
        }
        self.clip
            .as_ref()
            .map_or([0.0; CHANNELS], |c| c.sample(self.time))
    }
}

/// Système à pas fixe : avance les clips. La vue lit [`FaceCapture::current`] ; rien n'est copié dans
/// le [`Character`], qui part sur le réseau.
pub fn advance_face_capture(step: Res<FixedStep>, mut query: Query<&mut FaceCapture>) {
    for mut cap in &mut query {
        let Some(d) = cap.clip.as_ref().map(FaceClip::duration) else {
            continue;
        };
        if cap.time >= d && !cap.looping {
            continue;
        }
        cap.time += step.0;
        if cap.looping && d > 0.0 {
            cap.time %= d;
        }
    }
}
