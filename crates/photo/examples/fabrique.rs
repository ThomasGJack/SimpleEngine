//! Toute la chaîne, comme dans l'éditeur : `fabrique <modèles> "<taille ou ->" <photo>…`.
//! Télécharge d'abord les modèles absents (2,2 Go), depuis `SE_MIROIR=http://…` s'il est donné.

use anyhow::Context;
use se_photo::fetch::{Model, Store};
use se_photo::maker::{Ask, make, scale_from_text};

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let mut store = Store::new(args.next().context("dossier des modèles")?);
    let scale = args.next().filter(|s| s != "-");
    if let Ok(m) = std::env::var("SE_MIROIR") {
        store = store.mirror(m);
    }
    for model in Model::ALL {
        if !store.has(model) {
            eprintln!(
                "téléchargement : {} ({} Mo)",
                model.id(),
                model.bytes() / 1_000_000
            );
            store.fetch(model, &mut |_| true)?;
        }
    }
    let photos = args
        .map(|p| Ok((p.clone(), std::fs::read(&p).with_context(|| p.clone())?)))
        .collect::<anyhow::Result<Vec<_>>>()?;
    let ask = Ask {
        photos,
        cutouts: Vec::new(),
        scale: scale.map(|s| scale_from_text(&s)).transpose()?,
        material: None,
        hollow: None,
        triangles: 6000,
        texture: 1024,
        lods: 2,
    };
    let clock = std::time::Instant::now();
    let mut last = String::new();
    let made = make(
        &ask,
        &store,
        se_matter::Library::builtin()?,
        &mut |what, v| {
            if last != what {
                eprintln!(
                    "{:6.1} s  {:3.0} %  {what}",
                    clock.elapsed().as_secs_f32(),
                    v * 100.0
                );
                last = what.to_owned();
            }
            true
        },
    )?;
    let s = made.object.size;
    println!(
        "{:.3} x {:.3} x {:.3} m ; {} ; {} ; {:.3} kg ; {} ; {:.0} s\n{}",
        s.length,
        s.width,
        s.height,
        made.kind.as_ref().map_or("?", |k| &k.id),
        made.material,
        made.mass,
        made.machine,
        clock.elapsed().as_secs_f32(),
        made.object.notes.join("\n")
    );
    if let Some(seen) = &made.seen {
        println!("{:?}", seen.warnings);
    }
    Ok(())
}
