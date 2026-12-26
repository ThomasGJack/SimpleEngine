//! Jeu de voiture sur un circuit dessiné à la main, décrit par un fichier JSON.
//!
//! ```text
//! cargo run -p client --example circuit_dessine -- demos/circuit-cevenne/circuit/course.json demos/circuit-cevenne/assets
//! ```
//!
//! Le fichier donne les réglages du jeu (`RaceGame`), l'heure, la météo et les points de la route ;
//! la hauteur d'un point suit le paysage si elle n'est pas donnée. Un tour d'essai de l'IA dit si
//! le circuit se conduit.

use std::path::PathBuf;

use glam::{DVec3, Vec2};
use se_race::brief::Brief;
use se_race::ground::natural_height;
use se_race::layout::TrackRequest;
use se_race::project::build_project_on;
use se_race::scene::ground_of;
use se_race::sim::test_drive;
use se_race::{Node, RaceGame};
use serde::Deserialize;

type Failure = Box<dyn std::error::Error>;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Point {
    x: f64,
    z: f64,
    y: Option<f64>,
    width: Option<f32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Drawn {
    jeu: RaceGame,
    heure: f32,
    meteo: String,
    joueurs: u32,
    /// Part du relief que suit la route (0 : plate).
    relief: f32,
    points: Vec<Point>,
}

/// Points posés sur le paysage, montées adoucies.
fn nodes(drawn: &Drawn) -> Vec<Node> {
    let game = &drawn.jeu;
    let count = drawn.points.len();
    let mut heights: Vec<f64> = drawn
        .points
        .iter()
        .map(|p| {
            let at = Vec2::new(p.x as f32, p.z as f32);
            let natural = natural_height(game.landscape, game.seed, at, 0.0);
            p.y.unwrap_or_else(|| f64::from(1.0 + natural * drawn.relief))
        })
        .collect();
    for _ in 0..2 {
        let old = heights.clone();
        for i in 0..count {
            let around = old[(i + count - 1) % count] + old[(i + 1) % count];
            heights[i] = old[i] * 0.5 + around * 0.25;
        }
    }
    drawn
        .points
        .iter()
        .zip(heights)
        .map(|(p, y)| Node {
            position: DVec3::new(p.x, y, p.z),
            width: p.width.unwrap_or(game.width),
            bank: None,
        })
        .collect()
}

fn main() -> Result<(), Failure> {
    let mut args = std::env::args().skip(1);
    let source = args.next().ok_or("fichier JSON de la course attendu")?;
    let assets = PathBuf::from(args.next().ok_or("dossier des assets attendu")?);
    let drawn: Drawn = serde_json::from_str(&std::fs::read_to_string(&source)?)?;
    let nodes = nodes(&drawn);
    let ground = ground_of(&drawn.jeu, &nodes)?;
    println!("route : {:.0} m", ground.track.length);
    if let Some(car) = drawn.jeu.cars.first() {
        for skill in [0.5, 0.72, 0.92] {
            let run = test_drive(&ground, &car.params(), skill, 2);
            println!("force {skill} : {run:?}");
        }
    }
    let brief = Brief {
        description: String::new(),
        track: TrackRequest::default(),
        time_of_day: drawn.heure,
        weather: drawn.meteo,
        players: drawn.joueurs,
        notes: Vec::new(),
        lods: Vec::new(),
        game: drawn.jeu,
    };
    let project = build_project_on(&brief, nodes)?;
    for (path, bytes) in project.files.iter().chain(&project.scene.files) {
        let path = assets.join(path);
        std::fs::create_dir_all(path.parent().unwrap_or(&assets))?;
        std::fs::write(path, bytes)?;
    }
    println!("{} entités", project.scene.entities.len());
    Ok(())
}
