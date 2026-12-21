//! Texte libre (français ou anglais) → graphe Semis.
//!
//! « île avec forêt, un labyrinthe et un donjon sous la montagne » donne un graphe terrain
//! (île à montagne) → donjon sous la montagne (tunnel d'accès) → labyrinthe sur un replat →
//! chemins entre la plage, le labyrinthe et le donjon → forêt autour. La lecture est
//! déterministe (mots-clés) ; le graphe est rendu à l'IA, qui peut le corriger et le relancer
//! avec `proc_graph_run`.

use serde_json::{Value, json};

use crate::graph::{GRAPH_VERSION, ProcGraph, ProcNode, ProcOp};

/// Résultat de la lecture d'un texte.
#[derive(Debug, Clone, PartialEq)]
pub struct TextGraph {
    /// Graphe obtenu.
    pub graph: ProcGraph,
    /// Ce qui a été compris (une phrase par élément).
    pub understood: Vec<String>,
}

fn has(text: &str, words: &[&str]) -> bool {
    words.iter().any(|w| text.contains(w))
}

/// Nombre qui précède un des mots (« 3 étages » → 3).
fn number_before(text: &str, words: &[&str]) -> Option<usize> {
    for w in words {
        if let Some(i) = text.find(w) {
            let before: String = text[..i]
                .trim_end()
                .chars()
                .rev()
                .take_while(char::is_ascii_digit)
                .collect();
            let n: String = before.chars().rev().collect();
            if let Ok(v) = n.parse() {
                return Some(v);
            }
        }
    }
    None
}

/// Taille en mètres (« 2 km », « 800 m »).
fn size_of(text: &str) -> Option<f32> {
    let words: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || c == ',' || c == '×' || c == 'x')
        .filter(|w| !w.is_empty())
        .collect();
    for (i, w) in words.iter().enumerate() {
        let (num, unit) = match w.find(|c: char| !(c.is_ascii_digit() || c == '.')) {
            Some(k) if k > 0 => (&w[..k], &w[k..]),
            None => (*w, words.get(i + 1).copied().unwrap_or("")),
            _ => continue,
        };
        let Ok(v) = num.parse::<f32>() else { continue };
        match unit {
            "km" => return Some(v * 1000.0),
            "m" | "mètres" | "metres" | "meters" if v >= 100.0 => return Some(v),
            _ => {}
        }
    }
    None
}

fn node(id: &str, op: ProcOp, params: Value, pos: [f32; 2]) -> ProcNode {
    ProcNode {
        id: id.to_owned(),
        op,
        inputs: Vec::new(),
        params,
        seed: None,
        editor_pos: Some(pos),
    }
}

/// Lit un texte et construit le graphe correspondant.
#[must_use]
#[allow(clippy::too_many_lines)]
pub fn graph_from_text(text: &str, seed: u64) -> TextGraph {
    let t = text.to_lowercase();
    let mut understood = Vec::new();
    let mut nodes = Vec::new();
    let mut col = 0.0;
    // Disposition en zigzag pour l'éditeur visuel.
    let mut next_pos = || {
        col += 1.0;
        [
            col * 180.0 - 180.0,
            if (col as i32) % 2 == 0 { 115.0 } else { 35.0 },
        ]
    };

    let island = has(
        &t,
        &["île", "ile ", "ile,", "ilot", "îlot", "island", "archipel"],
    );
    let mountain = has(
        &t,
        &["montagne", "mont ", "sommet", "volcan", "mountain", "peak"],
    );
    let canyon = has(&t, &["canyon", "gorge"]);
    let plains = has(&t, &["plaine", "prairie", "plain", "meadow"]);
    let lake = has(&t, &["lac", "étang", "lake", "pond"]);
    let two_d = has(
        &t,
        &[
            "2d",
            "plateforme",
            "platformer",
            "platform",
            "tilemap",
            "vue de dessus",
            "top-down",
        ],
    );
    let maze = has(&t, &["labyrinthe", "dédale", "maze", "labyrinth"]);
    let dungeon = has(&t, &["donjon", "crypte", "catacombe", "dungeon", "crypt"]);
    let caves = has(&t, &["grotte", "caverne", "cave"]);
    let forest = has(
        &t,
        &[
            "forêt", "foret", "bois", "arbres", "forest", "woods", "trees", "jungle",
        ],
    );
    let rivers = has(
        &t,
        &[
            "rivière", "riviere", "fleuve", "ruisseau", "river", "stream",
        ],
    );
    let roads = has(&t, &["route", "chemin", "sentier", "road", "path", "trail"]);
    let village = has(&t, &["village", "hameau", "bourg", "town", "hamlet"]);
    let size = size_of(&t);
    let three_d = island
        || mountain
        || canyon
        || plains
        || lake
        || forest
        || rivers
        || village
        || (!two_d && (dungeon || caves || maze));

    if two_d && !three_d {
        let kind = if maze {
            "maze"
        } else if caves {
            "caves"
        } else if dungeon {
            "dungeon"
        } else {
            "platformer"
        };
        let difficulty = if has(&t, &["difficile", "dur", "hard"]) {
            0.9
        } else if has(&t, &["facile", "easy"]) {
            0.2
        } else {
            0.5
        };
        understood.push(format!("niveau 2D « {kind} » (difficulté {difficulty})"));
        nodes.push(node(
            "niveau",
            ProcOp::Level2d,
            json!({ "kind": kind, "width": if kind == "platformer" { 120 } else { 48 }, "height": if kind == "platformer" { 24 } else { 32 }, "difficulty": difficulty }),
            next_pos(),
        ));
        return TextGraph {
            graph: ProcGraph {
                version: GRAPH_VERSION,
                name: "semis".to_owned(),
                seed,
                base_terrain: None,
                nodes,
            },
            understood,
        };
    }

    // Terrain.
    let kind = if island {
        "island"
    } else if canyon {
        "canyon"
    } else if mountain {
        "mountains"
    } else {
        "plains"
    };
    let side = size
        .unwrap_or(if island { 1024.0 } else { 1536.0 })
        .clamp(256.0, 4096.0);
    let resolution = if side > 2048.0 { 4.0 } else { 2.0 };
    understood.push(format!(
        "terrain « {kind} » de {side:.0} × {side:.0} m{}{}",
        if island && mountain {
            ", montagne centrale"
        } else {
            ""
        },
        if lake { ", lac" } else { "" }
    ));
    nodes.push(node(
        "terrain",
        ProcOp::Terrain,
        json!({ "kind": kind, "size": side, "resolution": resolution, "mountain": mountain || !island, "lake": lake }),
        next_pos(),
    ));
    if rivers {
        understood.push("2 rivières descendant des hauteurs".to_owned());
        nodes.push(node(
            "rivieres",
            ProcOp::RiversRoads,
            json!({ "rivers": 2 }),
            next_pos(),
        ));
    }
    if caves {
        understood.push("réseau de grottes (3 entrées)".to_owned());
        nodes.push(node(
            "grottes",
            ProcOp::Caves,
            json!({ "count": 3, "branches": 2 }),
            next_pos(),
        ));
    }
    let mut points: Vec<&str> = Vec::new();
    if dungeon {
        let under = has(
            &t,
            &[
                "sous la montagne",
                "sous le mont",
                "sous terre",
                "souterrain",
                "under the mountain",
                "beneath",
                "underground",
            ],
        ) || (mountain && island);
        let floors = number_before(&t, &["étages", "etages", "niveaux", "floors", "levels"])
            .unwrap_or(2)
            .clamp(1, 6);
        let keys = if has(&t, &["sans clé", "no key"]) {
            0
        } else {
            2
        };
        understood.push(format!(
            "donjon de {floors} étage(s) avec {keys} clé(s){}",
            if under {
                ", sous la montagne avec un tunnel d'accès"
            } else {
                ""
            }
        ));
        nodes.push(node(
            "donjon",
            ProcOp::Dungeon,
            json!({ "at": if under && (mountain || island) { "under_mountain" } else { "auto" }, "floors": floors, "keys": keys, "width": 44, "depth": 44 }),
            next_pos(),
        ));
        points.push("donjon.entrance");
    }
    if maze {
        let difficulty = if has(&t, &["difficile", "hard", "géant", "geant", "giant"]) {
            0.9
        } else if has(&t, &["facile", "easy", "petit"]) {
            0.25
        } else {
            0.6
        };
        let levels = if has(&t, &["3d", "étages", "niveaux", "levels", "multi"]) && !dungeon {
            2
        } else {
            1
        };
        let style = if has(&t, &["pierre", "stone", "mur"]) {
            "stone"
        } else {
            "hedge"
        };
        understood.push(format!(
            "labyrinthe de {style} 19 × 19 (difficulté {difficulty}{}) sur un replat",
            if levels > 1 { ", 2 étages" } else { "" }
        ));
        nodes.push(node(
            "labyrinthe",
            ProcOp::Maze,
            json!({ "width": 19, "height": 19, "levels": levels, "difficulty": difficulty, "exits": 1, "style": style, "at": "auto" }),
            next_pos(),
        ));
        points.insert(0, "labyrinthe.entrance");
    }
    if village {
        understood.push("village d'environ 70 m de rayon sur un endroit plat".to_owned());
        nodes.push(node(
            "village",
            ProcOp::Village,
            json!({ "radius": 70 }),
            next_pos(),
        ));
        points.insert(0, "village.center");
    }
    if (roads || points.len() >= 2) && !points.is_empty() {
        let mut line: Vec<Value> = Vec::new();
        if island {
            line.push(json!("coast"));
        }
        line.extend(points.iter().map(|p| json!(p)));
        if line.len() >= 2 {
            understood.push(format!(
                "chemin reliant {}",
                line.iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join(" → ")
            ));
            nodes.push(node(
                "chemins",
                ProcOp::RiversRoads,
                json!({ "roads": [line], "road_width": 4 }),
                next_pos(),
            ));
        }
    }
    if forest || island {
        let essence = if has(&t, &["sapin", "conif", "pin", "pine", "conifer", "taïga"]) {
            "conifer"
        } else if has(
            &t,
            &["chêne", "chene", "feuillu", "oak", "broadleaf", "hêtre"],
        ) {
            "broadleaf"
        } else {
            "mixed"
        };
        let density = if has(&t, &["dense", "épaisse", "touffue", "thick"]) {
            0.9
        } else if has(&t, &["clairsemée", "sparse"]) {
            0.35
        } else {
            0.6
        };
        let clearings = if has(&t, &["clairière", "clairiere", "clearing"]) {
            4
        } else {
            2
        };
        understood.push(format!(
            "forêt {essence} (densité {density}, {clearings} clairières, lisières)"
        ));
        nodes.push(node(
            "foret",
            ProcOp::Forest,
            json!({ "essence": essence, "density": density, "clearings": clearings, "edge": 12 }),
            next_pos(),
        ));
    }
    TextGraph {
        graph: ProcGraph {
            version: GRAPH_VERSION,
            name: "semis".to_owned(),
            seed,
            base_terrain: None,
            nodes,
        },
        understood,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_validation_sentence() {
        let g = graph_from_text(
            "Île avec forêt, un labyrinthe et un donjon sous la montagne",
            7,
        );
        let ops: Vec<ProcOp> = g.graph.nodes.iter().map(|n| n.op).collect();
        assert_eq!(
            ops,
            [
                ProcOp::Terrain,
                ProcOp::Dungeon,
                ProcOp::Maze,
                ProcOp::RiversRoads,
                ProcOp::Forest
            ]
        );
        assert_eq!(g.graph.nodes[1].params["at"], "under_mountain");
        assert_eq!(g.graph.nodes[0].params["kind"], "island");
        g.graph.validate().unwrap();
    }

    #[test]
    fn reads_sizes_and_2d() {
        assert_eq!(size_of("une île de 2 km"), Some(2000.0));
        assert_eq!(size_of("zone 800 m de côté"), Some(800.0));
        let g = graph_from_text("niveau de plateforme 2D difficile", 1);
        assert_eq!(g.graph.nodes[0].op, ProcOp::Level2d);
        assert_eq!(g.graph.nodes[0].params["kind"], "platformer");
    }
}
