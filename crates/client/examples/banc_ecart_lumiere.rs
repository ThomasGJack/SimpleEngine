//! Phase 151 — banc de la lumière : temps GPU par passe et écart à l'image de référence, caméra
//! immobile puis en mouvement.
//!
//! ```text
//! cargo run --release -p client --example banc_ecart_lumiere -- [--scenes miroir,verre]
//!     [--size 1920x1080] [--quality ultra] [--samples 1024] [--bounces 8] [--frames 60] [--settle 32]
//!     [--set '{"ray_tracing":{"path_bounces":4}}'] [--png dossier] [--json fichier]
//!     [--references dossier] [--start capture|game]
//!     [--bake draft|normal|fine]
//! ```
//!
//! Pour chaque scène de `assets/scenes/lumiere`, ou chaque fichier `.sescene` donné par son chemin :
//!
//! - **immobile** : écart après 32 images continues (ce que voit un joueur arrêté) ;
//! - **mouvement** : la caméra avance de côté et tourne pendant 32 images, puis l'image est
//!   comparée à la référence de sa position d'arrivée (traînées, retard de la lumière) ;
//! - **grain** : écart entre deux passages du même trajet avec d'autres tirages (scintillement) ;
//! - **temps** : médiane de chaque passe GPU, caméra en mouvement.
//!
//! `--frames 0` ne mesure que la caméra immobile (les autres colonnes n'ont alors aucun sens).
//!
//! `--start` : `capture` (d'office) commence chaque essai par une image isolée, calculée avec
//! beaucoup de tirages et sans cache de lumière ; elle pèse encore dans la moyenne à la fin de
//! l'essai. `game` commence comme un jeu : la caméra regardait ailleurs et découvre la scène, puis
//! attend `--settle` images avant de marcher.
//!
//! `--set` change des réglages du rendu : une technique se mesure en la coupant. Les temps sont ceux
//! du programme taillé pour la scène, que le jeu compile à côté de la partie ; ceux du programme
//! général, en attendant, se mesurent avec `{"ray_tracing":{"path_fitted":false}}`.
//! `--bake` précalcule d'abord la lumière du décor fixe, lue aux qualités `low` et `medium`.
//! `--references` garde les images de référence d'un essai à l'autre (vider le dossier si une
//! scène, un matériau ou une lampe change).

use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use client::fidelity::light::{LightTrial, SCENES, measure_scene, scene_name};
use se_render::OffscreenRenderer;
use serde_json::json;

struct Args {
    scenes: Vec<String>,
    trial: LightTrial,
    png: Option<PathBuf>,
    json: Option<PathBuf>,
}

fn args() -> Result<Args> {
    let mut out = Args {
        scenes: SCENES.map(str::to_owned).to_vec(),
        trial: LightTrial {
            verbose: true,
            fitted: true,
            ..LightTrial::default()
        },
        png: None,
        json: None,
    };
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        let v = it
            .next()
            .with_context(|| format!("valeur manquante après {a}"))?;
        match a.as_str() {
            "--scenes" => out.scenes = v.split(',').map(str::to_owned).collect(),
            "--size" => {
                let (w, h) = v
                    .split_once('x')
                    .with_context(|| format!("--size attend LxH, reçu {v}"))?;
                out.trial.size = (w.parse()?, h.parse()?);
            }
            "--quality" => {
                out.trial.quality = serde_json::from_value(json!(v)).context("--quality")?
            }
            "--samples" => out.trial.samples = v.parse()?,
            "--bounces" => out.trial.bounces = v.parse()?,
            "--frames" => out.trial.frames = v.parse()?,
            "--settle" => out.trial.settle = v.parse()?,
            "--set" => {
                out.trial.set =
                    Some(serde_json::from_str(&v).context("--set attend un objet JSON")?);
            }
            "--png" => out.png = Some(v.into()),
            "--json" => out.json = Some(v.into()),
            "--bake" => {
                out.trial.bake = Some(serde_json::from_value(json!(v)).context("--bake")?);
            }
            "--references" => out.trial.references = Some(v.into()),
            "--start" => {
                out.trial.game = match v.as_str() {
                    "game" => true,
                    "capture" => false,
                    _ => bail!("--start attend capture ou game, reçu {v}"),
                };
            }
            _ => bail!(
                "option inconnue « {a} » ; options : --scenes, --size, --quality, --samples, --bounces, --frames, --settle, --set, --png, --json, --references, --start, --bake"
            ),
        }
    }
    let known = |s: &str| SCENES.contains(&s) || s.ends_with(".sescene");
    if let Some(s) = out.scenes.iter().find(|s| !known(s)) {
        bail!(
            "scène inconnue « {s} » ; scènes : {}, ou un fichier .sescene",
            SCENES.join(", ")
        );
    }
    Ok(out)
}

fn main() -> Result<()> {
    let args = args()?;
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../assets");
    for dir in [&args.png, &args.trial.references].into_iter().flatten() {
        std::fs::create_dir_all(dir)?;
    }
    let mut renderer = OffscreenRenderer::new(args.trial.size.0, args.trial.size.1)?;
    println!("GPU : {}", renderer.gpu().adapter_summary());
    let mut rows = Vec::new();
    println!("| Scène | Immobile | Mouvement | Grain | Lumière (ms) | Image (ms) |");
    println!("|---|---|---|---|---|---|");
    for scene in &args.scenes {
        let name = &scene_name(scene);
        let m = measure_scene(&mut renderer, &root, scene, &args.trial)?;
        if let Some(dir) = &args.png {
            for (suffix, image) in [
                ("reference", &m.truth),
                ("immobile", &m.still_image),
                ("mouvement", &m.moving_image),
            ] {
                let path = dir.join(format!("{name}_{suffix}.png"));
                std::fs::write(&path, image.to_png()?)
                    .with_context(|| path.display().to_string())?;
            }
        }
        println!(
            "| {name} | {:.3} | {:.3} | {:.3} | {:.2} | {:.2} |",
            m.still,
            m.moving,
            m.grain,
            m.light(),
            m.total
        );
        for (pass, ms) in m.passes.iter().filter(|(_, ms)| **ms >= 0.01) {
            println!("    {pass:<50} {ms:>8.3} ms");
        }
        rows.push(json!({
            "scene": name, "still": m.still, "moving": m.moving, "grain": m.grain,
            "light_ms": m.light(), "gpu_ms": m.total, "passes": m.passes,
        }));
    }
    if let Some(path) = &args.json {
        std::fs::write(path, serde_json::to_string_pretty(&rows)?)?;
    }
    Ok(())
}
