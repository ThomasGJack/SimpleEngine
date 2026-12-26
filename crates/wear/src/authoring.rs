//! Les gestes d'usure en lots annulables, avec l'état avant et après. Partagés par le MCP, Luau
//! et la création de véhicules.

use glam::{DVec3, Vec3};
use se_command::{Command, EntityId};
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{Environment, Name, Tarnish, Transform3d, Wear, WearPlace, YearClock};
use se_matter::Library;
use se_physics::Physics3d;
use serde::Serialize;

use crate::age::{self, Days, Shelter};
use crate::clean::{self, Dirt, Method};
use crate::laws::{self, YEAR};
use crate::object;
use crate::phrase::Story;
use crate::scratch::{self, Mark, Tool};
use crate::state::{self, Summary};

/// Côté d'un objet : l'avant d'un véhicule est vers −Z.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// −X.
    #[default]
    Left,
    /// +X.
    Right,
    /// −Z.
    Front,
    /// +Z.
    Rear,
    /// +Y.
    Top,
    /// −Y.
    Bottom,
}

impl Side {
    /// Tous les côtés.
    pub const ALL: [Self; 6] = [
        Self::Left,
        Self::Right,
        Self::Front,
        Self::Rear,
        Self::Top,
        Self::Bottom,
    ];

    /// Nom dans les outils.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
            Self::Front => "front",
            Self::Rear => "rear",
            Self::Top => "top",
            Self::Bottom => "bottom",
        }
    }

    fn normal(self) -> Vec3 {
        match self {
            Self::Left => Vec3::NEG_X,
            Self::Right => Vec3::X,
            Self::Front => Vec3::NEG_Z,
            Self::Rear => Vec3::Z,
            Self::Top => Vec3::Y,
            Self::Bottom => Vec3::NEG_Y,
        }
    }
}

/// Où passe une pointe.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Path {
    /// D'un point du monde à un autre.
    World(DVec3, DVec3),
    /// Un trait de `length` mètres au milieu d'un côté, à `height` de sa hauteur (0 à 1).
    Side {
        /// Côté.
        side: Side,
        /// Hauteur, 0 en bas.
        height: f32,
        /// Longueur (m).
        length: f32,
    },
}

/// Un geste.
#[derive(Debug, Clone, PartialEq)]
pub enum Act {
    /// Vieillir comme la phrase ou les réglages le disent.
    Age(Story),
    /// Rayer : dureté de l'outil (MPa), force (N), trajet.
    Scratch(f64, f64, Path),
    /// Nettoyer.
    Clean(Method),
    /// Salir (g/m²).
    Dirty(Dirt, f32),
}

/// Un objet avant et après.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Change {
    /// Objet.
    pub id: EntityId,
    /// Son nom.
    pub name: String,
    /// Avant.
    pub before: Summary,
    /// Après.
    pub after: Summary,
    /// Lieu et abri pris pour le vieillir.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<(WearPlace, Shelter)>,
    /// Trace laissée par une pointe ; `None` si elle n'a rien laissé.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mark: Option<Mark>,
    /// Bouts de cette trace dans le monde (m), et côté d'où on la voit.
    #[serde(skip)]
    pub trace: Option<[Vec3; 3]>,
}

/// Lot prêt à exécuter.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    /// Lot annulable en une fois.
    pub command: Command,
    /// Ce qui change.
    pub changes: Vec<Change>,
}

/// Boîte d'un modèle que le monde ne connaît pas (`.glb` sans collision), lue par l'appelant.
pub type Measure<'a> = &'a dyn Fn(&World, Entity) -> Option<(Vec3, Vec3)>;

/// Usure actuelle d'un objet, ou celle d'un objet neuf.
fn current(world: &World, library: &Library, entity: Entity, measure: Measure<'_>) -> Option<Wear> {
    if let Some(wear) = world.get::<Wear>(entity) {
        return Some(wear.clone());
    }
    let size = object::bounds(world, entity).or_else(|| measure(world, entity))?;
    Some(object::fresh(world, library, entity, size))
}

/// Prépare un geste sur `targets` et tout ce qui leur est attaché.
///
/// # Errors
/// Aucun objet qui ait une taille ou une matière.
pub fn plan(
    world: &World,
    library: &Library,
    targets: &[Entity],
    act: &Act,
    measure: Measure<'_>,
) -> Result<Plan, String> {
    let settings = object::settings(world);
    let clock = object::first::<Environment>(world).and_then(|e| e.year);
    let latitude = clock.map_or(YearClock::default().latitude, |c| c.latitude);
    let climate = object::first::<se_ecs::Climate>(world)
        .cloned()
        .unwrap_or_default();
    let mut days = Days::new(climate, latitude);
    let mut changes = Vec::new();
    let mut commands = Vec::new();
    let mut seen = std::collections::HashSet::new();
    // Une pointe raye ce qu'on lui montre, pas tout ce qui y est accroché.
    let whole = !matches!(act, Act::Scratch(..));
    let all = targets.iter().flat_map(|e| {
        if whole {
            object::group(world, *e)
        } else {
            world
                .get::<EntityId>(*e)
                .map(|id| (*id, *e))
                .into_iter()
                .collect()
        }
    });
    for (id, entity) in all {
        if !seen.insert(entity) {
            continue;
        }
        let Some(old) = current(world, library, entity, measure) else {
            continue;
        };
        let t = world
            .get::<Transform3d>(entity)
            .copied()
            .unwrap_or_default();
        let mut wear = old.clone();
        let mut place = None;
        let mut mark = None;
        let mut trace = None;
        match act {
            Act::Age(story) => {
                let physics = world.get_resource::<Physics3d>();
                let mut site = object::site_of(world, physics, &settings, entity, &wear);
                site.speed = 1.0;
                let shelter = match story.shelter {
                    Some(s) => s,
                    None if story.place == Some(WearPlace::Indoor) => Shelter::Indoor,
                    None => site.shelter,
                };
                let at = story
                    .place
                    .unwrap_or_else(|| object::place_at(world, &settings, t.position()));
                site.shelter = shelter;
                site.air = object::air_of(world, at, shelter);
                place = Some((at, shelter));
                let now = clock.map_or(YearClock::default().day, |c| c.day);
                tell(&mut wear, story, &site, &mut days, now, id);
            }
            Act::Scratch(tool, force, path) => {
                let under = object::hardness(world, library, entity);
                mark = scratch::mark(wear.coat, under, *tool, *force);
                if let Some(mark) = mark {
                    let (from, to) = ends(&wear, &t, *path);
                    let out = wear.nearest_normal(((from + to) * 0.5).to_array());
                    let place = |p: Vec3| t.translation + t.quat() * (p * t.scale);
                    trace = Some([place(from), place(to), t.quat() * Vec3::from(out)]);
                    scratch::scratch(&mut wear, from, to, mark);
                }
            }
            Act::Clean(method) => clean::clean(&mut wear, t.quat(), *method),
            Act::Dirty(dirt, amount) => clean::dirty(&mut wear, t.quat(), *dirt, *amount),
        }
        if !settings.effects {
            wear.strength = 1.0;
        }
        changes.push(Change {
            id,
            name: world
                .get::<Name>(entity)
                .map_or_else(|| format!("entité {id}"), |n| n.0.clone()),
            before: state::summary(&old),
            after: state::summary(&wear),
            place,
            mark,
            trace,
        });
        if wear != old {
            commands.push(Command::SetComponent {
                id,
                name: "Wear".to_owned(),
                value: serde_json::to_value(&wear).map_err(|e| e.to_string())?,
            });
        }
    }
    if changes.is_empty() {
        return Err(
            "aucun de ces objets n'a de taille : il faut un modèle (`Model3d`), une collision \
             (`Collider3d`) ou un véhicule"
                .to_owned(),
        );
    }
    let label = match act {
        Act::Age(s) => format!("vieillir de {:.1} ans", s.years.unwrap_or(0.0)),
        Act::Scratch(..) => "rayer".to_owned(),
        Act::Clean(m) => format!("nettoyer ({})", m.name()),
        Act::Dirty(..) => "salir".to_owned(),
    };
    Ok(Plan {
        command: Command::Batch { label, commands },
        changes,
    })
}

/// Applique une histoire à une usure.
pub fn tell(
    wear: &mut Wear,
    story: &Story,
    site: &age::Site,
    days: &mut Days,
    now: f64,
    seed: EntityId,
) {
    let years = story.years.unwrap_or(0.0);
    // Les rayures sont arrivées en route : elles ont eu le temps de rouiller.
    age::live(wear, site, days, years * 0.5, now);
    for k in 0..story.scratches as u64 {
        scribble(wear, seed.0, k);
    }
    age::live(wear, site, days, years * 0.5, now);
    if story.rusty && wear.tarnish != Tarnish::None {
        // « Rouillée » se voit, même sur une peinture qui aurait tenu.
        if wear.coat > 0.0 {
            wear.chalk = wear.chalk.max(1.3);
        }
        let least = laws::dose_per_year(wear.tarnish, &site.air).max(laws::dose_per_year(
            wear.tarnish,
            &laws::Air::of(WearPlace::Countryside),
        )) * 10.0;
        wear.dose = wear.dose.max(least as f32);
    }
    if story.mud > 0.0 {
        clean::dirty(wear, site.rotation, Dirt::Mud, story.mud);
    }
    if story.dust > 0.0 {
        clean::dirty(wear, site.rotation, Dirt::Dust, story.dust);
    }
    state::refresh_strength(wear);
}

/// Une rayure tirée au sort, la même à chaque fois pour le même objet.
fn scribble(wear: &mut Wear, seed: u64, k: u64) {
    let draw = |n: u64| se_seasons::roll(seed ^ 0x5ca7, k, n);
    let side = [Side::Left, Side::Right, Side::Rear, Side::Front][(draw(0) * 3.99) as usize];
    let path = Path::Side {
        side,
        height: 0.25 + 0.4 * draw(1),
        length: 0.3 + 0.9 * draw(2),
    };
    let force = f64::from(12.0 + 40.0 * draw(3));
    if let Some(mark) = scratch::mark(wear.coat, None, Tool::Stone.hardness(), force) {
        let (mut from, to) = ends(wear, &Transform3d::default(), path);
        from.y += (draw(4) - 0.5) * 0.12 * wear.size[1];
        scratch::scratch(wear, from, to, mark);
    }
}

/// Bouts d'un trajet dans le repère de l'objet.
fn ends(wear: &Wear, t: &Transform3d, path: Path) -> (Vec3, Vec3) {
    let scale = t.scale.abs().max(Vec3::splat(1e-4));
    match path {
        Path::World(a, b) => {
            let inside = |p: DVec3| t.quat().inverse() * (p - t.position()).as_vec3() / t.scale;
            (inside(a), inside(b))
        }
        Path::Side {
            side,
            height,
            length,
        } => {
            let (center, size) = (Vec3::from(wear.center), Vec3::from(wear.size));
            let n = side.normal();
            // Le trait suit la longueur du côté ; dessus et dessous, celle de l'objet.
            let along = if n.x == 0.0 && !(n.y != 0.0 && size.z > size.x) {
                Vec3::X
            } else {
                Vec3::Z
            };
            let long = (size * along).length();
            let half = (length / (scale * along).length() * 0.5).min(0.45 * long);
            let mut middle = center + n * size * 0.5;
            if n.y == 0.0 {
                middle.y = center.y + (height.clamp(0.02, 0.98) - 0.5) * size.y;
            }
            (middle - along * half, middle + along * half)
        }
    }
}

/// Usure d'un véhicule neuf en `at` après cette histoire.
pub(crate) fn vehicle_wear(
    world: &World,
    params: &se_vehicle::VehicleParams,
    at: DVec3,
    story: &Story,
) -> Wear {
    let (lo, hi) = se_vehicle::damage::step::body_box(params);
    let mut wear = Wear {
        tarnish: Tarnish::Rust,
        coat: laws::CAR_PAINT,
        wall: object::BODY_SHEET,
        center: ((lo + hi) * 0.5).to_array(),
        size: (hi - lo).max(Vec3::splat(1e-3)).to_array(),
        ..Wear::default()
    };
    let settings = object::settings(world);
    let clock = object::first::<Environment>(world).and_then(|e| e.year);
    let place = story
        .place
        .unwrap_or_else(|| object::place_at(world, &settings, at));
    let shelter = story.shelter.unwrap_or(match place {
        WearPlace::Indoor => Shelter::Indoor,
        _ => Shelter::Open,
    });
    let mut site = age::Site::open(object::air_of(world, place, shelter));
    site.shelter = shelter;
    let climate = object::first::<se_ecs::Climate>(world)
        .cloned()
        .unwrap_or_default();
    let (day, latitude) = clock.map_or_else(
        || (YearClock::default().day, YearClock::default().latitude),
        |c| (c.day, c.latitude),
    );
    let mut days = Days::new(climate, latitude);
    // Deux voitures posées à deux endroits n'ont pas les mêmes rayures.
    let seed = EntityId(at.x.to_bits() ^ at.z.to_bits().rotate_left(17));
    tell(&mut wear, story, &site, &mut days, day, seed);
    if !settings.effects {
        wear.strength = 1.0;
    }
    wear
}

/// Une année d'une plaque nue dans chaque lieu, pour comparer à la norme.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Trial {
    /// Lieu.
    pub place: &'static str,
    /// Catégorie ISO 9223.
    pub category: &'static str,
    /// Perte (µm) après 1, 5, 10, 20 et 50 ans.
    pub loss_um: [f64; 5],
    /// Années avant que la peinture d'une voiture lâche.
    pub paint_years: f64,
}

/// Années du tableau de [`trial`].
pub const TRIAL_YEARS: [f64; 5] = [1.0, 5.0, 10.0, 20.0, 50.0];

/// Tableau de corrosion d'un métal nu dans chaque lieu.
#[must_use]
pub fn trial(metal: Tarnish) -> Vec<Trial> {
    [
        (WearPlace::Indoor, "C1"),
        (WearPlace::Countryside, "C2"),
        (WearPlace::City, "C3"),
        (WearPlace::Coast, "C4"),
        (WearPlace::Industry, "C5"),
    ]
    .into_iter()
    .map(|(place, category)| {
        let air = laws::Air::of(place);
        let r = laws::first_year(metal, &air);
        Trial {
            place: place.name(),
            category,
            loss_um: TRIAL_YEARS.map(|t| r * t.powf(laws::exponent(metal))),
            paint_years: air.paint_years * f64::from(laws::FIRST_PEEL),
        }
    })
    .collect()
}

/// Écart relatif entre une usure vécue jour après jour pendant `years` et la même rattrapée d'un
/// coup : 0 si le calcul est juste.
#[must_use]
pub fn catch_up_gap(place: WearPlace, years: f64) -> f64 {
    let site = age::Site::open(laws::Air::of(place));
    let car = Wear {
        tarnish: Tarnish::Rust,
        coat: laws::CAR_PAINT,
        wall: object::BODY_SHEET,
        day: 7300.0,
        ..Wear::default()
    };
    let (mut live, mut late) = (car.clone(), car);
    let end = 7300.0 + years * YEAR;
    let mut days = Days::default();
    let mut at = 7300.0;
    while at < end {
        at = (at + 0.6).min(end);
        age::advance(&mut live, &site, &mut days, at);
    }
    age::advance(&mut late, &site, &mut days, end);
    let (a, b) = (state::summary(&live), state::summary(&late));
    [
        (a.tarnished, b.tarnished),
        (a.loss, b.loss),
        (a.dust, b.dust),
        (a.strength, b.strength),
    ]
    .into_iter()
    .map(|(a, b)| f64::from((a - b).abs() / a.abs().max(b.abs()).max(1e-6)))
    .fold(0.0, f64::max)
}
