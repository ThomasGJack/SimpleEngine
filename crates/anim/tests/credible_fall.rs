//! Phase 127, critère de validation mesuré : centre de masse en chute libre à 2 % de la
//! gravité, articulations dans les limites humaines, corps immobile au repos, chute dans un
//! escalier meublé puis relevé sans traverser le décor.

#![allow(clippy::unwrap_used)]

use glam::{DVec3, Mat4, Quat, Vec3};
use se_anim::active_ragdoll::{RagdollSim, step};
use se_anim::{
    ActiveRagdoll, LocalPose, RagdollState, Skeleton, load_skeleton_glb, mass_center, read_joints,
};
use se_ecs::Transform3d;
use se_ecs::entity::Entity;
use se_ecs::world::{Mut, World};
use se_physics::{
    BodyKind, Collider3d, ColliderShape3d, CollisionLayer, Physics3d, Physics3dConfig,
    QueryFilter3d, RigidBody3d, physics3d_step,
};

const DT: f32 = 0.05;

struct Stage {
    world: World,
    skeleton: Skeleton,
    entity: Entity,
    root: Vec3,
    yaw: f32,
    rag: ActiveRagdoll,
    sim: Option<RagdollSim>,
}

impl Stage {
    fn new(at: Vec3) -> Self {
        let path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../assets/models/personnage.glb");
        let mut world = World::new();
        world.insert_resource(Physics3dConfig::default());
        world.insert_resource(Physics3d::default());
        let entity = world.spawn_empty().id();
        Self {
            world,
            skeleton: load_skeleton_glb(&path).unwrap(),
            entity,
            root: at,
            yaw: 0.0,
            rag: ActiveRagdoll::default(),
            sim: None,
        }
    }

    /// Même scène, posée loin du centre du monde.
    fn far(mut self, origin: DVec3) -> Self {
        self.rag.origin = origin;
        self
    }

    fn solid(&mut self, center: Vec3, half: Vec3, layer: CollisionLayer) {
        self.world.spawn((
            Transform3d::at(self.rag.origin + center.as_dvec3()),
            Collider3d::new(ColliderShape3d::Box { half_extents: half }).in_layer(layer),
        ));
    }

    fn step(&mut self) {
        physics3d_step(&mut self.world);
        let place = Mat4::from_rotation_translation(
            Quat::from_rotation_y(self.yaw.to_radians()),
            self.root,
        );
        let targets = LocalPose::rest(&self.skeleton).globals(&self.skeleton, place);
        let out = self.world.resource_scope(|_, mut physics: Mut<Physics3d>| {
            step(
                &mut self.rag,
                &mut self.sim,
                &self.skeleton,
                &targets,
                place,
                &mut physics,
                self.entity,
                Vec3::ZERO,
                DT,
            )
        });
        self.root = out.new_root.unwrap_or(self.root);
        self.yaw = out.new_yaw.unwrap_or(self.yaw);
    }

    fn bones(&self) -> Vec<Mat4> {
        let rag = &self.rag;
        rag.points
            .iter()
            .zip(&rag.rotations)
            .map(|(p, q)| {
                Mat4::from_rotation_translation(Quat::from_array(*q).normalize(), Vec3::from(*p))
            })
            .collect()
    }

    /// Articulation la plus au-delà de sa limite : dépassement (degrés) et description.
    fn worst_joint(&self) -> (f32, String) {
        read_joints(&self.skeleton, &self.bones())
            .into_iter()
            .map(|j| {
                (
                    j.excess(),
                    format!("{} {} {:?}", j.bone, j.angles, j.limits),
                )
            })
            .fold((0.0, String::new()), |a, b| if b.0 > a.0 { b } else { a })
    }

    /// Os dont l'axe est dans un solide : combien un membre s'enfonce-t-il au-delà de sa peau ?
    fn inside(&self) -> Vec<String> {
        let physics = self.world.resource::<Physics3d>();
        let filter = QueryFilter3d::solid_ground()
            .excluding(self.entity)
            .measured_from(self.rag.origin);
        let probe = ColliderShape3d::Sphere { radius: 0.005 };
        let bones = self.bones();
        let mut found = Vec::new();
        for (i, node) in self.skeleton.nodes.iter().enumerate() {
            if se_anim::BodyPart::of_bone(&node.name).is_none() {
                continue;
            }
            let at = bones[i].w_axis.truncate();
            // Milieu du membre aussi.
            let from = node
                .parent
                .filter(|&p| se_anim::BodyPart::of_bone(&self.skeleton.nodes[p].name).is_some())
                .map_or(at, |p| bones[p].w_axis.truncate());
            for p in [at, at.midpoint(from)] {
                if !physics
                    .overlap(&probe, p, Quat::IDENTITY, &filter)
                    .is_empty()
                {
                    found.push(format!("{} en {p}", node.name));
                }
            }
        }
        found
    }
}

/// Escalier de 11 marches vers −Z, murs des deux côtés, meubles en bas et sur le palier.
fn furnished_stairs(origin: DVec3) -> Stage {
    let mut s = Stage::new(Vec3::new(0.0, 0.0, -0.3)).far(origin);
    let (terrain, building) = (CollisionLayer::Terrain, CollisionLayer::Building);
    for i in 0..=10 {
        let top = -0.17 * i as f32;
        let front = -0.5 - 0.28 * i as f32;
        let back = if i == 0 { 4.0 } else { front + 0.28 };
        let front = if i == 10 { -9.0 } else { front };
        s.solid(
            Vec3::new(0.0, top - 1.0, (front + back) * 0.5),
            Vec3::new(3.0, 1.0, (back - front) * 0.5),
            terrain,
        );
    }
    for x in [-1.0, 1.0] {
        s.solid(Vec3::new(x, 0.5, -2.0), Vec3::new(0.08, 3.0, 2.0), building);
    }
    // Commode contre le mur, table, puis une caisse et un tabouret qui bougent.
    s.solid(
        Vec3::new(-0.7, -1.3, -4.2),
        Vec3::new(0.25, 0.4, 0.5),
        building,
    );
    s.solid(
        Vec3::new(0.9, -1.35, -5.0),
        Vec3::new(0.6, 0.35, 0.4),
        building,
    );
    for (at, half, density) in [
        (Vec3::new(0.35, -1.45, -4.0), 0.25, 60.0),
        (Vec3::new(-0.3, -1.5, -5.2), 0.2, 120.0),
    ] {
        s.world.spawn((
            Transform3d::from_xyz(at.x, at.y, at.z),
            RigidBody3d::new(BodyKind::Dynamic),
            Collider3d {
                density,
                ..Collider3d::new(ColliderShape3d::Box {
                    half_extents: Vec3::splat(half),
                })
            },
        ));
    }
    s
}

#[test]
fn airborne_body_follows_gravity_within_two_percent() {
    let mut s = Stage::new(Vec3::new(0.0, 30.0, 0.0));
    s.solid(
        Vec3::NEG_Y * 0.5,
        Vec3::new(20.0, 0.5, 20.0),
        CollisionLayer::Terrain,
    );
    for _ in 0..3 {
        s.step();
    }
    // Balayé, bousculé : il part en vrille, bras et jambes en mouvement.
    s.rag.trip = [0.8, 0.0, 1.0];
    s.rag.push = [0.0, 2.0, -1.5];
    s.step();
    let mut track = Vec::new();
    for _ in 0..36 {
        s.step();
        assert_eq!(s.rag.state, RagdollState::Falling);
        track.push(mass_center(&s.skeleton, &s.bones()).unwrap());
    }
    // Vitesse moyenne entre images, puis accélération sur toute la chute.
    let n = track.len();
    let v = |i: usize| (track[i + 1] - track[i]) / DT;
    let time = (n - 2) as f32 * DT;
    let a = (v(n - 2) - v(0)) / time;
    println!("accélération du centre de masse : {a} m/s² sur {time:.2} s");
    assert!((a.y + 9.81).abs() < 0.02 * 9.81, "{a}");
    assert!(a.x.abs() < 0.2 && a.z.abs() < 0.2, "{a}");
    // Et la trajectoire elle-même : une parabole.
    let (p0, v0) = (track[0], v(0) - Vec3::Y * -9.81 * DT * 0.5);
    let t = (n - 1) as f32 * DT;
    let expected = p0 + v0 * t + Vec3::Y * (-9.81 * 0.5 * t * t);
    let fallen = p0.y - track[n - 1].y;
    let gap = expected.distance(track[n - 1]);
    println!("tombé de {fallen:.2} m, écart à la parabole {gap:.3} m");
    assert!(gap < 0.02 * fallen, "{gap} m sur {fallen} m");
}

#[test]
fn falls_down_furnished_stairs_and_gets_up() {
    tumble_down_stairs(DVec3::ZERO);
}

/// Phase 113 : à 100 km du centre, il se relève aussi à l'écart des murs et des meubles.
#[test]
fn gets_up_clear_of_walls_a_hundred_kilometres_away() {
    tumble_down_stairs(DVec3::new(98.0 * 1024.0, 0.0, -98.0 * 1024.0));
}

/// Balayage large : trente chutes ne montrent pas un défaut rare. À lancer à la main avant de
/// toucher aux chutes : `cargo test --release -p se_anim --test credible_fall -- --ignored`.
/// `SE_SEED=400` joue les 400 poussées suivantes de chaque sens.
///
/// Relevé le 25 décembre 2026 sur trois séries : 5, 4 et 4 défauts, surtout un membre qui frôle
/// un meuble ou une marche pendant une à trois images.
#[test]
#[ignore = "balayage de 1200 chutes"]
fn large_sweep_of_falls() {
    let failures = tumble(DVec3::ZERO, 400);
    println!("{} défauts sur 1200 : {failures:#?}", failures.len());
    assert!(failures.len() <= 8);
}

fn tumble_down_stairs(origin: DVec3) {
    let failures = tumble(origin, 10);
    assert!(failures.is_empty(), "{failures:#?}");
}

/// `count` poussées dans chaque sens, réparties sur les cœurs ; renvoie les défauts.
fn tumble(origin: DVec3, count: usize) -> Vec<String> {
    // Trois sens de départ (de face, de dos, de côté) et des poussées variées.
    let mut cases = Vec::new();
    for yaw in [0.0f32, 180.0, 90.0] {
        for k in 0..count {
            let k = (k + std::env::var("SE_SEED").map_or(0, |s| s.parse().unwrap())) as f32;
            let push = Vec3::new((k * 2.4).sin() * 1.2, 0.0, -2.0 - (k * 0.37).fract() * 2.6);
            cases.push((yaw, push.to_array()));
        }
    }
    let cases: Vec<_> = cases.into_iter().enumerate().collect();
    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    std::thread::scope(|scope| {
        let runs: Vec<_> = (0..cores)
            .map(|core| {
                let own: Vec<_> = cases.iter().skip(core).step_by(cores).copied().collect();
                scope.spawn(move || tumble_each(origin, own))
            })
            .collect();
        runs.into_iter().flat_map(|r| r.join().unwrap()).collect()
    })
}

fn tumble_each(origin: DVec3, cases: Vec<(usize, (f32, [f32; 3]))>) -> Vec<String> {
    let mut failures = Vec::new();
    for (n, (yaw, push)) in cases {
        let mut s = furnished_stairs(origin);
        s.yaw = yaw;
        let mut states = Vec::new();
        let mut worst = (0.0f32, String::new());
        let mut worst_up = worst.clone();
        let mut inside = Vec::new();
        let mut slide = 0.0f32;
        let mut rest: Vec<(Vec3, f32)> = Vec::new();
        let mut final_bones = Vec::new();
        let mut last: Option<Vec<Mat4>> = None;
        let mut fastest = 0.0f32;
        let mut fast = String::new();
        let mut down = 0;
        for tick in 0..400 {
            if tick == 4 {
                s.rag.push = push;
            }
            s.step();
            if states.last() != Some(&s.rag.state) {
                states.push(s.rag.state);
            }
            if s.rag.state == RagdollState::Standing {
                last = None;
                if s.rag.falls > 0 {
                    break;
                }
                continue;
            }
            let joint = s.worst_joint();
            let kept = if s.rag.state == RagdollState::GettingUp {
                &mut worst_up
            } else {
                &mut worst
            };
            if joint.0 > kept.0 {
                *kept = (joint.0, format!("{tick} {:?} {}", s.rag.state, joint.1));
            }
            inside.extend(
                s.inside()
                    .into_iter()
                    .map(|b| format!("{tick} {:?} {b}", s.rag.state)),
            );
            let bones = s.bones();
            let none = String::new();
            down = if s.rag.state == RagdollState::Down {
                down + 1
            } else {
                0
            };
            if let Some(last) = &last {
                let (speed, who) = bones
                    .iter()
                    .zip(last)
                    .zip(&s.skeleton.nodes)
                    .filter(|(_, n)| se_anim::BodyPart::of_bone(&n.name).is_some())
                    .map(|((a, b), n)| (a.w_axis.distance(b.w_axis) / DT, &n.name))
                    .fold((0.0, &none), |a, b| if b.0 > a.0 { b } else { a });
                if down > 4 {
                    slide = slide.max(speed);
                    // Trembler, c'est parcourir du chemin sans aller nulle part.
                    rest.resize(bones.len(), (Vec3::NAN, 0.0));
                    for ((a, b), (start, path)) in bones.iter().zip(last).zip(&mut rest) {
                        if start.is_nan() {
                            *start = b.w_axis.truncate();
                        }
                        *path += a.w_axis.distance(b.w_axis);
                    }
                    final_bones.clone_from(&bones);
                }
                if s.rag.state == RagdollState::GettingUp {
                    if speed > fastest {
                        fast = format!("{tick} {who}");
                    }
                    fastest = fastest.max(speed);
                }
            }
            last = Some(bones);
        }
        println!(
            "chute {n} ({yaw}°, {push:.1?}) : butée {:.2}° puis {:.2}°, au repos {slide:.3} m/s, relevé {fastest:.2} m/s ({fast}), {:?}, dans le décor {} : {:?}",
            worst.0,
            worst_up.0,
            s.rag.state,
            inside.len(),
            &inside[..inside.len().min(4)]
        );
        let shake = rest
            .iter()
            .zip(&final_bones)
            .map(|((start, path), end)| path - start.distance(end.w_axis.truncate()))
            .fold(0.0f32, f32::max);
        println!("tremblement {shake:.4} m");
        let mut wrong = |bad: bool, what: String| {
            if bad {
                failures.push(what);
            }
        };
        wrong(
            s.rag.state != RagdollState::Standing,
            format!("chute {n} : pas relevé, {states:?}"),
        );
        wrong(worst.0 >= 1.0, format!("chute {n} : {}", worst.1));
        wrong(worst_up.0 >= 1.0, format!("relevé {n} : {}", worst_up.1));
        wrong(!inside.is_empty(), format!("chute {n} : {inside:?}"));
        wrong(
            shake >= 0.03 || slide >= 0.5,
            format!("chute {n} : tremble sur {shake} m, glisse à {slide} m/s"),
        );
        wrong(
            fastest >= 7.0,
            format!("relevé {n} : {fast} à {fastest} m/s"),
        );
    }
    failures
}

/// Phase 113 : la même chute, à 100 km du centre du monde.
///
/// Un corps qui heurte un escalier amplifie tout arrondi, au centre aussi : une seule direction ne
/// prouve rien. Quarante chutes lointaines sont donc comparées à leur jumelle du centre, et à la
/// même chute du centre dont la poussée change d'un millionième de mètre par seconde.
#[test]
fn falls_the_same_a_hundred_kilometres_away() {
    const FALLS: usize = 40;
    let far = DVec3::new(98.0 * 1024.0, 0.0, -98.0 * 1024.0);
    let cores = std::thread::available_parallelism().map_or(1, std::num::NonZero::get);
    let drifts: Vec<[[f32; 4]; 2]> = std::thread::scope(|scope| {
        let runs: Vec<_> = (0..cores)
            .map(|core| {
                scope.spawn(move || {
                    (core..FALLS)
                        .step_by(cores)
                        .map(|n| drift_from_centre(far, n as f32))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        runs.into_iter().flat_map(|r| r.join().unwrap()).collect()
    });
    let median = |of: usize, period: usize| {
        let mut all: Vec<f32> = drifts.iter().map(|d| d[of][period]).collect();
        all.sort_by(f32::total_cmp);
        all[all.len() / 2]
    };
    for period in 0..4 {
        println!(
            "période {period} : {:.5} m à 100 km, {:.5} m au centre",
            median(0, period),
            median(1, period)
        );
    }
    // Avant la poussée, rien ne doit bouger, dans aucune chute.
    assert!(drifts.iter().all(|d| d[0][0] < 1e-6));
    // Tant que les pieds appuient : un dixième de millimètre.
    assert!(median(0, 1) < 2e-4, "{} m", median(0, 1));
    // Ensuite les chocs amplifient : pas plus loin du centre qu'au centre.
    for period in 2..4 {
        let (away, centre) = (median(0, period), median(1, period));
        assert!(away < 2.0 * centre, "{away} m, contre {centre} m au centre");
    }
}

/// Plus grand écart à la chute du centre, à `far` puis avec une poussée à peine différente, avant
/// la poussée, avant le tick 12, avant le tick 18 et jusqu'à deux secondes.
fn drift_from_centre(far: DVec3, n: f32) -> [[f32; 4]; 2] {
    let push = [
        -1.2 + 2.4 * (n * 0.618).fract(),
        0.0,
        -2.0 - 2.6 * (n * 0.37).fract(),
    ];
    let mut near = furnished_stairs(DVec3::ZERO);
    let mut others = [furnished_stairs(far), furnished_stairs(DVec3::ZERO)];
    let mut worst = [[0.0f32; 4]; 2];
    let mut fallen = false;
    for tick in 0..40 {
        if tick == 4 {
            near.rag.push = push;
            others[0].rag.push = push;
            others[1].rag.push = [push[0] + 1e-6, push[1], push[2]];
        }
        near.step();
        fallen |= near.rag.state == RagdollState::Falling;
        let period = match tick {
            0..5 => 0,
            5..12 => 1,
            12..18 => 2,
            _ => 3,
        };
        for (other, worst) in others.iter_mut().zip(&mut worst) {
            other.step();
            for (a, b) in near.rag.points.iter().zip(&other.rag.points) {
                worst[period] = worst[period].max(Vec3::from(*a).distance(Vec3::from(*b)));
            }
        }
    }
    assert!(fallen, "chute {n} : il est resté debout");
    worst
}

/// Bousculé au-dessus du vide (bord de toit, passerelle qui cède) : ses jambes ne le tirent pas
/// vers un sol qu'elles ne touchent pas.
#[test]
fn pushed_off_a_roof_he_just_falls() {
    let mut s = Stage::new(Vec3::new(0.0, 20.0, 0.0));
    s.solid(
        Vec3::NEG_Y * 0.5,
        Vec3::new(20.0, 0.5, 20.0),
        CollisionLayer::Terrain,
    );
    for _ in 0..3 {
        s.step();
    }
    s.rag.push = [2.5, 0.0, 0.5];
    s.step();
    let start = mass_center(&s.skeleton, &s.bones()).unwrap().y;
    for _ in 0..10 {
        s.step();
    }
    let fallen = start - mass_center(&s.skeleton, &s.bones()).unwrap().y;
    let expected = 9.81 * 0.5 * 0.5f32.powi(2);
    assert!(
        (fallen - expected).abs() < 0.15,
        "{fallen} m, attendu {expected} m"
    );
}

/// Un petit meuble que le corps bouscule entre dans un membre : si le membre ne peut pas plier pour
/// en sortir (coude ou genou à l'envers), c'est le meuble qui s'écarte.
#[test]
fn a_light_object_gives_way_to_a_limb_that_cannot_bend() {
    let half = 0.175;
    let mut stuck = Vec::new();
    for bone in ["main.D", "main.G", "pied.D", "pied.G"] {
        for side in [Vec3::X, Vec3::Y, Vec3::Z]
            .into_iter()
            .flat_map(|a| [a, -a])
        {
            let mut s = Stage::new(Vec3::new(0.0, 20.0, 0.0));
            s.step();
            s.rag.push = [0.0, 2.0, -1.5];
            for _ in 0..8 {
                s.step();
            }
            let node = s.skeleton.nodes.iter().position(|n| n.name == bone);
            let joint = s.bones()[node.unwrap()].w_axis.truncate();
            let speed = Vec3::NEG_Y * 9.81 * DT * 8.0;
            let at = joint + side * (half - 0.03);
            s.world.spawn((
                Transform3d::from_xyz(at.x, at.y, at.z),
                RigidBody3d {
                    velocity: speed - side,
                    ..RigidBody3d::new(BodyKind::Dynamic)
                },
                Collider3d {
                    density: 120.0,
                    ..Collider3d::new(ColliderShape3d::Box {
                        half_extents: Vec3::splat(half),
                    })
                },
            ));
            for tick in 0..3 {
                s.step();
                let inside = s.inside();
                if !inside.is_empty() {
                    stuck.push(format!("{bone} {side} tick {tick} : {inside:?}"));
                }
            }
        }
    }
    assert!(stuck.is_empty(), "{} : {stuck:#?}", stuck.len());
}
