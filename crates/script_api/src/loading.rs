//! `loading.*` : écran de chargement (phase 180). Un script ajoute ses étapes (génération du
//! monde…) à celles du moteur ; l'écran est au joueur, le serveur n'en a pas.

use bevy_ecs::world::World;
use se_ecs::ComponentRegistry;
use se_loading::{Loading, LoadingOrder, LoadingOrders};
use se_script::api;
use serde_json::{Value, json};

use crate::{Args, Functions, NetRole};

pub(crate) const FUNCTIONS: Functions = &[
    (
        api(
            "loading",
            "show",
            &[],
            "",
            "Montre l'écran de chargement jusqu'à loading.hide(). Le jeu tourne derrière.",
            "loading.show()\nloading.hide()",
        ),
        show,
    ),
    (
        api(
            "loading",
            "step",
            &[
                ("id", "string"),
                ("done", "number"),
                ("total", "number?"),
                ("text", "string?"),
            ],
            "",
            "Avancement d'une étape du jeu : « 34 sur 52 ». Sans total, l'écran dit « en cours ». text = nom montré, ou @clé d'une traduction. L'écran attend loading.finish(id).",
            "loading.step(\"monde\", 3, 10, \"Génération du monde\")\nloading.finish(\"monde\")",
        ),
        step,
    ),
    (
        api(
            "loading",
            "finish",
            &[("id", "string")],
            "",
            "Termine une étape du jeu. Quand il n'en reste plus, la partie commence.",
            "loading.step(\"monde\", 1)\nloading.finish(\"monde\")",
        ),
        finish,
    ),
    (
        api(
            "loading",
            "hide",
            &[],
            "",
            "Retire l'écran montré par loading.show().",
            "loading.show()\nloading.hide()",
        ),
        hide,
    ),
    (
        api(
            "loading",
            "active",
            &[],
            "boolean",
            "Vrai tant que l'écran de chargement cache le jeu.",
            "if not loading.active() then log.info(\"le joueur voit le jeu\") end",
        ),
        active,
    ),
    (
        api(
            "loading",
            "progress",
            &[],
            "number",
            "Avancement de 0 à 1 ; 1 quand rien ne se charge.",
            "log.info(\"chargement\", loading.progress())",
        ),
        progress,
    ),
];

fn order(world: &mut World, order: LoadingOrder) -> Result<Value, String> {
    if world.get_resource::<NetRole>() == Some(&NetRole::Server) {
        return Err(
            "loading.* : le serveur n'a pas d'écran ; appeler depuis un script client".to_owned(),
        );
    }
    let mut orders = world.get_resource_or_insert_with(LoadingOrders::default);
    // Sans fenêtre (serveur d'essai, tests), personne ne les lit : la liste ne grossit pas.
    if orders.0.len() >= 256 {
        orders.0.remove(0);
    }
    orders.0.push(order);
    Ok(Value::Null)
}

fn show(world: &mut World, _: &ComponentRegistry, _: &Args<'_>) -> Result<Value, String> {
    order(world, LoadingOrder::Show)
}

fn hide(world: &mut World, _: &ComponentRegistry, _: &Args<'_>) -> Result<Value, String> {
    order(world, LoadingOrder::Hide)
}

/// Une étape du moteur avance toute seule.
fn own_step(a: &Args<'_>) -> Result<String, String> {
    let id = a.text("id");
    if id.is_empty() || se_loading::steps::ALL.contains(&id) {
        return Err(format!(
            "étape « {id} » : nom vide ou réservé au moteur ({})",
            se_loading::steps::ALL.join(", ")
        ));
    }
    Ok(id.to_owned())
}

fn step(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let id = own_step(a)?;
    let label = a.value("text").and_then(Value::as_str).map(str::to_owned);
    order(
        world,
        LoadingOrder::Step {
            id,
            label,
            done: f64::from(a.number("done").unwrap_or(0.0)),
            total: a.value("total").and_then(Value::as_f64),
        },
    )
}

fn finish(world: &mut World, _: &ComponentRegistry, a: &Args<'_>) -> Result<Value, String> {
    let id = own_step(a)?;
    order(world, LoadingOrder::Finish(id))
}

fn shown(world: &World) -> Option<&Loading> {
    world.get_resource::<Loading>().filter(|l| l.active())
}

fn active(world: &mut World, _: &ComponentRegistry, _: &Args<'_>) -> Result<Value, String> {
    Ok(json!(shown(world).is_some()))
}

fn progress(world: &mut World, _: &ComponentRegistry, _: &Args<'_>) -> Result<Value, String> {
    Ok(json!(shown(world).map_or(1.0, Loading::progress)))
}
