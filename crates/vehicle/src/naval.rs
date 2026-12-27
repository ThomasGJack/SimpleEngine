//! Tableau de bord d'un bateau ou d'un sous-marin (phase 168) : flottaison, stabilité, eau
//! embarquée, profondeur. Les mêmes valeurs pour le MCP, les scripts et l'éditeur.

use std::sync::Arc;

use se_command::{Command, EntityId};
use se_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::ground::Ground;
use crate::machine::{Built, Core, Machine, breach_area, breach_of};
use crate::solid::WorldGround;
use crate::state::VehicleState;
use crate::workshop::edit::built_of;

/// Un compartiment étanche, de l'avant vers l'arrière.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Compartment {
    /// Volume (m³).
    pub volume_m3: f32,
    /// Eau dedans (%).
    pub water_percent: f32,
    /// Trou dans la coque (cm²).
    pub hole_cm2: f32,
}

/// Stabilité et flottaison du plan, sans avarie.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Stability {
    /// Tirant d'eau (m) ; absent, il coule.
    pub draft_m: Option<f32>,
    /// Franc-bord (m).
    pub freeboard_m: Option<f32>,
    /// Hauteur métacentrique (m) : négative, il chavire tout seul.
    pub metacentre_m: Option<f32>,
    /// Gîte (degrés) au-delà de laquelle il ne se redresse plus.
    pub capsize_deg: Option<f32>,
    /// Volume étanche (m³).
    pub displacement_m3: f32,
    /// Sous-marin : profondeur où la coque cède (m).
    pub crush_depth_m: Option<f32>,
    /// Sous-marin : assiette (degrés) en plongée à l'arrêt.
    pub dive_trim_deg: Option<f32>,
}

/// État à flot.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Naval {
    /// Plan.
    #[serde(flatten)]
    pub stability: Stability,
    /// Profondeur du centre de gravité (m) ; négative au-dessus de l'eau.
    pub depth_m: Option<f32>,
    /// Eau embarquée (kg).
    pub flooded_kg: f32,
    /// Compartiments.
    pub compartments: Vec<Compartment>,
    /// Ballasts pleins (%).
    pub ballast_percent: f32,
    /// Air comprimé restant (%).
    pub air_percent: f32,
}

fn hulled(built: &Built) -> Option<&Machine> {
    match &built.core {
        Core::Machine(m) => m.hull_bounds().map(|_| &**m),
        Core::Car(_) => None,
    }
}

/// Stabilité du plan `built` ; `None` sans coque.
#[must_use]
pub fn stability(built: &Built) -> Option<Stability> {
    let m = hulled(built)?;
    let hydro = m.hydro.as_ref();
    Some(Stability {
        draft_m: hydro.map(|h| h.draft),
        freeboard_m: hydro.map(|h| h.freeboard),
        metacentre_m: hydro.map(|h| h.metacentre),
        capsize_deg: m.capsize_angle(),
        displacement_m3: m.displacement(),
        crush_depth_m: m.crush(),
        dive_trim_deg: m.dive_trim(),
    })
}

/// État à flot de `built` ; `water` : niveau de l'eau à sa verticale. `None` sans coque.
#[must_use]
pub fn status(built: &Built, state: &VehicleState, water: Option<f32>) -> Option<Naval> {
    status_with(stability(built)?, built, state, water)
}

/// [`status`] quand la stabilité du plan est déjà connue : la calculer prend une milliseconde.
#[must_use]
pub fn status_with(
    stability: Stability,
    built: &Built,
    state: &VehicleState,
    water: Option<f32>,
) -> Option<Naval> {
    let m = hulled(built)?;
    let compartments = m
        .compartments()
        .zip(state.machine.water.iter().zip(&state.machine.breach))
        .map(|(volume, (water, breach))| Compartment {
            volume_m3: volume,
            water_percent: water * 100.0,
            hole_cm2: breach_area(*breach) * 1e4,
        })
        .collect();
    let centre = state.position + state.rotation() * m.cg;
    Some(Naval {
        stability,
        depth_m: water.map(|w| w - centre.y),
        flooded_kg: m.flooded(&state.machine.water),
        compartments,
        ballast_percent: state.machine.ballast * 100.0,
        air_percent: (1.0 - state.machine.air).clamp(0.0, 1.0) * 100.0,
    })
}

/// État à flot du véhicule `id` de la scène.
///
/// # Errors
/// Véhicule inconnu, ou sans coque.
pub fn status_of(world: &mut World, id: EntityId) -> Result<Naval, String> {
    let (built, state) = built_of(world, id)?;
    let level = WorldGround::new(world, None).water_level(state.position.x, state.position.z);
    status(&built, &state, level).ok_or_else(|| no_hull(id))
}

fn no_hull(id: EntityId) -> String {
    format!("le véhicule {id} n'a pas de coque : ajouter une pièce de sorte « hull »")
}

/// Perce, bouche, remplit ou vide un compartiment du véhicule `id`.
#[derive(Debug, Clone, Copy, PartialEq, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Damage {
    /// Compartiment, 0 à l'avant ; absent : tous.
    pub compartment: Option<usize>,
    /// Trou (cm²) ; 0 le bouche.
    pub hole_cm2: Option<f32>,
    /// Eau dedans (%).
    pub water_percent: Option<f32>,
}

/// Commande annulable qui applique `damage`.
///
/// # Errors
/// Véhicule sans coque, compartiment ou valeur hors limites.
pub fn damage_command(
    world: &mut World,
    id: EntityId,
    damage: Damage,
) -> Result<(Command, Arc<Built>, VehicleState), String> {
    let (built, mut state) = built_of(world, id)?;
    let count = hulled(&built)
        .ok_or_else(|| no_hull(id))?
        .compartments()
        .count();
    let range = match damage.compartment {
        None => 0..count,
        Some(i) if i < count => i..i + 1,
        Some(i) => {
            return Err(format!(
                "compartiment {i} introuvable : la coque en a {count}, numérotés de 0 (avant) à {} (arrière)",
                count.saturating_sub(1)
            ));
        }
    };
    let within = |name: &str, v: f32, most: f32| {
        if (0.0..=most).contains(&v) {
            Ok(v)
        } else {
            Err(format!("« {name} » = {v} hors limites (0 à {most})"))
        }
    };
    if let Some(hole) = damage.hole_cm2 {
        let breach = breach_of(within("hole_cm2", hole, 1e4)? / 1e4);
        state.machine.breach[range.clone()].fill(breach);
    }
    if let Some(water) = damage.water_percent {
        state.machine.water[range].fill(within("water_percent", water, 100.0)? / 100.0);
    }
    let command = Command::SetComponent {
        id,
        name: "VehicleState".into(),
        value: serde_json::to_value(state).map_err(|e| e.to_string())?,
    };
    Ok((command, built, state))
}
