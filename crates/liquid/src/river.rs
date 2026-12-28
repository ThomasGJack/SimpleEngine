//! Rivière d'un terrain calculée en jeu (phase 197) : ce qu'il faut poser dans la scène pour
//! qu'elle coule, et ses crues.

use glam::Vec2;
use se_ecs::{LiquidSource, SerializedComponents};
use se_terrain::Terrain;
use se_terrain::river::net::{Role, USUAL};
use serde_json::json;

/// Sources posées au plus : la tête, puis les plus gros affluents.
const SOURCES: usize = 6;
/// Rugosité du lit (Manning) : galets et berges herbues.
const ROUGHNESS: f32 = 0.04;
/// Accélération ordinaire du changement du sol : le cours tranquille ne creuse presque pas.
const WEAR: f32 = 1.0;

/// Case ordinaire (m) d'une rivière de `width` mètres : six par lit, entre 0,5 et 2 m.
#[must_use]
pub fn river_cell(width: f32) -> f32 {
    let wanted = (width / 6.0).clamp(0.5, 2.0);
    // Une puissance de deux : les cases tombent sur les points du terrain.
    [2.0, 1.0, 0.5]
        .into_iter()
        .find(|cell| *cell <= wanted * 1.2)
        .unwrap_or(0.5)
}

/// Composants à créer pour faire couler la rivière confiée au jeu par `Terrain::make_live` : une
/// étendue et ses sources, avec le nom de chacune.
///
/// # Errors
/// Aucune rivière n'est confiée au jeu.
pub fn river_pieces(terrain: &Terrain) -> Result<Vec<(String, SerializedComponents)>, String> {
    let missing = || "ce terrain n'a pas de rivière calculée en jeu".to_owned();
    let live = terrain.live.ok_or_else(missing)?;
    let bed = (terrain.splines.iter())
        .find_map(|s| {
            let bed = s.bed.as_ref().filter(|b| b.role == Role::Main)?;
            Some((s, bed))
        })
        .ok_or_else(missing)?;
    let (spline, bed) = bed;
    let from = bed.live_from.ok_or_else(missing)? as usize;
    let (min, max) = (Vec2::from(live.min), Vec2::from(live.max));
    let (middle, size) = ((min + max) * 0.5, max - min);
    let level = json!({ "level": terrain.water_level });
    let place = |at: Vec2, y: f32| json!({ "translation": [at.x, y, at.y] });
    let mut out = Vec::new();
    let mut flow = SerializedComponents::new();
    flow.insert(
        "LiquidFlow".to_owned(),
        json!({
            "size": size.to_array(),
            "cell": river_cell(spline.width),
            "river": true,
            "edges": [level.clone(), level.clone(), level.clone(), level],
            "roughness": ROUGHNESS,
            "erosion": WEAR,
        }),
    );
    flow.insert("Transform3d".to_owned(), place(middle, 0.0));
    out.push(("rivière".to_owned(), flow));

    // Le débit monte à chaque affluent : une source là où il monte le plus, par tronçon.
    let last = bed.flows.len().saturating_sub(1);
    let head = (from + 1).min(last);
    let mut springs = vec![(head, bed.flows[head])];
    let reach = last.saturating_sub(head);
    for part in 0..SOURCES - 1 {
        let (a, b) = (
            head + reach * part / (SOURCES - 1),
            head + reach * (part + 1) / (SOURCES - 1),
        );
        let gain = bed.flows[b] - bed.flows[a];
        let jump = (a + 1..=b).max_by(|i, j| {
            let rise = |k: usize| bed.flows[k] - bed.flows[k - 1];
            rise(*i).total_cmp(&rise(*j)).then(j.cmp(i))
        });
        if let Some(k) = jump.filter(|_| gain > 0.02 * bed.flows[last]) {
            springs.push((k, gain));
        }
    }
    for (rank, (k, bankfull)) in springs.into_iter().enumerate() {
        let mut source = LiquidSource::new(bankfull * USUAL);
        source.radius = (bed.half_width(k) * 0.6).max(river_cell(spline.width));
        let name = if rank == 0 {
            "source de la rivière".to_owned()
        } else {
            format!("affluent {rank}")
        };
        let mut parts = SerializedComponents::new();
        let value = serde_json::to_value(&source).map_err(|e| e.to_string())?;
        parts.insert("LiquidSource".to_owned(), value);
        let at = Vec2::from(spline.points[k]);
        parts.insert("Transform3d".to_owned(), place(at, bed.water[k]));
        out.push((name, parts));
    }
    Ok(out)
}
