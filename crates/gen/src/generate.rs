//! Générateur intégré « texte → 3D » et « image → 3D », sans service externe.
//!
//! Le texte est lu par mots-clés (français et anglais) : chaque objet connu a une recette
//! de formes simples, variée par la graine et colorée par le guide de style. Une image est
//! extrudée en volume (voxels), chaque pixel prenant la couleur de palette la plus proche.

use std::f32::consts::{FRAC_PI_2, TAU};

use crate::mesh::{Mesh, Model, shapes};
use crate::rng::Rng;
use crate::style::{linear_to_srgb, parse_hex};
use crate::{GenError, StyleGuide};

type Recipe = fn(&mut Kit<'_>);

/// Objets connus : (nom, mots-clés, est un personnage, recette).
const RECIPES: &[(&str, &[&str], bool, Recipe)] = &[
    (
        "sapin",
        &["sapin", "pin ", "conifère", "pine", "fir"],
        false,
        sapin,
    ),
    ("arbre", &["arbre", "chêne", "tree", "oak"], false, arbre),
    (
        "buisson",
        &["buisson", "haie", "bush", "shrub"],
        false,
        buisson,
    ),
    (
        "rocher",
        &["rocher", "pierre", "caillou", "rock", "boulder"],
        false,
        rocher,
    ),
    (
        "maison",
        &["maison", "chaumière", "house", "cottage"],
        false,
        maison,
    ),
    ("tour", &["tour", "donjon", "tower"], false, tour),
    ("puits", &["puits", "well"], false, puits),
    ("tonneau", &["tonneau", "baril", "barrel"], false, tonneau),
    ("caisse", &["caisse", "crate", "box"], false, caisse),
    ("coffre", &["coffre", "chest"], false, coffre),
    (
        "cloture",
        &["clôture", "cloture", "barrière", "fence"],
        false,
        cloture,
    ),
    (
        "lampadaire",
        &["lampadaire", "réverbère", "streetlamp", "lamp post"],
        false,
        lampadaire,
    ),
    (
        "lanterne",
        &["lanterne", "lantern", "lampe"],
        false,
        lanterne,
    ),
    ("banc", &["banc", "bench"], false, banc),
    ("table", &["table"], false, table),
    (
        "chaise",
        &["chaise", "tabouret", "chair", "stool"],
        false,
        chaise,
    ),
    (
        "charrette",
        &["charrette", "chariot", "cart", "wagon"],
        false,
        charrette,
    ),
    ("tente", &["tente", "tent"], false, tente),
    ("fontaine", &["fontaine", "fountain"], false, fontaine),
    ("champignon", &["champignon", "mushroom"], false, champignon),
    ("panneau", &["panneau", "pancarte", "sign"], false, panneau),
    ("pont", &["pont", "passerelle", "bridge"], false, pont),
    (
        "etal",
        &["étal", "etal", "stand", "marché", "stall"],
        false,
        etal,
    ),
    (
        "bois",
        &["tas de bois", "bûches", "buches", "logs", "woodpile"],
        false,
        buches,
    ),
    ("foin", &["foin", "meule", "hay"], false, foin),
    (
        "personnage",
        &[
            "personnage",
            "villageois",
            "garde",
            "pnj",
            "marchand",
            "character",
            "villager",
            "npc",
        ],
        true,
        personnage,
    ),
];

/// Noms des objets que le générateur intégré sait faire.
#[must_use]
pub fn known_objects() -> Vec<&'static str> {
    RECIPES.iter().map(|r| r.0).collect()
}

struct Kit<'a> {
    model: Model,
    style: &'a StyleGuide,
    rng: Rng,
    seg: u32,
    scale: f32,
}

impl Kit<'_> {
    fn add(&mut self, role: &str, mesh: Mesh) {
        let v = self.rng.range(-1.0, 1.0);
        let mat = self.style.material(role, v);
        let s = self.scale;
        let mesh = mesh.placed([0.0; 3], [s, s, s], 0.0);
        self.model.add(&mat, &mesh);
    }
    fn r(&mut self, lo: f32, hi: f32) -> f32 {
        self.rng.range(lo, hi)
    }
}

fn at(m: Mesh, x: f32, y: f32, z: f32) -> Mesh {
    m.placed([x, y, z], [1.0, 1.0, 1.0], 0.0)
}

fn boxed(w: f32, h: f32, d: f32, x: f32, y: f32, z: f32) -> Mesh {
    at(shapes::cuboid([w, h, d]), x, y + h / 2.0, z)
}

fn bumpy(mut m: Mesh, rng: &mut Rng, amount: f32) -> Mesh {
    let offsets: Vec<f32> = (0..m.positions.len())
        .map(|_| rng.range(-amount, amount))
        .collect();
    let mut cache: Vec<([i32; 3], f32)> = Vec::new();
    for (p, o) in m.positions.iter_mut().zip(offsets) {
        let key = [
            (p[0] * 1000.0) as i32,
            (p[1] * 1000.0) as i32,
            (p[2] * 1000.0) as i32,
        ];
        // Même déplacement pour les sommets confondus : pas de trou.
        let o = match cache.iter().find(|(k, _)| *k == key) {
            Some((_, v)) => *v,
            None => {
                cache.push((key, o));
                o
            }
        };
        let k = 1.0 + o;
        *p = [p[0] * k, p[1] * k, p[2] * k];
    }
    m.smooth_normals();
    m
}

fn arbre(k: &mut Kit<'_>) {
    let h = k.r(1.4, 2.2);
    let seg = k.seg;
    k.add("bois", shapes::frustum(0.18, 0.12, h, seg.min(8)));
    let n = 2 + k.rng.below(2);
    for i in 0..n {
        let (x, z) = (k.r(-0.35, 0.35), k.r(-0.35, 0.35));
        let r = k.r(0.75, 1.05) - i as f32 * 0.1;
        let crown = bumpy(shapes::sphere(r, 4, seg.min(7)), &mut k.rng, 0.12);
        k.add("feuillage", at(crown, x, h + 0.2 + i as f32 * 0.45, z));
    }
}

fn sapin(k: &mut Kit<'_>) {
    let seg = k.seg;
    k.add("bois", shapes::cylinder(0.14, 0.7, seg.min(6)));
    let tiers = 3 + k.rng.below(2);
    for i in 0..tiers {
        let r = 1.0 - i as f32 * 0.2;
        let y = 0.5 + i as f32 * 0.6;
        k.add(
            "feuillage",
            at(shapes::frustum(r, 0.0, 1.1, seg), 0.0, y, 0.0),
        );
    }
}

fn buisson(k: &mut Kit<'_>) {
    for _ in 0..3 {
        let (x, z, r) = (k.r(-0.4, 0.4), k.r(-0.4, 0.4), k.r(0.35, 0.55));
        let b = bumpy(shapes::sphere(r, 3, 6), &mut k.rng, 0.15);
        k.add("feuillage", at(b, x, r * 0.8, z));
    }
}

fn rocher(k: &mut Kit<'_>) {
    let r = k.r(0.5, 0.9);
    let b = bumpy(shapes::sphere(r, 4, 6), &mut k.rng, 0.25).placed(
        [0.0, r * 0.45, 0.0],
        [1.2, 0.7, 1.0],
        k.r(0.0, TAU),
    );
    k.add("pierre", b);
}

fn maison(k: &mut Kit<'_>) {
    let (w, d, h) = (k.r(3.0, 4.2), k.r(2.6, 3.4), k.r(2.0, 2.6));
    k.add("pierre", boxed(w, h, d, 0.0, 0.0, 0.0));
    let roof = k.r(1.2, 1.7);
    k.add(
        "toit",
        at(shapes::gable(w + 0.4, d + 0.5, roof), 0.0, h, 0.0),
    );
    k.add("bois", boxed(0.8, 1.5, 0.08, 0.0, 0.0, d / 2.0));
    for x in [-w / 3.0, w / 3.0] {
        k.add("lumiere", boxed(0.6, 0.6, 0.06, x, 1.0, d / 2.0));
    }
    k.add("pierre", boxed(0.45, 1.6, 0.45, w / 3.0, h, -d / 5.0));
}

fn tour(k: &mut Kit<'_>) {
    let (r, h) = (k.r(1.0, 1.4), k.r(5.0, 7.0));
    let seg = k.seg.max(8);
    k.add("pierre", shapes::cylinder(r, h, seg));
    k.add(
        "toit",
        at(shapes::frustum(r + 0.3, 0.0, 2.2, seg), 0.0, h, 0.0),
    );
    k.add("bois", boxed(0.9, 1.7, 0.1, 0.0, 0.0, r));
}

fn puits(k: &mut Kit<'_>) {
    let seg = k.seg.max(8);
    k.add("pierre", shapes::cylinder(0.8, 0.8, seg));
    k.add("eau", at(shapes::cylinder(0.65, 0.02, seg), 0.0, 0.7, 0.0));
    for x in [-0.7, 0.7] {
        k.add("bois", boxed(0.12, 1.9, 0.12, x, 0.0, 0.0));
    }
    k.add(
        "bois",
        at(
            shapes::cylinder(0.06, 1.5, 6).rotated(2, FRAC_PI_2),
            0.75,
            1.6,
            0.0,
        ),
    );
    k.add(
        "toit",
        at(
            shapes::gable(1.9, 1.4, 0.6).rotated(1, FRAC_PI_2),
            0.0,
            1.9,
            0.0,
        ),
    );
}

fn tonneau(k: &mut Kit<'_>) {
    let seg = k.seg.max(8);
    let h = k.r(0.9, 1.1);
    k.add("bois", shapes::frustum(0.38, 0.45, h / 2.0, seg));
    k.add(
        "bois",
        at(shapes::frustum(0.45, 0.38, h / 2.0, seg), 0.0, h / 2.0, 0.0),
    );
    for y in [0.12, h - 0.16] {
        k.add("metal", at(shapes::cylinder(0.43, 0.05, seg), 0.0, y, 0.0));
    }
}

fn caisse(k: &mut Kit<'_>) {
    let s = k.r(0.7, 0.9);
    k.add("bois", boxed(s, s, s, 0.0, 0.0, 0.0));
    k.add("terre", boxed(s + 0.04, 0.08, s + 0.04, 0.0, s - 0.08, 0.0));
    k.add("terre", boxed(s + 0.04, 0.08, s + 0.04, 0.0, 0.0, 0.0));
}

fn coffre(k: &mut Kit<'_>) {
    k.add("bois", boxed(1.0, 0.55, 0.6, 0.0, 0.0, 0.0));
    k.add(
        "bois",
        at(
            shapes::cylinder(0.3, 1.0, 8).rotated(2, FRAC_PI_2),
            0.5,
            0.55,
            0.0,
        ),
    );
    k.add("metal", boxed(0.15, 0.2, 0.05, 0.0, 0.4, 0.31));
}

fn cloture(k: &mut Kit<'_>) {
    let n = 3 + k.rng.below(2);
    for i in 0..n {
        let x = i as f32 * 1.0;
        let h = k.r(0.9, 1.05);
        k.add("bois", boxed(0.12, h, 0.12, x, 0.0, 0.0));
    }
    let len = (n - 1) as f32;
    for y in [0.35, 0.75] {
        k.add("bois", boxed(len + 0.2, 0.08, 0.05, len / 2.0, y, 0.07));
    }
}

fn lampadaire(k: &mut Kit<'_>) {
    k.add("metal", shapes::cylinder(0.07, 3.0, 6));
    k.add("metal", boxed(0.5, 0.05, 0.05, 0.25, 2.9, 0.0));
    k.add("lumiere", boxed(0.25, 0.35, 0.25, 0.45, 2.5, 0.0));
}

fn lanterne(k: &mut Kit<'_>) {
    k.add("metal", boxed(0.3, 0.05, 0.3, 0.0, 0.0, 0.0));
    k.add("lumiere", boxed(0.22, 0.35, 0.22, 0.0, 0.05, 0.0));
    k.add(
        "metal",
        at(shapes::frustum(0.2, 0.0, 0.15, 4), 0.0, 0.4, 0.0),
    );
}

fn banc(k: &mut Kit<'_>) {
    k.add("bois", boxed(1.6, 0.08, 0.45, 0.0, 0.45, 0.0));
    for x in [-0.65, 0.65] {
        k.add("bois", boxed(0.1, 0.45, 0.4, x, 0.0, 0.0));
    }
}

fn table(k: &mut Kit<'_>) {
    let (w, d) = (k.r(1.2, 1.6), k.r(0.7, 0.9));
    k.add("bois", boxed(w, 0.08, d, 0.0, 0.72, 0.0));
    for (x, z) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        k.add(
            "bois",
            boxed(
                0.08,
                0.72,
                0.08,
                x * (w / 2.0 - 0.08),
                0.0,
                z * (d / 2.0 - 0.08),
            ),
        );
    }
}

fn chaise(k: &mut Kit<'_>) {
    k.add("bois", boxed(0.45, 0.06, 0.45, 0.0, 0.42, 0.0));
    for (x, z) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        k.add("bois", boxed(0.05, 0.42, 0.05, x * 0.19, 0.0, z * 0.19));
    }
    k.add("bois", boxed(0.45, 0.5, 0.05, 0.0, 0.48, -0.2));
}

fn charrette(k: &mut Kit<'_>) {
    k.add("bois", boxed(1.8, 0.5, 1.1, 0.0, 0.5, 0.0));
    for z in [-0.62, 0.62] {
        k.add(
            "terre",
            at(
                shapes::cylinder(0.45, 0.1, 10).rotated(0, FRAC_PI_2),
                0.0,
                0.45,
                z - 0.05,
            ),
        );
    }
    for z in [-0.3, 0.3] {
        k.add("bois", boxed(1.2, 0.06, 0.06, 1.4, 0.6, z));
    }
}

fn tente(k: &mut Kit<'_>) {
    let (w, d) = (k.r(2.2, 2.8), k.r(2.0, 2.6));
    let top = k.r(1.5, 1.9);
    k.add("tissu", shapes::gable(w, d, top).rotated(1, FRAC_PI_2));
    k.add("bois", boxed(0.06, 1.9, 0.06, 0.0, 0.0, w / 2.0));
}

fn fontaine(k: &mut Kit<'_>) {
    let seg = k.seg.max(10);
    k.add("pierre", shapes::cylinder(1.6, 0.5, seg));
    k.add("eau", at(shapes::cylinder(1.4, 0.02, seg), 0.0, 0.45, 0.0));
    k.add("pierre", shapes::cylinder(0.25, 1.5, 8));
    k.add(
        "pierre",
        at(shapes::cylinder(0.6, 0.15, seg), 0.0, 1.5, 0.0),
    );
    k.add("eau", at(shapes::cylinder(0.5, 0.02, seg), 0.0, 1.62, 0.0));
}

fn champignon(k: &mut Kit<'_>) {
    let h = k.r(0.5, 0.9);
    k.add("tissu", shapes::frustum(0.15, 0.11, h, 6));
    k.add(
        "toit",
        at(shapes::frustum(0.55, 0.0, 0.4, k.seg.max(8)), 0.0, h, 0.0),
    );
}

fn panneau(k: &mut Kit<'_>) {
    k.add("bois", boxed(0.1, 1.6, 0.1, 0.0, 0.0, 0.0));
    k.add("bois", boxed(0.9, 0.45, 0.06, 0.0, 1.1, 0.06));
}

fn pont(k: &mut Kit<'_>) {
    for i in 0..8 {
        let z = -1.75 + i as f32 * 0.5;
        let y = 0.4 * (1.0 - (z / 2.0).powi(2));
        k.add("bois", boxed(1.6, 0.08, 0.45, 0.0, y, z));
    }
    for x in [-0.8, 0.8] {
        k.add("bois", boxed(0.08, 0.08, 4.0, x, 0.9, 0.0));
        for z in [-1.8, 0.0, 1.8] {
            k.add("bois", boxed(0.1, 0.9, 0.1, x, 0.0, z));
        }
    }
}

fn etal(k: &mut Kit<'_>) {
    k.add("bois", boxed(2.0, 0.8, 0.9, 0.0, 0.0, 0.0));
    for (x, z) in [(-0.95, -0.4), (0.95, -0.4), (-0.95, 0.4), (0.95, 0.4)] {
        k.add("bois", boxed(0.08, 2.2, 0.08, x, 0.0, z));
    }
    k.add("tissu", at(shapes::gable(2.3, 1.3, 0.5), 0.0, 2.2, 0.0));
    for x in [-0.6, 0.0, 0.6] {
        let fruit = shapes::sphere(0.12, 3, 6);
        k.add("toit", at(fruit, x, 0.9, 0.1));
    }
}

fn buches(k: &mut Kit<'_>) {
    for (i, (x, y)) in [
        (-0.3, 0.15),
        (0.0, 0.15),
        (0.3, 0.15),
        (-0.15, 0.42),
        (0.15, 0.42),
        (0.0, 0.69),
    ]
    .into_iter()
    .enumerate()
    {
        let len = 1.0 + (i % 2) as f32 * 0.1;
        k.add(
            "bois",
            at(
                shapes::cylinder(0.14, len, 7).rotated(0, FRAC_PI_2),
                x,
                y,
                -len / 2.0,
            ),
        );
    }
}

fn foin(k: &mut Kit<'_>) {
    let b = bumpy(shapes::sphere(0.9, 4, 8), &mut k.rng, 0.08).placed(
        [0.0, 0.55, 0.0],
        [1.0, 0.65, 1.0],
        0.0,
    );
    k.add("tissu", b);
}

fn personnage(k: &mut Kit<'_>) {
    let h = k.r(1.65, 1.85);
    let u = h / 1.8;
    for x in [-0.1, 0.1] {
        k.add("terre", boxed(0.14 * u, 0.8 * u, 0.16 * u, x * u, 0.0, 0.0));
    }
    k.add(
        "tissu",
        boxed(0.44 * u, 0.62 * u, 0.24 * u, 0.0, 0.8 * u, 0.0),
    );
    for x in [-0.29, 0.29] {
        k.add(
            "tissu",
            boxed(0.12 * u, 0.6 * u, 0.12 * u, x * u, 0.8 * u, 0.0),
        );
    }
    k.add(
        "peau",
        boxed(0.26 * u, 0.3 * u, 0.26 * u, 0.0, 1.45 * u, 0.0),
    );
    k.add(
        "bois",
        boxed(0.3 * u, 0.08 * u, 0.3 * u, 0.0, 1.72 * u, 0.0),
    );
}

/// Mots de taille dans la description.
fn size_factor(prompt: &str) -> f32 {
    if ["grand", "géant", "énorme", "big", "large", "huge"]
        .iter()
        .any(|w| prompt.contains(w))
    {
        1.35
    } else if ["petit", "minuscule", "small", "tiny"]
        .iter()
        .any(|w| prompt.contains(w))
    {
        0.7
    } else {
        1.0
    }
}

/// Résultat brut du générateur : modèle et indication « personnage » (à riguer).
pub struct Generated {
    /// Modèle.
    pub model: Model,
    /// Objet reconnu.
    pub object: &'static str,
    /// `true` pour un personnage.
    pub character: bool,
}

/// Texte → modèle 3D avec le générateur intégré.
///
/// # Errors
/// [`GenError::Request`] si aucun objet connu n'est reconnu dans `prompt`.
pub fn text_to_model(
    prompt: &str,
    name: &str,
    style: &StyleGuide,
    seed: u64,
) -> Result<Generated, GenError> {
    let lower = format!("{} ", prompt.to_lowercase());
    let (object, _, character, recipe) = RECIPES
        .iter()
        .find(|(_, words, _, _)| words.iter().any(|w| lower.contains(w)))
        .ok_or_else(|| {
            GenError::Request(format!(
                "aucun objet reconnu dans « {prompt} » ; objets du générateur intégré : {} (un fournisseur externe peut être branché pour le reste)",
                known_objects().join(", ")
            ))
        })?;
    let mut kit = Kit {
        model: Model {
            name: name.to_owned(),
            parts: Vec::new(),
            skeleton: None,
        },
        style,
        rng: Rng::new(seed ^ Rng::seed_from(prompt)),
        seg: style.segments.clamp(3, 32),
        scale: size_factor(&lower),
    };
    recipe(&mut kit);
    kit.model.parts.retain(|p| !p.mesh.indices.is_empty());
    Ok(Generated {
        model: kit.model,
        object,
        character: *character,
    })
}

/// Image PNG → modèle 3D : la silhouette (alpha, ou tout ce qui diffère du coin haut
/// gauche) est extrudée sur `depth` mètres ; l'image mesure `height` mètres de haut. Les
/// couleurs sont ramenées à la palette du guide.
///
/// # Errors
/// [`GenError`] si l'image est illisible ou vide.
pub fn image_to_model(
    png: &[u8],
    name: &str,
    height: f32,
    depth: f32,
    style: &StyleGuide,
) -> Result<Model, GenError> {
    let img = image::load_from_memory(png)
        .map_err(|e| GenError::Request(format!("image illisible : {e} (PNG attendu)")))?
        .to_rgba8();
    let max_side = img.width().max(img.height());
    let img = if max_side > 48 {
        image::imageops::resize(
            &img,
            img.width() * 48 / max_side,
            img.height() * 48 / max_side,
            image::imageops::FilterType::Nearest,
        )
    } else {
        img
    };
    let (w, h) = (img.width() as i32, img.height() as i32);
    let bg = *img.get_pixel(0, 0);
    let has_alpha = img.pixels().any(|p| p[3] < 255);
    let filled = |x: i32, y: i32| -> bool {
        if x < 0 || y < 0 || x >= w || y >= h {
            return false;
        }
        let p = img.get_pixel(x as u32, y as u32);
        if has_alpha {
            p[3] > 127
        } else {
            (0..3)
                .map(|i| (i32::from(p[i]) - i32::from(bg[i])).abs())
                .sum::<i32>()
                > 30
        }
    };
    let palette: Vec<(String, [f32; 3])> = style
        .palette
        .iter()
        .filter_map(|(r, hx)| parse_hex(hx).ok().map(|c| (r.clone(), c)))
        .collect();
    let px = height / h as f32;
    let mut model = Model {
        name: name.to_owned(),
        parts: Vec::new(),
        skeleton: None,
    };
    for y in 0..h {
        for x in 0..w {
            if !filled(x, y) {
                continue;
            }
            let p = img.get_pixel(x as u32, y as u32);
            let c = [
                f32::from(p[0]) / 255.0,
                f32::from(p[1]) / 255.0,
                f32::from(p[2]) / 255.0,
            ];
            let role = palette
                .iter()
                .min_by(|a, b| {
                    let d = |q: [f32; 3]| {
                        (q[0] - c[0]).powi(2) + (q[1] - c[1]).powi(2) + (q[2] - c[2]).powi(2)
                    };
                    d(a.1).total_cmp(&d(b.1))
                })
                .map_or("pierre", |(r, _)| r.as_str());
            // Seules les faces visibles sont créées (voisin vide).
            let cube = shapes::cuboid([px, px, depth]);
            let mut faces = Mesh::default();
            let open = [
                !filled(x + 1, y),
                !filled(x - 1, y),
                !filled(x, y - 1),
                !filled(x, y + 1),
                true,
                true,
            ];
            for (f, keep) in open.into_iter().enumerate() {
                if !keep {
                    continue;
                }
                let base = faces.positions.len() as u32;
                let v0 = f * 4;
                faces
                    .positions
                    .extend_from_slice(&cube.positions[v0..v0 + 4]);
                faces.normals.extend_from_slice(&cube.normals[v0..v0 + 4]);
                faces.indices.extend_from_slice(&[
                    base,
                    base + 1,
                    base + 2,
                    base,
                    base + 2,
                    base + 3,
                ]);
            }
            let cx = (x as f32 - w as f32 / 2.0 + 0.5) * px;
            let cy = (h - 1 - y) as f32 * px + px / 2.0;
            let mat = style.material(role, 0.0);
            model.add(&mat, &at(faces, cx, cy, 0.0));
        }
    }
    if model.parts.is_empty() {
        return Err(GenError::Request(
            "image vide : aucun pixel opaque à extruder".to_owned(),
        ));
    }
    Ok(model)
}

/// Ramène chaque matériau d'un modèle (importé ou externe) à la couleur de palette la plus
/// proche : impose le guide de style à n'importe quel modèle. Renvoie le nombre de
/// matériaux changés.
pub fn apply_style(model: &mut Model, style: &StyleGuide) -> usize {
    let palette: Vec<(String, [f32; 3])> = style
        .palette
        .iter()
        .filter_map(|(r, hx)| parse_hex(hx).ok().map(|c| (r.clone(), c)))
        .collect();
    let mut changed = 0;
    for part in &mut model.parts {
        let c = part.material.base_color;
        let srgb = [
            linear_to_srgb(c[0]),
            linear_to_srgb(c[1]),
            linear_to_srgb(c[2]),
        ];
        let Some((role, _)) = palette.iter().min_by(|a, b| {
            let d = |q: [f32; 3]| {
                (q[0] - srgb[0]).powi(2) + (q[1] - srgb[1]).powi(2) + (q[2] - srgb[2]).powi(2)
            };
            d(a.1).total_cmp(&d(b.1))
        }) else {
            continue;
        };
        let new = style.material(role, 0.0);
        if new.base_color != part.material.base_color {
            changed += 1;
        }
        part.material.base_color = new.base_color;
        part.material.roughness = new.roughness;
        part.material.metallic = new.metallic;
    }
    changed
}
