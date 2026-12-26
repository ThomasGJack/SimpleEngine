//! `body.*` : chair, muscles et chutes de référence d'un personnage (`se_anim`, phase 181).

use glam::DVec3;
use se_anim::falls::{FallOrder, ReferenceFall, stride_of};
use se_anim::flesh::{BodyGauges, BodyStudy, Flesh, FleshCalc, StudyView};
use se_anim::{ActiveRagdoll, AnimAssets};
use se_command::{Command, EntityId};
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{ComponentRegistry, Model3d};
use se_script::api;
use serde_json::{Value, json};

use crate::{Args, Functions, Point, find, set_component};

pub(crate) const FUNCTIONS: Functions = &[
    (
        api(
            "body",
            "fall",
            &[
                ("id", "EntityId"),
                (
                    "fall",
                    "\"trip\" | \"push\" | \"faint\" | \"stairs\" | \"flat\" | \"jump_roll\" | \"slope\"",
                ),
                ("position", "Vec3?"),
            ],
            "",
            "Monte le décor d'une chute de référence autour du personnage et le fait tomber une demi-seconde plus tard.",
            "body.fall(self, \"stairs\")",
        ),
        fall,
    ),
    (
        api(
            "body",
            "set",
            &[
                ("id", "EntityId"),
                (
                    "settings",
                    "{corpulence: number?, firmness: number?, tone: number?, mass: number?, visible: boolean?, calc: (\"auto\" | \"exact\" | \"learned\")?}",
                ),
            ],
            "",
            "Règle le corps d'un personnage : épaisseur et fermeté de la chair, tonus des muscles (1 = moyens), masse en kg, calcul de la chair (« exact » coupe le petit réseau). Ce qui n'est pas donné reste.",
            "body.set(self, { corpulence = 1.4, tone = 0.8 })",
        ),
        set,
    ),
    (
        api(
            "body",
            "study",
            &[
                ("id", "EntityId"),
                (
                    "view",
                    "\"skin\" | \"muscles\" | \"bones\" | \"strain\" | \"inside\"",
                ),
            ],
            "",
            "Montre la peau, les muscles, le squelette, la déformation de la chair ou l'intérieur du corps, et active body.measure.",
            "body.study(self, \"muscles\")",
        ),
        study,
    ),
    (
        api(
            "body",
            "measure",
            &[("id", "EntityId")],
            "{seconds: number, ground_force: number, peak_ground_force: number, pelvis_speed: number, peak_pelvis_speed: number, deformation: number, peak_deformation: number}?",
            "Mesures d'un personnage étudié : force du sol (N), vitesse du bassin (m/s), déformation de la chair (mm), maintenant et au plus fort de la chute. nil avant le premier tick d'étude.",
            "local cascadeur: EntityId?\n\nfunction on_start(self: EntityId)\n    cascadeur = entity.create({ Transform3d = {}, Model3d = { model = \"models/corps_reference.glb\" } })\n    body.study(cascadeur, \"skin\")\n    body.fall(cascadeur, \"flat\")\nend\n\nfunction on_tick(self: EntityId, dt: number)\n    local m = if cascadeur then body.measure(cascadeur) else nil\n    if m then\n        log.info(\"force au sol\", m.ground_force, \"N\")\n    end\nend",
        ),
        measure,
    ),
];

/// Personnage à corps humain.
fn human(world: &mut World, id: EntityId) -> Result<Entity, String> {
    let entity = find(world, id)?;
    let known = (world.get::<Model3d>(entity)).zip(world.get_resource::<AnimAssets>());
    // Modèle pas encore donné, ou monde miroir d'un joueur : rien à vérifier ici.
    let Some((model, assets)) = known else {
        return Ok(entity);
    };
    let model = &model.model;
    let skeleton = assets.skeleton(model).map_err(|e| e.to_string())?;
    if skeleton.body.is_none() {
        return Err(format!(
            "« {model} » n'a pas de corps humain reconnu (os bassin, torse, tete, cuisse.G…)"
        ));
    }
    Ok(entity)
}

fn fall(world: &mut World, registry: &ComponentRegistry, args: &Args<'_>) -> Result<Value, String> {
    let id = args.id("id")?;
    let entity = human(world, id)?;
    let name = args.text("fall");
    let fall = ReferenceFall::from_id(name).ok_or_else(|| {
        let known: Vec<&str> = ReferenceFall::ALL.iter().map(|f| f.id()).collect();
        format!("chute « {name} » inconnue ; chutes : {}", known.join(", "))
    })?;
    let place = match args.opt_point("position")? {
        Some(Point::Space(p)) => Some(p.as_dvec3()),
        Some(Point::Plane(_)) => return Err("« position » : { x, y, z } attendu".into()),
        None => None,
    };
    let order = FallOrder {
        id: Some(id),
        model: "",
        cube: se_building::CUBE_MODEL,
        place: place.filter(|p: &DVec3| p.is_finite()),
        yaw: None,
        view: None,
        stride: stride_of(world, entity),
    };
    let (_, mut commands) = order.commands(&fall.scene(), world)?;
    if let Some(assets) = world.get_resource::<AnimAssets>() {
        let path = assets.root().join(se_building::CUBE_MODEL);
        if !path.exists() {
            commands.insert(
                0,
                Command::WriteFile {
                    path: path.display().to_string(),
                    contents: Some(se_building::cube_glb()),
                },
            );
        }
    }
    for command in commands {
        (command.apply_forward(world, registry)).map_err(|e| e.to_string())?;
    }
    Ok(Value::Null)
}

fn set(world: &mut World, registry: &ComponentRegistry, args: &Args<'_>) -> Result<Value, String> {
    let id = args.id("id")?;
    let entity = human(world, id)?;
    let settings = args.value("settings").cloned().unwrap_or_default();
    #[allow(clippy::cast_possible_truncation)]
    let number = |key: &str| settings.get(key).and_then(Value::as_f64).map(|x| x as f32);
    let mut flesh = world.get::<Flesh>(entity).copied().unwrap_or_default();
    flesh.fat = number("corpulence").unwrap_or(flesh.fat);
    flesh.firm = number("firmness").unwrap_or(flesh.firm);
    let shown = settings.get("visible").and_then(Value::as_bool);
    flesh.shown = shown.unwrap_or(flesh.shown);
    if let Some(name) = settings.get("calc").and_then(Value::as_str) {
        flesh.calc = FleshCalc::from_name(name)?;
    }
    let kept = flesh.build();
    (flesh.fat, flesh.firm) = (kept.fat, kept.firm);
    set_component(world, registry, id, "Flesh", &flesh)?;
    let (tone, mass) = (number("tone"), number("mass"));
    if tone.is_some() || mass.is_some() {
        let mut ragdoll = (world.get::<ActiveRagdoll>(entity).cloned()).unwrap_or_default();
        ragdoll.strength = tone.map_or(ragdoll.strength, |t| t.clamp(0.0, 2.0));
        ragdoll.mass = mass.map_or(ragdoll.mass, |m| m.clamp(20.0, 250.0));
        set_component(world, registry, id, "ActiveRagdoll", &ragdoll)?;
    }
    Ok(Value::Null)
}

fn study(
    world: &mut World,
    registry: &ComponentRegistry,
    args: &Args<'_>,
) -> Result<Value, String> {
    let id = args.id("id")?;
    let entity = human(world, id)?;
    let name = args.text("view");
    let view = (StudyView::ALL.into_iter())
        .find(|v| v.name() == name)
        .ok_or_else(|| {
            let known: Vec<&str> = StudyView::ALL.iter().map(|v| v.name()).collect();
            format!("vue « {name} » inconnue ; vues : {}", known.join(", "))
        })?;
    if world.get::<ActiveRagdoll>(entity).is_none() {
        set_component(
            world,
            registry,
            id,
            "ActiveRagdoll",
            &ActiveRagdoll::default(),
        )?;
    }
    set_component(world, registry, id, "BodyStudy", &BodyStudy { view })?;
    Ok(Value::Null)
}

fn measure(
    world: &mut World,
    _registry: &ComponentRegistry,
    args: &Args<'_>,
) -> Result<Value, String> {
    let entity = find(world, args.id("id")?)?;
    let gauges = world.get_resource::<BodyGauges>();
    let Some(gauge) = gauges.and_then(|g| g.0.get(&entity)) else {
        return Ok(Value::Null);
    };
    let r = &gauge.report;
    let now = r.limbs.iter().map(|l| l.deformation_mm).fold(0.0, f32::max);
    Ok(json!({
        "seconds": r.seconds,
        "ground_force": r.ground_force,
        "peak_ground_force": r.peak_ground_force,
        "pelvis_speed": r.pelvis_speed,
        "peak_pelvis_speed": r.peak_pelvis_speed,
        "deformation": now,
        "peak_deformation": r.peak_deformation(),
    }))
}
