//! Phase 206 : usure d'un objet (corrosion, poussière, boue, peinture partie, lustre, rayures).
//!
//! Ici, seulement l'état et sa forme courte ; les lois sont dans `se_wear`. La boîte de l'objet a
//! six faces de 4 × 4 cases : assez pour dire « le bas des portes » ou « l'aile gauche », et moins
//! de 1 Ko par objet dans une sauvegarde.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD_NO_PAD;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::component::Component;
use crate::material::named_enum;

/// Cases par côté d'une face.
pub const WEAR_SIDE: usize = 4;
/// Cases d'une face.
pub const WEAR_FACE: usize = WEAR_SIDE * WEAR_SIDE;
/// Cases d'un objet : faces −X, +X, −Y, +Y, −Z, +Z.
pub const WEAR_CELLS: usize = 6 * WEAR_FACE;
/// Rayures gardées par objet ; au-delà, la moins profonde s'efface.
pub const MAX_SCRATCHES: usize = 12;

named_enum!(
    /// Ce que l'air fait à la matière nue.
    Tarnish, "ternissure", {
        /// Rien de visible (verre, pierre, plastique, inox, or).
        #[default]
        None = "none",
        /// Acier, fer, fonte : rouille.
        Rust = "rust",
        /// Zinc, acier galvanisé : gris mat.
        Zinc = "zinc",
        /// Cuivre, laiton, bronze : brun puis vert-de-gris.
        Copper = "copper",
        /// Aluminium : blanc terne.
        Aluminium = "aluminium",
        /// Bois : gris argenté.
        Wood = "wood",
    }
);

/// Une rayure : un trait droit creusé dans la surface.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Scratch {
    /// Un bout, dans le repère de l'objet (avant l'échelle).
    pub from: [f32; 3],
    /// L'autre bout.
    pub to: [f32; 3],
    /// Largeur (mm).
    pub width: f32,
    /// Profondeur (µm).
    pub depth: f32,
    /// Dose de corrosion de l'objet quand elle a été faite : le fond rouille depuis ce jour.
    pub born: f32,
}

/// Couches de la carte.
pub const WEAR_LAYERS: usize = 5;

/// Carte d'usure : une valeur par case et par couche.
#[derive(Debug, Clone, PartialEq)]
pub struct WearMap {
    /// Poussière (g/m²).
    pub dust: [f32; WEAR_CELLS],
    /// Boue sèche (g/m²).
    pub mud: [f32; WEAR_CELLS],
    /// Part de la surface dont la peinture est partie (0 à 1).
    pub bare: [f32; WEAR_CELLS],
    /// Lustre laissé par les mains et les pas (0 à 1).
    pub shine: [f32; WEAR_CELLS],
    /// Dose de corrosion de l'objet quand la case a été mise à nu ou poncée.
    pub born: [f32; WEAR_CELLS],
}

impl Default for WearMap {
    fn default() -> Self {
        let none = [0.0; WEAR_CELLS];
        Self {
            dust: none,
            mud: none,
            bare: none,
            shine: none,
            born: none,
        }
    }
}

impl WearMap {
    fn layers(&self) -> [&[f32; WEAR_CELLS]; WEAR_LAYERS] {
        [&self.dust, &self.mud, &self.bare, &self.shine, &self.born]
    }

    fn layers_mut(&mut self) -> [&mut [f32; WEAR_CELLS]; WEAR_LAYERS] {
        [
            &mut self.dust,
            &mut self.mud,
            &mut self.bare,
            &mut self.shine,
            &mut self.born,
        ]
    }

    /// Rien nulle part.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.layers().iter().all(|l| l.iter().all(|v| *v == 0.0))
    }
}

/// Usure d'un objet. Écrite par le moteur ; un créateur la demande d'une phrase (`wear_age`) et
/// n'écrit d'ordinaire que `coat`.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Wear {
    /// Ce que devient la matière nue.
    pub tarnish: Tarnish,
    /// Épaisseur de peinture (µm) ; 0 : surface nue.
    #[serde(serialize_with = "short")]
    pub coat: f32,
    /// Épaisseur de la pièce (mm), pour savoir ce que la rouille lui retire ; 0 : inconnue.
    #[serde(serialize_with = "short")]
    pub wall: f32,
    /// Centre de la boîte de l'objet, dans son repère (avant l'échelle).
    #[serde(serialize_with = "short_box")]
    pub center: [f32; 3],
    /// Taille de cette boîte.
    #[serde(serialize_with = "short_box")]
    pub size: [f32; 3],
    /// Date (jours de `YearClock`) jusqu'où l'usure est calculée ; négative : pas encore datée.
    #[serde(serialize_with = "short_day")]
    pub day: f64,
    /// Dose de corrosion reçue : la perte (µm) vaut `dose^b`, `b` étant l'exposant du métal.
    #[serde(serialize_with = "short")]
    pub dose: f32,
    /// Vie de la peinture déjà passée (1 : durée de vie prévue).
    #[serde(serialize_with = "short")]
    pub chalk: f32,
    /// Part de la résistance qui reste (1 : intacte), calculée d'après la perte et `wall`.
    #[serde(serialize_with = "short")]
    pub strength: f32,
    /// Carte des six faces.
    #[serde(
        serialize_with = "write_map",
        deserialize_with = "read_map",
        skip_serializing_if = "blank"
    )]
    pub map: Box<WearMap>,
    /// Rayures, de la plus ancienne à la plus récente.
    #[serde(
        serialize_with = "write_scratches",
        deserialize_with = "read_scratches",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub scratches: Vec<Scratch>,
}

/// Quatre chiffres suffisent, et un objet usé tient en moins d'un kilo-octet.
fn rounded(v: f32) -> f32 {
    if v == 0.0 || !v.is_finite() {
        return v;
    }
    let step = 10f64.powi(3 - f64::from(v.abs()).log10().floor() as i32);
    ((f64::from(v) * step).round() / step) as f32
}

fn short<S: Serializer>(v: &f32, to: S) -> Result<S::Ok, S::Error> {
    to.serialize_f32(rounded(*v))
}

fn short_box<S: Serializer>(v: &[f32; 3], to: S) -> Result<S::Ok, S::Error> {
    v.map(rounded).serialize(to)
}

/// À la minute et demie près.
fn short_day<S: Serializer>(v: &f64, to: S) -> Result<S::Ok, S::Error> {
    to.serialize_f64((v * 1000.0).round() / 1000.0)
}

fn blank(map: &WearMap) -> bool {
    map.is_clean()
}

impl Default for Wear {
    fn default() -> Self {
        Self {
            tarnish: Tarnish::None,
            coat: 0.0,
            wall: 0.0,
            center: [0.0; 3],
            size: [1.0; 3],
            day: -1.0,
            dose: 0.0,
            chalk: 0.0,
            strength: 1.0,
            map: Box::default(),
            scratches: Vec::new(),
        }
    }
}

impl Wear {
    /// Case qui contient le point `at` (repère de l'objet) sur la face qui regarde vers `normal`.
    #[must_use]
    pub fn cell(&self, at: [f32; 3], normal: [f32; 3]) -> usize {
        let axis = (0..3)
            .max_by(|a, b| normal[*a].abs().total_cmp(&normal[*b].abs()))
            .unwrap_or(1);
        let face = 2 * axis + usize::from(normal[axis] > 0.0);
        let [u, v] = Self::across(axis).map(|k| {
            let part = (at[k] - self.center[k]) / self.size[k].max(1e-4) + 0.5;
            ((part * WEAR_SIDE as f32).max(0.0) as usize).min(WEAR_SIDE - 1)
        });
        face * WEAR_FACE + v * WEAR_SIDE + u
    }

    /// Axes des colonnes et des lignes d'une face perpendiculaire à `axis`.
    #[must_use]
    pub fn across(axis: usize) -> [usize; 2] {
        match axis {
            0 => [2, 1],
            1 => [0, 2],
            _ => [0, 1],
        }
    }

    /// Centre d'une case, dans le repère de l'objet, et normale de sa face.
    #[must_use]
    pub fn cell_center(&self, cell: usize) -> ([f32; 3], [f32; 3]) {
        let (face, inside) = (cell / WEAR_FACE, cell % WEAR_FACE);
        let (axis, up) = (face / 2, face % 2 == 1);
        let side = if up { 0.5 } else { -0.5 };
        let mut part = [0.0; 3];
        part[axis] = side;
        let [u, v] = Self::across(axis);
        part[u] = ((inside % WEAR_SIDE) as f32 + 0.5) / WEAR_SIDE as f32 - 0.5;
        part[v] = ((inside / WEAR_SIDE) as f32 + 0.5) / WEAR_SIDE as f32 - 0.5;
        let mut normal = [0.0; 3];
        normal[axis] = 2.0 * side;
        let at = std::array::from_fn(|k| self.center[k] + part[k] * self.size[k]);
        (at, normal)
    }

    /// Face du point `at` (repère de l'objet) : la plus proche de la boîte.
    #[must_use]
    pub fn nearest_normal(&self, at: [f32; 3]) -> [f32; 3] {
        let part: [f32; 3] =
            std::array::from_fn(|k| (at[k] - self.center[k]) / self.size[k].max(1e-4));
        // Distance à la face, en mètres : une plaque mince est touchée sur le plat.
        let axis = (0..3)
            .min_by(|a, b| {
                let gap = |k: usize| (0.5 - part[k].abs()).abs() * self.size[k];
                gap(*a).total_cmp(&gap(*b))
            })
            .unwrap_or(1);
        let mut normal = [0.0; 3];
        normal[axis] = if part[axis] < 0.0 { -1.0 } else { 1.0 };
        normal
    }

    /// Ajoute une rayure ; une de trop efface la moins profonde.
    pub fn add_scratch(&mut self, scratch: Scratch) {
        self.scratches.push(scratch);
        if self.scratches.len() > MAX_SCRATCHES {
            let last = self.scratches.len() - 1;
            let least = (0..last)
                .min_by(|a, b| {
                    let weight = |i: usize| self.scratches[i].depth * self.scratches[i].width;
                    weight(*a).total_cmp(&weight(*b))
                })
                .unwrap_or(0);
            self.scratches.remove(least);
        }
    }

    /// Vérifie les valeurs.
    ///
    /// # Errors
    /// Champ hors bornes.
    pub fn validate(&self) -> Result<(), String> {
        let sound = |name: &str, v: f32, most: f32| {
            if v.is_finite() && (0.0..=most).contains(&v) {
                Ok(())
            } else {
                Err(format!("« {name} » doit être entre 0 et {most} (reçu {v})"))
            }
        };
        sound("coat", self.coat, 10_000.0)?;
        sound("wall", self.wall, 100_000.0)?;
        sound("dose", self.dose, f32::MAX)?;
        sound("chalk", self.chalk, 1e6)?;
        sound("strength", self.strength, 1.0)?;
        if self.size.iter().any(|s| !s.is_finite() || *s <= 0.0) {
            return Err(format!(
                "« size » : trois tailles positives attendues, reçu {:?}",
                self.size
            ));
        }
        Ok(())
    }
}

/// Octets au plus de la carte avant de passer aux cases de 4 bits.
const FINE_BYTES: usize = 400;

/// Carte en octets : par couche et par face, rien, une valeur unie, ou un maximum et 16 parts.
fn pack(map: &WearMap, fine: bool) -> Vec<u8> {
    let mut out = vec![u8::from(fine)];
    for layer in map.layers() {
        for face in layer.chunks_exact(WEAR_FACE) {
            let most = face.iter().copied().fold(0.0f32, f32::max);
            let least = face.iter().copied().fold(f32::MAX, f32::min);
            if most <= 0.0 || !most.is_finite() {
                out.push(0);
                continue;
            }
            let flat = most - least <= 0.002 * most;
            out.push(if flat { 1 } else { 2 });
            out.extend(most.to_le_bytes());
            if flat {
                continue;
            }
            let level = |v: f32, steps: f32| ((v / most).clamp(0.0, 1.0) * steps).round() as u8;
            if fine {
                out.extend(face.iter().map(|v| level(*v, 255.0)));
            } else {
                out.extend(
                    face.chunks_exact(2)
                        .map(|p| level(p[0], 15.0) << 4 | level(p[1], 15.0)),
                );
            }
        }
    }
    out
}

fn unpack(bytes: &[u8]) -> Option<WearMap> {
    let mut map = WearMap::default();
    let (fine, mut rest) = bytes.split_first()?;
    let mut take = |n: usize| {
        let (head, tail) = rest.split_at_checked(n)?;
        rest = tail;
        Some(head)
    };
    for layer in map.layers_mut() {
        for face in layer.chunks_exact_mut(WEAR_FACE) {
            let kind = take(1)?[0];
            if kind == 0 {
                continue;
            }
            let most = f32::from_le_bytes(take(4)?.try_into().ok()?);
            if !most.is_finite() || most < 0.0 {
                return None;
            }
            if kind == 1 {
                face.fill(most);
            } else if *fine != 0 {
                for (v, b) in face.iter_mut().zip(take(WEAR_FACE)?) {
                    *v = most * f32::from(*b) / 255.0;
                }
            } else {
                for (pair, b) in face.chunks_exact_mut(2).zip(take(WEAR_FACE / 2)?) {
                    pair[0] = most * f32::from(b >> 4) / 15.0;
                    pair[1] = most * f32::from(b & 15) / 15.0;
                }
            }
        }
    }
    Some(map)
}

fn write_map<S: Serializer>(map: &WearMap, to: S) -> Result<S::Ok, S::Error> {
    let mut bytes = pack(map, true);
    if bytes.len() > FINE_BYTES {
        bytes = pack(map, false);
    }
    to.serialize_str(&STANDARD_NO_PAD.encode(bytes))
}

fn bytes_of<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<u8>, D::Error> {
    let text = String::deserialize(from)?;
    STANDARD_NO_PAD
        .decode(text)
        .map_err(|e| serde::de::Error::custom(format!("carte d'usure illisible : {e}")))
}

fn read_map<'de, D: Deserializer<'de>>(from: D) -> Result<Box<WearMap>, D::Error> {
    let bytes = bytes_of(from)?;
    unpack(&bytes)
        .map(Box::new)
        .ok_or_else(|| serde::de::Error::custom("carte d'usure tronquée ou abîmée"))
}

/// Octets d'une rayure : deux bouts sur 16 bits (dans une boîte fixe de ±`REACH`), largeur,
/// profondeur, dose.
const SCRATCH_BYTES: usize = 18;

/// Largeur et profondeur sur un octet : pas de 4 %, de 0,01 à 200.
fn squeeze(v: f32) -> u8 {
    ((v.max(0.01) / 0.01).ln() / 0.04).round().clamp(0.0, 255.0) as u8
}

fn swell(b: u8) -> f32 {
    0.01 * (f32::from(b) * 0.04).exp()
}

fn write_scratches<S: Serializer>(all: &[Scratch], to: S) -> Result<S::Ok, S::Error> {
    // Le plus grand nombre cité donne l'échelle commune : 1/32 767 de la taille de l'objet.
    let reach = (all.iter())
        .flat_map(|s| s.from.into_iter().chain(s.to))
        .filter(|v| v.is_finite())
        .fold(1e-3f32, |m, v| m.max(v.abs()));
    let mut out = reach.to_le_bytes().to_vec();
    for s in all {
        for v in s.from.into_iter().chain(s.to) {
            let step = (v / reach * 32_767.0).round() as i16;
            out.extend(step.to_le_bytes());
        }
        out.extend([squeeze(s.width), squeeze(s.depth)]);
        out.extend(s.born.to_le_bytes());
    }
    to.serialize_str(&STANDARD_NO_PAD.encode(out))
}

fn read_scratches<'de, D: Deserializer<'de>>(from: D) -> Result<Vec<Scratch>, D::Error> {
    let bytes = bytes_of(from)?;
    let bad = || serde::de::Error::custom("rayures tronquées ou abîmées");
    let (head, rows) = bytes.split_at_checked(4).ok_or_else(bad)?;
    let reach = f32::from_le_bytes(head.try_into().map_err(|_| bad())?);
    if !reach.is_finite() || rows.len() % SCRATCH_BYTES != 0 {
        return Err(bad());
    }
    Ok(rows
        .chunks_exact(SCRATCH_BYTES)
        .take(MAX_SCRATCHES)
        .map(|row| {
            let at = |i: usize| {
                f32::from(i16::from_le_bytes([row[2 * i], row[2 * i + 1]])) / 32_767.0 * reach
            };
            let born = f32::from_le_bytes([row[14], row[15], row[16], row[17]]);
            Scratch {
                from: [at(0), at(1), at(2)],
                to: [at(3), at(4), at(5)],
                width: swell(row[12]),
                depth: swell(row[13]),
                born: if born.is_finite() { born.max(0.0) } else { 0.0 },
            }
        })
        .collect())
}

named_enum!(
    /// Air du lieu, d'après les catégories de la norme ISO 9223.
    WearPlace, "lieu", {
        /// Deviné : un océan proche donne la côte, sinon la campagne ; pièce fermée : intérieur.
        #[default]
        Auto = "auto",
        /// Intérieur chauffé et sec (C1).
        Indoor = "indoor",
        /// Campagne (C2).
        Countryside = "countryside",
        /// Ville (C3).
        City = "city",
        /// Bord de mer (C4).
        Coast = "coast",
        /// Usine, port, air pollué (C5).
        Industry = "industry",
    }
);

/// Réglages de l'usure de la scène (une seule entité les porte). Sans ce composant : active,
/// vitesse réelle, lieu deviné.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct WearSettings {
    /// `false` : plus rien ne s'use (ce qui est usé le reste).
    pub on: bool,
    /// Vitesse de la rouille, de la poussière et du vieillissement (1 : réelle).
    pub speed: f32,
    /// Air du lieu.
    pub place: WearPlace,
    /// Effets sur le jeu : pièces affaiblies, phares ternis.
    pub effects: bool,
}

impl Default for WearSettings {
    fn default() -> Self {
        Self {
            on: true,
            speed: 1.0,
            place: WearPlace::Auto,
            effects: true,
        }
    }
}

impl WearSettings {
    /// Vitesse la plus grande.
    pub const FASTEST: f32 = 100_000.0;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// La carte la plus bavarde possible.
    fn busy() -> Wear {
        let mut wear = Wear {
            tarnish: Tarnish::Aluminium,
            coat: 105.125,
            wall: 0.754_321,
            center: [0.012_345, 0.712_345, -0.112_345],
            size: [1.812_345, 1.412_345, 4.512_345],
            day: 7405.123_456_789,
            dose: 1234.567,
            chalk: 1.234_567,
            strength: 0.123_456,
            ..Wear::default()
        };
        for (l, layer) in wear.map.layers_mut().into_iter().enumerate() {
            for (i, v) in layer.iter_mut().enumerate() {
                *v = ((i * 7 + l * 13) % 17) as f32 / 16.0;
            }
        }
        for i in 0..MAX_SCRATCHES {
            let k = i as f32;
            wear.scratches.push(Scratch {
                from: [0.9, 0.1 * k, -2.0],
                to: [0.9, 0.1 * k, 2.0],
                width: 0.4,
                depth: 80.0,
                born: 3.0,
            });
        }
        wear
    }

    #[test]
    fn a_worn_object_fits_in_a_kilobyte() {
        let wear = busy();
        let text = serde_json::to_string(&wear).unwrap();
        assert!(text.len() < 1024, "{} octets : {text}", text.len());
        let back: Wear = serde_json::from_str(&text).unwrap();
        for (a, b) in wear.map.layers().iter().zip(back.map.layers()) {
            for (a, b) in a.iter().zip(b) {
                assert!((a - b).abs() < 0.035, "{a} contre {b}");
            }
        }
        let (a, b) = (wear.scratches[5], back.scratches[5]);
        assert!((a.to[2] - b.to[2]).abs() < 1e-3 && (b.depth / a.depth - 1.0).abs() < 0.03);
        // Relu puis réécrit : le même texte, sinon une partie enregistrée deux fois dériverait.
        assert_eq!(serde_json::to_string(&back).unwrap(), text);
    }

    #[test]
    fn a_simple_state_is_short_and_exact() {
        let mut wear = Wear::default();
        wear.map.dust[3 * WEAR_FACE..4 * WEAR_FACE].fill(2.5);
        let text = serde_json::to_string(&wear).unwrap();
        assert!(text.len() < 220, "{} octets", text.len());
        assert_eq!(serde_json::from_str::<Wear>(&text).unwrap(), wear);
        assert_eq!(serde_json::from_str::<Wear>("{}").unwrap(), Wear::default());
    }

    #[test]
    fn a_damaged_map_is_refused_without_panic() {
        for text in [
            r#"{"map":"é"}"#,
            r#"{"map":"AQI"}"#,
            r#"{"scratches":"AQID"}"#,
        ] {
            assert!(serde_json::from_str::<Wear>(text).is_err(), "{text}");
        }
    }

    #[test]
    fn cells_find_their_place() {
        let wear = busy();
        for cell in 0..WEAR_CELLS {
            let (at, normal) = wear.cell_center(cell);
            assert_eq!(wear.cell(at, normal), cell);
        }
        assert_eq!(wear.nearest_normal([0.9, 0.7, 0.3]), [1.0, 0.0, 0.0]);
    }

    #[test]
    fn the_shallowest_scratch_goes_first() {
        let mut wear = busy();
        wear.scratches[4].depth = 1.0;
        let new = Scratch {
            depth: 5.0,
            width: 0.1,
            ..Scratch::default()
        };
        wear.add_scratch(new);
        assert_eq!(wear.scratches.len(), MAX_SCRATCHES);
        assert!(wear.scratches.iter().all(|s| s.depth > 1.0));
        assert_eq!(wear.scratches.last(), Some(&new));
    }
}
