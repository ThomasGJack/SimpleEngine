//! Phase 198, à la main : une phrase donne un terrain, ses mesures et une vue de dessus.
//! `cargo run --release -p se_terrain --example roches -- DOSSIER ["phrase"]`.

use std::path::PathBuf;
use std::time::Instant;

use se_terrain::rock::surveys::{SURVEYS, measure};
use se_terrain::{BakeOptions, bake, recipe_from_text};

const SENTENCES: [&str; 10] = [
    "falaise de calcaire sur la mer",
    "orgues de basalte",
    "éboulis sous un sommet de granite",
    "un canyon de grès dans le désert",
    "des dunes de sable",
    "une vallée de montagne avec une falaise en strates",
    "des buttes de grès dans le désert",
    "des dômes de granite",
    "une falaise de craie sur la mer",
    "des montagnes enneigées de schiste",
];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let out = PathBuf::from(args.next().ok_or("dossier attendu")?);
    let asked: Vec<String> = args.collect();
    let list = if asked.is_empty() {
        SENTENCES.map(str::to_owned).to_vec()
    } else {
        asked
    };
    for (k, sentence) in list.iter().enumerate() {
        let mut read = recipe_from_text(sentence);
        if out.as_os_str() == "-" {
            // Mesures seules, sur quatre pays de 4 km comme les relevés.
            for seed in 1..=4 {
                read = recipe_from_text(&format!(
                    "{sentence}. Région de 4000 m x 4000 m. graine {seed}"
                ));
                read.recipe.resolution = 8.0;
                let land = read.recipe.rockland().ok_or("pas de roche")?;
                let start = Instant::now();
                let seen = measure(&land.shape()?.0);
                println!(
                    "{sentence} n° {seed} ({:.1} s) : {seen:.1?}",
                    start.elapsed().as_secs_f32()
                );
                let n = if sentence.contains("dune") {
                    2
                } else {
                    usize::from(sentence.contains("canyon"))
                };
                println!("   {} : {:.1?}", SURVEYS[n].name, SURVEYS[n].misses(&seen));
            }
            continue;
        }
        let start = Instant::now();
        let terrain = read.recipe.generate()?;
        let made = start.elapsed().as_secs_f32();
        let start = Instant::now();
        let baked = bake(&terrain, "cuit", &BakeOptions::default())?;
        println!(
            "« {sentence} » : {made:.1} s, cuisson {:.1} s, {} triangles de roche, {} blocs, {} grottes",
            start.elapsed().as_secs_f32(),
            baked.rock_triangles,
            terrain.rocks.len(),
            terrain.caves.len()
        );
        println!("  {}", read.notes.join(" ; "));
        let seen = measure(&terrain.heights);
        println!("  {seen:?}");
        for survey in &SURVEYS {
            println!("  {} : {:?}", survey.name, survey.misses(&seen));
        }
        let folder = out.join(format!("{k}"));
        for (path, bytes) in &baked.files {
            let to = folder.join(path);
            std::fs::create_dir_all(to.parent().ok_or("dossier")?)?;
            std::fs::write(to, bytes)?;
        }
    }
    Ok(())
}
