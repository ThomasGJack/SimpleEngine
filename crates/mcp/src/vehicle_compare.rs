//! Avions et bateaux face aux essais réels par MCP : `vehicle_compare` renvoie la table des
//! écarts et une image où les trajectoires sont superposées.

use se_vehicle::machine::reference::{Comparison, Overlay, Subject};
use se_vehicle::workshop::example;
use se_vehicle::{Built, seats::vehicle_of};
use serde_json::{Map, Value, json};

use crate::dispatch::{Out, json_text};
use crate::tools::{ToolDef, object};
use crate::vehicle::{arg_between, arg_entity, to_value};
use crate::{Permission, ToolContent, ToolContext, ToolHints};

/// Côté d'un cadre de l'image (pixels).
const FRAME: u32 = 360;
/// Cadres par rangée.
const ROW: u32 = 3;
const PAPER: image::Rgba<u8> = image::Rgba([250, 250, 248, 255]);
const LINES: image::Rgba<u8> = image::Rgba([214, 214, 210, 255]);
const ENGINE: image::Rgba<u8> = image::Rgba([214, 74, 30, 255]);
const REFERENCE: image::Rgba<u8> = image::Rgba([24, 78, 160, 255]);

/// Définitions des outils.
#[must_use]
pub fn compare_tool_defs() -> Vec<ToolDef> {
    vec![ToolDef {
        name: "vehicle_compare",
        description: "Compare un avion ou un bateau aux essais réels, sans rien changer à la scène. `id` (véhicule de la scène) ou `preset` (modèle de vehicle_catalog : avion-ecole, chasseur, cargo, petrolier, voilier…) choisit seul les essais qui lui ressemblent ; `trial` en impose un : `flights` (vols publiés par la NASA : boule qui tombe, boulet de canon, F-16 en palier et en virage), `sections` (profils NACA 0012 et 2412 en soufflerie), `tanker` (giration du pétrolier KVLCC2 en bassin), `light` (fiche technique d'un avion d'école), `yacht` (polaire de jauge d'un voilier de 9 m). Un navire passe aussi ses essais à la mer à `knots` nœuds (sa vitesse de croisière sinon) : giration, zigzag et arrêt d'urgence face aux limites internationales. Renvoie une ligne par grandeur (mesure, référence, écart permis, source) et une image : trajectoire du moteur en orange, points de référence en bleu, un cadre par essai dans l'ordre de `overlays`. Sans argument : tous les essais publiés.",
        schema: object(
            json!({
                "id": { "type": "integer", "minimum": 1 },
                "preset": { "type": "string" },
                "trial": { "type": "string", "enum": Subject::ALL.map(Subject::name) },
                "knots": { "type": "number", "minimum": 2, "maximum": 60 }
            }),
            &[],
        ),
        permission: Permission::Read,
        hints: ToolHints::READ,
    }]
}

/// Trait entre deux points de l'image.
fn stroke(img: &mut image::RgbaImage, a: [f32; 2], b: [f32; 2], color: image::Rgba<u8>) {
    let steps = (b[0] - a[0]).abs().max((b[1] - a[1]).abs()).ceil().max(1.0);
    for i in 0..=steps as u32 {
        let t = i as f32 / steps;
        dot(
            img,
            [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t],
            1,
            color,
        );
    }
}

fn dot(img: &mut image::RgbaImage, at: [f32; 2], radius: i32, color: image::Rgba<u8>) {
    for (dx, dy) in (-radius..=radius).flat_map(|x| (-radius..=radius).map(move |y| (x, y))) {
        let (x, y) = (at[0].round() as i32 + dx, at[1].round() as i32 + dy);
        if dx * dx + dy * dy <= radius * radius
            && let (Ok(x), Ok(y)) = (u32::try_from(x), u32::try_from(y))
            && let Some(pixel) = img.get_pixel_mut_checked(x, y)
        {
            *pixel = color;
        }
    }
}

/// Les courbes, un cadre chacune, de gauche à droite puis de haut en bas.
fn picture(overlays: &[Overlay]) -> Result<Vec<u8>, String> {
    let count = overlays.len() as u32;
    let mut img = image::RgbaImage::from_pixel(
        FRAME * count.clamp(1, ROW),
        FRAME * count.div_ceil(ROW).max(1),
        PAPER,
    );
    for (i, overlay) in (0u32..).zip(overlays) {
        let corner = [(i % ROW * FRAME) as f32, (i / ROW * FRAME) as f32];
        let bounds = overlay.bounds();
        let side = FRAME as f32 - 40.0;
        let place = |p: &[f32; 2]| {
            let [x, y] = bounds.share(p);
            [
                corner[0] + 20.0 + x * side,
                corner[1] + 20.0 + (1.0 - y) * side,
            ]
        };
        for k in 0..=4 {
            let at = 20.0 + side * k as f32 / 4.0;
            let end = 20.0 + side;
            let [x, y] = corner;
            stroke(&mut img, [x + at, y + 20.0], [x + at, y + end], LINES);
            stroke(&mut img, [x + 20.0, y + at], [x + end, y + at], LINES);
        }
        for pair in overlay.engine.windows(2) {
            stroke(&mut img, place(&pair[0]), place(&pair[1]), ENGINE);
        }
        // Une trentaine de points suffit à voir l'écart sans cacher le trait.
        let every = (overlay.reference.len() / 30).max(1);
        for p in overlay.reference.iter().step_by(every) {
            dot(&mut img, place(p), 3, REFERENCE);
        }
    }
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png)
        .map_err(|e| format!("encodage PNG impossible : {e}"))?;
    Ok(out.into_inner())
}

impl ToolContext<'_> {
    pub(crate) fn vehicle_compare(&mut self, args: &Map<String, Value>) -> Out {
        let (name, built): (String, Option<Built>) = if args.contains_key("id") {
            let id = arg_entity(args, "id")?;
            let (_, vehicle, _, _) =
                vehicle_of(&mut self.engine.world, id).map_err(|e| e.to_string())?;
            let built = vehicle.params.built().ok_or_else(|| {
                format!("le véhicule {id} n'est pas fait de pièces : vehicle_convert le traduit")
            })?;
            (format!("véhicule {id}"), Some(built.clone()))
        } else if let Some(preset) = args.get("preset").and_then(Value::as_str) {
            (preset.into(), Some(example(preset)?.assemble()?))
        } else {
            ("essais publiés".into(), None)
        };
        let ship = built.as_ref().filter(|b| b.ship().is_some());
        let subjects = match (args.get("trial").and_then(Value::as_str), &built) {
            (Some(trial), _) => vec![Subject::parse(trial)?],
            (None, Some(built)) => Subject::of(built),
            (None, None) => Subject::ALL.to_vec(),
        };
        if subjects.is_empty() && ship.is_none() {
            return Err(format!(
                "« {name} » n'a pas d'essai réel à sa mesure ; `trial` compare le moteur aux essais publiés : {}",
                Subject::ALL.map(Subject::name).join(", ")
            ));
        }
        let mut result = Comparison::default();
        for subject in subjects {
            subject.compare(&mut result)?;
        }
        if let Some(ship) = ship {
            let cruise = ship.top_speed() / 0.514_444;
            let knots = arg_between(args, "knots", cruise.clamp(2.0, 60.0), 2.0..=60.0)?;
            result.sea_trials(ship, knots)?;
        }
        let good = result.lines.iter().filter(|l| l.ok).count();
        let summary = format!(
            "{name} : {good} grandeurs sur {} dans la tolérance des essais réels",
            result.lines.len()
        );
        let png = picture(&result.overlays)?;
        // L'image montre les courbes : la réponse ne garde que leurs titres et leurs axes.
        let overlays: Vec<Value> = (result.overlays.iter())
            .map(|o| {
                let b = o.bounds();
                json!({ "id": o.id, "name": o.name, "axes": o.axes, "from": b.low, "to": b.high })
            })
            .collect();
        let value = json!({
            "vehicle": name,
            "passed": result.ok(),
            "lines": to_value(&result.lines)?,
            "overlays": overlays,
            "legend": "orange : moteur ; bleu : référence",
            "summary": summary,
        });
        Ok((vec![json_text(&value), ToolContent::Png(png)], summary))
    }
}
