//! API Luau `clothes` (phase 189) : habiller un personnage de vêtements simulés.
//!
//! ```lua
//! clothes.wear({ id = self, pieces = { { garment = "tshirt", ease = 1.6 }, "veste" } })
//! clothes.remove({ id = self, garments = { "veste" } })
//! ```

use std::sync::Arc;

use se_command::EntityId;
use se_ecs::ComponentRegistry;
use se_ecs::world::World;
use se_wind::{Plan, describe_catalogue, describe_clothes, dress_command, undress_command};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::ScriptExtensions;
use crate::spec::{ApiFunction, ApiSpec, api};

fn request<T: DeserializeOwned>(args: Value) -> Result<T, String> {
    serde_json::from_value(args).map_err(|e| e.to_string())
}

fn run(world: &mut World, registry: &ComponentRegistry, plan: Plan) -> Result<Value, String> {
    (plan.command.apply_forward(world, registry)).map_err(|e| e.to_string())?;
    Ok(json!(plan.summary))
}

fn wear(world: &mut World, registry: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let plan = dress_command(world, request(args)?)?;
    run(world, registry, plan)
}

fn remove(world: &mut World, registry: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let plan = undress_command(world, request(args)?)?;
    run(world, registry, plan)
}

fn worn(world: &mut World, _: &ComponentRegistry, args: Value) -> Result<Value, String> {
    let id = (args.as_u64()).ok_or("identifiant d'entité attendu, par exemple self")?;
    Ok(describe_clothes(world, Some(EntityId(id)))?["pieces"].take())
}

fn catalog(_: &mut World, _: &ComponentRegistry, _: Value) -> Result<Value, String> {
    Ok(describe_catalogue())
}

const WEAR: ApiSpec = api(
    "clothes",
    "wear",
    &[(
        "args",
        "{id: EntityId, pieces: {string | {garment: string, fabric: string?, color: {number}?, ease: number?, length: number?, density: number?, stretch: number?, bend: number?}}, replace: boolean?}",
    )],
    "string",
    "Met des vêtements simulés : un nom suffit (short, pantalon, jupe, tshirt, chemise, robe, pull, veste, blouson, cape) ; ease va de 0 (près du corps) à 2 (très ample).",
    "clothes.wear({ id = self, pieces = { { garment = \"tshirt\", ease = 1.6 }, { garment = \"veste\", fabric = \"cuir\" } } })",
);

const REMOVE: ApiSpec = api(
    "clothes",
    "remove",
    &[("args", "{id: EntityId, garments: {string}?}")],
    "string",
    "Ôte des vêtements simulés, ou tous si garments est absent.",
    "clothes.wear({ id = self, pieces = { \"tshirt\", \"cape\" } })\nclothes.remove({ id = self, garments = { \"cape\" } })",
);

const WORN: ApiSpec = api(
    "clothes",
    "worn",
    &[("id", "EntityId")],
    "{{garment: string, layer: number, fabric: string, color: {number}, ease: number, length: number, density_kg_m2: number, stretch_n_m: {number}, bend_n_m: number}}",
    "Vêtements simulés que porte un personnage, de la peau vers l'extérieur.",
    "clothes.wear({ id = self, pieces = { \"pull\" } })\nfor _, piece in clothes.worn(self) do\n    log.info(piece.garment, piece.fabric)\nend",
);

const CATALOG: ApiSpec = api(
    "clothes",
    "catalog",
    &[],
    "{garments: {{garment: string, label: string, covers: string, layer: number, fabric: string}}, fabrics: {{fabric: string, label: string, usage: string, density_kg_m2: number, stretch_n_m: {number}, shear_n_m: number, bend_n_m: number, thickness_mm: number, friction: number}}}",
    "Vêtements que l'on sait tailler et étoffes, avec leurs grandeurs réelles.",
    "for _, etoffe in clothes.catalog().fabrics do\n    log.info(etoffe.fabric, etoffe.density_kg_m2, \"kg/m2\")\nend",
);

pub(crate) fn install(ext: &mut ScriptExtensions) {
    type Call = fn(&mut World, &ComponentRegistry, Value) -> Result<Value, String>;
    let calls: [(&ApiSpec, Call); 4] = [
        (&WEAR, wear),
        (&REMOVE, remove),
        (&WORN, worn),
        (&CATALOG, catalog),
    ];
    for (spec, f) in calls {
        // Les noms et les types sont constants, vérifiés par les tests.
        let _ = ext.add_described(ApiFunction::from(spec), Arc::new(f));
    }
}
