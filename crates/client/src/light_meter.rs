//! Phase 186 : luxmètre et luminancemètre. Répond aux demandes de [`LightMeter`] avec le tracé de
//! chemins de l'image de référence : le relevé est juste même quand l'image affichée triche.

use std::collections::BTreeMap;

use glam::Vec3;
use se_command::{EntityId, entity_by_id};
use se_core::Engine;
use se_ecs::{LightMeter, LightProbeRequest, LightReading};
use se_render::{
    CANDELA_PER_UNIT, Frame3d, LightProbe, LightScale, MeterSettings, OffscreenRenderer,
    RenderError,
};

use crate::view3d::{SceneModels, with_offscreen_frame};

/// Finesse des relevés : 1 % d'erreur type.
const PRECISION: f32 = 0.01;
/// Image du luxmètre : elle ne sert qu'à charger la scène.
const VIEW: (u32, u32) = (64, 36);

/// Mesure ce que demande [`LightMeter`].
///
/// # Errors
/// Scène impossible à préparer, GPU sans ray tracing : les demandes restent en attente.
pub fn answer(
    renderer: &mut OffscreenRenderer,
    engine: &mut Engine,
    models: &mut SceneModels,
) -> Result<(), String> {
    let wanted = (engine.world.get_resource::<LightMeter>())
        .map(|m| m.wanted.clone())
        .unwrap_or_default();
    if wanted.is_empty() {
        return Ok(());
    }
    let mut read = BTreeMap::new();
    let mut objects = BTreeMap::new();
    for (name, id) in wanted.iter().filter_map(|(n, q)| Some((n, q.object?))) {
        match entity_by_id(&mut engine.world, EntityId(id)) {
            Ok(entity) => {
                objects.insert(name.clone(), entity);
            }
            Err(e) => {
                read.insert(name.clone(), Err(e.to_string()));
            }
        }
    }
    let mut requests: Vec<_> = (wanted.iter())
        .filter(|(name, _)| !read.contains_key(*name))
        .map(|(name, q)| (name.clone(), q.clone()))
        .collect();
    let origin = if objects.is_empty() {
        None
    } else {
        // Une première image isolée donne la place des objets.
        models.boxes = objects.values().map(|e| (*e, None)).collect();
        let origin = with_offscreen_frame(renderer, VIEW, engine, models, |_, f| Ok(f.origin));
        Some(origin.map_err(|e| format!("{e:#}"))?)
    };
    let boxes = std::mem::take(&mut models.boxes);
    requests.retain_mut(|(name, q)| {
        let Some(entity) = objects.get(name) else {
            return true;
        };
        let Some((low, high)) = boxes.get(entity).copied().flatten() else {
            let why = "cet objet n'a pas de modèle 3D : donner un point `at`".to_owned();
            read.insert(name.clone(), Err(why));
            return false;
        };
        let top = Vec3::new((low.x + high.x) * 0.5, high.y, (low.z + high.z) * 0.5);
        let top = (top.as_dvec3() + origin.unwrap_or_default()).as_vec3();
        q.at = top.to_array();
        true
    });
    let list: Vec<_> = requests.iter().map(|(_, q)| q.clone()).collect();
    if !list.is_empty() {
        let found = with_offscreen_frame(renderer, VIEW, engine, models, |r, frame| {
            measure(r, frame, &list)
        });
        let found = found.map_err(|e| format!("{e:#}"))?;
        read.extend(requests.into_iter().map(|(name, _)| name).zip(found));
    }
    let mut meter = engine
        .world
        .get_resource_or_insert_with(LightMeter::default);
    meter.wanted.retain(|name, _| !read.contains_key(name));
    meter.read.extend(read);
    Ok(())
}

fn measure(
    r: &mut OffscreenRenderer,
    frame: &Frame3d<'_>,
    requests: &[LightProbeRequest],
) -> Result<Vec<Result<LightReading, String>>, RenderError> {
    // Toujours à la vraie échelle : à celle d'origine, soleil et lampes n'ont pas la même unité.
    let mut frame = frame.clone();
    if frame.post.light_scale == LightScale::Classic {
        frame.post.light_scale = LightScale::Real;
        frame = frame.in_light_scale();
    }
    let origin = frame.origin;
    let near = |p: [f32; 3]| (Vec3::from(p).as_dvec3() - origin).as_vec3();
    let mut places = Vec::with_capacity(requests.len());
    for q in requests {
        let eye = q.eye.map_or(frame.camera.position, near);
        let place = match q.normal {
            Some(n) => Some((near(q.at), Vec3::from(n).normalize_or(Vec3::Y))),
            // Au-dessus de l'objet, le luxmètre descend jusqu'à sa surface.
            None if q.object.is_some() => {
                let top = near(q.at);
                r.aim(&frame, top + Vec3::Y * 0.02, top - Vec3::Y)?
            }
            None => r.aim(&frame, eye, near(q.at))?,
        };
        places.push(place.map(|(at, normal)| (at, normal, eye)));
    }
    let found: Vec<_> = places.iter().flatten().copied().collect();
    let received: Vec<_> = (found.iter())
        .map(|&(position, normal, _)| LightProbe::Received { position, normal })
        .collect();
    let seen: Vec<_> = (found.iter())
        .map(|&(position, _, eye)| LightProbe::Seen { position, eye })
        .collect();
    let settings = MeterSettings {
        precision: PRECISION,
        ..MeterSettings::default()
    };
    let light = r.measure_light(&frame, &received, &settings)?;
    let shown = MeterSettings {
        bounces: &settings.bounces[1..],
        ..settings
    };
    let shown = r.measure_light(&frame, &seen, &shown)?;
    let mut read = (0..found.len()).map(|i| {
        let (at, normal, _) = found[i];
        let (direct, all) = (light[0][i], light[1][i]);
        let strongest = all.color.iter().copied().fold(1e-9, f32::max);
        let lux = all.value() * CANDELA_PER_UNIT;
        let direct_lux = direct.value().min(all.value()) * CANDELA_PER_UNIT;
        LightReading {
            position: (at.as_dvec3() + origin).as_vec3().to_array(),
            normal: normal.to_array(),
            lux,
            direct_lux,
            bounce_lux: lux - direct_lux,
            luminance: shown[0][i].value() * CANDELA_PER_UNIT,
            color: all.color.map(|c| c / strongest),
            uncertainty: all.error * CANDELA_PER_UNIT,
        }
    });
    Ok(places
        .iter()
        .map(|p| {
            p.and_then(|_| read.next()).ok_or_else(|| {
                "aucune surface dans cette direction : viser un objet, ou donner `normal`"
                    .to_owned()
            })
        })
        .collect())
}
