//! Phase 217 : le testeur joue seul à de vrais jeux, trouve les défauts cachés et n'en invente
//! pas.
#![allow(clippy::unwrap_used)]

mod commun;

use std::sync::Arc;
use std::time::{Duration, Instant};

use commun::Bench;
use se_tester::{Options, Report};

/// Teste le jeu du banc et attend le rapport.
fn tested(bench: &mut Bench, seconds: u64) -> Arc<Report> {
    let options = Options {
        budget: Duration::from_secs(seconds),
        ..Options::default()
    };
    bench.state.test_my_game(options).unwrap();
    let desk = bench.state.tester();
    let assets = bench.state.assets_root.clone();
    let started = Instant::now();
    let mut shown = String::new();
    while let Some((status, _)) = desk.progress(&assets).running {
        let line = format!(
            "{} : {:.0} s de jeu, {} parties, {} zones, {} soupçons",
            status.stage, status.played, status.games, status.zones, status.suspects
        );
        if line != shown {
            println!("{:4} s {line}", started.elapsed().as_secs());
            shown = line;
        }
        std::thread::sleep(Duration::from_secs(2));
    }
    let progress = desk.progress(&assets);
    assert_eq!(progress.error, None);
    progress.report.unwrap()
}

/// Essai à la main : `SE_JEU=plateforme-2d SE_SECONDES=60 cargo test -p editor --test testeur
/// un_jeu -- --ignored --nocapture`.
#[test]
#[ignore = "essai à la main"]
fn un_jeu() {
    let game = std::env::var("SE_JEU").unwrap_or_else(|_| "plateforme-2d".to_owned());
    let seconds = std::env::var("SE_SECONDES").map_or(60, |s| s.parse().unwrap());
    let mut bench = if game == "circuit" {
        Bench::example(&game)
    } else {
        Bench::new(&game)
    };
    let report = tested(&mut bench, seconds);
    println!("{}", report.text());
    println!("vitesse ×{:.0}", report.speed());
    println!("{}", Report::folder(&bench.state.assets_root).display());
}
