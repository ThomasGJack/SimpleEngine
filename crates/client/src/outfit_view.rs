//! Tenue d'un personnage que la foule ne dessine plus : assis, en train de monter en voiture, tombé.
//!
//! Sa pose est alors calculée os par os et il passe par le chemin des modèles ordinaires, qui ne
//! connaît pas les couleurs par pièce de [`CrowdLook`]. Il reçoit donc une copie du modèle à ses
//! couleurs, nommée par [`PREFIX`] suivi de ce qui la décrit, comme les objets habillés de Patine.

use std::collections::HashSet;
use std::path::Path;

use se_ecs::CrowdLook;
use se_render::{ModelData, RenderError};
use serde::{Deserialize, Serialize};

/// Début du nom d'un modèle à la tenue d'un personnage.
pub(crate) const PREFIX: &str = "@tenue:";
/// Copies faites au plus dans une partie. Au-delà, une nouvelle tenue garde les couleurs du modèle.
const MOST: usize = 256;

#[derive(Serialize, Deserialize)]
struct Outfit {
    model: String,
    colors: [u32; 4],
}

/// Tenues déjà demandées.
#[derive(Default)]
pub(crate) struct Outfits(HashSet<String>);

impl Outfits {
    /// Nom du modèle `model` aux couleurs de `look`, ou `None` s'il garde les siennes.
    pub(crate) fn dressed(
        &mut self,
        assets: &Path,
        model: &str,
        look: &CrowdLook,
    ) -> Option<String> {
        let colors = (look.slots()).map(|c| c.map_or(0, se_render::pack_look_color));
        if colors == [0; 4] {
            return None;
        }
        let model = if model.starts_with('@') {
            model.to_owned()
        } else {
            let path = se_core::asset_path(assets, model);
            path.to_string_lossy().into_owned()
        };
        let text = serde_json::to_string(&Outfit { model, colors }).ok()?;
        let name = format!("{PREFIX}{text}");
        if !self.0.contains(&name) {
            if self.0.len() >= MOST {
                return None;
            }
            self.0.insert(name.clone());
        }
        Some(name)
    }
}

/// Charge un modèle à la tenue d'un personnage (`name` commence par [`PREFIX`]).
pub(crate) fn load(name: &str) -> Result<ModelData, RenderError> {
    let text = name.strip_prefix(PREFIX).unwrap_or(name);
    let outfit: Outfit = serde_json::from_str(text).map_err(|e| RenderError::Model {
        origin: "tenue d'un personnage".to_owned(),
        message: e.to_string(),
    })?;
    let mut model = crate::view3d::load_model_data(Path::new(&outfit.model))?;
    model.recolor(outfit.colors);
    Ok(model)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assets() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets")
    }

    #[test]
    fn a_seated_player_keeps_the_colour_of_their_shirt() {
        let look = CrowdLook {
            top: Some([1.0, 0.0, 0.0]),
            ..CrowdLook::default()
        };
        let mut outfits = Outfits::default();
        let person = "models/personnage.glb";
        let name = outfits.dressed(&assets(), person, &look).unwrap();
        let plain = crate::view3d::load_model_data(&assets().join(person)).unwrap();
        let worn = crate::view3d::load_model_data(Path::new(&name)).unwrap();
        let mut shirts = 0;
        for (before, after) in plain.materials.iter().zip(&worn.materials) {
            if se_render::look_slot_of(&after.name) == 2 {
                assert_eq!(after.base_color, [1.0, 0.0, 0.0, 1.0]);
                shirts += 1;
            } else {
                assert_eq!(after.base_color, before.base_color, "{}", after.name);
            }
        }
        assert!(shirts > 0, "aucune chemise dans {person}");
    }

    #[test]
    fn plain_looks_and_too_many_outfits_keep_the_model() {
        let mut outfits = Outfits::default();
        let plain = CrowdLook::default();
        assert_eq!(outfits.dressed(&assets(), "@cube", &plain), None);
        let look = |i: usize| CrowdLook {
            top: Some([i as f32 / 255.0, (i / 256) as f32, 0.0]),
            ..CrowdLook::default()
        };
        for i in 0..MOST {
            assert!(outfits.dressed(&assets(), "@cube", &look(i)).is_some());
        }
        assert_eq!(outfits.dressed(&assets(), "@cube", &look(MOST)), None);
        assert!(outfits.dressed(&assets(), "@cube", &look(0)).is_some());
    }
}
