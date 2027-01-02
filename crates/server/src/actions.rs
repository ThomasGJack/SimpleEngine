//! Actions instantanées au serveur (phase 141) : envoi aux joueurs des portes et objets posés
//! en cours de partie, et outils MCP `action_perform`, `action_stats`, `action_probe`,
//! `combat_body`.

use std::time::Duration;

use glam::Vec3;
use se_action::{Action, Pickup, Probe, ProbeEvent, ProbeReport, ProbeSettings, ProbeTargets};
use se_building::WorldObject;
use se_combat::{Health, Weapon};
use se_command::EntityId;
use se_ecs::entity::Entity;
use se_ecs::query::{Or, With, Without};
use se_ecs::world::World;
use se_ecs::{
    Bolt, Cable, EffectStart, Electric, GasVolume, HerdMember, LiquidTank, Magnet, Model3d,
    Planting, SmokeFire, Spray, Transform, Transform3d,
};
use se_living_city::server::LivingPart;
use se_mcp::{McpRequest, Permission, ToolContent, ToolDef, ToolHints};
use se_nav::NavDoor;
use se_net::{NetId, Replicated};
use se_physics::{
    Collider, Collider3d, CollisionMask, Physics3d, QueryFilter3d, RayQuery3d, RigidBody3d,
};
use se_xr::Grabbable;
use serde_json::{Map, Value, json};

use crate::GameServer;

/// Nom du joueur témoin de `action_probe`.
const PROBE_NAME: &str = "Essai des actions";
/// Latence aller-retour maximale simulée (ms).
const MAX_LATENCY_MS: f64 = 400.0;
/// Place libre qu'il faut devant et derrière le joueur témoin (m).
const PROBE_ROOM: f32 = 7.0;

type Out = Result<(Vec<ToolContent>, String), String>;

/// Ce qui agit ou se tient : porte, objet à ramasser, appareil, gaz, cuve, jet d'eau.
type Working = Or<(
    With<NavDoor>,
    With<Pickup>,
    With<Grabbable>,
    With<SmokeFire>,
    With<GasVolume>,
    With<Planting>,
    With<HerdMember>,
    With<Electric>,
    With<Cable>,
    With<Magnet>,
    With<Bolt>,
    With<LiquidTank>,
    With<Spray>,
    (With<RigidBody3d>, With<Model3d>),
)>;

/// Ce qui se voit, s'entend ou arrête un joueur : décor, lampes, eau, sons, jeux 2D.
type Visible = Or<(
    Or<(
        With<Model3d>,
        With<Collider3d>,
        With<se_ecs::PointLight>,
        With<se_ecs::DirectionalLight>,
        With<se_ecs::Water>,
        With<se_ecs::ParticleEmitter>,
        With<se_ecs::Decal3d>,
        With<se_ecs::Billboard>,
        With<se_ecs::GrassField>,
        With<se_ecs::WorldPanel>,
        With<se_ecs::MapMarker>,
        With<se_ecs::WindSource>,
        With<se_audio::AudioEmitter>,
        With<se_ecs::WindCloth>,
        With<se_ecs::RopeLine>,
    )>,
    Or<(
        With<se_audio::AudioOccluder>,
        With<se_audio::ReverbZone>,
        With<se_audio::MusicTrigger>,
        With<se_ecs::ScatterField>,
        With<se_ecs::Flock>,
        Or<(With<se_ecs::ReflectionProbe>, With<se_ecs::BakedLighting>)>,
        With<se_ecs::LiquidFlow>,
        With<se_ecs::RenderSettings>,
        With<se_ecs::RenderStyle>,
        With<se_ecs::AdvancedRendering>,
        With<se_ecs::PlayerCamera>,
        With<se_character::Character>,
        With<se_character::Figure>,
        With<se_ecs::MachinePart>,
    )>,
    Or<(
        With<se_ecs::Sprite>,
        With<se_ecs::Tilemap>,
        With<se_ecs::Light2d>,
        With<se_ecs::Lighting2d>,
        With<se_ecs::Occluder2d>,
        With<se_ecs::ParallaxLayer>,
        With<se_ecs::Weather2d>,
        With<Collider>,
    )>,
)>;

/// Un objet posé pendant la partie (MCP, script) part vers les joueurs, comme ceux de la scène.
/// Les objets d'un chantier et de la ville vivante ont leur propre règle.
pub fn mark_replicated(world: &mut World) {
    let mut working =
        world.query_filtered::<Entity, (Working, With<Transform3d>, Without<Replicated>)>();
    let mut visible = world.query_filtered::<Entity, (
        Visible,
        With<EntityId>,
        Or<(With<Transform3d>, With<Transform>)>,
        Without<Replicated>,
        Without<WorldObject>,
        Without<LivingPart>,
    )>();
    let mut new: Vec<Entity> = working.iter(world).collect();
    new.extend(visible.iter(world));
    for entity in new {
        world.entity_mut(entity).insert(Replicated);
    }
}

/// Éteint les explosions finies : un joueur qui arrive plus tard ne les revoit pas.
pub fn end_explosions(world: &mut World) {
    /// Durée (s) d'une boule de feu et de sa fumée.
    const OVER: f32 = 30.0;
    let now = se_core::effect_time(world);
    let mut query = world.query::<(Entity, &SmokeFire, &EffectStart)>();
    let over: Vec<(Entity, SmokeFire)> = query
        .iter(world)
        .filter(|(_, fire, effect)| {
            fire.enabled
                && fire.burst > 0.0
                && fire.power <= 0.0
                && fire.smoke <= 0.0
                && fire.repeat <= 0.0
                && now - effect.start > OVER
        })
        .map(|(entity, fire, _)| (entity, *fire))
        .collect();
    for (entity, mut fire) in over {
        fire.enabled = false;
        world.entity_mut(entity).insert(fire);
    }
}

/// Essai en cours : joueur témoin, entités posées pour lui, réponse attendue par l'IA.
pub struct ProbeRun {
    probe: Probe,
    request: McpRequest,
    dummy: Option<(Entity, Vec3, Vec3)>,
    spawned: Vec<Entity>,
    moved_at: u32,
}

/// Réponse d'un essai terminé, à journaliser par le serveur MCP.
pub(crate) struct ProbeAnswer {
    pub(crate) request: McpRequest,
    pub(crate) result: Out,
}

/// Outils de ce module.
#[must_use]
pub fn tool_defs() -> Vec<ToolDef> {
    let object = |properties: Value, required: &[&str]| json!({ "type": "object", "properties": properties, "required": required });
    vec![
        ToolDef {
            name: "action_perform",
            description: "Fait agir un joueur ou un bot sur un objet, avec exactement les vérifications d'un vrai client (vivant, portée, mur, verrou, bras libres, place dans l'inventaire) : `player` = `id` de list_players, `action` = « open » / « close » (porte, nav_door_add), « take » (objet Pickup, action_object_add), « grab » (objet Grabbable) ou « drop » (lâche ce qu'il porte), `target` = ID d'entité de l'objet (inutile pour drop). Renvoie accepté ou la raison du refus ; un refus ne compte pas pour l'anti-triche.",
            schema: object(
                json!({
                    "player": { "type": "integer", "minimum": 1 },
                    "action": { "type": "string", "enum": ["open", "close", "take", "grab", "drop"] },
                    "target": { "type": "integer", "minimum": 0 }
                }),
                &["player", "action"],
            ),
            permission: Permission::Run,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "action_stats",
            description: "Gestes instantanés des joueurs (portes, objets) jugés par le serveur : demandes, acceptées, refusées, suspectes (qu'un client honnête n'enverrait pas, transmises à l'anti-triche), réglages de tolérance, et les `last` dernières décisions (défaut 10) avec leur raison.",
            schema: object(
                json!({ "last": { "type": "integer", "minimum": 0, "maximum": 64 } }),
                &[],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
        ToolDef {
            name: "action_probe",
            description: "Mesure ce que ressent un joueur à `latency_ms` de latence aller-retour (défaut 150) : un joueur témoin se connecte pour de vrai, ouvre et ferme une porte, tire sur la tête, le torse, les bras et les jambes d'une cible qui bouge, puis tout est retiré. Pour chaque geste : images avant que l'effet se voie (`frames`, 1 = dès l'image suivante), délai de confirmation du serveur, accord entre ce que le joueur a vu et ce que le serveur a jugé. `passed` : tout s'est vu dès l'image suivante et le serveur a tout confirmé. Dure environ 8 s ; monde 3D (player_model dans le .seserver).",
            schema: object(
                json!({
                    "latency_ms": { "type": "number", "minimum": 0, "maximum": MAX_LATENCY_MS },
                    "doors": { "type": "integer", "description": "Portes essayées (défaut : 2)", "minimum": 0, "maximum": 6 },
                    "shots": { "type": "integer", "description": "Tirs essayés (défaut : 8)", "minimum": 0, "maximum": 20 }
                }),
                &[],
            ),
            permission: Permission::Run,
            hints: ToolHints::CHANGE,
        },
        ToolDef {
            name: "combat_body",
            description: "Corps touchable d'un joueur, d'un bot ou d'un PNJ avec Health (`id` = ID réseau de list_players) dans un monde 3D : capsules tête, torse, bras, jambes (bouts et rayon en mètres, dans le monde), telles qu'un tireur les voyait il y a `rewind_ms` ms (défaut 0). Viser le milieu d'une capsule avec combat_fire et le même `rewind_ms` touche cette partie. Dégâts par partie : champ `parts` du composant Weapon ({\"head\": 2, \"torso\": 1, \"arms\": 0.75, \"legs\": 0.75}) ; corps sur mesure : composant HitBody.",
            schema: object(
                json!({
                    "id": { "type": "integer", "minimum": 1 },
                    "rewind_ms": { "type": "number", "minimum": 0 }
                }),
                &["id"],
            ),
            permission: Permission::Read,
            hints: ToolHints::READ,
        },
    ]
}

/// Exécute un outil de ce module ; `None` si `tool` n'en fait pas partie. `action_probe`
/// répond plus tard : voir [`start_probe`].
pub fn call(game: &mut GameServer, tool: &str, args: &Map<String, Value>) -> Option<Out> {
    Some(match tool {
        "action_perform" => perform(game, args),
        "action_stats" => {
            let last = args.get("last").and_then(Value::as_u64).unwrap_or(10) as usize;
            let stats = game.actions.stats();
            let mut recent: Vec<_> = game.actions.recent().rev().take(last).collect();
            recent.reverse();
            let summary = format!(
                "{} gestes, {} acceptés, {} refusés, {} suspects",
                stats.requests, stats.accepted, stats.refused, stats.suspicious
            );
            let value =
                json!({ "stats": stats, "settings": game.actions.config, "recent": recent });
            Ok((vec![ToolContent::Json(value)], summary))
        }
        "combat_body" => combat_body(game, args),
        "action_probe" => Err("action_probe répond après l'essai : l'appeler par MCP".to_owned()),
        _ => return None,
    })
}

fn net_id(args: &Map<String, Value>, key: &str) -> Result<u32, String> {
    args.get(key)
        .and_then(Value::as_u64)
        .and_then(|n| u32::try_from(n).ok())
        .ok_or_else(|| format!("argument « {key} » manquant : ID réseau (`id` de list_players)"))
}

fn entity_by_net_id(world: &mut World, id: u32) -> Option<Entity> {
    world
        .query::<(Entity, &NetId)>()
        .iter(world)
        .find_map(|(e, n)| (n.0 == id).then_some(e))
}

fn perform(game: &mut GameServer, args: &Map<String, Value>) -> Out {
    let player = net_id(args, "player")?;
    if game.net.entity_of(player).is_none() {
        let known: Vec<u32> = game
            .net
            .viewer_stats(&game.engine.world)
            .iter()
            .map(|s| s.net_id)
            .collect();
        return Err(format!(
            "joueur {player} introuvable ; joueurs et bots : {known:?}"
        ));
    }
    let kind = args
        .get("action")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let mut target = || -> Result<u32, String> {
        let id = args
            .get("target")
            .and_then(Value::as_u64)
            .ok_or("argument « target » manquant : ID d'entité de la porte ou de l'objet")?;
        let world = &mut game.engine.world;
        mark_replicated(world);
        game.net.assign_net_ids(world);
        let mut objects = world.query_filtered::<
            (&EntityId, &NetId),
            Or<(With<NavDoor>, With<Pickup>, With<Grabbable>)>,
        >();
        let found: Vec<(u64, u32)> = objects.iter(world).map(|(e, n)| (e.0, n.0)).collect();
        found
            .iter()
            .find_map(|(e, n)| (*e == id).then_some(*n))
            .ok_or_else(|| {
                let mut ids: Vec<u64> = found.iter().map(|(e, _)| *e).collect();
                ids.sort_unstable();
                format!("entité {id} : ni porte ni objet ; portes et objets : {ids:?}")
            })
    };
    let action = match kind {
        "open" | "close" => Action::Door {
            target: target()?,
            open: kind == "open",
        },
        "take" => Action::Take { target: target()? },
        "grab" => Action::Grab { target: target()? },
        "drop" => Action::Drop {},
        other => {
            return Err(format!(
                "argument « action » : open, close, take, grab ou drop attendu, reçu « {other} »"
            ));
        }
    };
    let (tick, rate) = (game.net.tick(), game.net.config().tick_rate.max(1.0) as f32);
    let result = game.actions.rehearse(
        &mut game.engine.world,
        &game.engine.registry,
        &mut game.xr,
        player,
        action,
        tick,
        rate,
    );
    let summary = match &result.reason {
        None => format!("{kind} : accepté pour le joueur {player}"),
        Some(reason) => format!("{kind} : refusé, {reason}"),
    };
    // Les raisons citent l'ID réseau, celui que voient les joueurs.
    let value = json!({
        "accepted": result.accepted,
        "reason": result.reason,
        "target_net_id": action.target(),
        "tick": tick,
    });
    Ok((vec![ToolContent::Json(value)], summary))
}

fn combat_body(game: &mut GameServer, args: &Map<String, Value>) -> Out {
    let id = net_id(args, "id")?;
    let rewind_ms = args.get("rewind_ms").and_then(Value::as_f64).unwrap_or(0.0);
    let tick = f64::from(game.net.tick()) - rewind_ms * game.combat.config.tick_rate / 1000.0;
    let world = &mut game.engine.world;
    let entity = entity_by_net_id(world, id)
        .ok_or_else(|| format!("entité réseau {id} introuvable (voir list_players)"))?;
    let zones = game
        .combat
        .body_at(world, id, entity, tick)
        .ok_or_else(|| {
            format!(
                "entité {id} absente de l'historique 3D : il lui faut Health et Transform3d, et un \
             rembobinage d'au plus {} ms",
                game.combat.config.max_rewind_ms
            )
        })?;
    let rows: Vec<Value> = zones
        .iter()
        .map(|z| json!({ "part": z.part, "a": z.a, "b": z.b, "center": (z.a + z.b) * 0.5, "radius": z.radius }))
        .collect();
    let summary = format!("entité {id} : {} zones", rows.len());
    let value = json!({ "id": id, "rewind_ms": rewind_ms, "zones": rows });
    Ok((vec![ToolContent::Json(value)], summary))
}

/// Lance l'essai demandé par `request` ; la réponse part quand il est fini. `Some` : refusé
/// tout de suite.
pub(crate) fn start_probe(game: &mut GameServer, request: McpRequest) -> Option<ProbeAnswer> {
    match probe_settings(game, &request.args)
        .and_then(|s| Probe::start(s).map_err(|e| format!("essai impossible à lancer : {e}")))
    {
        Ok(probe) => {
            game.probe = Some(ProbeRun {
                probe,
                request,
                dummy: None,
                spawned: Vec::new(),
                moved_at: 0,
            });
            None
        }
        Err(e) => Some(ProbeAnswer {
            request,
            result: Err(e),
        }),
    }
}

/// Adresse par laquelle un joueur témoin rejoint ce serveur, sur la même machine.
pub(crate) fn probe_address(game: &GameServer) -> Result<std::net::SocketAddr, String> {
    let mut server = game
        .net
        .local_addr()
        .ok_or("le serveur n'écoute sur aucune adresse")?;
    if server.ip().is_unspecified() {
        server.set_ip([127, 0, 0, 1].into());
    }
    Ok(server)
}

fn probe_settings(game: &GameServer, args: &Map<String, Value>) -> Result<ProbeSettings, String> {
    if game.probe.is_some() {
        return Err("un essai est déjà en cours : attendre son résultat (environ 8 s)".to_owned());
    }
    if game.net.config().player_model.is_none() {
        return Err(
            "essai prévu pour un monde 3D : mettre `player_model` dans le .seserver".to_owned(),
        );
    }
    let latency = args
        .get("latency_ms")
        .and_then(Value::as_f64)
        .unwrap_or(150.0);
    if !(0.0..=MAX_LATENCY_MS).contains(&latency) {
        return Err(format!(
            "« latency_ms » = {latency} : entre 0 et {MAX_LATENCY_MS} attendu"
        ));
    }
    let count = |key: &str, default: u64, max: u64| {
        let n = args.get(key).and_then(Value::as_u64).unwrap_or(default);
        u32::try_from(n.min(max)).unwrap_or_default()
    };
    let server = probe_address(game)?;
    let connect_token = if game.net.is_secure() {
        // Un vrai joueur tire son identifiant au hasard ; celui du témoin est réservé.
        let token = game.net.issue_connect_token(u64::MAX - 141);
        Some(token.map_err(|e| e.to_string())?)
    } else {
        None
    };
    Ok(ProbeSettings {
        server,
        name: PROBE_NAME.to_owned(),
        latency: Duration::from_secs_f64(latency / 1000.0),
        doors: count("doors", 2, 6),
        shots: count("shots", 8, 20),
        connect_token,
    })
}

/// Avance l'essai en cours. `Some` : il vient de finir, et ses entités sont retirées.
pub(crate) fn advance_probe(game: &mut GameServer) -> Option<ProbeAnswer> {
    let mut run = game.probe.take()?;
    // L'IA n'attend plus (délai dépassé, déconnexion) : on range quand même.
    let result = match run.probe.poll() {
        Some(ProbeEvent::Joined(player)) => match place_targets(game, &mut run, player) {
            Ok(targets) => {
                run.probe.send_targets(targets);
                None
            }
            Err(e) => Some(Err(e)),
        },
        Some(ProbeEvent::Done(result)) => Some(result.map(|r| describe(&r))),
        None => None,
    };
    // La cible va et vient : le serveur doit rembobiner pour juger ce que le tireur a vu.
    let tick = game.net.tick();
    if let Some((entity, middle, side)) = run.dummy
        && run.moved_at != tick
        && let Some(mut t) = game.engine.world.get_mut::<Transform3d>(entity)
    {
        run.moved_at = tick;
        let seconds = f64::from(tick) / game.net.config().tick_rate.max(1.0);
        t.translation = middle + side * (seconds * 1.6).sin() as f32;
    }
    let Some(result) = result else {
        game.probe = Some(run);
        return None;
    };
    for entity in run.spawned.drain(..) {
        game.engine.world.despawn(entity);
    }
    Some(ProbeAnswer {
        request: run.request,
        result,
    })
}

/// Pose la porte et la cible autour du joueur témoin, du côté où rien ne gêne, et l'arme.
fn place_targets(
    game: &mut GameServer,
    run: &mut ProbeRun,
    player: u32,
) -> Result<ProbeTargets, String> {
    let avatar = game
        .net
        .entity_of(player)
        .ok_or("le joueur témoin est déjà parti")?;
    let world = &mut game.engine.world;
    let feet = world
        .get::<Transform3d>(avatar)
        .ok_or("le joueur témoin n'a pas de position 3D")?
        .translation;
    let clear = |dir: Vec3, room: f32| {
        let ray = RayQuery3d {
            origin: feet + Vec3::Y * 1.2,
            dir,
            max_distance: room,
        };
        let filter = QueryFilter3d {
            layers: CollisionMask::ALL,
            fixed_only: false,
            exclude: Some(avatar),
            ..QueryFilter3d::default()
        };
        world
            .get_resource::<Physics3d>()
            .is_none_or(|p| p.cast_ray_where(&ray, &filter, &|_| true).is_none())
    };
    let ahead = [Vec3::NEG_Z, Vec3::X, Vec3::Z, Vec3::NEG_X]
        .into_iter()
        .find(|d| {
            let side = d.cross(Vec3::Y);
            clear(*d, PROBE_ROOM)
                && clear((*d * 6.0 + side).normalize(), PROBE_ROOM)
                && clear((*d * 6.0 - side).normalize(), PROBE_ROOM)
                && clear(-*d, 2.0)
        })
        .ok_or_else(|| {
            format!(
                "pas de place pour l'essai autour du point d'apparition {feet} : il faut \
                 {PROBE_ROOM} m libres d'un côté"
            )
        })?;
    let door = world
        .spawn((
            NavDoor::default(),
            Model3d::new("@cube"),
            Transform3d {
                translation: feet - ahead * 1.4 + Vec3::Y * 1.05,
                rotation: Vec3::new(0.0, ahead.x.atan2(ahead.z).to_degrees(), 0.0),
                ..Transform3d::IDENTITY
            },
            Replicated,
        ))
        .id();
    let middle = feet + ahead * 6.0;
    let dummy = world
        .spawn((
            Health::full(1.0e6),
            Transform3d {
                translation: middle,
                ..Transform3d::IDENTITY
            },
            Replicated,
        ))
        .id();
    if world.get::<Weapon>(avatar).is_none() {
        world.entity_mut(avatar).insert(Weapon::default());
    }
    run.spawned.extend([door, dummy]);
    run.dummy = Some((dummy, middle, ahead.cross(Vec3::Y)));
    game.net.assign_net_ids(world);
    let id = |e: Entity| world.get::<NetId>(e).map(|n| n.0);
    match (id(door), id(dummy)) {
        (Some(door), Some(dummy)) => Ok(ProbeTargets { door, dummy }),
        _ => Err("entités d'essai sans identifiant réseau".to_owned()),
    }
}

fn describe(report: &ProbeReport) -> (Vec<ToolContent>, String) {
    let total = report.gestures.len();
    let confirmed: Vec<f32> = report
        .gestures
        .iter()
        .filter_map(|g| g.confirmed_ms)
        .collect();
    let average = confirmed.iter().sum::<f32>() / confirmed.len().max(1) as f32;
    let summary = format!(
        "{} à {:.0} ms : effet visible en {} image(s) au plus, {}/{total} gestes confirmés tels que vus, réponse du serveur en {average:.0} ms",
        if report.passed() {
            "réussi"
        } else {
            "à revoir"
        },
        report.latency_ms,
        report.worst_frames(),
        report.agreed(),
    );
    let value = json!({
        "passed": report.passed(),
        "latency_ms": report.latency_ms,
        "measured_rtt_ms": report.measured_rtt_ms.round(),
        "longest_frame_ms": report.longest_frame_ms.round(),
        "worst_frames": report.worst_frames(),
        "agreed": report.agreed(),
        "gestures": report.gestures,
        "average_confirmation_ms": average.round(),
    });
    (vec![ToolContent::Json(value)], summary)
}
