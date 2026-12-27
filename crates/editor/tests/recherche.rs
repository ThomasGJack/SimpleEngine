//! Une IA trouve-t-elle le bon outil, et son logiciel accepte-t-il tous ceux de l'éditeur ?
//!
//! `recherche.txt` contient des demandes de créateurs, en français et en anglais, avec les outils
//! qui y répondent. L'un d'eux doit être parmi les cinq premiers de `find_tools`, le nombre que
//! montrent aussi les logiciels d'IA qui cherchent un outil eux-mêmes.

#![allow(clippy::unwrap_used)]

mod commun;

use commun::Bench;
use se_mcp::{TEXT_LIMIT, ToolContent};
use serde_json::{Value, json};

const REQUESTS: &str = include_str!("recherche.txt");
/// Part des demandes, en pour cent, dont la réponse est dans les cinq premiers outils.
const ENOUGH: usize = 90;

fn found(bench: &mut Bench, request: &str) -> Vec<String> {
    let answer = bench.tool("find_tools", json!({ "query": request }));
    let value = answer
        .iter()
        .find_map(|part| match part {
            ToolContent::Json(value) => Some(value.clone()),
            ToolContent::Text(text) => serde_json::from_str::<Value>(text).ok(),
            ToolContent::Png(_) => None,
        })
        .unwrap();
    value["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|tool| tool["name"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn a_request_finds_its_tool() {
    let mut bench = Bench::new("vide");
    let lines: Vec<Vec<&str>> = REQUESTS
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
        .map(|l| l.split('|').collect())
        .collect();
    for (column, language) in ["français", "anglais"].iter().enumerate() {
        let mut missed = Vec::new();
        for line in &lines {
            let tools = found(&mut bench, line[column]);
            let first = &tools[..tools.len().min(5)];
            let wanted: Vec<&str> = line[2].split(',').collect();
            if !first.iter().any(|t| wanted.iter().any(|w| t.contains(w))) {
                missed.push(format!("« {} » : {}", line[column], first.join(", ")));
            }
        }
        let score = 100 * (lines.len() - missed.len()) / lines.len();
        println!("{language} : {score} % de {} demandes", lines.len());
        println!("{}", missed.join("\n"));
        assert!(
            score >= ENOUGH,
            "{language} : {score} % au lieu de {ENOUGH} %\n{}",
            missed.join("\n")
        );
    }
}

/// Tous les outils servis, services du jeu ouverts compris.
#[test]
fn every_served_tool_reaches_the_ai_whole() {
    let bench = Bench::new("vide");
    let mut tools = se_mcp::all_tools(&bench.state.engine.world);
    tools.extend(editor::mcp_tools::editor_tool_defs());
    let wrong: Vec<String> = tools
        .iter()
        .flat_map(|tool| {
            se_mcp::problems(tool)
                .into_iter()
                .map(|p| format!("{} : {p}", tool.name))
        })
        .collect();
    assert!(
        wrong.is_empty(),
        "limite {TEXT_LIMIT}\n{}",
        wrong.join("\n")
    );
}
