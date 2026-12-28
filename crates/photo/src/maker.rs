//! De la photo déposée à l'objet prêt : détourage, reconnaissance, forme, matière, poids.

use se_matter::{Library, Property};

use crate::chain::{Object, Order, Scale, measured};
use crate::cut::{look_at, trim};
use crate::fetch::{Model, Store};
use crate::guess::guessed;
use crate::know::{Kind, Knowledge, Matter, Seen};
use crate::nets::{Cutout, Guesser, Looker};
use crate::nn::{Compute, Cpu, Gpu};
use crate::shape::ground::{COINS, Yardstick};
use crate::sheet::alone;
use crate::{PhotoError, Picture};

/// Photos au plus : au-delà, la mesure ne gagne plus rien.
pub const MOST: usize = 40;
/// Photos à partir desquelles la forme est mesurée et non devinée.
pub const ENOUGH: usize = 8;
/// Matière prise quand rien ne permet de la reconnaître.
const PLAIN: &str = "polypropylene";
/// Taille prise quand rien ne la donne, en mètres.
const USUAL: f64 = 0.3;

/// Ce qu'on demande.
#[derive(Debug, Clone)]
pub struct Ask {
    /// Photos : nom et contenu du fichier (PNG ou JPEG).
    pub photos: Vec<(String, Vec<u8>)>,
    /// Détourage déjà fait de chaque photo (image claire sur l'objet, noire ailleurs), s'il y en a :
    /// même longueur que `photos`, ou vide.
    pub cutouts: Vec<Option<Vec<u8>>>,
    /// Taille réelle ; absente : feuille A4 si elle est là, sinon taille courante de l'objet.
    pub scale: Option<Scale>,
    /// Matière imposée (identifiant ou nom de la bibliothèque).
    pub material: Option<String>,
    /// Récipient ouvert ou non ; absent : d'après le genre d'objet.
    pub hollow: Option<bool>,
    /// Triangles du modèle le plus fin.
    pub triangles: usize,
    /// Côté de sa texture.
    pub texture: usize,
    /// Niveaux de détail en plus.
    pub lods: usize,
}

/// Objet fini.
#[derive(Debug, Clone)]
pub struct Made {
    /// Forme, texture, mesures.
    pub object: Object,
    /// Matière retenue : identifiant dans la bibliothèque.
    pub material: String,
    /// Ce que la photo montre, si le modèle de reconnaissance est là.
    pub seen: Option<Seen>,
    /// Genre d'objet le plus probable.
    pub kind: Option<Kind>,
    /// Masse, en kilogrammes.
    pub mass: f64,
    /// Volume de matière retenu, en mètres cubes.
    pub matter_volume: f64,
    /// Photos utilisées.
    pub photos: usize,
    /// Forme mesurée, ou devinée d'après une seule photo.
    pub measured: bool,
    /// Où les réseaux ont tourné.
    pub machine: String,
}

/// Lit une taille dans une phrase : « il fait 80 cm de haut », « 1,2 m de large », « feuille A4 »,
/// « pièce de 1 euro », « 80 cm ».
///
/// # Errors
/// [`PhotoError::Request`] si la phrase ne contient pas de mesure.
pub fn scale_from_text(text: &str) -> Result<Scale, PhotoError> {
    let low = text.to_lowercase().replace(',', ".");
    if low.contains("a4") || low.contains("feuille") {
        return Ok(Scale::Beside(Yardstick::Sheet));
    }
    if low.contains("pièce") || low.contains("piece") || low.contains("coin") {
        let named = COINS
            .iter()
            .find(|(name, _)| low.contains(&name.to_lowercase()));
        return named
            .map(|(_, d)| Scale::Beside(Yardstick::Coin(*d)))
            .ok_or_else(|| {
                PhotoError::Request(format!(
                    "pièce non reconnue dans « {text} » ; pièces connues : {}",
                    COINS.map(|(n, _)| n).join(", ")
                ))
            });
    }
    let bytes = low.as_bytes();
    let bad = || {
        PhotoError::Request(format!(
            "aucune mesure lue dans « {text} » ; exemples : « 80 cm », « 80 cm de haut », « 1,2 m \
             de large », « feuille A4 », « pièce de 1 euro »"
        ))
    };
    let start = bytes.iter().position(u8::is_ascii_digit).ok_or_else(bad)?;
    let end = low[start..]
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .map_or(low.len(), |n| start + n);
    let value: f64 = low[start..end]
        .trim_end_matches('.')
        .parse()
        .map_err(|_| bad())?;
    let rest = low[end..].trim_start();
    let word: String = rest
        .chars()
        .take_while(|c| c.is_alphabetic() || *c == '"')
        .collect();
    let unit = match word.as_str() {
        "mm" | "millimètre" | "millimètres" | "millimeters" => 0.001,
        "cm" | "centimètre" | "centimètres" | "centimeters" => 0.01,
        "dm" => 0.1,
        "m" | "mètre" | "mètres" | "metre" | "metres" | "meter" | "meters" => 1.0,
        "in" | "inch" | "inches" | "pouce" | "pouces" | "\"" => 0.0254,
        "ft" | "feet" | "foot" | "pieds" | "pied" => 0.3048,
        _ => return Err(bad()),
    };
    // « 1 m 80 »
    let mut metres = value * unit;
    if unit == 1.0 {
        let more: String = rest[word.len()..]
            .trim_start()
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        if more.len() == 2 {
            metres += more.parse::<f64>().unwrap_or(0.0) * 0.01;
        }
    }
    if !(0.002..=100.0).contains(&metres) {
        return Err(PhotoError::Request(format!(
            "taille de {metres} m refusée : de 2 mm à 100 m"
        )));
    }
    let has = |all: &[&str]| all.iter().any(|w| low.contains(w));
    Ok(if has(&["haut", "tall", "high", "height"]) {
        Scale::Height(metres)
    } else if has(&["larg", "wide", "width", "profond"]) {
        Scale::Width(metres)
    } else if has(&["long", "length"]) {
        Scale::Length(metres)
    } else {
        Scale::Largest(metres)
    })
}

/// Détourage donné avec la photo, ramené à sa taille.
fn given_mask(bytes: &[u8], p: &Picture, name: &str) -> Result<Vec<u8>, PhotoError> {
    let m = Picture::decode(bytes, name)?;
    let (a, b) = (m.size.map(|v| v as f32), p.size.map(|v| v as f32));
    if (a[0] / a[1] - b[0] / b[1]).abs() > 0.02 * b[0] / b[1] {
        return Err(PhotoError::Photo(format!(
            "le détourage de « {name} » fait {} × {} pixels et n'a pas la forme de la photo ({} × {})",
            m.size[0], m.size[1], p.size[0], p.size[1]
        )));
    }
    Ok(m.crop([0.0; 2], a, p.size)
        .as_chunks::<3>()
        .0
        .iter()
        .map(|c| c[0])
        .collect())
}

/// Volume de matière dans l'objet : plein, creux mesuré, ou coque.
fn matter_volume(object: &Object, kind: Option<&Kind>, wall: Option<f64>) -> f64 {
    // Creux ouvert : la forme elle-même s'arrête déjà aux parois.
    if object.wall.is_some() {
        return object.volume;
    }
    let Some(kind) = kind else {
        return object.volume;
    };
    let area = object.levels.first().map_or(0.0, |l| l.surface.area());
    match wall.filter(|_| kind.cased || kind.hollow) {
        Some(wall) => (area * wall).min(object.volume),
        None => object.volume * kind.fill,
    }
}

/// Fait un objet à partir de photos. `tick` reçoit l'étape et l'avancement (0 à 1) et rend `false`
/// pour arrêter.
///
/// # Errors
/// [`PhotoError`] qui dit quoi faire : modèle à télécharger, photo à refaire, mesure à donner.
pub fn make(
    ask: &Ask,
    store: &Store,
    library: &Library,
    tick: &mut dyn FnMut(&str, f32) -> bool,
) -> Result<Made, PhotoError> {
    if ask.photos.is_empty() {
        return Err(PhotoError::Request("aucune photo donnée".into()));
    }
    if ask.photos.len() > MOST {
        return Err(PhotoError::Request(format!(
            "{} photos : {MOST} au plus, vingt suffisent",
            ask.photos.len()
        )));
    }
    if let Some(m) = &ask.material {
        library
            .material(m)
            .map_err(|e| PhotoError::Request(e.to_string()))?;
    }
    let mut pictures = Vec::new();
    for (name, bytes) in &ask.photos {
        pictures.push(Picture::decode(bytes, name)?);
    }
    match Gpu::open() {
        Ok(gpu) => run(&gpu, gpu.name(), ask, &pictures, store, library, tick),
        // Sans carte graphique qui convient, le processeur fait le même calcul, plus lentement.
        Err(_) => run(&Cpu, "processeur", ask, &pictures, store, library, tick),
    }
}

fn run<C: Compute>(
    c: &C,
    machine: &str,
    ask: &Ask,
    pictures: &[Picture],
    store: &Store,
    library: &Library,
    tick: &mut dyn FnMut(&str, f32) -> bool,
) -> Result<Made, PhotoError> {
    let n = pictures.len();
    let mut notes = Vec::new();
    // Une à sept photos : la forme est devinée d'après la première.
    let several = n >= ENOUGH;
    if !several && n > 1 {
        notes.push(format!(
            "{n} photos ne suffisent pas pour mesurer la forme : elle est devinée d'après la \
             première ; prenez-en {ENOUGH} ou plus, vingt de préférence"
        ));
    }
    let pictures = if several { pictures } else { &pictures[..1] };
    // Ce qui manque se dit avant de calculer.
    let mut masks = Vec::new();
    for (i, p) in pictures.iter().enumerate() {
        let given = ask.cutouts.get(i).and_then(Option::as_ref);
        masks.push(
            given
                .map(|b| given_mask(b, p, &ask.photos[i].0))
                .transpose()?,
        );
    }
    let cutout = if masks.iter().any(Option::is_none) {
        Some(store.open(Model::Cutout)?)
    } else {
        None
    };
    let shape = if several {
        None
    } else {
        Some(store.open(Model::Shape)?)
    };
    let mut done = Vec::new();
    if let Some(weights) = &cutout {
        let net = Cutout::new(weights)?;
        for (i, p) in pictures
            .iter()
            .enumerate()
            .filter(|(i, _)| masks[*i].is_none())
        {
            if !tick("détourage", 0.3 * i as f32 / pictures.len() as f32) {
                return Err(PhotoError::Cancelled);
            }
            done.push((i, trim(c, &net, p)?));
        }
    }
    for (i, m) in done {
        masks[i] = Some(m);
    }
    let masks: Vec<Vec<u8>> = masks.into_iter().flatten().collect();
    if !tick("matière et genre d'objet", 0.3) {
        return Err(PhotoError::Cancelled);
    }
    let seen = if store.has(Model::Looker) {
        let weights = store.open(Model::Looker)?;
        let net = Looker::new(&weights)?;
        let count = pictures.len().min(4);
        let mut looks = Vec::new();
        for k in 0..count {
            let i = k * pictures.len() / count;
            looks.push(look_at(
                c,
                &net,
                &pictures[i],
                &alone(&pictures[i], &masks[i]).0,
            )?);
        }
        let mut seen = Knowledge::builtin()?.read(&looks);
        // Une personne se voit sur la photo entière, pas seulement sur l'objet détouré.
        let whole = pictures[0].size.map(|v| v as f32);
        let whole = crate::cut::look(c, &net, &pictures[0], [0.0; 2], whole)?;
        for w in Knowledge::builtin()?.read(&[whole]).warnings {
            if !seen.warnings.contains(&w) {
                seen.warnings.push(w);
            }
        }
        Some(seen)
    } else {
        notes.push(format!(
            "matière et genre non reconnus : le modèle facultatif « {} » n'est pas téléchargé \
             ({} Mo)",
            Model::Looker.id(),
            Model::Looker.bytes() / 1_000_000
        ));
        None
    };
    let kind = seen
        .as_ref()
        .and_then(|s| s.kinds.first())
        .filter(|k| k.1 > 0.25)
        .map(|k| k.0.clone());
    let guess: Option<(Matter, f32)> = seen.as_ref().and_then(|s| s.matters.first().cloned());
    let material = match (&ask.material, &guess) {
        (Some(m), _) => m.clone(),
        (None, Some((m, p))) => {
            if *p < 0.6 {
                let others = seen.iter().flat_map(|s| &s.matters).skip(1).take(2);
                let others: Vec<&str> = others.map(|(m, _)| m.name.as_str()).collect();
                notes.push(format!(
                    "matière incertaine : « {} » à {:.0} %, sinon {} ; dites laquelle si ce n'est \
                     pas la bonne",
                    m.name,
                    p * 100.0,
                    others.join(" ou ")
                ));
            }
            m.id.clone()
        }
        (None, None) => PLAIN.to_owned(),
    };
    let material = library
        .material(&material)
        .map_err(|e| PhotoError::Request(e.to_string()))?;
    let known = Knowledge::builtin()?
        .matters()
        .iter()
        .find(|m| m.id == material.id);
    let density = material
        .value(Property::Density)
        .or(known.and_then(|m| m.density))
        .ok_or_else(|| {
            PhotoError::Request(format!(
                "le poids de « {} » est inconnu : donnez une matière proche dont la masse \
                 volumique est connue",
                material.name_fr
            ))
        })?;
    let order = Order {
        scale: ask
            .scale
            .unwrap_or(Scale::Usual(kind.as_ref().map_or(USUAL, |k| k.size))),
        triangles: ask.triangles,
        texture: ask.texture,
        lods: ask.lods,
        hollow: ask
            .hollow
            .unwrap_or(kind.as_ref().is_some_and(|k| k.hollow)),
    };
    let mut rest = |what: &str, v: f32| tick(what, 0.35 + 0.65 * v);
    let mut object = match &shape {
        None => measured(
            pictures,
            &masks,
            &vec![true; pictures.len()],
            &order,
            &mut rest,
        )?,
        Some(weights) => {
            let net = Guesser::new(weights)?;
            guessed(c, &net, &pictures[0], &masks[0], &order, &mut rest)?
        }
    };
    let volume = matter_volume(&object, kind.as_ref(), known.and_then(|m| m.wall));
    if let Some(k) = kind.as_ref().filter(|k| k.doors) {
        notes.push(format!(
            "« {} » : ses portes et tiroirs font corps avec lui, ils ne s'ouvrent pas",
            k.id
        ));
    }
    notes.append(&mut object.notes);
    object.notes = notes;
    Ok(Made {
        mass: volume * density,
        matter_volume: volume,
        object,
        material: material.id.clone(),
        seen,
        kind,
        photos: pictures.len(),
        measured: shape.is_none(),
        machine: machine.to_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_are_read_in_sentences() {
        let read = |t| scale_from_text(t).unwrap();
        assert_eq!(
            read("fais-en un objet, il mesure 80 cm"),
            Scale::Largest(0.8)
        );
        assert_eq!(read("1,2 m de large"), Scale::Width(1.2));
        assert_eq!(read("1 m 80 de haut"), Scale::Height(1.8));
        assert_eq!(read("feuille A4"), Scale::Beside(Yardstick::Sheet));
        assert_eq!(
            read("une pièce de 1 euro"),
            Scale::Beside(Yardstick::Coin(0.023_25))
        );
        assert_eq!(read("120mm long"), Scale::Length(0.12));
        for bad in ["grand", "80", "une pièce de 3 euros", "900 km"] {
            assert!(scale_from_text(bad).is_err(), "{bad}");
        }
    }
}
