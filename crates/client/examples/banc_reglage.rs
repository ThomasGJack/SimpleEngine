//! Banc de la phase 175 : réglage automatique contre préréglages, sur plusieurs scènes.
//!
//! ```text
//! cargo run --release -p client --example banc_reglage -- --fps 60 --size 3840x2160 --out mesures.json
//! ```
//!
//! Chaque scène est réglée deux fois de suite, comme un joueur qui relance le réglage, puis une
//! troisième fois sans rien savoir des deux premières. Le premier résultat et les quatre
//! préréglages sont ensuite mesurés à nouveau, à part : la recherche ne se juge pas elle-même.
//! Options : `--scenes a,b`, `--seconds 90`, `--assets dossier`.

use std::path::PathBuf;
use std::time::Instant;

use anyhow::{Context, Result, bail};
use client::auto_tune::bench::{Bench, Stage, Times};
use client::auto_tune::knobs::{Choice, PRESETS, Space};
use client::auto_tune::search::VERIFIED;
use client::auto_tune::{AutoTuner, Tuned};
use client::view3d::SceneModels;
use se_core::Engine;
use se_ecs::{AutoTune, RenderSettings, TuneRequest};
use se_render::OffscreenRenderer;
use serde_json::{Value, json};

const SCENES: &str = "scenes/monde3d.sescene,scenes/foret.sescene,\
    scenes/lumiere/rue_mouillee_nuit.sescene,scenes/lumiere/marche_de_nuit.sescene,\
    scenes/lumiere/piece_fenetre.sescene";

struct Options {
    assets: PathBuf,
    scenes: Vec<String>,
    request: TuneRequest,
    size: (u32, u32),
    out: Option<PathBuf>,
}

fn options() -> Result<Options> {
    let mut out = Options {
        assets: PathBuf::from("assets"),
        scenes: SCENES.split(',').map(str::to_owned).collect(),
        request: TuneRequest::default(),
        size: (1920, 1080),
        out: None,
    };
    let mut args = std::env::args().skip(1);
    while let Some(name) = args.next() {
        let value = args
            .next()
            .with_context(|| format!("{name} : valeur manquante"))?;
        match name.as_str() {
            "--assets" => out.assets = value.into(),
            "--scenes" => out.scenes = value.split(',').map(str::to_owned).collect(),
            "--fps" => out.request.fps = value.parse()?,
            "--seconds" => out.request.seconds = value.parse()?,
            "--out" => out.out = Some(value.into()),
            "--size" => {
                let (w, h) = value.split_once('x').context("--size LARGEURxHAUTEUR")?;
                out.size = (w.parse()?, h.parse()?);
            }
            _ => bail!("option {name} inconnue ; --assets --scenes --fps --seconds --size --out"),
        }
    }
    out.request.size = Some(out.size);
    Ok(out)
}

fn open(options: &Options, scene: &str) -> Result<Engine> {
    let mut engine = Engine::new(20.0)?;
    se_physics::register_physics_components(&mut engine.registry)?;
    se_physics::register_physics3d_components(&mut engine.registry)?;
    se_script::register_script_component(&mut engine.registry)?;
    let path = options.assets.join(scene);
    engine.load_scene(&path)?;
    se_script_api::start_scenes(
        &mut engine.world,
        &engine.registry,
        &options.assets,
        Some(&path),
        None,
    );
    Ok(engine)
}

/// Une recherche, depuis rien ou depuis ce qui était gardé. Renvoie son résultat, sa durée (s)
/// et ce qu'elle garde.
fn search(options: &Options, scene: &str, kept: Option<Tuned>) -> Result<(Value, f32, Tuned)> {
    let mut engine = open(options, scene)?;
    let mut tuner = AutoTuner::new(&mut engine.world, &options.assets);
    if let Some(kept) = kept {
        engine.world.insert_resource(kept);
    }
    let started = Instant::now();
    (engine.world.resource_mut::<AutoTune>())
        .ask(options.request.clone())
        .map_err(anyhow::Error::msg)?;
    while tuner.called(&engine.world) {
        tuner.step(&mut engine, None);
    }
    let report = (engine.world.resource::<AutoTune>().report.clone())
        .context("aucun résultat")?
        .map_err(anyhow::Error::msg)?;
    let seconds = started.elapsed().as_secs_f32();
    let kept = (engine.world.remove_resource::<Tuned>()).context("rien n'a été gardé")?;
    Ok((report["scenes"][0].clone(), seconds, kept))
}

/// Mesure à part les préréglages et les réglages trouvés : temps d'une image (ms), écart à l'ultra.
fn judge(
    options: &Options,
    scene: &str,
    found: &RenderSettings,
) -> Result<Vec<(String, Times, f32)>> {
    let mut engine = open(options, scene)?;
    let mut renderer = OffscreenRenderer::new(options.size.0, options.size.1)?;
    let mut models = SceneModels::new(options.assets.clone());
    let mut stage = Stage {
        renderer: &mut renderer,
        engine: &mut engine,
        models: &mut models,
    };
    let (creator, advanced) = stage.creator();
    let error = anyhow::Error::msg;
    let space = (Space::new(&creator, false).map_err(error)?).with_advanced(advanced);
    let bench = Bench::new(&mut stage, &space, options.size, &[], false, true).map_err(error)?;
    let mut choices: Vec<(String, Choice)> = (0..4)
        .map(|i| (PRESETS[i].0.name().to_owned(), space.preset(i)))
        .collect();
    let found = space.find(found).context("réglage trouvé illisible")?;
    choices.push(("réglé".to_owned(), found));
    let mut out = Vec::new();
    for (name, choice) in choices {
        let (mut ms, mut gap) = (Times::default(), 0.0);
        for view in 0..bench.views.len() {
            gap += (bench.shoot(&mut stage, &space, &choice, view))
                .and_then(|mut s| s.gap())
                .map_err(error)?;
            let times = (bench.verify(&mut stage, &space, &choice, view)).map_err(error)?;
            if times.frame() > ms.frame() {
                ms = times;
            }
        }
        out.push((name, ms, gap / bench.views.len() as f32));
    }
    Ok(out)
}

fn main() -> Result<()> {
    let options = options()?;
    let limit = 1000.0 / options.request.fps;
    println!(
        "{} images par seconde ({limit:.2} ms) en {} × {}",
        options.request.fps, options.size.0, options.size.1
    );
    let mut all = Vec::new();
    for scene in &options.scenes {
        println!("\n{scene}");
        let (first, seconds, kept) = search(&options, scene, None)?;
        // Ce que donne le même bouton, pressé une deuxième fois.
        let (second, again, _) = search(&options, scene, Some(kept))?;
        // Bien plus sévère : une autre recherche qui ne sait rien de la première.
        let (blind, blind_seconds, _) = search(&options, scene, None)?;
        let ms = |v: &Value| v["frame_ms"].as_f64().unwrap_or(f64::NAN) as f32;
        let same = (ms(&first) / ms(&second) - 1.0).abs();
        let same_blind = (ms(&first) / ms(&blind) - 1.0).abs();
        for line in first["why"].as_array().into_iter().flatten() {
            println!("  {}", line.as_str().unwrap_or_default());
        }
        let settings: RenderSettings = serde_json::from_value(first["settings"].clone())?;
        let table = judge(&options, scene, &settings)?;
        for (name, ms, gap) in &table {
            let short = (first["presets"][name]["ms"].as_f64())
                .or(first["frame_ms"].as_f64())
                .unwrap_or(0.0);
            println!(
                "  {name:<8} {:>7.2} ms (carte {:.2}, processeur {:.2}, recherche {short:.2})   \
                 écart {gap:.4}",
                ms.frame(),
                ms.gpu,
                ms.cpu
            );
        }
        let (tuned, presets) = table.split_last().context("aucune mesure")?;
        let best = (presets.iter())
            .filter(|p| p.1.frame() <= limit * VERIFIED)
            .min_by(|a, b| a.2.total_cmp(&b.2));
        // L'ultra tient : il n'y a rien à gagner.
        let gain = best.map(|b| if b.2 < 1e-3 { 0.0 } else { 1.0 - tuned.2 / b.2 });
        println!(
            "  recherches : {seconds:.0} s et {again:.0} s, {} et {} essais, cadences à {:.1} % près \
             ({:.1} % en repartant de rien, {blind_seconds:.0} s) ; {}",
            first["tried"],
            second["tried"],
            same * 100.0,
            same_blind * 100.0,
            match (best, gain) {
                (Some(b), Some(gain)) => format!(
                    "{} {} ; écart plus faible de {:.0} % que « {} »",
                    if tuned.1.frame() <= limit {
                        "cadence tenue"
                    } else {
                        "CADENCE NON TENUE"
                    },
                    format_args!("({:.2} ms)", tuned.1.frame()),
                    gain * 100.0,
                    b.0
                ),
                _ => "aucun préréglage ne tient la cadence".to_owned(),
            }
        );
        all.push(json!({
            "scene": scene, "seconds": [seconds, again, blind_seconds], "same": same,
            "same_blind": same_blind, "first": first, "second": second, "blind": blind, "gain": gain,
            "judged": table.iter()
                .map(|(name, ms, gap)| json!({ "name": name, "ms": ms.frame(), "gap": gap }))
                .collect::<Vec<_>>(),
        }));
    }
    if let Some(path) = &options.out {
        std::fs::write(path, serde_json::to_string_pretty(&all)?)?;
        println!("\n{}", path.display());
    }
    Ok(())
}
