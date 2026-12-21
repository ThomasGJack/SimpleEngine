//! Phase 82 : un graphe complet depuis un texte (île, forêt, labyrinthe, donjon sous la
//! montagne), déterministe ; aperçu de dessus écrit dans `SE_SHOT_DIR` s'il est donné.

#![allow(clippy::unwrap_used)]

use se_populate::default_kit;
use se_proc::{ProcGraph, ProcOp, StructurePlan, graph_from_text, preview_png, run_graph};

const TEXT: &str = "Île avec forêt, un labyrinthe et un donjon sous la montagne";

#[test]
fn island_with_forest_maze_and_dungeon_is_deterministic() {
    let kit = default_kit();
    let g = graph_from_text(TEXT, 82);
    let t0 = std::time::Instant::now();
    let a = run_graph(&g.graph, None, &kit).unwrap();
    println!("graphe exécuté en {:?}", t0.elapsed());
    for r in &a.reports {
        println!("{} ({:?}) : {}", r.id, r.op, r.summary);
    }
    let t = a.terrain.as_ref().unwrap();
    // Île : mer aux coins, terre au centre.
    let half = t.heights.size().x * 0.5 - 10.0;
    assert!(t.height_at(half, half) < t.water_level);
    // Labyrinthe sur la terre ferme, donjon sous la surface.
    let maze = a
        .structures
        .iter()
        .find(|s| matches!(s.plan, StructurePlan::Maze(..)))
        .unwrap();
    assert!(maze.origin.y > t.water_level);
    let dungeon = a
        .structures
        .iter()
        .find(|s| matches!(s.plan, StructurePlan::Dungeon(..)))
        .unwrap();
    if let StructurePlan::Dungeon(d, dims) = &dungeon.plan {
        assert!(d.solve().is_some(), "donjon soluble");
        let hall = a.marker("donjon.hall").unwrap();
        let top = dungeon.origin.y + dims.wall;
        assert!(
            top < t.height_at(hall.x, hall.z) - 5.0,
            "le donjon est sous terre"
        );
    }
    assert!(!a.tunnels.is_empty(), "tunnel d'accès");
    assert!(a.marker("labyrinthe.entrance").is_some());
    assert!(a.marker("donjon.entrance").is_some());
    assert!(a.plants.len() > 500, "{} plantes", a.plants.len());
    // Aucun arbre dans le labyrinthe.
    if let StructurePlan::Maze(m, dims) = &maze.plan {
        let (fx, fz) = dims.footprint(m);
        let inside = a.plants.iter().filter(|p| {
            p.position.x > maze.origin.x
                && p.position.x < maze.origin.x + fx
                && p.position.z > maze.origin.z
                && p.position.z < maze.origin.z + fz
        });
        assert_eq!(inside.count(), 0);
    }
    // Même graine → même monde ; autre graine → autre monde.
    let b = run_graph(&g.graph, None, &kit).unwrap();
    assert_eq!(a.fingerprint(), b.fingerprint());
    let other = run_graph(&graph_from_text(TEXT, 83).graph, None, &kit).unwrap();
    assert_ne!(a.fingerprint(), other.fingerprint());
    // Le graphe s'écrit et se relit (.seproc).
    let back = ProcGraph::from_json(&g.graph.to_json()).unwrap();
    assert_eq!(back, g.graph);
    assert_eq!(back.nodes[0].op, ProcOp::Terrain);

    let png = preview_png(&a, 1024);
    assert!(png.len() > 10_000);
    if let Ok(dir) = std::env::var("SE_SHOT_DIR") {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(format!("{dir}/semis_apercu.png"), &png).unwrap();
        std::fs::write(format!("{dir}/semis_ile.seproc"), g.graph.to_json()).unwrap();
    }
}

#[test]
fn readable_graph_errors() {
    let e = ProcGraph::from_json(r#"{"nodes": [{"id": "a", "op": "volcan"}]}"#).unwrap_err();
    assert!(e.to_string().contains("terrain, forest, maze"), "{e}");
    let e = ProcGraph::from_json(r#"{"nodes": [{"id": "a", "op": "maze", "inputs": ["b"]}]}"#)
        .unwrap_err();
    assert!(e.to_string().contains("« b » introuvable"), "{e}");
    let g = ProcGraph::from_json(r#"{"nodes": [{"id": "f", "op": "forest"}]}"#).unwrap();
    let e = run_graph(&g, None, &default_kit()).unwrap_err();
    assert!(e.to_string().contains("min"), "{e}");
    let g = ProcGraph::from_json(
        r#"{"nodes": [{"id": "r", "op": "rivers_roads", "params": {"rivers": 1}}]}"#,
    )
    .unwrap();
    let e = run_graph(&g, None, &default_kit()).unwrap_err();
    assert!(e.to_string().contains("terrain est nécessaire"), "{e}");
}
