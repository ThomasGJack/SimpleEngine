//! Banc d'ouverture des modèles : ce que coûtent la lecture et la préparation de chaque `.glb`
//! d'un dossier, et la mémoire vive qu'ils prennent, sans carte graphique.
//!
//! ```text
//! cargo run --release -p se_render --example banc_modeles -- demos/dernier-virage/assets
//! cargo run --release -p se_render --example banc_modeles -- demos/dernier-virage/assets cache
//! ```
//!
//! Avec un dossier de cache, le premier passage le remplit (images compressées comprises), le
//! second mesure un lancement ordinaire.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use se_render::{ModelData, ModelPrep, images_to_lighten, order_triangles, set_prepared_cache_dir};

fn find(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for path in entries.flatten().map(|e| e.path()) {
        if path.is_dir() {
            find(&path, out);
        } else if path.extension().is_some_and(|e| e == "glb") {
            out.push(path);
        }
    }
}

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1e3
}

/// Un modèle lu et préparé, gardé en mémoire comme dans un jeu.
struct Measured {
    file: PathBuf,
    read: f64,
    prep: f64,
    kept: (ModelData, ModelPrep),
}

fn measure(file: &Path) -> Option<Measured> {
    let start = Instant::now();
    let mut model = match ModelData::from_glb_file(file) {
        Ok(model) => model.joined(),
        Err(e) => {
            eprintln!("{e}");
            return None;
        }
    };
    let read = ms(start);
    let start = Instant::now();
    let mut prep = ModelPrep::new(&model);
    order_triangles(&mut model, &mut prep);
    Some(Measured {
        file: file.to_path_buf(),
        read,
        prep: ms(start),
        kept: (model, prep),
    })
}

fn main() {
    let Some(dir) = std::env::args().nth(1) else {
        eprintln!("dossier d'assets attendu");
        return;
    };
    set_prepared_cache_dir(std::env::args().nth(2).map(PathBuf::from));
    let mut files = Vec::new();
    find(Path::new(&dir), &mut files);
    files.sort();
    let start = Instant::now();
    let next = AtomicUsize::new(0);
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    let mut models = std::thread::scope(|s| {
        let work = || {
            let mut found = Vec::new();
            while let Some(file) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                found.extend(measure(file));
            }
            found
        };
        let threads: Vec<_> = (0..cores).map(|_| s.spawn(work)).collect();
        let found = threads.into_iter().filter_map(|t| t.join().ok());
        found.flatten().collect::<Vec<_>>()
    });
    let wall = ms(start);
    models.sort_by(|a, b| (b.read + b.prep).total_cmp(&(a.read + a.prep)));
    for m in models.iter().take(5) {
        println!(
            "lecture {:5.0} ms, préparation {:5.0} ms  {}",
            m.read,
            m.prep,
            m.file.display()
        );
    }
    println!(
        "{} modèles, {} triangles ; calcul : lecture {:.0} ms, préparation {:.0} ms ; \
         attente {wall:.0} ms sur {cores} fils",
        models.len(),
        models
            .iter()
            .map(|m| m.kept.0.triangle_count())
            .sum::<usize>(),
        models.iter().map(|m| m.read).sum::<f64>(),
        models.iter().map(|m| m.prep).sum::<f64>(),
    );
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    for line in status.lines().filter(|l| l.starts_with("VmRSS")) {
        println!("mémoire vive : {line}");
    }
    if images_to_lighten() > 0 {
        let start = Instant::now();
        while images_to_lighten() > 0 {
            std::thread::sleep(Duration::from_millis(50));
        }
        println!(
            "images compressées à côté, sur un fil : {:.0} ms",
            ms(start)
        );
    }
}
