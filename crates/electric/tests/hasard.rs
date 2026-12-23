//! Parties jouées au hasard : circuits, feux, cuves, jets d'eau et foudre mêlés. Rien ne
//! plante, aucune mesure n'est folle, et la même graine rejoue la même partie.
#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;

use se_command::{Command, EntityId, IdAllocator};
use se_core::Engine;
use se_ecs::{
    Bolt, Heat, HeatState, LiquidTank, Power, RoomAir, SerializedComponents, Shock, Transform3d,
};
use serde_json::{Value, json};

struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }

    fn pick<T: Clone>(&mut self, of: &[T]) -> T {
        of[self.below(of.len())].clone()
    }

    fn real(&mut self, low: f64, high: f64) -> f64 {
        low + (high - low) * (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// Du minuscule au démesuré.
    fn wide(&mut self) -> f64 {
        let power = self.real(-6.0, 9.0);
        10f64.powf(power)
    }
}

fn engine() -> Engine {
    let mut engine = Engine::new(20.0).unwrap();
    se_combat::register_components(&mut engine.registry).unwrap();
    se_physics::register_physics3d_components(&mut engine.registry).unwrap();
    se_liquid::install_liquids(&mut engine);
    se_heat::install_heat(&mut engine);
    se_electric::install_electricity(&mut engine);
    se_physics::add_physics3d_systems(&mut engine, se_physics::Physics3dConfig::default());
    engine
}

struct Game {
    engine: Engine,
    dice: Dice,
    done: usize,
    refused: BTreeMap<String, usize>,
}

impl Game {
    fn new(seed: u64) -> Self {
        Self {
            engine: engine(),
            dice: Dice(seed),
            done: 0,
            refused: BTreeMap::new(),
        }
    }

    fn ids(&mut self) -> Vec<u64> {
        let mut query = self.engine.world.query::<&EntityId>();
        let mut ids: Vec<u64> = query.iter(&self.engine.world).map(|i| i.0).collect();
        ids.sort_unstable();
        ids
    }

    fn block(&mut self) -> Result<Command, String> {
        let d = &mut self.dice;
        let half = [0; 3].map(|_| d.real(0.01, 1.0));
        let at = [d.real(-8.0, 8.0), d.real(0.0, 3.0), d.real(-8.0, 8.0)];
        let material = d.pick(&[
            "oak", "steel", "copper", "concrete", "glass", "ice", "cotton",
        ]);
        let mut components = json!({
            "Transform3d": { "translation": at },
            "RealMaterial": { "material": material, "wet": d.below(4) == 0 },
            "Collider3d": { "shape": { "box": { "half_extents": half } } },
        });
        if d.below(3) == 0 {
            components["RigidBody3d"] = json!({ "kind": "dynamic" });
        }
        if d.below(5) == 0 {
            components["Health"] = json!({ "current": 100.0, "max": 100.0 });
        }
        let id = self
            .engine
            .world
            .get_resource_or_insert_with(IdAllocator::default)
            .allocate();
        Ok(Command::CreateEntity {
            id: Some(id),
            components: serde_json::from_value(components).unwrap(),
            scene_order: None,
        })
    }

    /// Une action tirée au sort ; les refus sont permis, pas les plantages.
    fn act(&mut self) {
        let ids = self.ids();
        let some = |d: &mut Dice| if ids.is_empty() { 1 } else { d.pick(&ids) };
        let d = &mut self.dice;
        let at = json!([d.real(-8.0, 8.0), d.real(0.0, 3.0), d.real(-8.0, 8.0)]);
        let what = d.below(12);
        let world = &mut self.engine.world;
        let plan: Result<Command, String> = match what {
            0 | 1 => self.block(),
            2 | 3 => {
                let mut r = json!({ "kind": d.pick(se_electric::KINDS), "position": at });
                for name in ["volts", "watts", "amps", "ohms", "internal"] {
                    if d.below(6) == 0 {
                        r[name] = json!(d.wide());
                    }
                }
                serde_json::from_value(r)
                    .map_err(|e| e.to_string())
                    .and_then(|r| se_electric::device_command(world, &r))
                    .map(|p| p.command)
            }
            4 | 5 => {
                let mut r = json!({ "from": some(d), "to": some(d) });
                if d.below(2) == 0 {
                    r["section"] = json!(d.wide());
                }
                if d.below(3) == 0 {
                    r["wires"] = json!(1);
                    r["from_pole"] = json!(d.pick(&["+", "-", "out"]));
                    r["to_pole"] = json!(d.pick(&["+", "-", "out"]));
                }
                // Cordon souple, souvent trop court.
                if d.below(3) == 0 {
                    r["flexible"] = json!(true);
                    if d.below(2) == 0 {
                        r["length"] = json!(d.wide());
                    }
                }
                serde_json::from_value(r)
                    .map_err(|e| e.to_string())
                    .and_then(|r| se_electric::cable_command(world, &r))
                    .map(|p| p.command)
            }
            6 => {
                let r = match d.below(5) {
                    0 => json!({ "id": some(d), "closed": d.below(2) == 0 }),
                    1 => json!({ "id": some(d), "on": d.below(2) == 0 }),
                    2 => json!({ "id": some(d), "repair": true }),
                    3 => json!({ "id": some(d), "volts": d.wide() }),
                    _ => json!({ "id": some(d), "watts": d.wide() }),
                };
                serde_json::from_value(r)
                    .map_err(|e| e.to_string())
                    .and_then(|r| se_electric::device_command(world, &r))
                    .map(|p| p.command)
            }
            7 => {
                let r = match d.below(5) {
                    0 | 1 => json!({ "id": some(d), "ignite": true }),
                    2 => json!({ "id": some(d), "watts": d.wide(), "seconds": d.real(0.1, 60.0) }),
                    3 => json!({ "id": some(d), "celsius": d.real(-270.0, 3500.0) }),
                    _ => json!({ "id": some(d), "start_celsius": d.real(-270.0, 3500.0) }),
                };
                serde_json::from_value(r)
                    .map_err(|e| e.to_string())
                    .and_then(|r| se_heat::heat_command(world, &r))
                    .map(|p| p.command)
            }
            8 => {
                let r = if d.below(3) == 0 {
                    json!({ "position": at, "size": [d.real(1.0, 9.0), 2.5, d.real(1.0, 9.0)],
                        "opening": [d.real(0.0, 2.0), d.real(0.0, 2.0)], "open": d.below(2) == 0 })
                } else {
                    Value::Null
                };
                if r.is_null() {
                    let r = json!({ "target": some(d), "liters_per_minute": d.real(1.0, 5000.0),
                        "liters": d.real(1.0, 100.0), "agent": d.pick(&["water", "foam"]) });
                    serde_json::from_value(r)
                        .map_err(|e| e.to_string())
                        .and_then(|r| se_heat::spray_command(world, &r))
                        .map(|p| p.command)
                } else {
                    serde_json::from_value(r)
                        .map_err(|e| e.to_string())
                        .and_then(|r| se_heat::room_command(world, &r))
                        .map(|p| p.command)
                }
            }
            9 => {
                let liquid = d.pick(&["water", "oil", "mercury", "gasoline", "ethanol"]);
                let r = json!({ "position": at, "size": [1.0, 1.0, 1.0],
                    "contents": [{ "liquid": liquid, "liters": d.real(0.0, 1000.0) }],
                    "outlet": { "diameter": d.real(0.005, 0.2), "open": d.below(2) == 0 } });
                serde_json::from_value(r)
                    .map_err(|e| e.to_string())
                    .and_then(|r| se_liquid::tank_command(world, r))
                    .map(|p| p.command)
            }
            10 => {
                let r = json!({ "position": at, "kiloamps": d.real(1.0, 300.0) });
                serde_json::from_value(r)
                    .map_err(|e| e.to_string())
                    .and_then(|r| se_electric::strike_command(world, &r))
                    .map(|p| p.command)
            }
            _ if ids.is_empty() => return,
            _ if d.below(2) == 0 => Ok(Command::DeleteEntity {
                id: EntityId(some(d)),
            }),
            _ => {
                let id = EntityId(some(d));
                let value = json!({ "translation": at,
                    "scale": [d.real(0.1, 3.0), d.real(0.1, 3.0), d.real(0.1, 3.0)] });
                Ok(Command::SetComponent {
                    id,
                    name: "Transform3d".to_owned(),
                    value,
                })
            }
        };
        let applied = plan.and_then(|command| {
            command
                .apply(&mut self.engine.world, &self.engine.registry)
                .map(|_| ())
                .map_err(|e| e.to_string())
        });
        match applied {
            Ok(()) => self.done += 1,
            Err(e) => {
                let key: String = e.chars().filter(|c| !c.is_ascii_digit()).take(70).collect();
                *self.refused.entry(key).or_default() += 1;
            }
        }
    }

    /// Une valeur qui n'est pas un nombre, ou une grandeur impossible.
    fn wrong(&mut self) -> Option<String> {
        fn scan<T: bevy_ecs::component::Component + std::fmt::Debug>(
            world: &mut bevy_ecs::world::World,
        ) -> Option<String> {
            let mut query = world.query::<(Option<&EntityId>, &T)>();
            query.iter(world).find_map(|(id, c)| {
                let text = format!("{c:?}");
                (text.contains("NaN") || text.contains("inf")).then(|| format!("{id:?} {text}"))
            })
        }
        let world = &mut self.engine.world;
        let found = scan::<Power>(world)
            .or_else(|| scan::<Heat>(world))
            .or_else(|| scan::<HeatState>(world))
            .or_else(|| scan::<LiquidTank>(world))
            .or_else(|| scan::<RoomAir>(world))
            .or_else(|| scan::<Shock>(world))
            .or_else(|| scan::<Transform3d>(world))
            .or_else(|| scan::<Bolt>(world));
        if found.is_some() {
            return found;
        }
        let mut query = world.query::<(Option<&EntityId>, &RoomAir)>();
        query.iter(world).find_map(|(id, r)| {
            (!(0.0..=0.25).contains(&r.oxygen) || !(1.0..=4000.0).contains(&r.temperature))
                .then(|| format!("{id:?} {r:?}"))
        })
    }

    fn save(&mut self) -> BTreeMap<u64, SerializedComponents> {
        let mut query = self
            .engine
            .world
            .query::<(bevy_ecs::entity::Entity, &EntityId)>();
        let all: Vec<_> = query
            .iter(&self.engine.world)
            .map(|(e, i)| (i.0, e))
            .collect();
        all.into_iter()
            .map(|(id, e)| {
                let c = self
                    .engine
                    .registry
                    .serialize_entity(&self.engine.world, e)
                    .unwrap();
                (id, c)
            })
            .collect()
    }
}

fn play(seed: u64, rounds: usize) -> Game {
    let mut game = Game::new(seed);
    for round in 0..rounds {
        game.act();
        let ticks = game.dice.below(8) as u64;
        game.engine.run_ticks(ticks);
        if let Some(wrong) = game.wrong() {
            panic!("graine {seed}, action {round} : {wrong}");
        }
    }
    game
}

/// Graine de départ et nombre de parties : `SE_GRAINE`, `SE_PARTIES`.
fn setting(name: &str, default: u64) -> u64 {
    std::env::var(name)
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(default)
}

#[test]
fn random_games_never_break_and_replay_the_same() {
    let first = setting("SE_GRAINE", 1);
    for seed in first..first + setting("SE_PARTIES", 3) {
        let mut game = play(seed, 250);
        let end = game.save();
        println!(
            "graine {seed} : {} actions, {} objets",
            game.done,
            end.len()
        );
        if std::env::var_os("SE_GRAINE").is_some() {
            println!("{:#?}", game.refused);
        }
        assert!(game.done > 100, "{:?}", game.refused);
        let again = play(seed, 250).save();
        for (id, components) in &end {
            let other = again.get(id);
            assert_eq!(other, Some(components), "graine {seed}, entité {id}");
        }
        assert_eq!(end.len(), again.len());
    }
}

/// Nombres et mots de `value`, chacun avec son chemin.
fn leaves(path: &str, value: &Value, out: &mut BTreeMap<String, Value>) {
    match value {
        Value::Object(map) => map
            .iter()
            .for_each(|(k, v)| leaves(&format!("{path}.{k}"), v, out)),
        Value::Array(list) => list
            .iter()
            .enumerate()
            .for_each(|(i, v)| leaves(&format!("{path}[{i}]"), v, out)),
        leaf => {
            out.insert(path.to_owned(), leaf.clone());
        }
    }
}

/// Écarts entre deux parties : mots différents, ou nombres éloignés de plus de 3 %.
fn gaps(
    a: &BTreeMap<u64, SerializedComponents>,
    b: &BTreeMap<u64, SerializedComponents>,
) -> Vec<String> {
    const LOOKED: [&str; 7] = [
        "Electric",
        "Power",
        "Cable",
        "Heat",
        "HeatState",
        "LiquidTank",
        "RoomAir",
    ];
    let flat = |s: &BTreeMap<u64, SerializedComponents>| {
        let mut out = BTreeMap::new();
        for (id, components) in s {
            for name in LOOKED {
                if let Some(c) = components.get(name) {
                    leaves(&format!("{id}.{name}"), c, &mut out);
                }
            }
        }
        out
    };
    let (a, b) = (flat(a), flat(b));
    let keys: std::collections::BTreeSet<&String> = a.keys().chain(b.keys()).collect();
    keys.into_iter()
        // Un feu grossit de façon exponentielle : le rythme des échanges, qui repart de zéro,
        // suffit à le décaler. Seuls comptent ici l'état gardé et la mousse.
        .filter(|k| {
            !(k.contains(".Heat") || k.contains(".RoomAir"))
                || k.ends_with(".strength")
                || k.contains(".foam[")
        })
        .filter_map(|k| {
            let (x, y) = (a.get(k), b.get(k));
            let near = match (x.and_then(Value::as_f64), y.and_then(Value::as_f64)) {
                (Some(x), Some(y)) => (x - y).abs() <= 0.03 * x.abs().max(y.abs()) + 0.02,
                _ => x == y,
            };
            (!near).then(|| format!("{k} : {x:?} contre {y:?}"))
        })
        .collect()
}

#[test]
fn a_reloaded_game_goes_on_like_the_original() {
    let first = setting("SE_GRAINE", 1);
    let mut all = Vec::new();
    for seed in first..first + setting("SE_PARTIES", 3) {
        let mut game = play(seed, 120);
        let mut copy = Game::new(seed);
        for (id, components) in game.save() {
            Command::CreateEntity {
                id: Some(EntityId(id)),
                components,
                scene_order: None,
            }
            .apply(&mut copy.engine.world, &copy.engine.registry)
            .unwrap();
        }
        game.engine.run_ticks(100);
        copy.engine.run_ticks(100);
        let found = gaps(&game.save(), &copy.save());
        println!("graine {seed} : {} écarts", found.len());
        all.extend(found.into_iter().map(|g| format!("graine {seed}, {g}")));
    }
    assert!(all.is_empty(), "{:#?}", &all[..all.len().min(60)]);
}
