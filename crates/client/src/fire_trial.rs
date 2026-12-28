//! Phase 191 : essais de feux demandés par l'éditeur, MCP ou un script ([`FireTrials`]).

use glam::Vec3;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{FirePoint, FireProfile, FireTrials, SmokeFire, plume_temperature, plume_velocity};
use se_render::{FireTrial, FireTrialAsk, GpuContext, Renderer3d};

/// Air autour du feu (°C).
const AIR_CELSIUS: f32 = se_render::AIR_TEMPERATURE - 273.15;

/// Fait les essais demandés : chaque feu brûle à part, seul et dans l'air calme, à la finesse de
/// l'image, comme en laboratoire. L'image en cours attend la fin.
pub(crate) fn run(world: &mut World, gpu: &GpuContext, three: &Renderer3d) {
    let Some(mut trials) = world.get_resource_mut::<FireTrials>() else {
        return;
    };
    if trials.asked.is_empty() {
        return;
    }
    let asked = std::mem::take(&mut trials.asked);
    for (entity, seconds) in asked {
        let Some(profile) = measured(world, entity, seconds, (gpu, three)) else {
            continue;
        };
        if let Some(mut trials) = world.get_resource_mut::<FireTrials>() {
            trials.done.push((entity, profile));
        }
    }
}

fn measured(
    world: &World,
    entity: Entity,
    seconds: f32,
    (gpu, three): (&GpuContext, &Renderer3d),
) -> Option<FireProfile> {
    let fire = world.get::<SmokeFire>(entity).copied()?;
    // La puissance entretenue seule, sans fumée ajoutée ni répétition.
    let fire = SmokeFire {
        enabled: true,
        burst: 0.0,
        smoke: 0.0,
        ..fire
    };
    let key = (entity.to_bits(), Vec3::ZERO);
    let mut system = se_look::volume_system(key, &fire, (0.0, None), Vec3::ZERO)?;
    system.params.wind = Vec3::ZERO;
    let ask = FireTrialAsk {
        quality: three.volume_quality(),
        seconds,
        ..FireTrialAsk::default()
    };
    let trial = three.fire_trial(gpu, &system, &[], &ask)?;
    Some(profile(fire.power, 2.0 * system.params.radius, &trial))
}

/// Un essai du rendu à côté des lois.
#[must_use]
pub fn profile(power_kw: f32, diameter: f32, trial: &FireTrial) -> FireProfile {
    FireProfile {
        power_kw,
        diameter,
        seconds: trial.seconds,
        heat_kw: trial.heat_kw,
        flame_height: trial.flame_height,
        puffing: trial.puffing,
        points: trial
            .samples
            .iter()
            .map(|s| FirePoint {
                height: s.height,
                celsius: AIR_CELSIUS + s.excess,
                law_celsius: AIR_CELSIUS + plume_temperature(power_kw, s.height),
                speed: s.rise,
                law_speed: plume_velocity(power_kw, s.height),
                flame: s.presence,
            })
            .collect(),
        cells: trial.cells,
        cell: trial.cell,
    }
}
