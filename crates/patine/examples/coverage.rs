//! Combien de nœuds de la bibliothèque et de fichiers `.ptex` SE sait-il calculer ?
//!
//! `cargo run -p se_patine --example coverage -- [dossier de .ptex] [mot]`

use se_patine::graph::Graph;
use se_patine::library::library;
use se_patine::program::Program;
use serde_json::json;

fn main() {
    let mut args = std::env::args().skip(1);
    let folder = args.next();
    let only = args.next();
    let mut failures = 0;
    let mut total = 0;
    for name in library().names() {
        if only.as_ref().is_some_and(|o| !name.contains(o.as_str())) {
            continue;
        }
        for linked in [false, true] {
            let graph = match node_graph(name, linked) {
                Ok(graph) => graph,
                Err(error) => {
                    println!("{name} : {error}");
                    failures += 1;
                    continue;
                }
            };
            let Some(id) = graph.find("tested") else {
                continue;
            };
            for output in 0..graph.outputs(id).len() {
                total += 1;
                let result = Program::preview(&graph, (id, output)).and_then(|program| {
                    for warning in program.warnings.iter().filter(|_| linked) {
                        println!("-- {name} : {warning}");
                    }
                    for pass in program.passes() {
                        se_patine::gpu::check(pass)?;
                    }
                    Ok(())
                });
                if let Err(error) = result {
                    failures += 1;
                    println!(
                        "== {name}[{output}] relié={linked} : {}",
                        error.to_string().chars().take(700).collect::<String>()
                    );
                }
            }
        }
    }
    println!("{} sorties de nœuds, {failures} refusées", total);
    let Some(folder) = folder else { return };
    let Ok(files) = std::fs::read_dir(folder) else {
        return;
    };
    let (mut ok, mut all) = (0, 0);
    for file in files
        .flatten()
        .filter(|f| f.path().extension().is_some_and(|e| e == "ptex"))
    {
        all += 1;
        let name = file.file_name().to_string_lossy().into_owned();
        let text = std::fs::read_to_string(file.path()).unwrap_or_default();
        let result = serde_json::from_str::<serde_json::Value>(&text)
            .map_err(|e| se_patine::PatineError::File(e.to_string()))
            .and_then(|data| Graph::load(&data))
            .and_then(|graph| Program::material(&graph))
            .and_then(|program| {
                for warning in &program.warnings {
                    println!("-- {name} : {warning}");
                }
                for pass in program.passes() {
                    se_patine::gpu::check(pass)?;
                }
                Ok(())
            });
        match result {
            Ok(()) => ok += 1,
            Err(error) => println!(
                "== {name} : {}",
                error.to_string().chars().take(900).collect::<String>()
            ),
        }
    }
    println!("{ok} fichiers .ptex sur {all}");
}

/// Un graphe avec ce nœud, seul ou avec toutes ses entrées reliées.
fn node_graph(name: &str, linked: bool) -> Result<Graph, se_patine::PatineError> {
    let alone = Graph::load(&json!({ "nodes": [{ "type": name, "name": "tested" }] }))?;
    if !linked {
        return Ok(alone);
    }
    let mut nodes = vec![
        json!({ "type": name, "name": "tested" }),
        json!({ "type": "perlin", "name": "noise" }),
        json!({ "type": "buffer", "name": "stored", "version": 2, "parameters": { "size": 8 } }),
        json!({ "type": "sdcircle", "name": "sdf2d" }),
        json!({ "type": "sdf3d_sphere", "name": "sdf3d" }),
        json!({ "type": "tex3d_fbm_3", "name": "tex3d" }),
        json!({ "type": "fill2", "name": "fill" }),
    ];
    let mut links = vec![
        json!(["noise", 0, "stored", 0]),
        json!(["noise", 0, "fill", 0]),
    ];
    let id = alone.find("tested").unwrap_or(0);
    for (i, input) in alone.inputs(id).iter().enumerate() {
        let from = match input.kind.as_str() {
            "sdf2d" => "sdf2d",
            "sdf3d" | "sdf3dc" => "sdf3d",
            "tex3d" | "tex3d_gs" => "tex3d",
            "fill" => "fill",
            "v4v4" => continue,
            _ => "stored",
        };
        links.push(json!([from, 0, "tested", i]));
    }
    nodes.retain(|n| {
        links.iter().any(|l| l[0] == n["name"] || l[2] == n["name"]) || n["name"] == "tested"
    });
    Graph::load(&json!({ "nodes": nodes, "connections": links }))
}
