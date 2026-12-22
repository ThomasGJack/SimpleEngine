//! Banc commun : l'éditeur piloté par ses outils MCP, sans fenêtre.
#![allow(dead_code, clippy::unwrap_used)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use editor::state::{EditorState, Severity};
use se_command::EntityId;
use se_mcp::ToolContent;
use serde_json::{Value, json};

/// Un dossier par banc : les tests d'un même modèle tournent en parallèle.
static NEXT: AtomicU32 = AtomicU32::new(0);

/// Éditeur sans fenêtre avec un projet créé dans un dossier temporaire.
pub struct Bench {
    pub state: EditorState,
    pub dir: PathBuf,
}

impl Bench {
    /// Projet créé depuis un modèle.
    pub fn new(template: &str) -> Self {
        let mut bench = Self::empty(template);
        let folder = bench.dir.clone();
        bench.tool(
            "create_project",
            json!({ "name": "Essai", "template": template, "folder": folder }),
        );
        bench
    }

    /// Copie d'un exemple du moteur.
    pub fn example(id: &str) -> Self {
        let mut bench = Self::empty(id);
        let folder = bench.dir.clone();
        bench.tool("open_example", json!({ "id": id, "folder": folder }));
        bench
    }

    /// Éditeur sans projet.
    pub fn empty(id: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "se_modele_{}_{}_{}",
            id.replace('-', "_"),
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut state = EditorState::new(dir.join("brouillon"), dir.join("mcp.toml")).unwrap();
        state.recent_file = dir.join("projets.json");
        Self { state, dir }
    }

    pub fn tool(&mut self, name: &str, args: Value) -> Vec<ToolContent> {
        self.state
            .run_tool(name, args)
            .unwrap_or_else(|e| panic!("{name} : {e}"))
    }

    pub fn named(&mut self, name: &str) -> EntityId {
        let world = &mut self.state.engine.world;
        let mut query = world.query::<(&se_ecs::Name, &EntityId)>();
        query
            .iter(world)
            .find(|(n, _)| n.0 == name)
            .map(|(_, id)| *id)
            .unwrap_or_else(|| panic!("entité « {name} » absente"))
    }

    pub fn component(&mut self, name: &str, component: &str) -> Value {
        let id = self.named(name);
        let entity = self.state.entity(id).unwrap();
        self.state
            .engine
            .registry
            .get(&self.state.engine.world, entity, component)
            .unwrap()
            .unwrap_or_else(|| panic!("« {name} » sans {component}"))
    }

    pub fn press(&mut self, actions: &[&str], ticks: u32) {
        self.tool(
            "press_action",
            json!({ "actions": actions, "ticks": ticks }),
        );
        self.state.update(std::time::Duration::ZERO);
        let errors: Vec<_> = self
            .state
            .console
            .iter()
            .filter(|l| l.severity == Severity::Error)
            .collect();
        assert!(errors.is_empty(), "{errors:?}");
    }

    /// Position d'une entité sur un axe.
    pub fn at(&mut self, name: &str, component: &str, axis: usize) -> f64 {
        self.component(name, component)["translation"][axis]
            .as_f64()
            .unwrap()
    }

    /// Marche jusqu'à `goal` sur un axe, avec l'action qui recule et celle qui avance.
    pub fn walk(&mut self, component: &str, axis: usize, goal: f64, back: &str, forward: &str) {
        for _ in 0..200 {
            let gap = goal - self.at("heros", component, axis);
            if gap.abs() < 0.4 {
                return;
            }
            self.press(&[if gap < 0.0 { back } else { forward }], 1);
        }
        panic!("le héros n'atteint pas {goal} sur l'axe {axis}");
    }

    /// Capture, écrite dans `SE_MODELES_CAPTURES` si la variable existe.
    pub fn capture(&mut self, name: &str) {
        let parts = self.tool("screenshot", json!({ "width": 960, "height": 540 }));
        let png = parts
            .iter()
            .find_map(|p| match p {
                ToolContent::Png(bytes) => Some(bytes),
                _ => None,
            })
            .unwrap();
        assert!(png.len() > 2_000, "image vide");
        if let Some(dir) = std::env::var_os("SE_MODELES_CAPTURES") {
            std::fs::write(PathBuf::from(dir).join(format!("{name}.png")), png).unwrap();
        }
    }
}

impl Drop for Bench {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
