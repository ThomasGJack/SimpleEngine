//! `light.*` : luxmètre des scripts (phase 186). La mesure suit la lumière rebond après rebond :
//! elle demande une carte graphique et prend un instant, donc on demande, puis on lit plus tard.

use se_ecs::world::World;
use se_ecs::{ComponentRegistry, LightMeter, LightProbeRequest};
use se_script::api;
use serde_json::{Value, json};

use crate::{Args, Functions, NetRole};

pub(crate) const FUNCTIONS: Functions = &[
    (
        api(
            "light",
            "measure",
            &[
                ("name", "string"),
                ("at", "Vec3 | EntityId"),
                ("normal", "Vec3?"),
            ],
            "",
            "Demande une mesure de lumière. at = un objet (le luxmètre se pose au milieu de son dessus) ou un point ; avec un point, normal = direction vers laquelle tourner le capteur (vers le haut par défaut). Le relevé se lit avec light.read(name) quelques images plus tard. Pour les réglages et les essais, pas à chaque image.",
            "light.measure(\"table\", self)\nlight.measure(\"sol\", { 0, 0.01, 0 })",
        ),
        measure,
    ),
    (
        api(
            "light",
            "read",
            &[("name", "string")],
            "LightReading?",
            "Dernier relevé demandé sous ce nom, ou nil s'il n'est pas prêt.",
            "local r = light.read(\"table\")\nif r then log.info(r.lux, \"lux, dont\", r.bounce_lux, \"par rebonds\") end",
        ),
        read,
    ),
];

fn measure(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    if world.get_resource::<NetRole>() == Some(&NetRole::Server) {
        return Err(
            "light.* : le serveur ne dessine rien ; appeler depuis un script client".to_owned(),
        );
    }
    let mut request = LightProbeRequest::default();
    if a.value("at").is_some_and(Value::is_number) {
        request.object = Some(a.id("at")?.0);
    } else {
        request.at = a.vec3("at")?.to_array();
        request.normal = Some([0.0, 1.0, 0.0]);
    }
    if a.value("normal").is_some() {
        if request.object.is_some() {
            return Err("« normal » ne sert qu'avec un point : retirer l'un des deux".to_owned());
        }
        request.normal = Some(a.vec3("normal")?.to_array());
    }
    world
        .get_resource_or_insert_with(LightMeter::default)
        .ask(a.text("name"), request)?;
    Ok(Value::Null)
}

fn read(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let found = world
        .get_resource::<LightMeter>()
        .and_then(|m| m.read.get(a.text("name")));
    match found {
        None => Ok(Value::Null),
        Some(Ok(r)) => Ok(json!(r)),
        Some(Err(why)) => Err(why.clone()),
    }
}
