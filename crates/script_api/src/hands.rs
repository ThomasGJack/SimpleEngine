//! `hands.*` : les mains des personnages (`se_hands`, phase 201).

use se_command::EntityId;
use se_ecs::world::World;
use se_ecs::{ComponentRegistry, Grip};
use se_hands::{Act, HANDS, HandEvents, Hands, Order, Side, Stage, Way, order};
use se_script::api;
use serde_json::{Value, json};

use crate::{Args, Functions, find, set_component};

const HAND: (&str, &str) = ("hand", "\"right\" | \"left\" | nil");

pub(crate) const FUNCTIONS: Functions = &[
    (
        api(
            "hands",
            "take",
            &[
                ("id", "EntityId"),
                ("item", "EntityId"),
                HAND,
                ("grip", "string?"),
            ],
            "",
            "Le personnage prend un objet à portée de bras ; la prise est choisie d'après sa forme, son poids et son nom. Les ordres d'un même personnage s'enchaînent.",
            "local tasse = world.find(\"Tasse\")\nif tasse then\n    hands.take(self, tasse)\nend",
        ),
        take,
    ),
    (
        api(
            "hands",
            "lift",
            &[
                ("id", "EntityId"),
                ("item", "EntityId"),
                ("way", "\"arms\" | \"shoulder\" | \"back\" | \"drag\" | nil"),
                ("with", "EntityId?"),
            ],
            "",
            "Soulève un objet lourd : dans les bras, sur l'épaule, dans le dos, ou tiré au sol ; `with` prend l'autre bout. Le poids penche, ralentit et fatigue le personnage. `hands.put` le pose, `hands.drop` le lâche.",
            "local caisse = world.find(\"Caisse\")\nif caisse then\n    hands.lift(self, caisse, \"shoulder\")\nend",
        ),
        lift,
    ),
    (
        api(
            "hands",
            "give",
            &[("id", "EntityId"), ("to", "EntityId"), HAND],
            "",
            "Donne l'objet tenu à un autre personnage, à moins de 1,35 m.",
            "local ami = world.find(\"Ami\")\nif ami then\n    hands.give(self, ami)\nend",
        ),
        give,
    ),
    (
        api(
            "hands",
            "pass",
            &[("id", "EntityId")],
            "",
            "Passe l'objet tenu dans l'autre main.",
            "hands.pass(self)",
        ),
        pass,
    ),
    (
        api(
            "hands",
            "put",
            &[("id", "EntityId"), ("at", "Vec3"), ("yaw", "number?"), HAND],
            "",
            "Pose l'objet tenu : son origine arrive au point `at` du monde, tournée de `yaw` degrés.",
            "hands.put(self, { 0, 0.8, -0.5 })",
        ),
        put,
    ),
    (
        api(
            "hands",
            "throw",
            &[("id", "EntityId"), ("at", "Vec3?"), HAND],
            "",
            "Lance l'objet tenu vers un point du monde, ou droit devant. La vitesse dépend du poids de l'objet.",
            "hands.throw(self, { 0, 0, -8 })",
        ),
        throw,
    ),
    (
        api(
            "hands",
            "drop",
            &[("id", "EntityId"), HAND],
            "",
            "Lâche l'objet tenu.",
            "hands.drop(self)",
        ),
        drop,
    ),
    (
        api(
            "hands",
            "push",
            &[
                ("id", "EntityId"),
                ("item", "EntityId"),
                ("force", "number?"),
                ("seconds", "number?"),
            ],
            "",
            "Pousse des deux mains l'objet placé devant le personnage : force en newtons (250), durée en secondes (1).",
            "local caisse = world.find(\"Caisse\")\nif caisse then\n    hands.push(self, caisse, 400, 2)\nend",
        ),
        push,
    ),
    (
        api(
            "hands",
            "turn",
            &[
                ("id", "EntityId"),
                ("item", "EntityId"),
                ("degrees", "number"),
                ("axis", "Vec3?"),
                ("seconds", "number?"),
                HAND,
            ],
            "",
            "Tourne sur place un objet fixe (clé dans une serrure, levier, vanne) autour de son origine ; axe Z de l'objet par défaut.",
            "local vanne = world.find(\"Vanne\")\nif vanne then\n    hands.turn(self, vanne, 90)\nend",
        ),
        turn,
    ),
    (
        api(
            "hands",
            "held",
            &[("id", "EntityId"), HAND],
            "EntityId?",
            "Objet tenu par une main, ou par l'une des deux ; nil si elles sont vides.",
            "local objet = hands.held(self)\nif objet then\n    log.info(\"en main :\", objet)\nend",
        ),
        held,
    ),
    (
        api(
            "hands",
            "busy",
            &[("id", "EntityId")],
            "boolean",
            "Vrai tant qu'un geste est en cours ou attend.",
            "if not hands.busy(self) then\n    hands.drop(self)\nend",
        ),
        busy,
    ),
    (
        api(
            "hands",
            "last_event",
            &[("id", "EntityId")],
            "{what: string, item: EntityId, tick: number, detail: string}?",
            "Dernier événement des mains du personnage : taken, given, put, thrown, dropped, slipped, pushed, turned, ou failed avec la raison.",
            "local e = hands.last_event(self)\nif e and e.what == \"slipped\" then\n    log.info(\"tombé :\", e.detail)\nend",
        ),
        last_event,
    ),
];

type Out = Result<Value, String>;

fn side(args: &Args<'_>) -> Option<Side> {
    match args.text("hand") {
        "right" => Some(Side::Right),
        "left" => Some(Side::Left),
        _ => None,
    }
}

fn send(world: &mut World, registry: &ComponentRegistry, args: &Args<'_>, act: Act) -> Out {
    let id = args.id("id")?;
    let hand = side(args);
    let hands = order::request(world, id, Order { hand, act })?;
    set_component(world, registry, id, HANDS, &hands)?;
    Ok(Value::Null)
}

fn take(world: &mut World, registry: &ComponentRegistry, args: &Args<'_>) -> Out {
    let name = args.text("grip");
    let grip = if name.is_empty() {
        None
    } else {
        let known = |g: &Grip| se_hands::act::label(*g);
        Some(
            Grip::ALL
                .into_iter()
                .find(|g| known(g) == name)
                .ok_or_else(|| {
                    let all: Vec<String> = Grip::ALL.iter().map(known).collect();
                    format!("prise « {name} » inconnue ; possibles : {}", all.join(", "))
                })?,
        )
    };
    let item = args.id("item")?.0;
    send(world, registry, args, Act::Take { item, grip })
}

fn lift(world: &mut World, registry: &ComponentRegistry, args: &Args<'_>) -> Out {
    let way = match args.value("way") {
        Some(v) => serde_json::from_value(v.clone()).map_err(|_| {
            format!("façon de porter {v} inconnue ; possibles : arms, shoulder, back, drag")
        })?,
        None => Way::default(),
    };
    let act = Act::Lift {
        item: args.id("item")?.0,
        way,
        with: args
            .value("with")
            .map(|_| args.id("with"))
            .transpose()?
            .map(|id| id.0),
    };
    send(world, registry, args, act)
}

fn give(world: &mut World, registry: &ComponentRegistry, args: &Args<'_>) -> Out {
    let to = args.id("to")?.0;
    send(world, registry, args, Act::Give { to })
}

fn pass(world: &mut World, registry: &ComponentRegistry, args: &Args<'_>) -> Out {
    send(world, registry, args, Act::Pass)
}

fn put(world: &mut World, registry: &ComponentRegistry, args: &Args<'_>) -> Out {
    let act = Act::Put {
        at: args.vec3("at")?,
        yaw: args.number("yaw"),
    };
    send(world, registry, args, act)
}

fn throw(world: &mut World, registry: &ComponentRegistry, args: &Args<'_>) -> Out {
    let at = args.value("at").map(|_| args.vec3("at")).transpose()?;
    send(world, registry, args, Act::Throw { at, velocity: None })
}

fn drop(world: &mut World, registry: &ComponentRegistry, args: &Args<'_>) -> Out {
    send(world, registry, args, Act::Drop)
}

fn push(world: &mut World, registry: &ComponentRegistry, args: &Args<'_>) -> Out {
    let act = Act::Push {
        item: args.id("item")?.0,
        force: args.number("force").unwrap_or(250.0),
        seconds: args.number("seconds").unwrap_or(1.0),
    };
    send(world, registry, args, act)
}

fn turn(world: &mut World, registry: &ComponentRegistry, args: &Args<'_>) -> Out {
    let axis = args.value("axis").map(|_| args.vec3("axis")).transpose()?;
    let act = Act::Turn {
        item: args.id("item")?.0,
        degrees: args.number("degrees").unwrap_or(0.0),
        axis: axis.unwrap_or(glam::Vec3::Z),
        seconds: args.number("seconds").unwrap_or(1.0),
    };
    send(world, registry, args, act)
}

fn held(world: &mut World, _registry: &ComponentRegistry, args: &Args<'_>) -> Out {
    let entity = find(world, args.id("id")?)?;
    let hands = world.get::<Hands>(entity);
    let sides = side(args).map_or_else(|| Side::BOTH.to_vec(), |s| vec![s]);
    let item = hands.and_then(|h| sides.into_iter().find_map(|s| h.held(s)).map(|h| h.item));
    let item = item.or_else(|| hands.and_then(Hands::hauls));
    Ok(json!(item))
}

fn busy(world: &mut World, _registry: &ComponentRegistry, args: &Args<'_>) -> Out {
    let entity = find(world, args.id("id")?)?;
    let busy = world.get::<Hands>(entity).is_some_and(|h| {
        !h.orders.is_empty()
            || h.work.iter().any(Option::is_some)
            || h.haul.is_some_and(|h| h.stage != Stage::Carry)
    });
    Ok(json!(busy))
}

fn last_event(world: &mut World, _registry: &ComponentRegistry, args: &Args<'_>) -> Out {
    let EntityId(id) = args.id("id")?;
    let event = world
        .get_resource::<HandEvents>()
        .and_then(|e| e.list.iter().rev().find(|e| e.who == id));
    Ok(event.map_or(
        Value::Null,
        |e| json!({ "what": e.what, "item": e.item, "tick": e.tick, "detail": e.detail }),
    ))
}
