//! Une petite ville complète en un appel : maisons, commerces, école, places et refuge, puis
//! des familles qui y habitent, y travaillent et se connaissent. Même graine, même ville.

use glam::Vec3;
use se_brain::talk::ecs::TalkNpc;
use se_brain::talk::world::Persona;
use se_command::EntityId;
use se_ecs::{Model3d, Name, Transform3d};
use se_physics::{Collider3d, ColliderShape3d};
use se_senses::Senses;

use super::{Kin, LifeMemory, LifeNeeds, LifePlace, PlaceKind, RESIDENT_BRAIN, Resident};
use crate::Rng;
use crate::life::{Relation, Relationships};

/// Cube unité.
pub const WALL_MODEL: &str = "models/building/cube.glb";
/// Modèle des habitants.
pub const PERSON_MODEL: &str = "models/kit/pnj.glb";
/// Modèle de dialogue des habitants.
pub(super) const TALK_MODEL: &str = "talk/base.setalk";
/// Largeur d'une parcelle (m).
const LOT: f32 = 14.0;
/// Élèves par école, au plus.
const PUPILS: usize = 45;
/// Demi-dimensions d'un bâtiment (m).
const HALF: [f32; 2] = [4.0, 3.5];
const WALL_HEIGHT: f32 = 2.8;

/// Commerces et ateliers : nom, métier, postes, ouverture.
const TRADES: [(&str, &str, u32, [f32; 2]); 16] = [
    ("la bijouterie", "bijoutier", 3, [9.0, 18.0]),
    ("la boulangerie", "boulanger", 5, [6.0, 14.0]),
    ("l'école", "professeur", 8, [8.0, 16.0]),
    ("l'épicerie", "épicier", 4, [8.0, 19.0]),
    ("la forge", "forgeron", 6, [8.0, 17.0]),
    ("l'atelier", "artisan", 12, [8.0, 17.0]),
    ("la bibliothèque", "bibliothécaire", 4, [9.0, 18.0]),
    ("la ferme", "fermier", 12, [7.0, 16.0]),
    ("le garage", "mécanicien", 8, [8.0, 18.0]),
    ("la pharmacie", "pharmacien", 4, [9.0, 19.0]),
    ("le port", "docker", 16, [6.0, 15.0]),
    ("la mairie", "employé", 8, [9.0, 17.0]),
    ("la clinique", "infirmier", 10, [7.0, 20.0]),
    ("la fabrique", "ouvrier", 24, [7.0, 16.0]),
    ("le restaurant", "cuisinier", 8, [10.0, 22.0]),
    ("la librairie", "libraire", 3, [9.0, 18.0]),
];
/// Suffixes des commerces suivants du même genre.
const QUARTERS: [&str; 8] = [
    "du nord",
    "du sud",
    "du port",
    "de la gare",
    "du parc",
    "du pont",
    "des remparts",
    "de la colline",
];
/// Lieux de loisir : nom, couvert.
const HANGOUTS: [(&str, bool); 6] = [
    ("la place", false),
    ("la taverne", true),
    ("le marché", false),
    ("le parc", false),
    ("le café", true),
    ("la fontaine", false),
];
const WOMEN: [&str; 24] = [
    "Alma", "Ana", "Anouk", "Camille", "Chloé", "Clara", "Élise", "Emma", "Fanny", "Inès",
    "Jeanne", "Julie", "Léa", "Lina", "Lucie", "Manon", "Marie", "Nadia", "Nina", "Olga", "Rose",
    "Sarah", "Yasmine", "Zoé",
];
const MEN: [&str; 24] = [
    "Adam", "Alain", "Basile", "Bruno", "Claude", "Diego", "Émile", "Farid", "Gabin", "Hugo",
    "Ivan", "Jules", "Karim", "Léon", "Louis", "Malo", "Marc", "Noé", "Omar", "Paul", "Rémi",
    "Simon", "Théo", "Yanis",
];
const SURNAMES: [&str; 40] = [
    "Moreau",
    "Lefèvre",
    "Garnier",
    "Roussel",
    "Marchand",
    "Perrin",
    "Fontaine",
    "Chevalier",
    "Blanchet",
    "Lambert",
    "Gauthier",
    "Mercier",
    "Dupuis",
    "Colin",
    "Renaud",
    "Vidal",
    "Leroux",
    "Benali",
    "Costa",
    "Diallo",
    "Nguyen",
    "Kowalski",
    "Rossi",
    "Silva",
    "Haddad",
    "Bertin",
    "Carpentier",
    "Delmas",
    "Faure",
    "Girard",
    "Hubert",
    "Jacquet",
    "Klein",
    "Lacroix",
    "Masson",
    "Noël",
    "Olivier",
    "Picard",
    "Rivière",
    "Tessier",
];
const TRAITS: [&str; 6] = ["bourru", "jovial", "timide", "bavard", "fatigué", "fier"];

/// Réglages d'une ville.
#[derive(Debug, Clone, PartialEq)]
pub struct TownOptions {
    /// Habitants.
    pub residents: u32,
    /// Centre (au sol).
    pub center: Vec3,
    /// Graine.
    pub seed: u64,
    /// Murs et modèles 3D ; sinon, seulement les lieux.
    pub buildings: bool,
    /// Dalle de sol sous la ville (avec les murs seulement).
    pub ground: bool,
    /// Nom de la ville.
    pub name: String,
}

/// Élément à créer, avec son futur numéro.
pub enum Part {
    /// Mur.
    Wall(Name, Transform3d, Model3d, Collider3d),
    /// Lieu.
    Place(Name, Transform3d, LifePlace),
    /// Habitant.
    Person(Box<PersonPart>),
}

/// Composants d'un habitant.
pub struct PersonPart {
    /// Nom.
    pub name: Name,
    /// Position.
    pub at: Transform3d,
    /// Silhouette.
    pub model: Option<Model3d>,
    /// Vie.
    pub life: Resident,
    /// Relations de départ.
    pub relations: Relationships,
    /// Mémoire vide.
    pub memory: LifeMemory,
    /// Vue et ouïe.
    pub senses: Senses,
    /// Dialogue.
    pub talk: TalkNpc,
    /// Cerveau.
    pub brain: &'static str,
}

/// Ville prête à créer. Les références entre habitants et lieux sont des rangs :
/// [`TownPlan::link`] les remplace par les vrais numéros.
pub struct TownPlan {
    /// Lieux puis habitants, puis murs.
    pub parts: Vec<Part>,
    /// Lieux au début de `parts`.
    pub places: usize,
    /// Habitants ensuite.
    pub people: usize,
    /// Côté du carré construit (m).
    pub side: f32,
}

impl TownPlan {
    /// Remplace les rangs par les numéros attribués à la création (`ids[rang]`).
    pub fn link(&mut self, ids: &[EntityId]) {
        let real = |r: &mut EntityId| {
            if let Some(id) = ids.get(r.0 as usize) {
                *r = *id;
            }
        };
        for p in &mut self.parts {
            let Part::Person(p) = p else { continue };
            for r in p.life.home.iter_mut().chain(p.life.work.iter_mut()) {
                real(r);
            }
            for k in &mut p.life.family {
                real(&mut k.who);
            }
            for f in &mut p.life.friends {
                real(f);
            }
            p.relations.with = std::mem::take(&mut p.relations.with)
                .into_iter()
                .map(|(k, v)| (ids.get(k as usize).map_or(k, |id| id.0), v))
                .collect();
        }
    }
}

fn choose<'a, T: ?Sized>(rng: &mut Rng, list: &[&'a T]) -> &'a T {
    list[(rng.unit() * list.len() as f64) as usize % list.len()]
}

fn below(rng: &mut Rng, n: usize) -> usize {
    (rng.unit() * n.max(1) as f64) as usize % n.max(1)
}

/// Murs d'un bâtiment, une porte d'1,6 m vers le sud.
fn walls(name: &str, c: Vec3, tint: [f32; 4], out: &mut Vec<Part>) {
    let [hx, hz] = HALF;
    let t = 0.2;
    let door = 0.8;
    let front = (hx - door) / 2.0;
    for (offset, size) in [
        (
            Vec3::new(0.0, 0.0, -hz),
            Vec3::new(2.0 * hx, WALL_HEIGHT, t),
        ),
        (
            Vec3::new(-hx, 0.0, 0.0),
            Vec3::new(t, WALL_HEIGHT, 2.0 * hz),
        ),
        (Vec3::new(hx, 0.0, 0.0), Vec3::new(t, WALL_HEIGHT, 2.0 * hz)),
        (
            Vec3::new(-door - front, 0.0, hz),
            Vec3::new(2.0 * front, WALL_HEIGHT, t),
        ),
        (
            Vec3::new(door + front, 0.0, hz),
            Vec3::new(2.0 * front, WALL_HEIGHT, t),
        ),
    ] {
        out.push(Part::Wall(
            Name(format!("mur de {name}")),
            Transform3d {
                translation: c + offset + Vec3::Y * (WALL_HEIGHT / 2.0),
                scale: size,
                ..Transform3d::default()
            },
            Model3d {
                tint,
                ..Model3d::new(WALL_MODEL)
            },
            Collider3d::new(ColliderShape3d::Box {
                half_extents: Vec3::splat(0.5),
            }),
        ));
    }
}

/// Dessine la ville. Les références sont des rangs dans `parts`.
#[must_use]
pub fn plan_town(o: &TownOptions) -> TownPlan {
    let mut rng = Rng::new(o.seed ^ 0x5EED_1163);
    let wanted = o.residents.max(1) as usize;
    // Ménages de 2 à 5 personnes.
    let mut households: Vec<usize> = Vec::new();
    let mut left = wanted;
    while left > 0 {
        let n = (2 + below(&mut rng, 4)).min(left);
        households.push(n);
        left -= n;
    }
    // Un logement sur six reste libre.
    let mut homes = households.len() + households.len() / 6 + 1;
    // Commerces : assez de postes pour les adultes.
    let mut trades: Vec<(String, &str, u32, [f32; 2])> = Vec::new();
    let mut posts = 0;
    let adults = wanted * 6 / 10 + 1;
    while posts < adults || trades.len() < 3 {
        let i = trades.len();
        let (name, job, n, open) = TRADES[i % TRADES.len()];
        let round = i / TRADES.len();
        let name = if round == 0 {
            name.to_owned()
        } else {
            let q = QUARTERS[(round - 1) % QUARTERS.len()];
            let more = (round - 1) / QUARTERS.len();
            if more == 0 {
                format!("{name} {q}")
            } else {
                format!("{name} {q} {}", more + 1)
            }
        };
        posts += n as usize;
        trades.push((name, job, n, open));
    }
    // Assez d'écoles pour que chaque enfant y tienne : quelques logements libres en deviennent.
    let children: usize = households.iter().map(|n| n.saturating_sub(2)).sum();
    let mut schools = trades.iter().filter(|t| t.1 == "professeur").count();
    while schools * PUPILS < children && homes > households.len() + 1 {
        let (_, job, staff, open) = TRADES[2];
        schools += 1;
        homes -= 1;
        trades.insert(0, (format!("l'école n° {schools}"), job, staff, open));
    }
    let class = children.div_ceil(schools.max(1));
    let hangouts = (3 + wanted / 200).min(HANGOUTS.len());
    let total = homes + trades.len() + hangouts + 1;
    let cols = (total as f32).sqrt().ceil() as usize;
    let side = cols as f32 * LOT;
    let corner = o.center - Vec3::new(side / 2.0 - LOT / 2.0, 0.0, side / 2.0 - LOT / 2.0);
    // Lieux de travail et de loisir répartis parmi les maisons.
    let mut lots: Vec<usize> = (0..total).collect();
    for i in (1..lots.len()).rev() {
        lots.swap(i, below(&mut rng, i + 1));
    }
    let at =
        |lot: usize| corner + Vec3::new((lot % cols) as f32 * LOT, 0.0, (lot / cols) as f32 * LOT);
    let ground = |p: Vec3| Transform3d {
        translation: p,
        ..Transform3d::default()
    };

    let mut surnames: Vec<String> = Vec::new();
    for i in 0..households.len() {
        let base = SURNAMES[i % SURNAMES.len()];
        surnames.push(match i / SURNAMES.len() {
            0 => base.to_owned(),
            // Deux familles du même nom : on les distingue par un second.
            n => format!("{base}-{}", SURNAMES[(i + n * 7) % SURNAMES.len()]),
        });
    }

    let mut parts = Vec::new();
    let mut built = Vec::new();
    let mut spots: Vec<Vec3> = Vec::new();
    let mut used = lots.into_iter();
    let mut add = |place: LifePlace, tint: [f32; 4], rooms: bool, parts: &mut Vec<Part>| {
        let p = at(used.next().unwrap_or(0));
        if rooms && o.buildings {
            walls(&place.name, p, tint, &mut built);
        }
        spots.push(p);
        parts.push(Part::Place(Name(place.name.clone()), ground(p), place));
    };
    for h in 0..homes {
        let name = surnames.get(h).map_or_else(
            || format!("la maison libre n° {}", h - households.len() + 1),
            |s| format!("chez les {s}"),
        );
        let warm = 0.55 + 0.3 * rng.unit() as f32;
        add(
            LifePlace {
                kind: PlaceKind::Home,
                name,
                capacity: 6,
                open: [0.0, 24.0],
                ..LifePlace::default()
            },
            [0.85, warm, 0.5, 1.0],
            true,
            &mut parts,
        );
    }
    let first_trade = homes;
    for (name, job, n, open) in &trades {
        add(
            LifePlace {
                kind: PlaceKind::Work,
                name: name.clone(),
                capacity: *n,
                job: (*job).to_owned(),
                open: *open,
                ..LifePlace::default()
            },
            [0.45, 0.55, 0.75, 1.0],
            true,
            &mut parts,
        );
    }
    for (name, covered) in HANGOUTS.iter().take(hangouts) {
        add(
            LifePlace {
                kind: PlaceKind::Leisure,
                name: (*name).to_owned(),
                capacity: 200,
                open: [0.0, 24.0],
                covered: *covered,
                ..LifePlace::default()
            },
            [0.6, 0.4, 0.3, 1.0],
            *covered,
            &mut parts,
        );
    }
    add(
        LifePlace {
            kind: PlaceKind::Shelter,
            name: "le gymnase".into(),
            capacity: 200,
            open: [0.0, 24.0],
            ..LifePlace::default()
        },
        [0.5, 0.6, 0.5, 1.0],
        true,
        &mut parts,
    );
    let places = parts.len();

    // Familles : deux adultes, qui travaillent au plus près de chez eux, puis des enfants.
    let mut free: Vec<u32> = trades.iter().map(|t| t.2).collect();
    // Les élèves se répartissent : la plus proche des écoles où il reste de la place.
    let mut pupils: Vec<usize> = vec![0; trades.len()];
    let nearest = |home: Vec3, ok: &dyn Fn(usize) -> bool| {
        (0..trades.len()).filter(|t| ok(*t)).min_by(|a, b| {
            let d = |t: usize| spots[first_trade + t].distance_squared(home);
            d(*a).total_cmp(&d(*b))
        })
    };
    let mut jobs: Vec<Option<usize>> = Vec::new();
    let mut house_of: Vec<usize> = Vec::new();
    let mut people: Vec<PersonPart> = Vec::new();
    for (h, n) in households.iter().enumerate() {
        let first = people.len();
        for m in 0..*n {
            let woman = (m + h).is_multiple_of(2);
            let given = choose(&mut rng, if woman { &WOMEN } else { &MEN });
            let mut name = format!("{given} {}", surnames[h]);
            if people[first..].iter().any(|p| p.name.0 == name) {
                let list: &[&str] = if woman { &WOMEN } else { &MEN };
                name = format!("{} {}", list[(m * 5 + h) % list.len()], surnames[h]);
            }
            let adult = m < 2;
            // Un foyer sur huit est à la retraite.
            let hire = if adult && h % 8 != 7 {
                nearest(spots[h], &|t| free[t] > 0)
            } else {
                None
            };
            if let Some(t) = hire {
                free[t] -= 1;
            }
            let (job, work) = match hire {
                Some(t) => (
                    trades[t].1.to_owned(),
                    Some(EntityId((first_trade + t) as u64)),
                ),
                None if !adult => {
                    let school = nearest(spots[h], &|t| {
                        trades[t].1 == "professeur" && pupils[t] < class
                    });
                    if let Some(t) = school {
                        pupils[t] += 1;
                    }
                    (
                        "élève".to_owned(),
                        school.map(|t| EntityId((first_trade + t) as u64)),
                    )
                }
                None => ("retraité".to_owned(), None),
            };
            let family = (0..*n)
                .filter(|o| *o != m)
                .map(|o| Kin {
                    who: EntityId((places + first + o) as u64),
                    tie: match (adult, o < 2) {
                        (true, true) => "conjoint",
                        (true, false) => "enfant",
                        (false, true) => "parent",
                        (false, false) => "fratrie",
                    }
                    .to_owned(),
                })
                .collect();
            let angle = m as f32 * 1.3;
            let start = spots[h] + Vec3::new(angle.cos() * 1.5, 0.0, angle.sin() * 1.5);
            let shade = 0.35 + 0.5 * rng.unit() as f32;
            people.push(PersonPart {
                name: Name(name.clone()),
                at: ground(start),
                model: o.buildings.then(|| Model3d {
                    tint: [shade, 0.45, 1.0 - shade * 0.6, 1.0],
                    ..Model3d::new(PERSON_MODEL)
                }),
                life: Resident {
                    home: Some(EntityId(h as u64)),
                    work,
                    job: job.clone(),
                    family,
                    needs: LifeNeeds {
                        hunger: 60.0 + 35.0 * rng.unit() as f32,
                        energy: 60.0 + 35.0 * rng.unit() as f32,
                        social: 40.0 + 50.0 * rng.unit() as f32,
                        fun: 40.0 + 50.0 * rng.unit() as f32,
                    },
                    ..Resident::default()
                },
                relations: Relationships::default(),
                memory: LifeMemory::default(),
                senses: {
                    let mut s = Senses {
                        rate_hz: 1.0,
                        ..Senses::default()
                    };
                    s.sight.range = 20.0;
                    s
                },
                talk: TalkNpc {
                    model: TALK_MODEL.into(),
                    persona: Persona {
                        name,
                        role: job,
                        home: o.name.clone(),
                        traits: vec![choose(&mut rng, &TRAITS).to_owned()],
                        max_tokens: 60,
                        ..Persona::default()
                    },
                    written: vec!["Bonjour.".into(), "Belle journée, non ?".into()],
                },
                brain: RESIDENT_BRAIN,
            });
            house_of.push(h);
            jobs.push(hire);
        }
    }
    // Amis : des voisins et des collègues, dans les deux sens.
    let count = people.len();
    let mut by_job: Vec<Vec<usize>> = vec![Vec::new(); trades.len()];
    for (i, j) in jobs.iter().enumerate() {
        if let Some(j) = j {
            by_job[*j].push(i);
        }
    }
    for i in 0..count {
        for k in 0..2 {
            let other = match jobs[i].map(|j| &by_job[j]) {
                Some(mates) if k == 0 && mates.len() > 1 => mates[below(&mut rng, mates.len())],
                _ => {
                    let reach = 24.min(count);
                    (i + count - reach / 2 + below(&mut rng, reach)) % count
                }
            };
            if house_of[other] == house_of[i] {
                continue;
            }
            for (a, b) in [(i, other), (other, i)] {
                let id = EntityId((places + b) as u64);
                if !people[a].life.friends.contains(&id) {
                    people[a].life.friends.push(id);
                    people[a].relations.with.insert(
                        id.0,
                        Relation {
                            friendship: 40.0,
                            ..Relation::default()
                        },
                    );
                }
            }
        }
        let kin: Vec<u64> = people[i].life.family.iter().map(|k| k.who.0).collect();
        for k in kin {
            people[i].relations.with.insert(
                k,
                Relation {
                    friendship: 70.0,
                    ..Relation::default()
                },
            );
        }
    }
    parts.extend(people.into_iter().map(|p| Part::Person(Box::new(p))));
    if o.buildings && o.ground {
        built.push(Part::Wall(
            Name(format!("sol de {}", o.name)),
            Transform3d {
                translation: o.center - Vec3::Y * 0.1,
                scale: Vec3::new(side + LOT, 0.2, side + LOT),
                ..Transform3d::default()
            },
            Model3d {
                tint: [0.42, 0.5, 0.38, 1.0],
                ..Model3d::new(WALL_MODEL)
            },
            Collider3d::new(ColliderShape3d::Box {
                half_extents: Vec3::splat(0.5),
            }),
        ));
    }
    parts.extend(built);
    TownPlan {
        parts,
        places,
        people: count,
        side,
    }
}
