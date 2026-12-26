//! Qualité de l'image choisie dans l'éditeur, sans toucher ni au projet ni au jeu exporté.
//!
//! L'éditeur pose [`ViewQuality`] dans le monde ; le rendu le lit à chaque image. Pendant un
//! essai, l'image est celle d'un joueur qui choisit ce préréglage. Pour se promener dans la
//! scène, les effets coûteux réglés un à un par le créateur s'allègent aussi.

use se_core::Engine;
use se_ecs::prelude::Resource;
use se_ecs::{RenderQuality, RenderSettings};
use serde_json::{Map, Value};

/// Préréglage imposé à la vue de l'éditeur. Absent : la qualité du jeu.
#[derive(Resource, Debug, Clone, Copy, PartialEq, Eq)]
pub struct ViewQuality {
    /// Préréglage.
    pub quality: RenderQuality,
    /// Vrai pendant un essai, faux pour la vue de la scène.
    pub playing: bool,
}

/// Exécute `draw` avec la qualité du jeu : une capture montre ce que verra le joueur, quelle que
/// soit la vue. La simulation des liquides ne s'aperçoit de rien.
pub fn at_game_quality<T>(engine: &mut Engine, draw: impl FnOnce(&mut Engine) -> T) -> T {
    // Ni avec les réglages trouvés pour la machine du créateur.
    crate::auto_tune::without(engine, |engine| at_project_quality(engine, draw))
}

fn at_project_quality<T>(engine: &mut Engine, draw: impl FnOnce(&mut Engine) -> T) -> T {
    let Some(view) = engine.world.remove_resource::<ViewQuality>() else {
        return draw(engine);
    };
    let liquids = engine
        .world
        .get_resource::<se_liquid::LiquidDetail>()
        .copied();
    let drawn = draw(engine);
    engine.world.insert_resource(view);
    if let Some(liquids) = liquids {
        engine.world.insert_resource(liquids);
    }
    drawn
}

/// Réglages qui font l'allure de l'image, gardés tels quels.
const LOOK: [&str; 11] = [
    "light_scale",
    "display_effects",
    "tonemap",
    "exposure",
    "bloom",
    "color_grading",
    "vignette",
    "grain",
    "chromatic_aberration",
    "depth_of_field",
    "motion_blur",
];

/// Effets coûteux : le préréglage décide de leur finesse, le créateur de leur force et de leur
/// absence.
const COSTLY: [&str; 10] = [
    "ssao",
    "ssr",
    "shadows",
    "contact_shadows",
    "gi",
    "reflections",
    "lueur",
    "ray_tracing",
    "relief",
    "myriade",
];

/// Réglages de la scène avec un autre préréglage : ceux qu'aurait un joueur qui le choisit.
pub(crate) fn as_player(
    settings: Option<&RenderSettings>,
    quality: RenderQuality,
) -> RenderSettings {
    RenderSettings {
        quality: Some(quality),
        ..settings.cloned().unwrap_or_default()
    }
}

/// Réglages de la scène pour s'y promener : même allure, au coût du préréglage.
pub(crate) fn to_walk(settings: Option<&RenderSettings>, quality: RenderQuality) -> RenderSettings {
    let own = settings
        .and_then(|s| serde_json::to_value(s).ok())
        .unwrap_or_default();
    let mut kept = Map::new();
    for name in LOOK {
        if let Some(value) = own.get(name) {
            kept.insert(name.to_owned(), value.clone());
        }
    }
    for name in COSTLY {
        let Some(effect) = own.get(name) else {
            continue;
        };
        let mut part = Map::new();
        if effect.get("enabled") == Some(&Value::Bool(false)) {
            part.insert("enabled".to_owned(), Value::Bool(false));
        }
        if let Some(force) = effect.get("intensity") {
            part.insert("intensity".to_owned(), force.clone());
        }
        kept.insert(name.to_owned(), Value::Object(part));
    }
    let kept = serde_json::from_value(Value::Object(kept)).unwrap_or_default();
    as_player(Some(&kept), quality)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::view3d::resolve_post;
    use se_render::Quality;

    fn heavy() -> RenderSettings {
        serde_json::from_str(
            r#"{"quality": "ultra", "tonemap": "agx", "msaa": 4, "render_scale": 2.0,
                "bloom": {"intensity": 0.3}, "ssr": {"enabled": false},
                "shadows": {"resolution": 4096, "cascades": 4},
                "lueur": {"enabled": true, "intensity": 0.7, "cascades": 3},
                "ray_tracing": {"enabled": true, "path_tracing": true}}"#,
        )
        .unwrap()
    }

    #[test]
    fn walking_costs_no_more_than_the_preset_and_keeps_the_look() {
        let low = resolve_post(None, Quality::Low).unwrap();
        let walk = to_walk(Some(&heavy()), RenderQuality::Low);
        let post = resolve_post(Some(&walk), Quality::Ultra).unwrap();
        assert_eq!(post.quality, Quality::Low);
        assert_eq!(post.shadows, low.shadows);
        assert_eq!(post.ray_tracing, low.ray_tracing);
        assert_eq!((post.msaa, post.render_scale), (low.msaa, low.render_scale));
        assert_eq!(post.lueur.enabled, low.lueur.enabled);
        assert_eq!(post.tonemap, se_render::Tonemap::Agx);
        assert!((post.bloom.intensity - 0.3).abs() < 1e-6);
        assert!((post.lueur.intensity - 0.7).abs() < 1e-6);

        // Un effet que le créateur a coupé reste coupé, même en ultra.
        let walk = to_walk(Some(&heavy()), RenderQuality::Ultra);
        let post = resolve_post(Some(&walk), Quality::Low).unwrap();
        assert_eq!(post.quality, Quality::Ultra);
        assert!(!post.ssr.enabled);
        assert!(!post.ray_tracing.path_tracing);
    }

    #[test]
    fn a_trial_looks_like_a_player_choosing_the_preset() {
        let settings = as_player(Some(&heavy()), RenderQuality::Low);
        let post = resolve_post(Some(&settings), Quality::Ultra).unwrap();
        assert_eq!(post.quality, Quality::Low);
        assert_eq!(post.shadows.resolution, 4096);
        assert_eq!(
            to_walk(None, RenderQuality::Low),
            as_player(None, RenderQuality::Low)
        );
    }

    #[test]
    fn every_named_effect_exists() {
        for name in LOOK.iter().chain(&COSTLY) {
            let all = serde_json::to_value(se_render::PostSettings::preset(Quality::Low)).unwrap();
            assert!(all.get(name).is_some(), "{name}");
        }
    }
}
