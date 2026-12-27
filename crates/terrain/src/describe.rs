//! Analyseur déterministe de texte libre (français / anglais) → [`TerrainRecipe`].
//!
//! Il reconnaît des mots-clés de relief (« montagnes », « lac », « rivière », « route »,
//! « grotte »…), des quantités (« deux lacs », « 3 collines »), des tailles (« grandes »,
//! « petit », « de 500 m »), des positions (« au nord », « à l'est », « au centre ») et des
//! liaisons (« qui relie l'ouest à l'est », « du nord au sud »). Il ne devine rien d'autre :
//! la recette produite est renvoyée à l'IA, qui peut la corriger et la renvoyer telle quelle.

use glam::Vec2;
use serde::Serialize;

use crate::exact;
use crate::noise::hash_unit;
use crate::recipe::{Feature, Side, TerrainRecipe, route_around};
use crate::rock::land::Landscape;

/// Résultat de l'analyse : recette + explications.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Interpretation {
    /// Recette produite.
    pub recipe: TerrainRecipe,
    /// Ce qui a été compris, une ligne par relief.
    pub notes: Vec<String>,
    /// Éléments reconnus mais non gérés par le terrain (ex. forêts).
    pub ignored: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Mountain,
    Hill,
    Plateau,
    Valley,
    Lake,
    Island,
    Coast,
    Plain,
    River,
    Road,
    Cave,
}

/// (mot, type, pluriel)
const KEYWORDS: &[(&str, Kind, bool)] = &[
    ("montagne", Kind::Mountain, false),
    ("montagnes", Kind::Mountain, true),
    ("mont", Kind::Mountain, false),
    ("monts", Kind::Mountain, true),
    ("massif", Kind::Mountain, true),
    ("chaine", Kind::Mountain, true),
    ("pic", Kind::Mountain, false),
    ("pics", Kind::Mountain, true),
    ("sommet", Kind::Mountain, false),
    ("sommets", Kind::Mountain, true),
    ("mountain", Kind::Mountain, false),
    ("mountains", Kind::Mountain, true),
    ("peak", Kind::Mountain, false),
    ("peaks", Kind::Mountain, true),
    ("range", Kind::Mountain, true),
    ("colline", Kind::Hill, false),
    ("collines", Kind::Hill, true),
    ("butte", Kind::Hill, false),
    ("buttes", Kind::Hill, true),
    ("hill", Kind::Hill, false),
    ("hills", Kind::Hill, true),
    ("plateau", Kind::Plateau, false),
    ("plateaux", Kind::Plateau, true),
    ("plateaus", Kind::Plateau, true),
    ("mesa", Kind::Plateau, false),
    ("vallee", Kind::Valley, false),
    ("vallees", Kind::Valley, true),
    ("vallon", Kind::Valley, false),
    ("canyon", Kind::Valley, false),
    ("gorge", Kind::Valley, false),
    ("valley", Kind::Valley, false),
    ("valleys", Kind::Valley, true),
    ("lac", Kind::Lake, false),
    ("lacs", Kind::Lake, true),
    ("etang", Kind::Lake, false),
    ("etangs", Kind::Lake, true),
    ("lake", Kind::Lake, false),
    ("lakes", Kind::Lake, true),
    ("pond", Kind::Lake, false),
    ("ponds", Kind::Lake, true),
    ("ile", Kind::Island, false),
    ("island", Kind::Island, false),
    ("cote", Kind::Coast, false),
    ("plage", Kind::Coast, false),
    ("mer", Kind::Coast, false),
    ("ocean", Kind::Coast, false),
    ("coast", Kind::Coast, false),
    ("beach", Kind::Coast, false),
    ("sea", Kind::Coast, false),
    ("plaine", Kind::Plain, false),
    ("plaines", Kind::Plain, true),
    ("prairie", Kind::Plain, false),
    ("plain", Kind::Plain, false),
    ("plains", Kind::Plain, true),
    ("meadow", Kind::Plain, false),
    ("riviere", Kind::River, false),
    ("rivieres", Kind::River, true),
    ("fleuve", Kind::River, false),
    ("ruisseau", Kind::River, false),
    ("river", Kind::River, false),
    ("rivers", Kind::River, true),
    ("stream", Kind::River, false),
    ("creek", Kind::River, false),
    ("route", Kind::Road, false),
    ("routes", Kind::Road, true),
    ("chemin", Kind::Road, false),
    ("sentier", Kind::Road, false),
    ("road", Kind::Road, false),
    ("roads", Kind::Road, true),
    ("path", Kind::Road, false),
    ("trail", Kind::Road, false),
    ("grotte", Kind::Cave, false),
    ("grottes", Kind::Cave, true),
    ("caverne", Kind::Cave, false),
    ("tunnel", Kind::Cave, false),
    ("cave", Kind::Cave, false),
    ("caves", Kind::Cave, true),
    ("cavern", Kind::Cave, false),
];

const UNSUPPORTED: &[(&str, &str)] = &[
    ("foret", "forêts : la végétation arrive avec la phase 28"),
    ("forest", "forests: vegetation comes with phase 28"),
    ("bois", "bois : la végétation arrive avec la phase 28"),
    ("arbres", "arbres : la végétation arrive avec la phase 28"),
    ("trees", "trees: vegetation comes with phase 28"),
    ("ville", "villes : génération de villes en phase 28"),
    ("village", "villages : génération de villes en phase 28"),
    ("city", "cities: city generation comes with phase 28"),
    ("town", "towns: city generation comes with phase 28"),
];

fn normalize(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.to_lowercase().chars() {
        match c {
            'é' | 'è' | 'ê' | 'ë' => out.push('e'),
            'à' | 'â' | 'ä' => out.push('a'),
            'î' | 'ï' => out.push('i'),
            'ô' | 'ö' => out.push('o'),
            'ù' | 'û' | 'ü' => out.push('u'),
            'ç' => out.push('c'),
            'œ' => out.push_str("oe"),
            '×' => out.push_str(" x "),
            '²' => out.push('2'),
            '’' => out.push('\''),
            _ => out.push(c),
        }
    }
    out
}

/// Découpe en mots (lettres/chiffres) ; « 2,5 » et « 2.5 » restent un seul nombre.
fn tokenize(clause: &str) -> Vec<String> {
    let chars: Vec<char> = clause.chars().collect();
    let mut out = Vec::new();
    let mut cur = String::new();
    for (k, &c) in chars.iter().enumerate() {
        let decimal = (c == ',' || c == '.')
            && k > 0
            && chars[k - 1].is_ascii_digit()
            && chars.get(k + 1).is_some_and(char::is_ascii_digit);
        if c.is_alphanumeric() || decimal {
            cur.push(if decimal { '.' } else { c });
        } else if !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    // « 800m » → « 800 », « m »
    let mut split = Vec::new();
    for t in out {
        let digits: String = t
            .chars()
            .take_while(|c| c.is_ascii_digit() || *c == '.')
            .collect();
        if !digits.is_empty() && digits.len() < t.len() {
            split.push(digits.clone());
            split.push(t[digits.len()..].to_owned());
        } else {
            split.push(t);
        }
    }
    split
}

fn number(w: &str) -> Option<f32> {
    if let Ok(v) = w.parse::<f32>() {
        return Some(v);
    }
    Some(match w {
        "un" | "une" | "a" | "an" | "one" | "seul" | "seule" | "single" => 1.0,
        "deux" | "two" | "pair" => 2.0,
        "trois" | "three" => 3.0,
        "quatre" | "four" => 4.0,
        "cinq" | "five" => 5.0,
        "six" => 6.0,
        "sept" | "seven" => 7.0,
        "huit" | "eight" => 8.0,
        "plusieurs" | "several" | "quelques" | "some" | "few" => 3.0,
        _ => return None,
    })
}

const ARTICLES: &[&str] = &[
    "un", "une", "des", "de", "d", "du", "le", "la", "les", "l", "a", "an", "the", "some",
];
const BIG: &[&str] = &[
    "grand",
    "grande",
    "grands",
    "grandes",
    "haut",
    "haute",
    "hauts",
    "hautes",
    "immense",
    "immenses",
    "gigantesque",
    "gigantesques",
    "enorme",
    "enormes",
    "vaste",
    "vastes",
    "large",
    "big",
    "huge",
    "tall",
    "high",
    "giant",
    "great",
    "massive",
    "wide",
];
const SMALL: &[&str] = &[
    "petit", "petite", "petits", "petites", "bas", "basse", "basses", "small", "little", "tiny",
    "low", "modeste", "modestes", "narrow", "etroit", "etroite",
];
const SNOW: &[&str] = &[
    "enneige",
    "enneigee",
    "enneigees",
    "enneiges",
    "neige",
    "neiges",
    "neigeux",
    "neigeuse",
    "snowy",
    "snow",
    "snowcapped",
    "capped",
    "glacier",
    "glaciers",
];
const CLIFF: &[&str] = &[
    "falaise",
    "falaises",
    "escarpe",
    "escarpee",
    "escarpement",
    "abrupt",
    "abrupte",
    "cliff",
    "cliffs",
    "steep",
    "rocheux",
    "rocheuse",
    "rocky",
];
const FROM: &[&str] = &["de", "du", "depuis", "from", "d"];
const TO: &[&str] = &[
    "a", "au", "aux", "vers", "jusqu", "to", "towards", "toward", "into",
];

#[derive(Debug, Clone, Copy, PartialEq)]
enum Place {
    Dir(Vec2),
    Center,
}

fn place_at(tokens: &[String], k: usize) -> Option<(Place, usize)> {
    let w = tokens[k].as_str();
    let next = tokens.get(k + 1).map(String::as_str);
    let prev = k.checked_sub(1).map(|p| tokens[p].as_str());
    let base = match w {
        "nord" | "north" | "septentrional" | "septentrionale" | "northern" => Vec2::new(0.0, -1.0),
        "sud" | "south" | "meridional" | "meridionale" | "southern" => Vec2::new(0.0, 1.0),
        "ouest" | "west" | "occidental" | "occidentale" | "western" => Vec2::new(-1.0, 0.0),
        "east" | "oriental" | "orientale" | "eastern" => Vec2::new(1.0, 0.0),
        // « est » est aussi le verbe être : direction seulement après « l' », « nord », « sud ».
        "est" if matches!(prev, Some("l" | "nord" | "sud")) => Vec2::new(1.0, 0.0),
        "northeast" => Vec2::new(1.0, -1.0),
        "northwest" => Vec2::new(-1.0, -1.0),
        "southeast" => Vec2::new(1.0, 1.0),
        "southwest" => Vec2::new(-1.0, 1.0),
        "centre" | "center" | "milieu" | "middle" | "central" | "centrale" | "centraux" => {
            return Some((Place::Center, 1));
        }
        _ => return None,
    };
    // Combinaisons « nord-est », « north west ».
    if base.y != 0.0 && base.x == 0.0 {
        match next {
            Some("est" | "east") => return Some((Place::Dir(base + Vec2::X), 2)),
            Some("ouest" | "west") => return Some((Place::Dir(base - Vec2::X), 2)),
            _ => {}
        }
    }
    Some((Place::Dir(base), 1))
}

#[derive(Debug, Default)]
struct Segment {
    kind: Option<Kind>,
    plural: bool,
    count: Option<u32>,
    scale: f32,
    snow: bool,
    cliff: bool,
    places: Vec<(Place, Option<bool>)>,
    heights: Vec<f32>,
    widths: Vec<f32>,
    depth: Option<f32>,
}

fn analyse_segment(tokens: &[String], kw: usize, start: usize, end: usize) -> Segment {
    let (kind, plural) = KEYWORDS
        .iter()
        .find(|(w, _, _)| *w == tokens[kw])
        .map_or((None, false), |(_, k, p)| (Some(*k), *p));
    let mut s = Segment {
        kind,
        plural,
        scale: 1.0,
        ..Segment::default()
    };
    let mut k = start;
    while k < end {
        let w = tokens[k].as_str();
        if BIG.contains(&w) {
            s.scale *= 1.4;
        } else if SMALL.contains(&w) {
            s.scale *= 0.6;
        } else if SNOW.contains(&w) {
            s.snow = true;
        } else if CLIFF.contains(&w) {
            s.cliff = true;
        }
        if k < kw
            && let Some(n) = number(w)
            && !(tokens.get(k + 1).is_some_and(|u| {
                ["m", "km", "metres", "meters", "metre", "meter"].contains(&u.as_str())
            }))
            && !(w == "a" && k + 1 < end && place_at(tokens, k + 1).is_some())
        {
            s.count = Some(n.clamp(1.0, 12.0) as u32);
        }
        if let Some(v) = w
            .parse::<f32>()
            .ok()
            .filter(|_| k > kw || tokens.get(k + 1).is_some_and(|u| u == "m" || u == "km"))
        {
            let unit = tokens.get(k + 1).map_or("m", String::as_str);
            let meters = if unit == "km" { v * 1000.0 } else { v };
            let around: Vec<&str> = tokens[k.saturating_sub(3)..(k + 4).min(tokens.len())]
                .iter()
                .map(String::as_str)
                .collect();
            if around
                .iter()
                .any(|t| ["profond", "profonde", "profondeur", "deep", "depth"].contains(t))
            {
                s.depth = Some(meters);
            } else if around
                .iter()
                .any(|t| ["large", "largeur", "wide", "width"].contains(t))
            {
                s.widths.push(meters);
            } else {
                s.heights.push(meters);
            }
        }
        if let Some((place, used)) = place_at(tokens, k) {
            let prev = k.checked_sub(1).map(|p| tokens[p].as_str());
            let prev2 = k.checked_sub(2).map(|p| tokens[p].as_str());
            let is_from = prev.is_some_and(|p| FROM.contains(&p))
                || (prev == Some("l") && prev2.is_some_and(|p| FROM.contains(&p)));
            let is_to = prev.is_some_and(|p| TO.contains(&p))
                || (prev == Some("l") && prev2.is_some_and(|p| TO.contains(&p)));
            let role = if is_to && !is_from {
                Some(true)
            } else if is_from && !is_to && s.places.is_empty() {
                Some(false)
            } else {
                None
            };
            s.places.push((place, role));
            k += used;
            continue;
        }
        k += 1;
    }
    s
}

fn stable_seed(text: &str) -> u32 {
    let mut h: u32 = 0x811C_9DC5;
    for b in text.bytes() {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    h % 1_000_000
}

fn find_size(tokens: &[String]) -> Option<f32> {
    let unit = |k: usize| -> Option<f32> {
        match tokens.get(k).map(String::as_str) {
            Some("km" | "kilometres" | "kilometers") => Some(1000.0),
            Some("m" | "metres" | "meters") => Some(1.0),
            Some("km2") => Some(-1.0),
            _ => None,
        }
    };
    for k in 0..tokens.len() {
        let Ok(a) = tokens[k].parse::<f32>() else {
            continue;
        };
        // « 4 km2 » / « 4 km 2 » (surface)
        if unit(k + 1) == Some(-1.0)
            || (unit(k + 1) == Some(1000.0)
                && tokens
                    .get(k + 2)
                    .is_some_and(|t| t == "2" || t == "carres" || t == "square"))
        {
            return Some(a.sqrt() * 1000.0);
        }
        if tokens.get(k + 1).is_some_and(|t| t == "square") && unit(k + 2).is_some() {
            return Some(a.sqrt() * 1000.0);
        }
        // « 2 km x 2 km », « 2 x 2 km »
        let (mul, xk) = match unit(k + 1) {
            Some(m) if m > 0.0 => (Some(m), k + 2),
            _ => (None, k + 1),
        };
        if tokens
            .get(xk)
            .is_some_and(|t| t == "x" || t == "par" || t == "by")
            && let Some(b) = tokens.get(xk + 1).and_then(|t| t.parse::<f32>().ok())
        {
            let m = mul
                .or_else(|| unit(xk + 2).filter(|m| *m > 0.0))
                .unwrap_or(1.0);
            return Some(a.max(b) * m);
        }
    }
    None
}

fn side_of(dir: Vec2) -> Side {
    if dir.y.abs() >= dir.x.abs() {
        if dir.y < 0.0 {
            Side::North
        } else {
            Side::South
        }
    } else if dir.x > 0.0 {
        Side::East
    } else {
        Side::West
    }
}

fn fmt_pos(p: Vec2) -> String {
    format!("({:.0}, {:.0})", p.x, p.y)
}

/// « Une rivière qui descend de la montagne à la mer » : les trois mots ensemble demandent un
/// pays complet, où l'eau a creusé la montagne. Renvoie le relief et sa note.
fn watershed(segments: &[Segment], tokens: &[String], size: f32) -> Option<(Feature, String)> {
    let of = |kind: Kind| segments.iter().find(|s| s.kind == Some(kind));
    let (river, mountain, coast) = (of(Kind::River)?, of(Kind::Mountain)?, of(Kind::Coast)?);
    if of(Kind::Island).is_some() || river.count.is_some_and(|n| n > 1) {
        return None;
    }
    let toward = |s: &Segment| {
        s.places.iter().find_map(|(p, _)| match p {
            Place::Dir(d) => Some(d.normalize_or_zero()),
            Place::Center => None,
        })
    };
    let sea = toward(coast)
        .or_else(|| toward(mountain).map(|d| -d))
        .map_or(Side::South, side_of);
    let named = |words: &[&str]| tokens.iter().position(|t| words.contains(&t.as_str()));
    let great = named(&["fleuve"]).is_some();
    let width = (river.widths.first().copied())
        .or_else(|| great.then_some(size * 0.018 * river.scale))
        .or_else(|| (river.scale != 1.0).then_some(size * 0.007 * river.scale))
        .map(|w| w.clamp(1.0, 300.0));
    let falls = named(&[
        "cascade",
        "cascades",
        "chute",
        "chutes",
        "waterfall",
        "waterfalls",
    ])
    .map_or(2, |k| {
        let before = k.checked_sub(1).map(|p| tokens[p].as_str());
        match before {
            Some("sans" | "aucune" | "no" | "without") => 0,
            Some(w) => number(w).map_or(3, |n| n.clamp(0.0, 12.0) as u32),
            None => 3,
        }
    });
    let relief = mountain
        .heights
        .first()
        .copied()
        .unwrap_or((size * 0.16).min(700.0) * mountain.scale);
    let note = format!(
        "pays d'une rivière : montagne de {relief:.0} m creusée par ses ruisseaux, {falls} \
         cascade(s), plaine à méandres et delta vers la mer (côté {sea:?}){}",
        width.map_or_else(String::new, |w| format!(
            ", rivière large de {w:.0} m en bas"
        ))
    );
    let country = Feature::Watershed {
        sea,
        relief,
        width,
        rain: crate::river::net::RiverWish::default().rain,
        falls,
        age: 7.0,
        snow: mountain.snow,
    };
    Some((country, note))
}

/// Une phrase qui nomme une roche ou une forme de roche donne un pays taillé dans son sous-sol.
fn rockland(
    segments: &[Segment],
    tokens: &[String],
    recipe: &TerrainRecipe,
) -> Option<(Vec<Feature>, String)> {
    let mut wish = crate::rock::wish::read(tokens)?;
    let river = segments.iter().any(|s| s.kind == Some(Kind::River));
    // « Une rivière de la montagne à la mer » garde son pays à elle.
    if river && watershed(segments, tokens, recipe.size[0]).is_some() {
        return None;
    }
    // Une montagne posée au milieu d'autres reliefs garde l'ancienne recette, sauf si sa roche ou
    // ses couches sont nommées.
    let plain = wish.rock.is_none() && !wish.layered;
    let others = segments.iter().any(|s| {
        matches!(
            s.kind,
            Some(Kind::Lake | Kind::Island | Kind::River | Kind::Plain | Kind::Hill)
        )
    });
    if plain && wish.landscape == Landscape::Peaks && others {
        return None;
    }
    let size = recipe.size[0].min(recipe.size[1]);
    let height = tokens.windows(2).enumerate().find_map(|(k, w)| {
        let v = w[0].parse::<f32>().ok()?;
        let near = &tokens[k.saturating_sub(5)..(k + 5).min(tokens.len())];
        let tall = |t: &String| {
            matches!(
                t.as_str(),
                "haut" | "haute" | "hauts" | "hautes" | "hauteur" | "high" | "tall" | "height"
            ) || t.starts_with("falaise")
                || t.starts_with("cliff")
        };
        let map = k > 0 && (tokens[k - 1] == "x" || (k > 1 && tokens[k - 2] == "region"));
        (w[1] == "m" && !map && near.iter().any(tall)).then_some(v)
    });
    let scale = (segments.iter()).fold(1.0f32, |m, s| if s.scale == 1.0 { m } else { s.scale });
    let relief = height.unwrap_or(wish.relief(size) * scale);
    let snow = tokens.iter().any(|t| SNOW.contains(&t.as_str()));
    if snow && wish.landscape == Landscape::Scarp {
        wish.landscape = Landscape::Peaks;
    }
    let open = (0..tokens.len())
        .find_map(|k| match place_at(tokens, k)?.0 {
            Place::Dir(d) => Some(side_of(d)),
            Place::Center => None,
        })
        .unwrap_or(Side::East); // éclairée le matin, sous tous les ciels du moteur
    let subsoil = wish.subsoil(relief, recipe.water_level, recipe.seed);
    let note = wish.note(&subsoil, relief, open);
    let mut features = vec![Feature::Rockland {
        landscape: wish.landscape,
        subsoil,
        relief,
        open,
        wet: wish.wet(),
        snow,
        blocks: 4000,
    }];
    let asked = segments.iter().any(|s| s.kind == Some(Kind::Cave));
    for k in 0..if asked { 0 } else { wish.caves() } {
        features.push(Feature::Cave {
            points: Vec::new(),
            near: Some([(k as f32 - 0.5) * size * 0.4, 0.0]),
            radius: 4.0,
            length: 70.0,
        });
    }
    Some((features, note))
}

/// Analyse un texte libre et produit une recette.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn recipe_from_text(text: &str) -> Interpretation {
    let norm = normalize(text);
    let all_tokens = tokenize(&norm);
    let size = find_size(&all_tokens)
        .unwrap_or(2000.0)
        .clamp(200.0, 8000.0);
    let mut recipe = TerrainRecipe {
        name: "terrain".into(),
        size: [size, size],
        resolution: if size > 4096.0 { 4.0 } else { 2.0 },
        seed: stable_seed(&norm),
        ..TerrainRecipe::default()
    };
    if let Some(k) = all_tokens.iter().position(|t| t == "graine" || t == "seed")
        && let Some(v) = all_tokens.get(k + 1).and_then(|t| t.parse::<u32>().ok())
    {
        recipe.seed = v;
    }
    let mut notes = Vec::new();
    let mut ignored = Vec::new();
    for (w, why) in UNSUPPORTED {
        if all_tokens
            .iter()
            .any(|t| t.trim_end_matches('s') == *w || t == w)
            && !ignored.contains(&(*why).to_owned())
        {
            ignored.push((*why).to_owned());
        }
    }

    // Segments : un par mot-clé de relief.
    let mut segments = Vec::new();
    for clause in norm.split(['.', ';', '!', '?', '\n', ',', ':']) {
        let tokens = tokenize(clause);
        let kws: Vec<usize> = (0..tokens.len())
            .filter(|&k| KEYWORDS.iter().any(|(w, _, _)| *w == tokens[k]))
            .filter(|&k| {
                // « chaîne de montagnes » : un seul relief.
                !(tokens[k] == "chaine" && tokens.get(k + 2).is_some_and(|t| t.starts_with("montagne")))
                    // « mont » dans « en amont » ou « du mont » ambigu : on garde.
                    && !(tokens[k] == "range" && k > 0 && tokens[k - 1] == "mountain")
            })
            .collect();
        for (n, &kw) in kws.iter().enumerate() {
            let prev_end = if n == 0 { 0 } else { kws[n - 1] + 1 };
            let next_kw = kws.get(n + 1).copied().unwrap_or(tokens.len());
            // Préfixe : quantités, articles et adjectifs de taille juste avant le mot-clé.
            let mut start = kw;
            while start > prev_end {
                let w = tokens[start - 1].as_str();
                if ARTICLES.contains(&w)
                    || BIG.contains(&w)
                    || SMALL.contains(&w)
                    || number(w).is_some()
                {
                    start -= 1;
                } else {
                    break;
                }
            }
            if n == 0 {
                start = 0;
            }
            // Fin : jusqu'au préfixe du mot-clé suivant.
            let mut end = next_kw;
            if n + 1 < kws.len() {
                while end > kw + 1 {
                    let w = tokens[end - 1].as_str();
                    if ARTICLES.contains(&w)
                        || BIG.contains(&w)
                        || SMALL.contains(&w)
                        || number(w).is_some()
                    {
                        end -= 1;
                    } else {
                        break;
                    }
                }
            }
            segments.push(analyse_segment(&tokens, kw, start, end));
        }
    }

    // Une roche, une falaise, un canyon, des dunes : le sous-sol fait le relief.
    let stone = rockland(&segments, &all_tokens, &recipe);
    if let Some((_, note)) = &stone {
        notes.push(note.clone());
        segments.retain(|s| matches!(s.kind, Some(Kind::Lake | Kind::Road | Kind::Cave)));
    }

    // Une rivière qui va de la montagne à la mer : le pays entier naît de l'eau.
    let source = watershed(&segments, &all_tokens, size);
    if let Some((_, note)) = &source {
        notes.push(note.clone());
        segments.retain(|s| {
            !matches!(
                s.kind,
                Some(Kind::Mountain | Kind::River | Kind::Coast | Kind::Valley | Kind::Plain)
            )
        });
    }

    let half = size * 0.5;
    let region = size * 0.32;
    let jitter = |k: u32, salt: i32| hash_unit(k as i32, salt, recipe.seed) - 0.5;
    let dir_of = |p: &Place| match p {
        Place::Dir(d) => d.normalize_or_zero(),
        Place::Center => Vec2::ZERO,
    };
    let first_place = |s: &Segment| s.places.first().map(|(p, _)| *p);

    // Contexte utile aux autres reliefs.
    let mountain_dir = segments
        .iter()
        .find(|s| s.kind == Some(Kind::Mountain))
        .map(|s| first_place(s).map_or(Vec2::new(0.0, -1.0), |p| dir_of(&p)));
    let mut lakes: Vec<(Vec2, f32)> = Vec::new();
    let mut mountains: Vec<(Vec2, f32)> = Vec::new();
    let mut features = Vec::new();
    let mut deferred = Vec::new();
    let mut fid = 0u32;

    for s in &segments {
        let Some(kind) = s.kind else { continue };
        let default_count = if s.plural {
            match kind {
                Kind::Mountain => 3,
                Kind::Hill => 4,
                Kind::Lake => 2,
                _ => 2,
            }
        } else {
            1
        };
        let count = s.count.unwrap_or(default_count).max(1);
        let place = first_place(s);
        match kind {
            Kind::Mountain | Kind::Hill | Kind::Plateau | Kind::Lake => {
                let (center_dir, spread_axis) = match place {
                    Some(Place::Dir(d)) => (
                        d.normalize_or_zero(),
                        Vec2::new(-d.y, d.x).normalize_or(Vec2::X),
                    ),
                    Some(Place::Center) => (Vec2::ZERO, Vec2::X),
                    None => match kind {
                        Kind::Mountain => (Vec2::new(0.0, -1.0), Vec2::X),
                        Kind::Lake => (Vec2::ZERO, Vec2::X),
                        _ => {
                            let a = hash_unit(fid as i32, 99, recipe.seed) * std::f32::consts::TAU;
                            let (s, c) = (exact::sin(a), exact::cos(a));
                            (Vec2::new(c, s), Vec2::new(-s, c))
                        }
                    },
                };
                let (radius, height, depth) = match kind {
                    Kind::Mountain => (size * 0.2, (size * 0.19).min(420.0), 0.0),
                    Kind::Hill => (size * 0.09, (size * 0.025).min(60.0), 0.0),
                    Kind::Plateau => (size * 0.12, (size * 0.04).min(90.0), 0.0),
                    _ => (size * 0.08, 0.0, 12.0),
                };
                let radius =
                    radius * s.scale.sqrt() / exact::pow((count as f32).sqrt().max(1.0), 0.35);
                let height = s.heights.first().copied().unwrap_or(height * s.scale);
                let spacing = radius * 1.25;
                let center = center_dir * region;
                for k in 0..count {
                    let off = (k as f32 - (count as f32 - 1.0) * 0.5) * spacing;
                    let c = (center
                        + spread_axis * off
                        + Vec2::new(jitter(fid + k, 1), jitter(fid + k, 2)) * radius * 0.4)
                        .clamp(Vec2::splat(-half * 0.9), Vec2::splat(half * 0.9));
                    let h = height * (0.85 + 0.3 * (jitter(fid + k, 3) + 0.5));
                    features.push(match kind {
                        Kind::Mountain => {
                            mountains.push((c, radius));
                            Feature::Mountain {
                                center: c.to_array(),
                                radius,
                                height: h,
                                snow: s.snow,
                                sharpness: if s.cliff { 0.9 } else { 0.55 },
                            }
                        }
                        Kind::Hill => Feature::Hill {
                            center: c.to_array(),
                            radius,
                            height: h,
                        },
                        Kind::Plateau => Feature::Plateau {
                            center: c.to_array(),
                            radius,
                            height: h,
                        },
                        _ => {
                            let r = s.heights.first().copied().unwrap_or(radius);
                            lakes.push((c, r));
                            Feature::Lake {
                                center: c.to_array(),
                                radius: r,
                                depth: s.depth.unwrap_or(depth),
                            }
                        }
                    });
                }
                fid += count;
                let what = match kind {
                    Kind::Mountain => "montagne(s)",
                    Kind::Hill => "colline(s)",
                    Kind::Plateau => "plateau(x)",
                    _ => "lac(s)",
                };
                notes.push(format!(
                    "{count} {what}{} autour de {} (rayon {:.0} m{})",
                    if s.snow { " enneigée(s)" } else { "" },
                    fmt_pos(center),
                    radius,
                    if kind == Kind::Lake {
                        String::new()
                    } else {
                        format!(", hauteur ≈ {height:.0} m")
                    }
                ));
            }
            Kind::Island => {
                features.push(Feature::Island {
                    center: [0.0, 0.0],
                    radius: half * 0.8 * s.scale.min(1.2),
                });
                notes.push("île au centre, entourée d'eau".into());
            }
            Kind::Coast => {
                let side = place.map_or(Side::South, |p| side_of(dir_of(&p)));
                features.push(Feature::Coast {
                    side,
                    width: size * 0.18 * s.scale,
                    slope: None,
                });
                notes.push(format!("côte / mer du côté {side:?}"));
            }
            Kind::Plain => {
                let c = place.map_or(Vec2::ZERO, |p| dir_of(&p) * region);
                features.push(Feature::Plain {
                    center: c.to_array(),
                    radius: size * 0.3 * s.scale,
                    flatness: 0.8,
                });
                notes.push(format!("plaine autour de {}", fmt_pos(c)));
            }
            Kind::Valley | Kind::River | Kind::Road | Kind::Cave => deferred.push(s),
        }
    }

    // Reliefs qui dépendent des autres : vallées, rivières, routes, grottes.
    let edge = |d: Vec2| d * half * 0.995;
    let path_between = |from: Vec2, to: Vec2, via: Option<Vec2>, salt: u32| -> Vec<[f32; 2]> {
        let mut pts = vec![from];
        let perp = Vec2::new(-(to - from).y, (to - from).x).normalize_or(Vec2::X);
        match via {
            Some(v) => {
                pts.push((from + v) * 0.5 + perp * jitter(salt, 5) * size * 0.08);
                pts.push(v);
                pts.push((v + to) * 0.5 + perp * jitter(salt, 6) * size * 0.08);
            }
            None => {
                for k in 1..4 {
                    let t = k as f32 / 4.0;
                    pts.push(from.lerp(to, t) + perp * jitter(salt + k, 7) * size * 0.1);
                }
            }
        }
        pts.push(to);
        pts.into_iter().map(|p| p.to_array()).collect()
    };
    let ends = |s: &Segment, default_from: Vec2, default_to: Vec2| -> (Vec2, Vec2, bool) {
        let from = s
            .places
            .iter()
            .find(|(_, r)| *r == Some(false))
            .map(|(p, _)| dir_of(p));
        let to = s
            .places
            .iter()
            .find(|(_, r)| *r == Some(true))
            .map(|(p, _)| dir_of(p));
        let unlabeled: Vec<Vec2> = s
            .places
            .iter()
            .filter(|(_, r)| r.is_none())
            .map(|(p, _)| dir_of(p))
            .collect();
        match (from, to) {
            (Some(f), Some(t)) => (f, t, true),
            (Some(f), None) => (f, unlabeled.first().copied().unwrap_or(-f), true),
            (None, Some(t)) => (unlabeled.first().copied().unwrap_or(-t), t, true),
            (None, None) if unlabeled.len() >= 2 => (unlabeled[0], unlabeled[1], true),
            (None, None) => (default_from, default_to, false),
        }
    };
    let main_lake = lakes.first().map(|(c, _)| *c);
    let mut river_paths: Vec<Vec<[f32; 2]>> = Vec::new();
    for s in deferred.iter().filter(|s| s.kind == Some(Kind::River)) {
        let src_dir = mountain_dir.unwrap_or(Vec2::new(0.0, -1.0));
        let (f, t, explicit) = ends(s, src_dir, -src_dir);
        let count = s.count.unwrap_or(1);
        for k in 0..count {
            // Sans précision : la source est sur le flanc des montagnes, l'embouchure au bord opposé.
            let from = if !explicit && mountain_dir.is_some() {
                let r = mountains.first().map_or(size * 0.2, |m| m.1);
                f * (region - r * 0.45)
            } else {
                edge(f)
            };
            let shift = Vec2::new(-(t - f).y, (t - f).x).normalize_or(Vec2::X)
                * (k as f32 - (count as f32 - 1.0) * 0.5)
                * size
                * 0.25;
            let via = if k == 0 { main_lake } else { None };
            let pts = path_between(from + shift, edge(t) + shift, via, 40 + k);
            let width = s
                .widths
                .first()
                .copied()
                .unwrap_or(14.0 * s.scale)
                .clamp(2.0, 120.0);
            let depth = s.depth.unwrap_or(2.5 * s.scale.sqrt());
            notes.push(format!(
                "rivière de {} vers {}{} (largeur {width:.0} m)",
                fmt_pos(Vec2::from(pts[0])),
                fmt_pos(Vec2::from(*pts.last().unwrap_or(&pts[0]))),
                if via.is_some() {
                    " en passant par le lac"
                } else {
                    ""
                }
            ));
            river_paths.push(pts.clone());
            features.push(Feature::River {
                points: pts,
                width,
                depth,
            });
        }
    }
    let has_valley = deferred.iter().any(|s| s.kind == Some(Kind::Valley));
    for s in deferred.iter().filter(|s| s.kind == Some(Kind::Valley)) {
        let perp_dir = mountain_dir.map_or(Vec2::new(-1.0, 0.0), |d| Vec2::new(-d.y, d.x));
        let (f, t, explicit) = ends(s, perp_dir, -perp_dir);
        let points = match (explicit, river_paths.first()) {
            (false, Some(river)) => {
                let mut p = river.clone();
                // La vallée prolonge la rivière jusqu'aux bords.
                if let Some(first) = p.first_mut() {
                    let d = Vec2::from(*first);
                    *first = edge(d.normalize_or(Vec2::new(0.0, -1.0))).to_array();
                }
                p
            }
            _ => path_between(edge(f), edge(t), main_lake, 60),
        };
        let width = s.widths.first().copied().unwrap_or(size * 0.35 * s.scale);
        let depth = s
            .heights
            .first()
            .copied()
            .or(s.depth)
            .unwrap_or(25.0 * s.scale);
        notes.push(format!(
            "vallée de {width:.0} m de large, {depth:.0} m de profondeur"
        ));
        // Les vallées passent avant les rivières (creusement du relief d'abord).
        features.insert(
            0,
            Feature::Valley {
                points,
                width,
                depth,
            },
        );
    }
    if has_valley {
        recipe.base_height = 35.0;
    }
    for s in deferred.iter().filter(|s| s.kind == Some(Kind::Road)) {
        let (f, t, _) = ends(s, Vec2::new(-1.0, 0.0), Vec2::new(1.0, 0.0));
        let count = s.count.unwrap_or(1);
        for k in 0..count {
            let shift = Vec2::new(-(t - f).y, (t - f).x).normalize_or(Vec2::Y)
                * (k as f32 - (count as f32 - 1.0) * 0.5)
                * size
                * 0.25;
            let raw = path_between(edge(f) + shift, edge(t) + shift, None, 80 + k);
            let width = s
                .widths
                .first()
                .copied()
                .unwrap_or(8.0 * s.scale.sqrt())
                .clamp(2.0, 40.0);
            let mut obstacles: Vec<(Vec2, f32)> =
                lakes.iter().map(|(c, r)| (*c, r * 1.45 + width)).collect();
            obstacles.extend(mountains.iter().map(|(c, r)| (*c, r * 0.75)));
            let prefer = -mountain_dir.unwrap_or(Vec2::new(0.0, -1.0));
            let pts = route_around(&raw, &obstacles, prefer);
            notes.push(format!(
                "route de {} vers {} (largeur {width:.0} m), contourne lacs et sommets",
                fmt_pos(Vec2::from(pts[0])),
                fmt_pos(Vec2::from(*pts.last().unwrap_or(&pts[0])))
            ));
            features.push(Feature::Road { points: pts, width });
        }
    }
    for s in deferred.iter().filter(|s| s.kind == Some(Kind::Cave)) {
        let near = match first_place(s) {
            Some(p) => dir_of(&p) * region,
            None => mountains.first().map_or(Vec2::ZERO, |(c, _)| *c * 0.7),
        };
        let count = s.count.unwrap_or(1);
        for k in 0..count {
            let n =
                near + Vec2::new(jitter(200 + k, 1), jitter(200 + k, 2)) * size * 0.1 * k as f32;
            features.push(Feature::Cave {
                points: Vec::new(),
                near: Some(n.to_array()),
                radius: (6.0 * s.scale).clamp(2.0, 20.0),
                length: 120.0 * s.scale,
            });
        }
        notes.push(format!(
            "{count} grotte(s) creusée(s) dans la pente la plus raide près de {}",
            fmt_pos(near)
        ));
    }
    if features.is_empty() && source.is_none() && stone.is_none() {
        notes.push("aucun relief reconnu : terrain doux de base (mots compris : montagne, colline, plateau, vallée, lac, île, côte, plaine, rivière, route, grotte ; positions : nord, sud, est, ouest, centre)".into());
    }
    if let Some((country, _)) = source {
        features.insert(0, country);
        // Sa plaine porte la rivière : le relief de fond n'a pas à s'y ajouter.
        recipe.base_height = 0.0;
        recipe.roughness = 0.0;
    }
    if let Some((land, _)) = stone {
        features.splice(0..0, land);
        recipe.base_height = 0.0;
        recipe.roughness = 0.0;
    }
    recipe.features = features;
    notes.insert(
        0,
        format!(
            "région de {size:.0} m × {size:.0} m ({:.1} km²), graine {}",
            size * size / 1.0e6,
            recipe.seed
        ),
    );
    Interpretation {
        recipe,
        notes,
        ignored,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALLEE: &str = "Une vallée verte traversée par une rivière, un lac au centre, des montagnes enneigées au nord, une route qui relie l'ouest à l'est, une grotte dans la falaise. Région de 2 km × 2 km.";

    #[test]
    fn french_description_gives_expected_features() {
        let i = recipe_from_text(VALLEE);
        let r = &i.recipe;
        assert_eq!(r.size, [2000.0, 2000.0]);
        let count = |k: &str| r.features.iter().filter(|f| f.kind() == k).count();
        assert_eq!(count("mountain"), 3, "{:#?}", r.features);
        assert_eq!(count("lake"), 1);
        assert_eq!(count("river"), 1);
        assert_eq!(count("road"), 1);
        assert_eq!(count("valley"), 1);
        assert_eq!(count("cave"), 1);
        for f in &r.features {
            match f {
                Feature::Mountain { center, snow, .. } => {
                    assert!(center[1] < -300.0, "au nord : {center:?}");
                    assert!(snow);
                }
                Feature::Lake { center, .. } => assert!(Vec2::from(*center).length() < 150.0),
                Feature::Road { points, .. } => {
                    assert!(
                        points[0][0] < -900.0 && points.last().unwrap()[0] > 900.0,
                        "{points:?}"
                    );
                }
                Feature::River { points, .. } => {
                    assert!(
                        points[0][1] < points.last().unwrap()[1],
                        "coule du nord vers le sud"
                    );
                }
                _ => {}
            }
        }
        assert!(i.notes.len() >= 6, "{:?}", i.notes);
        // Déterministe.
        assert_eq!(recipe_from_text(VALLEE), i);
    }

    #[test]
    fn a_river_from_the_mountain_to_the_sea_needs_no_point() {
        let i = recipe_from_text("une rivière qui descend de la montagne à la mer");
        assert!(
            matches!(
                i.recipe.features.as_slice(),
                [Feature::Watershed {
                    sea: Side::South,
                    width: None,
                    falls: 2,
                    age: 7.0,
                    ..
                }]
            ),
            "{:?}",
            i.recipe.features
        );
        let i = recipe_from_text(
            "un fleuve large de 40 m avec 3 cascades, des montagnes à l'est et la mer, une grotte",
        );
        let Feature::Watershed {
            sea, width, falls, ..
        } = i.recipe.features[0]
        else {
            panic!("{:?}", i.recipe.features)
        };
        assert_eq!((sea, width, falls), (Side::West, Some(40.0), 3));
        assert_eq!(i.recipe.features[1].kind(), "cave");
    }

    #[test]
    fn english_and_quantities() {
        let i = recipe_from_text(
            "An island with two small hills in the west, a big lake to the east and a road from north to south. 4 km2. Seed 42. Some forest.",
        );
        let r = &i.recipe;
        assert_eq!(r.seed, 42);
        assert_eq!(r.size, [2000.0, 2000.0]);
        let hills: Vec<_> = r
            .features
            .iter()
            .filter_map(|f| match f {
                Feature::Hill { center, .. } => Some(*center),
                _ => None,
            })
            .collect();
        assert_eq!(hills.len(), 2);
        assert!(hills.iter().all(|c| c[0] < -300.0), "{hills:?}");
        assert!(
            r.features
                .iter()
                .any(|f| matches!(f, Feature::Lake { center, .. } if center[0] > 300.0))
        );
        assert!(
            r.features
                .iter()
                .any(|f| matches!(f, Feature::Island { .. }))
        );
        let road = r
            .features
            .iter()
            .find_map(|f| match f {
                Feature::Road { points, .. } => Some(points.clone()),
                _ => None,
            })
            .unwrap();
        assert!(road[0][1] < -900.0 && road.last().unwrap()[1] > 900.0);
        assert_eq!(i.ignored.len(), 1);
    }

    #[test]
    fn est_as_verb_is_not_a_direction() {
        let i = recipe_from_text("La montagne est haute. Un lac à l'est.");
        let m = i
            .recipe
            .features
            .iter()
            .find_map(|f| match f {
                Feature::Mountain { center, .. } => Some(*center),
                _ => None,
            })
            .unwrap();
        assert!(
            m[0].abs() < 300.0,
            "montagne par défaut au nord, pas à l'est : {m:?}"
        );
        assert!(
            i.recipe
                .features
                .iter()
                .any(|f| matches!(f, Feature::Lake { center, .. } if center[0] > 300.0))
        );
        let sized = recipe_from_text("une plaine de 3 x 3 km");
        assert_eq!(sized.recipe.size, [3000.0, 3000.0]);
    }
}
