//! Un croquis de profil devient un corps : le plus gros trait est le tronc, ceux qui descendent
//! sous le ventre sont des pattes, les autres une tête et une queue.

use glam::{Vec2, Vec3};

use crate::CreatureError;
use crate::describe::{Described, describe};
use crate::plan::{Bend, CreaturePlan, Leg, MAX_LEGS, PLAN_VERSION};

/// Hauteur d'une créature dessinée dont on ne dit pas la taille (m).
const HEIGHT: f32 = 1.0;
/// Masse volumique d'un tronc d'animal (kg/m³).
const DENSITY: f32 = 1000.0;
/// Traits au plus.
const MOST: usize = 40;

/// Boîte d'un trait.
fn bounds(stroke: &[Vec2]) -> (Vec2, Vec2) {
    stroke
        .iter()
        .fold((Vec2::MAX, Vec2::MIN), |(a, b), p| (a.min(*p), b.max(*p)))
}

/// Une patte dessinée : hanche, genou, bout, en mètres depuis le centre du tronc, vers l'avant et
/// vers le haut.
struct Drawn {
    hip: Vec2,
    knee: Vec2,
    foot: Vec2,
    /// Longueur de la plante (m).
    sole: f32,
}

/// Point du trait le plus loin de la corde `a`–`b`, et sa distance.
fn bulge(stroke: &[Vec2], a: Vec2, b: Vec2) -> (Vec2, f32) {
    let normal = (b - a).normalize_or(Vec2::NEG_Y).perp();
    stroke
        .iter()
        .map(|p| (*p, (*p - a).dot(normal).abs()))
        .max_by(|x, y| x.1.total_cmp(&y.1))
        .unwrap_or((a.midpoint(b), 0.0))
}

fn leg_of(stroke: &[Vec2], half: Vec2) -> Option<Drawn> {
    let mut line = stroke.to_vec();
    let (first, last) = (*line.first()?, *line.last()?);
    if last.y > first.y {
        line.reverse();
    }
    let low = line.iter().map(|p| p.y).fold(f32::MAX, f32::min);
    let tall = line[0].y - low;
    // Le bas du trait, presque à plat, est la plante du pied.
    let heel = line.iter().position(|p| p.y < low + 0.08 * tall)?;
    let foot = line[heel];
    let sole = line[heel..]
        .iter()
        .map(|p| (p.x - foot.x).abs())
        .fold(0.0, f32::max);
    // La patte s'attache au bord du ventre, même si le trait commence plus haut ou plus bas.
    let top = line[0];
    let hip = Vec2::new(
        top.x.clamp(-0.9 * half.x, 0.9 * half.x),
        top.y.clamp(-0.5 * half.y, 0.5 * half.y),
    );
    let (knee, _) = bulge(&line[..=heel], hip, foot);
    Some(Drawn {
        hip,
        knee,
        foot,
        sole: if sole > 0.12 * tall {
            sole.min(0.4 * tall)
        } else {
            0.0
        },
    })
}

/// Dessine le corps que montre un croquis de profil. `strokes` : des traits de points `[x, y]`,
/// comme sur une image (y vers le bas), dans n'importe quelle unité. Chaque patte dessinée en vaut
/// deux, une de chaque côté. `height` : taille réelle du haut du dos au sol (m). `text` ajoute ce
/// qu'un profil ne montre pas : nom, couleur, force, poids.
///
/// # Errors
/// Croquis sans tronc ou sans patte, ou corps impossible.
pub fn draw(
    strokes: &[Vec<[f32; 2]>],
    height: Option<f32>,
    text: &str,
) -> Result<Described, CreatureError> {
    let bad = |what: &str| CreatureError::Plan("croquis".to_owned(), what.to_owned());
    if strokes.len() > MOST {
        return Err(bad(&format!("{} traits (au plus {MOST})", strokes.len())));
    }
    if strokes.iter().flatten().flatten().any(|x| !x.is_finite()) {
        return Err(bad("un point n'est pas un nombre fini"));
    }
    // Vers le haut plutôt que vers le bas.
    let lines: Vec<Vec<Vec2>> = strokes
        .iter()
        .filter(|s| s.len() >= 2)
        .map(|s| s.iter().map(|[x, y]| Vec2::new(*x, -*y)).collect())
        .collect();
    let size = |s: &[Vec2]| {
        let (a, b) = bounds(s);
        (b - a).x * (b - a).y
    };
    // Un trait fermé d'abord ; sinon le plus étendu des traits.
    let closed = |s: &[Vec2]| {
        let (a, b) = bounds(s);
        s.len() >= 4 && s[0].distance(s[s.len() - 1]) < 0.3 * (b - a).length()
    };
    let body = (0..lines.len())
        .max_by(|&i, &j| {
            let key = |k: usize| (closed(&lines[k]), size(&lines[k]));
            let (a, b) = (key(i), key(j));
            a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))
        })
        .ok_or_else(|| bad("aucun trait ; dessiner un tronc fermé puis des pattes"))?;
    let (low, high) = bounds(&lines[body]);
    let extent = high - low;
    if extent.min_element() <= 0.0 {
        return Err(bad("le tronc est plat ; le dessiner comme un ovale"));
    }
    let ground = lines
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != body)
        .map(|(_, s)| bounds(s).0.y)
        .fold(f32::MAX, f32::min);
    if ground > low.y - 0.1 * extent.y {
        return Err(bad(
            "aucune patte : tracer des traits qui descendent sous le tronc",
        ));
    }
    let tall = height.unwrap_or(HEIGHT);
    if !(0.05..=30.0).contains(&tall) {
        return Err(bad(&format!("height = {tall} m (attendu : 0,05 à 30)")));
    }
    let scale = tall / (high.y - ground);
    let middle = low.midpoint(high);

    let mut legs = Vec::new();
    let mut others = Vec::new();
    for (i, s) in lines.iter().enumerate().filter(|(i, _)| *i != body) {
        let (a, _) = bounds(s);
        // Une patte va presque jusqu'au sol.
        if a.y < ground + 0.35 * (low.y - ground) {
            legs.push(i);
        } else {
            others.push(i);
        }
    }
    // La tête est le trait le plus haut ; elle dit où est l'avant.
    let centre = |i: usize| {
        let (a, b) = bounds(&lines[i]);
        a.midpoint(b)
    };
    let closed_first = |i: &usize| (closed(&lines[*i]), centre(*i).y);
    let head = others.iter().copied().max_by(|a, b| {
        let (a, b) = (closed_first(a), closed_first(b));
        a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))
    });
    let ahead = head.map_or(1.0, |h| if centre(h).x < middle.x { -1.0 } else { 1.0 });
    let tail = others
        .iter()
        .copied()
        .find(|i| Some(*i) != head && (centre(*i).x - middle.x) * ahead < 0.0);
    let real = |p: Vec2| {
        let q = (p - middle) * scale;
        Vec2::new(q.x * ahead, q.y)
    };
    let half = extent * 0.5 * scale;
    let mut drawn: Vec<Drawn> = legs
        .iter()
        .filter_map(|i| {
            let line: Vec<Vec2> = lines[*i].iter().map(|p| real(*p)).collect();
            leg_of(&line, half)
        })
        .collect();
    drawn.sort_by(|a, b| b.hip.x.total_cmp(&a.hip.x));
    if drawn.is_empty() || 2 * drawn.len() > MAX_LEGS {
        return Err(bad(&format!(
            "{} pattes dessinées, qui en font {} (attendu : 1 à {} traits)",
            drawn.len(),
            2 * drawn.len(),
            MAX_LEGS / 2
        )));
    }

    let words = (!text.trim().is_empty())
        .then(|| describe(text))
        .transpose()?;
    // Un tronc d'animal est un peu moins large que haut.
    let spread = drawn.len() > 2;
    let wide = half.y * if spread { 2.4 } else { 1.6 };
    let body = Vec3::new(wide, 2.0 * half.y, 2.0 * half.x);
    let volume = std::f32::consts::PI / 6.0 * body.x * body.y * body.z;
    // Le tronc fait 70 % du corps.
    let weight = DENSITY * volume / 0.7;
    let radius = (weight / drawn.len() as f32 / 2.0).cbrt() * 0.011;
    let mut plan = CreaturePlan {
        version: PLAN_VERSION,
        name: "croquis".to_owned(),
        text: text.trim().to_owned(),
        mass: weight,
        body,
        front_weight: 0.0,
        legs: Vec::new(),
        head: head.map_or(0.0, |h| {
            let (a, b) = bounds(&lines[h]);
            ((b - a).min_element() * scale).clamp(0.3 * body.y, 1.2 * body.y)
        }),
        tail: tail.map_or(0.0, |t| {
            let (a, b) = bounds(&lines[t]);
            (b - a).length() * scale
        }),
        strength: 1.0,
        color: [0.36, 0.26, 0.18],
    };
    if let Some(words) = &words {
        plan.name.clone_from(&words.plan.name);
        plan.front_weight = words.plan.front_weight;
        plan.strength = words.plan.strength;
        plan.color = words.plan.color;
    }
    for d in &drawn {
        plan.legs
            .extend([-1.0, 1.0].map(|side| leg(d, side, body, radius, spread)));
    }
    balance(&mut plan);
    plan.validate()?;
    let mut understood = vec![
        format!("tronc de {:.2} m sur {:.2} m", body.z, body.y),
        format!(
            "{} pattes ({} dessinées, une de chaque côté)",
            plan.legs.len(),
            drawn.len()
        ),
        format!("{:.1} kg d'après son volume", plan.mass),
    ];
    if head.is_some() {
        understood.push(format!(
            "tête {} du dessin",
            if ahead > 0.0 {
                "à droite"
            } else {
                "à gauche"
            }
        ));
    } else {
        understood.push("sans tête : l'avant est à droite du dessin".to_owned());
    }
    if tail.is_some() {
        understood.push("une queue".to_owned());
    }
    Ok(Described { plan, understood })
}

fn leg(d: &Drawn, side: f32, body: Vec3, radius: f32, spread: bool) -> Leg {
    let place = |p: Vec2, x: f32| Vec3::new(side * x, p.y, -p.x);
    let hip = place(d.hip, 0.42 * body.x);
    // Des pattes nombreuses s'écartent, comme chez les insectes.
    let out = if spread {
        0.6 * (d.hip.y - d.foot.y)
    } else {
        0.0
    };
    let foot = place(d.foot, 0.42 * body.x + out);
    let line = foot - hip;
    let knee = d.knee - d.hip;
    let shin = d.foot - d.knee;
    // Genou dessiné : ses deux longueurs. Trait droit : deux moitiés, avec de quoi plier.
    let (mut upper, mut lower) = (
        knee.length().hypot(0.5 * out),
        shin.length().hypot(0.5 * out),
    );
    if upper.min(lower) < 0.25 * line.length() {
        (upper, lower) = (0.5 * line.length(), 0.5 * line.length());
    }
    let least = line.length() / 0.95;
    if upper + lower < least {
        let grow = least / (upper + lower);
        upper *= grow;
        lower *= grow;
    }
    // De quel côté de la ligne hanche-pied est le genou ?
    let chord = d.foot - d.hip;
    let forward = knee.x - chord.x * (knee.y / chord.y.min(-1e-3));
    Leg {
        hip,
        foot,
        upper,
        lower,
        radius: radius.clamp(0.04 * line.length(), 0.12 * line.length()),
        sole: d.sole,
        bend: if spread {
            Bend::Up
        } else if forward < 0.0 {
            Bend::Back
        } else {
            Bend::Front
        },
    }
}

/// Un dessin met rarement les pieds juste sous le poids : tous se décalent ensemble jusqu'à le
/// porter.
fn balance(plan: &mut CreaturePlan) {
    let feet: f32 = plan.legs.iter().map(|l| l.foot.z).sum::<f32>() / plan.legs.len() as f32;
    let shift = plan.centre_of_mass().z - feet;
    let two = plan.legs.len() == 2;
    for leg in &mut plan.legs {
        if two {
            // Un bipède tient sur ses plantes, hanches au-dessus.
            leg.sole = leg.sole.max(0.3 * (leg.hip.y - leg.foot.y));
            leg.hip.z += shift;
        }
        leg.foot.z += shift;
        let reach = leg.foot.distance(leg.hip) / 0.95;
        let grow = (reach / (leg.upper + leg.lower)).max(1.0);
        leg.upper *= grow;
        leg.lower *= grow;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn oval(cx: f32, cy: f32, rx: f32, ry: f32) -> Vec<[f32; 2]> {
        (0..=20)
            .map(|i| {
                let (s, c) = (i as f32 / 20.0 * std::f32::consts::TAU).sin_cos();
                [cx + rx * c, cy + ry * s]
            })
            .collect()
    }

    #[test]
    fn a_dog_is_drawn_in_profile() {
        let strokes = vec![
            oval(200.0, 200.0, 100.0, 40.0),
            oval(70.0, 150.0, 25.0, 25.0),
            vec![[130.0, 220.0], [140.0, 270.0], [125.0, 320.0]],
            vec![[270.0, 220.0], [255.0, 270.0], [280.0, 320.0]],
            vec![[300.0, 190.0], [350.0, 150.0]],
        ];
        let got = draw(&strokes, Some(0.7), "un chien noir").unwrap();
        let plan = &got.plan;
        assert_eq!(plan.legs.len(), 4, "{:?}", got.understood);
        assert!(plan.head > 0.0 && plan.tail > 0.0);
        assert!((plan.body.z - 0.875).abs() < 0.01, "{}", plan.body);
        // La tête est à gauche du dessin : la patte de gauche est à l'avant.
        assert!(plan.legs[0].hip.z < 0.0);
        assert_eq!(plan.legs[0].bend, Bend::Back);
        assert_eq!(plan.legs[2].bend, Bend::Front);
        assert_eq!(plan.name, "chien noir");
    }

    #[test]
    fn a_drawing_without_legs_says_what_to_draw() {
        let error = draw(&[oval(0.0, 0.0, 10.0, 5.0)], None, "").unwrap_err();
        assert!(error.to_string().contains("aucune patte"), "{error}");
        assert!(draw(&[], None, "").is_err());
    }

    #[test]
    fn one_or_five_drawn_legs_make_a_body() {
        for n in [1, 3, 5] {
            let mut strokes = vec![oval(0.0, 0.0, 100.0, 40.0)];
            for i in 0..n {
                let x = if n == 1 {
                    0.0
                } else {
                    -80.0 + 160.0 * i as f32 / (n - 1) as f32
                };
                strokes.push(vec![[x, 20.0], [x + 5.0, 70.0], [x, 120.0]]);
            }
            let got = draw(&strokes, Some(1.0), "").unwrap();
            assert_eq!(got.plan.legs.len(), 2 * n);
        }
    }
}
