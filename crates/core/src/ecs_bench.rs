//! Banc de l'ECS seul (phase 218) : ce que coûtent les entités elles-mêmes, sans aucune règle de
//! jeu. Il dit quoi améliorer en premier dans l'ECS, et prouve ensuite qu'on ne perd rien.
//!
//! En ligne de commande : exemple `banc_ecs`.

use std::hint::black_box;
use std::time::{Duration, Instant};

use se_ecs::Transform3d;
use se_ecs::prelude::{Changed, Commands, Component, Entity, Query, Res, Resource, With, World};
use serde::{Deserialize, Serialize};

use crate::{CoreError, Engine, ParallelSystems};

/// Systèmes vides de la ligne « lancer les systèmes ».
const SYSTEMS: usize = 100;
/// Ticks par passage de cette ligne.
const TICKS: usize = 20;

#[derive(Component, Clone, Copy)]
struct Speed([f32; 3]);

/// Un objet sur dix : sert de filtre.
#[derive(Component, Clone, Copy)]
struct Marked;

/// Composant posé et retiré, rangé en tableau.
#[derive(Component, Clone, Copy)]
struct Extra(#[expect(dead_code, reason = "donne une taille au composant")] [f32; 4]);

/// Le même, rangé à part (`SparseSet`).
#[derive(Component, Clone, Copy)]
#[component(storage = "SparseSet")]
struct SparseExtra(#[expect(dead_code, reason = "donne une taille au composant")] [f32; 4]);

#[derive(Resource)]
struct Nothing;

/// Une ligne du banc : la même opération, répétée.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EcsBenchLine {
    /// Ce qui est mesuré.
    pub name: String,
    /// Objets du monde (0 : la ligne n'en dépend pas).
    pub objects: usize,
    /// Fils demandés.
    pub threads: usize,
    /// Durée du passage le plus rapide, en millisecondes.
    pub best_ms: f64,
    /// Durée du passage médian, en millisecondes.
    pub median_ms: f64,
    /// Nanosecondes par élément traité, au passage le plus rapide.
    pub ns_each: f64,
}

/// Mesures d'une taille de monde.
struct Bench {
    objects: usize,
    threads: usize,
    passes: usize,
    lines: Vec<EcsBenchLine>,
}

impl Bench {
    /// `pass` prépare ce qu'il lui faut et rend la seule durée à compter.
    fn line(&mut self, name: &str, each: usize, mut pass: impl FnMut() -> Duration) {
        // Un premier passage à vide : mémoire réservée, caches remplis.
        pass();
        let mut times: Vec<Duration> = (0..self.passes).map(|_| pass()).collect();
        times.sort_unstable();
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        self.lines.push(EcsBenchLine {
            name: name.to_owned(),
            objects: self.objects,
            threads: self.threads,
            best_ms: ms(times[0]),
            median_ms: ms(times[times.len() / 2]),
            ns_each: times[0].as_secs_f64() * 1e9 / each.max(1) as f64,
        });
    }
}

fn timed(work: impl FnOnce()) -> Duration {
    let start = Instant::now();
    work();
    start.elapsed()
}

fn object(i: usize) -> (Transform3d, Speed) {
    let x = i as f32;
    (
        Transform3d::from_xyz(x, 0.0, -x),
        Speed([0.1, 0.0, x * 1e-6]),
    )
}

/// Monde de `n` objets, un sur dix marqué, et ses entités dans un ordre mélangé.
fn world(n: usize) -> (World, Vec<Entity>) {
    let mut world = World::new();
    let mut entities: Vec<Entity> = world.spawn_batch((0..n).map(object)).collect();
    for e in entities.iter().step_by(10) {
        world.entity_mut(*e).insert(Marked);
    }
    // Mélange fixe : les accès directs d'un jeu ne suivent pas l'ordre de la mémoire.
    let mut seed = 0x9E37_79B9_7F4A_7C15_u64;
    for i in (1..n).rev() {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        entities.swap(i, (seed % (i as u64 + 1)) as usize);
    }
    (world, entities)
}

/// Une image sans changement : ce qui a été écrit avant n'est plus « récent ».
fn settle(world: &mut World) {
    world.clear_trackers();
}

/// Lignes qui n'occupent qu'un fil.
fn single(b: &mut Bench) {
    let n = b.objects;
    b.line("créer un par un", n, || {
        let mut world = World::new();
        timed(|| {
            for i in 0..n {
                black_box(world.spawn(object(i)).id());
            }
        })
    });
    b.line("créer par lot", n, || {
        let mut world = World::new();
        timed(|| world.spawn_batch((0..n).map(object)).for_each(drop))
    });
    b.line("supprimer", n, || {
        let (mut world, entities) = world(n);
        timed(|| {
            for e in entities {
                black_box(world.despawn(e));
            }
        })
    });

    let (mut world, shuffled) = world(n);
    let mut read = world.query::<&Transform3d>();
    b.line("parcourir, lire", n, || {
        timed(|| {
            let sum: f32 = read.iter(&world).map(|t| t.translation.x).sum();
            black_box(sum);
        })
    });
    let mut write = world.query::<(&mut Transform3d, &Speed)>();
    b.line("parcourir, écrire", n, || {
        timed(|| {
            for (mut t, s) in write.iter_mut(&mut world) {
                t.translation.x += s.0[0];
                t.translation.z += s.0[2];
            }
        })
    });
    let mut filtered = world.query_filtered::<&Transform3d, With<Marked>>();
    b.line("parcourir un objet sur dix", n / 10, || {
        timed(|| {
            let sum: f32 = filtered.iter(&world).map(|t| t.translation.x).sum();
            black_box(sum);
        })
    });
    b.line("lire un objet par son entité", n, || {
        timed(|| {
            let sum: f32 = shuffled
                .iter()
                .filter_map(|e| world.get::<Transform3d>(*e))
                .map(|t| t.translation.x)
                .sum();
            black_box(sum);
        })
    });

    let some: Vec<Entity> = shuffled.iter().copied().take(n / 10).collect();
    b.line(
        "ajouter puis retirer un composant (tableau)",
        n / 10,
        || {
            timed(|| {
                for e in &some {
                    world.entity_mut(*e).insert(Extra([1.0; 4]));
                }
                for e in &some {
                    world.entity_mut(*e).remove::<Extra>();
                }
            })
        },
    );
    b.line(
        "ajouter puis retirer un composant (à part)",
        n / 10,
        || {
            timed(|| {
                for e in &some {
                    world.entity_mut(*e).insert(SparseExtra([1.0; 4]));
                }
                for e in &some {
                    world.entity_mut(*e).remove::<SparseExtra>();
                }
            })
        },
    );

    let mut changed = world.query_filtered::<Entity, Changed<Transform3d>>();
    b.line("trouver ce qui a changé (rien)", n, || {
        settle(&mut world);
        timed(|| {
            black_box(changed.iter(&world).count());
        })
    });
    b.line("trouver ce qui a changé (un sur cent)", n, || {
        settle(&mut world);
        for e in shuffled.iter().take(n / 100) {
            if let Some(mut t) = world.get_mut::<Transform3d>(*e) {
                t.translation.y += 1.0;
            }
        }
        timed(|| {
            black_box(changed.iter(&world).count());
        })
    });
}

fn empty_read(_: Query<&Transform3d>, _: Res<Nothing>) {}
fn empty_commands(_: Commands) {}

/// Moteur avec [`SYSTEMS`] systèmes vides, dont un sur dix émet des commandes.
fn idle_engine() -> Result<Engine, CoreError> {
    let mut engine = Engine::new(20.0)?;
    engine.world.insert_resource(Nothing);
    for _ in 0..SYSTEMS / 10 {
        engine.add_fixed_systems((
            empty_commands,
            empty_read,
            empty_read,
            empty_read,
            empty_read,
            empty_read,
            empty_read,
            empty_read,
            empty_read,
            empty_read,
        ));
    }
    Ok(engine)
}

/// Parcours partagé entre les fils.
#[cfg(not(target_arch = "wasm32"))]
fn parallel(b: &mut Bench) {
    let n = b.objects;
    let (mut world, _) = world(n);
    let mut write = world.query::<(&mut Transform3d, &Speed)>();
    b.line("parcourir, écrire, en parallèle", n, || {
        timed(|| {
            write.par_iter_mut(&mut world).for_each(|(mut t, s)| {
                t.translation.x += s.0[0];
                t.translation.z += s.0[2];
            });
        })
    });
}

/// Coût du lancement des systèmes, sans objet.
fn systems(b: &mut Bench) -> Result<(), CoreError> {
    let mut engine = idle_engine()?;
    engine.set_parallel_systems(if b.threads == 1 {
        ParallelSystems::Never
    } else {
        ParallelSystems::Always
    });
    engine.run_ticks(5);
    b.line("lancer 100 systèmes vides", SYSTEMS * TICKS, || {
        timed(|| engine.run_ticks(TICKS as u64))
    });
    Ok(())
}

/// Mesure l'ECS avec `threads` fils, pour chaque taille de monde de `objects` : `passes` passages
/// par ligne. Les opérations qui n'occupent qu'un fil ne sont mesurées qu'avec `threads` = 1.
///
/// La réserve de fils des systèmes se crée une fois par programme : mesurer un autre nombre de
/// fils demande un autre programme (l'exemple `banc_ecs` le fait).
///
/// # Errors
/// Moteur de mesure impossible à créer.
pub fn ecs_bench(
    objects: &[usize],
    threads: usize,
    passes: usize,
) -> Result<Vec<EcsBenchLine>, CoreError> {
    let chosen = crate::chosen_worker_threads();
    crate::set_worker_threads(threads);
    #[cfg(not(target_arch = "wasm32"))]
    se_ecs::schedule::init_system_threads(threads);
    let mut b = Bench {
        objects: 0,
        threads,
        passes: passes.max(1),
        lines: Vec::new(),
    };
    for &n in objects {
        b.objects = n;
        if threads == 1 {
            single(&mut b);
        }
        #[cfg(not(target_arch = "wasm32"))]
        parallel(&mut b);
    }
    b.objects = 0;
    let done = systems(&mut b);
    crate::set_worker_threads(chosen);
    done.map(|()| b.lines)
}

/// Les lignes à un seul fil et le lancement des systèmes, avec les fils déjà en place. Contrairement
/// à [`ecs_bench`], ne fixe pas la réserve de fils : utilisable dans un éditeur ouvert.
///
/// # Errors
/// Moteur de mesure impossible à créer.
pub fn ecs_bench_here(objects: usize, passes: usize) -> Result<Vec<EcsBenchLine>, CoreError> {
    let mut b = Bench {
        objects,
        threads: crate::worker_threads(),
        passes: passes.max(1),
        lines: Vec::new(),
    };
    single(&mut b);
    b.objects = 0;
    systems(&mut b)?;
    Ok(b.lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_line_is_measured() {
        let lines = ecs_bench(&[200], 1, 1).unwrap();
        assert_eq!(lines.len(), 13);
        let here = ecs_bench_here(200, 1).unwrap();
        assert!(here.iter().all(|l| lines.iter().any(|o| o.name == l.name)));
        for l in &lines {
            assert!(l.best_ms <= l.median_ms, "{}", l.name);
            assert!(l.ns_each.is_finite(), "{}", l.name);
        }
    }
}
