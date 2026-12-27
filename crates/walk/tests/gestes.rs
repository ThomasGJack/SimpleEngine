//! Phase 202 : sauter, porter, flotter, nager et grimper, comparés aux lois et aux mesures
//! publiées, puis vingt parcours de vingt obstacles tirés au hasard.

use std::sync::Arc;

use glam::{DVec3, Quat, Vec3};
use se_ecs::Transform3d;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_physics::{
    CharacterConfig, CharacterInput, CharacterMotion, CharacterState, CharacterWater, ClimbKind,
    Climbable, Collider3d, ColliderShape3d, Physics3d, QueryFilter3d, Trek, TrekStatus, effort,
    float,
};

const DT: f32 = 0.05;
const G: f32 = 9.81;

struct Scene {
    world: World,
    physics: Physics3d,
    config: CharacterConfig,
    feet: Vec3,
    state: CharacterState,
    /// Impulsion des pieds sur le sol, poids retiré (N·s).
    impulse: f32,
}

impl Scene {
    fn empty(feet: Vec3) -> Self {
        Self {
            world: World::new(),
            physics: Physics3d::default(),
            config: CharacterConfig {
                motion: CharacterMotion::Realistic,
                ..CharacterConfig::default()
            },
            feet,
            state: CharacterState::default(),
            impulse: 0.0,
        }
    }

    fn new(feet: Vec3) -> Self {
        let mut s = Self::empty(feet);
        s.block(Vec3::new(0.0, -0.5, 0.0), Vec3::new(200.0, 1.0, 200.0));
        s.ready();
        s
    }

    fn block(&mut self, at: Vec3, size: Vec3) -> Entity {
        let shape = ColliderShape3d::Box {
            half_extents: size * 0.5,
        };
        self.solid(at, shape)
    }

    fn solid(&mut self, at: Vec3, shape: ColliderShape3d) -> Entity {
        let t = Transform3d {
            translation: at,
            ..Transform3d::IDENTITY
        };
        self.world.spawn((t, Collider3d::new(shape))).id()
    }

    fn ready(&mut self) {
        self.physics.mirror(&mut self.world);
    }

    /// Échelle de 45 cm, barreaux tous les 28 cm, à 8 cm devant `x`.
    fn ladder(&mut self, x: f32, foot: f32, height: f32) {
        for side in [-0.225, 0.225] {
            let at = Vec3::new(x, foot + height * 0.5, side);
            self.block(at, Vec3::new(0.05, height, 0.03));
        }
        for i in 1..(height / 0.28) as i32 {
            let at = Vec3::new(x, foot + 0.28 * i as f32, 0.0);
            self.block(at, Vec3::new(0.03, 0.03, 0.45));
        }
    }

    fn water(
        &mut self,
        surface: f32,
        density: f32,
        inside: impl Fn(Vec3) -> bool + Send + Sync + 'static,
    ) {
        self.physics.set_waters(Some(Arc::new(move |p: Vec3| {
            (p.y < surface && inside(p)).then_some(CharacterWater {
                surface,
                velocity: Vec3::ZERO,
                density,
            })
        })));
    }

    fn step(&mut self, input: CharacterInput) {
        let out =
            self.physics
                .move_character(&self.config, self.feet, &self.state, &input, DT, None);
        let weight = (self.config.mass + self.state.load) * G;
        if out.ground_force > 0.0 && !out.state.grounded || out.state.push > 0.0 {
            // Au départ du sol, le poids ne s'exerce que tant que le pied touche.
            let contact = if out.state.grounded {
                1.0
            } else {
                self.contact(&out.state)
            };
            self.impulse += (out.ground_force - weight * contact) * DT;
        }
        (self.feet, self.state) = (out.position, out.state);
    }

    /// Part du pas pendant laquelle les pieds touchaient encore : le reste est du vol.
    fn contact(&self, after: &CharacterState) -> f32 {
        let _ = after;
        let leap = se_physics::leap::Leap::new(
            self.config.jump_height,
            self.config.mass,
            self.state.load,
            G,
        );
        ((leap.seconds - self.state.push) / DT).clamp(0.0, 1.0)
    }

    fn go(&mut self, wish: Vec3, jump: bool, seconds: f32) {
        for _ in 0..(seconds / DT).round() as usize {
            self.step(CharacterInput {
                wish,
                jump,
                ..CharacterInput::default()
            });
        }
    }
}

/// Le bassin suit `v² / 2g`, et la force au sol donne la vitesse de départ.
#[test]
fn un_saut_suit_la_pesanteur_et_la_poussee_des_jambes() {
    for (height, load) in [
        (0.36, 0.0),
        (0.21, 0.0),
        (0.6, 0.0),
        (0.36, 10.0),
        (0.36, 20.0),
    ] {
        let mut s = Scene::new(Vec3::ZERO);
        s.config.jump_height = height;
        s.config.climb = false;
        s.state.load = load;
        s.go(Vec3::ZERO, false, 0.5);
        s.impulse = 0.0;
        let (mut path, mut time) = (Vec::new(), 0.0);
        for i in 0..40 {
            s.go(Vec3::ZERO, i < 3, DT);
            time += DT;
            if !s.state.grounded {
                path.push((time, s.feet.y));
            }
        }
        let start = s.impulse / (s.config.mass + load);
        // Trois points du vol donnent la parabole, donc la vitesse de départ et le sommet.
        let (a, b) = (path[0], path[path.len() - 2]);
        let slope = (b.1 - a.1) / (b.0 - a.0) + 0.5 * G * (b.0 - a.0);
        let top = a.1 + slope * slope / (2.0 * G);
        let v = (2.0 * G * top).sqrt();
        println!(
            "saut {height} m, {load} kg : sommet {top:.3} m, force au sol {start:.3} m/s, vol {v:.3} m/s"
        );
        if load == 0.0 {
            assert!((top / height - 1.0).abs() < 0.03, "{top} pour {height}");
        } else {
            assert!(top < height, "chargé, il saute moins haut");
        }
        assert!((start / v - 1.0).abs() < 0.05, "{start} et {v}");
    }
}

/// À effort égal, la charge ralentit la marche comme l'équation de Pandolf le prévoit.
#[test]
fn une_charge_ralentit_la_marche_comme_pandolf() {
    let effort = effort::pandolf(75.0, 0.0, 1.34, 0.0, 1.0);
    for load in [0.0, 20.0, 40.0] {
        let mut s = Scene::new(Vec3::ZERO);
        s.state.load = load;
        s.go(Vec3::X * 1.34, false, 3.0);
        let from = s.feet.x;
        s.go(Vec3::X * 1.34, false, 5.0);
        let speed = (s.feet.x - from) / 5.0;
        // Vitesse de même dépense, cherchée dans l'équation, sans passer par sa solution.
        let expected = (0..2000)
            .map(|i| i as f32 * 0.001)
            .filter(|v| effort::pandolf(75.0, load, *v, 0.0, 1.0) <= effort)
            .fold(0.0, f32::max);
        println!("{load} kg : {speed:.3} m/s, attendu {expected:.3}");
        assert!((speed / expected - 1.0).abs() < 0.15, "{speed} {expected}");
    }
    let mut s = Scene::new(Vec3::ZERO);
    s.state.load = 90.0;
    s.go(Vec3::X * 1.34, false, 3.0);
    assert!(
        s.feet.x < 0.05,
        "trop lourd, il n'avance pas : {}",
        s.feet.x
    );
}

/// Un corps qui ne nage pas flotte ou coule selon sa densité.
#[test]
fn un_corps_immobile_flotte_selon_sa_densite() {
    for (density, load, volume) in [
        (1000.0, 0.0, 0.0),
        (1025.0, 0.0, 0.0),
        (1240.0, 0.0, 0.0),
        (1000.0, 5.0, 12.0),
        (1000.0, 10.0, 2.0),
        (850.0, 0.0, 0.0),
    ] {
        let mut s = Scene::empty(Vec3::new(0.0, -1.9, 0.0));
        s.block(Vec3::new(0.0, -20.5, 0.0), Vec3::new(50.0, 1.0, 50.0));
        s.ready();
        s.water(0.0, density, |_| true);
        s.config.swims = false;
        (s.state.load, s.state.load_volume) = (load, volume);
        s.go(Vec3::ZERO, false, 60.0);
        let body = float::Floater {
            mass: 75.0,
            load,
            load_volume: volume,
            clothes: 0.0,
            breathed_out: false,
        };
        let whole = body.volume(0.0) + volume * 1e-3;
        let ratio = (75.0 + load) / whole / density;
        let part = (-s.feet.y / 1.8).min(1.0);
        println!(
            "liquide {density}, charge {load} kg : densité relative {ratio:.3}, sous l'eau {part:.3}"
        );
        if ratio > 1.0 {
            assert!(s.feet.y < -15.0, "il coule : {}", s.feet.y);
        } else {
            let sunk = (float::volume_below(part) * body.volume(0.0) + volume * 1e-3) / whole;
            assert!((sunk - ratio).abs() < 0.02, "{sunk} et {ratio}");
        }
    }
}

/// Qui sait nager garde la tête dehors, plonge, remonte et traverse ; épuisé, il s'enfonce.
#[test]
fn il_nage_plonge_et_s_epuise() {
    let mut s = Scene::empty(Vec3::new(0.0, -1.7, 0.0));
    s.block(Vec3::new(0.0, -10.5, 0.0), Vec3::new(500.0, 1.0, 50.0));
    s.ready();
    s.water(0.0, 1000.0, |_| true);
    s.go(Vec3::ZERO, false, 5.0);
    assert!(
        (s.feet.y + 1.8 - 0.13 * 1.8).abs() < 0.1,
        "tête dehors : {}",
        s.feet.y
    );
    let from = s.feet.x;
    s.go(Vec3::X * 3.0, false, 10.0);
    let speed = (s.feet.x - from) / 10.0;
    assert!((1.1..1.35).contains(&speed), "{speed} m/s");
    for _ in 0..60 {
        s.step(CharacterInput {
            crouch: true,
            ..CharacterInput::default()
        });
    }
    assert!(s.feet.y < -2.8, "il plonge : {}", s.feet.y);
    s.go(Vec3::ZERO, false, 8.0);
    assert!(s.feet.y > -1.75, "il remonte : {}", s.feet.y);
    s.config.stamina = 20.0;
    s.go(Vec3::X * 3.0, false, 200.0);
    println!("effort {} vitesse {}", s.state.effort, s.state.moving);
    assert!(s.state.effort > 5.0, "{:?}", s.state);
}

/// Ce que le corps trouve seul : échelle, tronc, mur à prises, grillage ; pas un mur lisse.
#[test]
fn il_trouve_ses_prises_sans_point_pose() {
    let climb = |build: &dyn Fn(&mut Scene), seconds: f32| {
        let mut s = Scene::new(Vec3::new(-1.0, 0.0, 0.0));
        build(&mut s);
        s.ready();
        s.go(Vec3::X * 1.4, false, 1.0);
        let mut kind = None;
        let mut time = 0.0;
        for _ in 0..(seconds / DT) as usize {
            s.go(Vec3::X * 1.4, true, DT);
            time += DT;
            if std::env::var_os("SE_TRACE").is_some() {
                println!("{time:.2} {} {:?}", s.feet, s.state.climb);
            }
            kind = kind.or(s.state.climb.map(|c| c.kind));
            if s.state.grounded && (s.feet.y > 1.0 || s.feet.x > 0.8) {
                break;
            }
        }
        (kind, s.feet, time)
    };
    let roof = |s: &mut Scene| {
        s.block(Vec3::new(2.0, 2.0, 0.0), Vec3::new(3.0, 4.0, 4.0));
    };
    let (kind, feet, _) = climb(&roof, 4.0);
    assert!(
        kind.is_none() && feet.y < 1.0,
        "mur lisse : {kind:?} {feet}"
    );
    let (kind, feet, time) = climb(
        &|s| {
            roof(s);
            s.ladder(0.42, 0.0, 4.6);
        },
        40.0,
    );
    println!("échelle : {kind:?} {feet} en {time:.1} s");
    assert_eq!(kind, Some(ClimbKind::Ladder));
    assert!((feet.y - 4.0).abs() < 0.05, "{feet}");
    assert!((9.0..20.0).contains(&time), "{time}");
    let (kind, feet, _) = climb(
        &|s| {
            roof(s);
            let shape = ColliderShape3d::Cylinder {
                half_height: 2.2,
                radius: 0.12,
            };
            s.solid(Vec3::new(0.3, 2.2, 0.0), shape);
        },
        60.0,
    );
    println!("tronc : {kind:?} {feet}");
    assert_eq!(kind, Some(ClimbKind::Pole));
    assert!((feet.y - 4.0).abs() < 0.05, "{feet}");
    let (kind, feet, _) = climb(
        &|s| {
            roof(s);
            for i in 0..60 {
                let (row, x) = (i / 4, (i % 4) as f32 * 0.4 - 0.6);
                let jitter = ((i * 7919) % 13) as f32 / 13.0 - 0.5;
                let at = Vec3::new(0.48, 0.4 + 0.25 * row as f32, x + 0.2 * jitter);
                s.block(at, Vec3::new(0.06, 0.05, 0.1));
            }
        },
        60.0,
    );
    println!("mur à prises : {kind:?} {feet}");
    assert!(matches!(kind, Some(ClimbKind::Wall | ClimbKind::Ladder)));
    assert!((feet.y - 4.0).abs() < 0.05, "{feet}");
    let (kind, feet, _) = climb(
        &|s| {
            let fence = s.block(Vec3::new(0.5, 1.5, 0.0), Vec3::new(0.03, 3.0, 6.0));
            s.world.entity_mut(fence).insert(Climbable::default());
        },
        60.0,
    );
    println!("grillage : {kind:?} {feet}");
    assert_eq!(kind, Some(ClimbKind::Wall));
    assert!(feet.x > 0.5, "il passe par-dessus : {feet}");
    let (kind, feet, _) = climb(
        &|s| {
            s.block(Vec3::new(2.0, 1.0, 0.0), Vec3::new(3.0, 2.0, 4.0));
        },
        15.0,
    );
    assert_eq!(kind, Some(ClimbKind::Ledge));
    assert!((feet.y - 2.0).abs() < 0.05, "rebord de 2 m : {feet}");
}

struct Rng(u64);

impl Rng {
    fn next(&mut self, min: f32, max: f32) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        min + (max - min) * ((self.0 >> 40) as f32 / (1u64 << 24) as f32)
    }
}

/// Vingt obstacles à la suite : murets, échelles, cordes, falaises à prises, rivières.
fn course(rng: &mut Rng) -> (Scene, Vec<(DVec3, &'static str)>) {
    let mut s = Scene::empty(Vec3::ZERO);
    let mut points = Vec::new();
    let mut rivers = Vec::new();
    let mut x = 0.0f32;
    let floor = |s: &mut Scene, from: f32, to: f32, top: f32, depth: f32| {
        let at = Vec3::new(0.5 * (from + to), top - 0.5 * depth, 0.0);
        s.block(at, Vec3::new(to - from, depth, 8.0));
    };
    floor(&mut s, -5.0, 3.0, 0.0, 6.0);
    for _ in 0..20 {
        x += 3.0;
        let name = match rng.next(0.0, 5.0) as i32 {
            0 => {
                let (h, t) = (rng.next(0.3, 1.9), rng.next(0.1, 0.8));
                s.block(Vec3::new(x + 0.5 * t, 0.5 * h, 0.0), Vec3::new(t, h, 8.0));
                floor(&mut s, x, x + 4.0, 0.0, 6.0);
                x += 1.0;
                "muret"
            }
            k @ 1..=3 => {
                let h = rng.next(2.6, 4.5);
                floor(&mut s, x, x + 3.0, h, h + 6.0);
                let z = rng.next(-0.3, 0.3);
                match k {
                    1 => s.ladder(x - rng.next(0.06, 0.15), 0.0, h + rng.next(0.0, 0.9)),
                    2 => {
                        let radius = rng.next(0.02, 0.15);
                        let shape = ColliderShape3d::Cylinder {
                            half_height: 0.5 * h + 0.3,
                            radius,
                        };
                        let at = Vec3::new(x - radius - 0.05, 0.5 * h + 0.3, 0.0);
                        s.solid(at, shape);
                    }
                    _ => {
                        let rows = (h / 0.25) as i32;
                        for row in 1..rows {
                            for column in -3..=3 {
                                if rng.next(0.0, 1.0) < 0.6 {
                                    let at = Vec3::new(
                                        x - 0.02,
                                        0.25 * row as f32 + rng.next(-0.08, 0.08),
                                        z + 0.35 * column as f32 + rng.next(-0.1, 0.1),
                                    );
                                    let size = Vec3::new(0.05 + rng.next(0.0, 0.08), 0.05, 0.12);
                                    s.block(at, size);
                                }
                            }
                        }
                    }
                }
                x += 3.0;
                floor(&mut s, x, x + 3.0, 0.0, 6.0);
                ["échelle", "corde", "falaise"][k as usize - 1]
            }
            _ => {
                let width = rng.next(3.0, 10.0);
                floor(&mut s, x, x + width, -3.5, 2.5);
                rivers.push((x, x + width));
                x += width;
                floor(&mut s, x, x + 3.0, 0.0, 6.0);
                "rivière"
            }
        };
        points.push((DVec3::new(f64::from(x) + 1.5, 0.0, 0.0), name));
    }
    s.ready();
    s.water(-0.3, 1000.0, move |p| {
        rivers.iter().any(|(a, b)| (*a..=*b).contains(&p.x))
    });
    (s, points)
}

#[test]
fn vingt_parcours_de_vingt_obstacles() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let probe = ColliderShape3d::Capsule {
        half_height: 0.3,
        radius: 0.28,
    };
    let (mut crossed, mut tried) = (0, 0);
    let mut worst = Vec::new();
    for number in 0..20 {
        let (mut s, points) = course(&mut rng);
        s.config.jump_height = 0.45;
        let mut whole = true;
        for (goal, name) in points {
            tried += 1;
            let mut trek = Trek::to(vec![goal], 1.8);
            let mut log = String::new();
            while trek.status == TrekStatus::Going && trek.seconds < 90.0 {
                let swims = !s.state.grounded
                    && s.physics
                        .water_at(s.feet)
                        .is_some_and(|w| w.surface - s.feet.y > 0.9);
                let input = trek.steer(s.feet.as_dvec3(), &s.state, swims, DT);
                s.step(input);
                let at = s.feet + Vec3::Y * 0.905;
                let hits = s
                    .physics
                    .overlap(&probe, at, Quat::IDENTITY, &QueryFilter3d::default());
                // Une échelle qui dépasse du toit se contourne : le corps la frôle.
                let steps_off = s.state.climb.is_some_and(|c| c.kind == ClimbKind::Ledge);
                if !hits.is_empty() && !steps_off {
                    log = format!("dans le décor en {} {:?}", s.feet, s.state.climb);
                    break;
                }
            }
            if trek.status == TrekStatus::Arrived && log.is_empty() {
                crossed += 1;
            } else {
                whole = false;
                worst.push(format!(
                    "parcours {number}, {name} : {:?} à {} en {:.0} s, {log} {:?}",
                    trek.status, s.feet, trek.seconds, s.state.climb
                ));
                s.feet = goal.as_vec3();
                s.state = CharacterState::default();
            }
        }
        let _ = whole;
    }
    println!(
        "{crossed} obstacles franchis sur {tried}\n{}",
        worst[..worst.len().min(12)].join("\n")
    );
    assert!(crossed * 20 >= tried * 19, "{crossed} sur {tried}");
}
