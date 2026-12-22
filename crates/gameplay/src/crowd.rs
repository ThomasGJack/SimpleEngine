//! Fonctions `crowd.*` (Luau) et outils `crowd_*` (MCP) de la phase 139 : files d'attente,
//! groupes, abris au combat, réglage de l'évitement. Le mouvement lui-même est dans `se_nav`.

use bevy_ecs::prelude::{Entity, Local, Query, Res, ResMut, With, Without};
use glam::{Vec2, Vec3};
use se_command::EntityId;
use se_core::FixedStep;
use se_ecs::{Name, Transform3d};
use se_nav::{
    CrowdBodies, CrowdBody, NavAgent, NavCover, NavCrowd, NavGroup, NavMode, NavQueue,
    NavQueueTicket, NavWander, NavWorld, find_cover, leave_queue,
};
use se_physics::Physics3d;
use se_script::Player;
use serde_json::{Value, json};

use crate::service::{Args, ServiceDef, opt, req};
use crate::tx::{GameComponent, Tx, staged};
use crate::{GameResult, GameplayError, service};

/// PNJ concernés au plus par un appel.
const MAX_IDS: usize = 5000;

impl GameComponent for NavAgent {
    const NAME: &'static str = "NavAgent";
}
impl GameComponent for NavWander {
    const NAME: &'static str = "NavWander";
}
impl GameComponent for NavQueue {
    const NAME: &'static str = "NavQueue";
}
impl GameComponent for NavQueueTicket {
    const NAME: &'static str = "NavQueueTicket";
}
impl GameComponent for NavGroup {
    const NAME: &'static str = "NavGroup";
}
impl GameComponent for NavCover {
    const NAME: &'static str = "NavCover";
}
impl GameComponent for NavCrowd {
    const NAME: &'static str = "NavCrowd";
}

/// Tous les services de l'espace `crowd`.
#[must_use]
pub fn services() -> Vec<ServiceDef> {
    vec![
        service!(
            "crowd",
            "queue",
            Write,
            "Crée une file d'attente (guichet, comptoir, arrêt de bus), ou en pose une sur une entité. La file part derrière la tête et se replie contre un mur. Ensuite : crowd.join.",
            [
                opt("entity", "integer", "ID d'une entité existante"),
                opt("x", "number", "position X de la tête de file"),
                opt("y", "number", "hauteur du sol"),
                opt("z", "number", "position Z"),
                opt(
                    "yaw",
                    "number",
                    "où regarde la tête, en degrés (0 : vers −Z ; la file part à l'opposé)"
                ),
                opt("name", "string", "nom (défaut « file »)"),
                opt(
                    "spacing",
                    "number",
                    "écart entre deux personnes (défaut 1,1 m)"
                ),
                opt(
                    "serve_s",
                    "number",
                    "temps pour servir une personne (défaut 5 s ; 0 : attendre crowd.serve)"
                ),
                opt("places", "integer", "places (défaut 30)"),
                opt(
                    "exit",
                    "array",
                    "[x, y, z] où aller une fois servi (défaut : reprendre sa route)"
                )
            ],
            s_queue
        ),
        service!(
            "crowd",
            "join",
            Write,
            "Envoie des PNJ faire la queue : ils prennent place dans l'ordre d'arrivée, avancent, sont servis (on_served) puis reprennent leur route.",
            [
                req("queue", "integer", "ID de la file"),
                req("entities", "array", "IDs des PNJ")
            ],
            s_join
        ),
        service!(
            "crowd",
            "serve",
            Write,
            "Sert tout de suite la personne en tête de la file.",
            [req("queue", "integer", "ID de la file")],
            s_serve
        ),
        service!(
            "crowd",
            "line",
            Read,
            "État d'une file : personnes dans l'ordre, celles qui arrivent, nombre de servis.",
            [req("queue", "integer", "ID de la file")],
            s_line
        ),
        service!(
            "crowd",
            "group",
            Write,
            "Fait marcher des PNJ ensemble : le premier mène, les autres l'entourent, passent en file dans un passage étroit, et il attend les retardataires. Diriger le chef suffit.",
            [
                req("entities", "array", "IDs, le chef d'abord"),
                opt("abreast", "integer", "personnes de front (défaut 3)"),
                opt("gap", "number", "écart entre deux membres (défaut 0,9 m)")
            ],
            s_group
        ),
        service!(
            "crowd",
            "take_cover",
            Write,
            "Met des PNJ à l'abri d'adversaires, derrière un mur, une caisse ou un talus. Ils se cachent, se montrent par moments (l'instant de tirer) et changent de place si on les contourne.",
            [
                req("entities", "array", "IDs des PNJ"),
                req("from", "array", "IDs des adversaires"),
                opt(
                    "radius",
                    "number",
                    "distance maximale de l'abri (défaut 20 m)"
                ),
                opt(
                    "hide_s",
                    "number",
                    "temps caché entre deux sorties (défaut 3 s)"
                ),
                opt(
                    "peek_s",
                    "number",
                    "durée d'une sortie (défaut 1,5 s ; 0 : ne jamais se montrer)"
                )
            ],
            s_take_cover
        ),
        service!(
            "crowd",
            "find_cover",
            Read,
            "Cherche le meilleur abri autour d'une entité, face à des adversaires, sans la déplacer.",
            [
                req("entity", "integer", "ID de celui qui se cache"),
                req("from", "array", "IDs des adversaires"),
                opt("radius", "number", "distance maximale (défaut 20 m)")
            ],
            s_find_cover
        ),
        service!(
            "crowd",
            "leave",
            Write,
            "Libère des PNJ : ils quittent leur file, leur groupe et leur abri, et reprennent leur allure.",
            [req("entities", "array", "IDs des PNJ")],
            s_leave
        ),
        service!(
            "crowd",
            "style",
            Write,
            "Règle la façon dont les foules s'évitent, pour tout le monde. Sans argument : valeurs d'origine.",
            [
                opt(
                    "avoidance",
                    "boolean",
                    "s'écarter avant de se toucher (défaut vrai)"
                ),
                opt("horizon", "number", "secondes d'avance (défaut 2)"),
                opt("body_radius", "number", "rayon d'un corps (défaut 0,25 m)"),
                opt(
                    "keep_side",
                    "number",
                    "côté tenu face à quelqu'un : 1 à droite, -1 à gauche, 0 aucun (défaut 1)"
                )
            ],
            s_style
        ),
    ]
}

fn ids(a: &Args<'_>, name: &str) -> GameResult<Vec<EntityId>> {
    let mut ids: Vec<EntityId> = a.parse(name, "une liste d'identifiants, ex. [3, 4]")?;
    if ids.is_empty() || ids.len() > MAX_IDS {
        return Err(GameplayError::arg(
            name,
            &format!("de 1 à {MAX_IDS} identifiants d'entités"),
        ));
    }
    let mut seen = std::collections::BTreeSet::new();
    ids.retain(|id| seen.insert(id.0));
    Ok(ids)
}

fn between(a: &Args<'_>, name: &str, default: f32, low: f32, high: f32) -> GameResult<f32> {
    let v = a.f64_or(name, f64::from(default))? as f32;
    if (low..=high).contains(&v) {
        Ok(v)
    } else {
        Err(GameplayError::arg(
            name,
            &format!("un nombre de {low} à {high}"),
        ))
    }
}

/// Le PNJ marche déjà, ou sait marcher à partir de maintenant.
fn walker(tx: &mut Tx<'_>, id: EntityId) -> GameResult<NavAgent> {
    tx.check(id)?;
    if tx.get::<Transform3d>(id)?.is_none() {
        return Err(GameplayError::arg(
            "entities",
            &format!("des entités placées en 3D (l'entité {id} n'a pas de Transform3d)"),
        ));
    }
    Ok(tx.get::<NavAgent>(id)?.unwrap_or_default())
}

fn queue_of(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<(EntityId, NavQueue)> {
    let id = a.id("queue")?;
    Ok((id, tx.require(id, "crowd.queue en crée une")?))
}

/// Ceux d'une file : `(rang, id)`, dans l'ordre ; ceux qui arrivent à la fin.
fn line(tx: &mut Tx<'_>, queue: EntityId) -> GameResult<Vec<(Option<u32>, EntityId)>> {
    let mut all = Vec::new();
    for id in tx.ids_with::<NavQueueTicket>() {
        if let Some(t) = tx.get::<NavQueueTicket>(id)?
            && t.queue == queue
        {
            all.push((t.place, id));
        }
    }
    all.sort_by_key(|(place, id)| (place.unwrap_or(u32::MAX), id.0));
    Ok(all)
}

fn s_queue(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let exit = match a.value("exit") {
        Some(v) if !v.is_null() => Some(a.parse::<Vec3>("exit", "une position [x, y, z]")?),
        _ => None,
    };
    let queue = NavQueue {
        spacing: between(a, "spacing", 1.1, 0.6, 10.0)?,
        serve_s: between(a, "serve_s", 5.0, 0.0, 3600.0)?,
        places: a.u64_or("places", 30)?.clamp(1, 1000) as u32,
        exit,
        ..NavQueue::default()
    };
    let given = ["x", "z"].iter().any(|k| a.value(k).is_some());
    let place = |old: Transform3d| -> GameResult<Transform3d> {
        let mut t = old;
        if given {
            t.translation = Vec3::new(
                a.f64_or("x", 0.0)? as f32,
                a.f64_or("y", 0.0)? as f32,
                a.f64_or("z", 0.0)? as f32,
            );
        }
        t.rotation.y = a.f64_or("yaw", f64::from(t.rotation.y))? as f32;
        if t.translation.is_finite() && t.rotation.is_finite() {
            Ok(t)
        } else {
            Err(GameplayError::arg("x", "des nombres finis"))
        }
    };
    let id = match a.opt_id("entity")? {
        Some(id) => {
            tx.check(id)?;
            let old = tx.get::<Transform3d>(id)?;
            if old.is_none() && !given {
                return Err(GameplayError::arg(
                    "x",
                    "une position, car l'entité n'en a pas",
                ));
            }
            if tx.get::<NavAgent>(id)?.is_some() {
                return Err(GameplayError::arg(
                    "entity",
                    "un lieu fixe (guichet, comptoir), pas un PNJ qui marche",
                ));
            }
            tx.set(id, place(old.unwrap_or_default())?)?;
            tx.set(id, queue)?;
            id
        }
        None => {
            if !given {
                return Err(GameplayError::arg(
                    "x",
                    "une position (x, z), ou `entity` pour une entité placée",
                ));
            }
            let name = a.opt_str("name")?.unwrap_or("file").to_owned();
            let at = place(Transform3d::default())?;
            tx.create(vec![staged(Name(name)), staged(at), staged(queue)])
        }
    };
    Ok(json!({ "queue": id }))
}

fn s_join(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let (queue, _) = queue_of(tx, a)?;
    let ids = ids(a, "entities")?;
    for id in &ids {
        let agent = walker(tx, *id)?;
        let old = tx.get::<NavQueueTicket>(*id)?;
        if old.as_ref().is_some_and(|t| t.queue == queue) {
            continue;
        }
        let mut ticket = NavQueueTicket::new(queue);
        if let Some(old) = old {
            // D'une file à l'autre : il garde sa vraie destination.
            ticket.resume = old.resume;
            ticket.arrive_radius = old.arrive_radius;
        }
        tx.set(*id, agent)?;
        tx.set(*id, ticket)?;
    }
    Ok(json!({ "queue": queue, "joined": ids.len() }))
}

fn s_serve(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let (id, mut queue) = queue_of(tx, a)?;
    let head = line(tx, id)?
        .into_iter()
        .find(|(place, _)| *place == Some(0))
        .map(|(_, id)| id);
    if let Some(head) = head {
        release(tx, head, queue.exit)?;
        queue.served += 1;
        queue.serving_s = 0.0;
        tx.set(id, queue.clone())?;
    }
    Ok(json!({ "served": head, "total": queue.served }))
}

fn s_line(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let (id, queue) = queue_of(tx, a)?;
    let all = line(tx, id)?;
    let (waiting, coming): (Vec<_>, Vec<_>) = all.into_iter().partition(|(p, _)| p.is_some());
    let only = |v: Vec<(Option<u32>, EntityId)>| v.into_iter().map(|(_, id)| id).collect();
    let (waiting, coming): (Vec<EntityId>, Vec<EntityId>) = (only(waiting), only(coming));
    Ok(json!({ "waiting": waiting, "coming": coming, "served": queue.served }))
}

fn s_group(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let ids = ids(a, "entities")?;
    let abreast = a.u64_or("abreast", 3)?.clamp(1, 20) as u32;
    let gap = between(a, "gap", 0.9, 0.55, 10.0)?;
    let leader = ids[0];
    for id in &ids {
        let mut agent = walker(tx, *id)?;
        let old = tx.get::<NavGroup>(*id)?;
        // Un champ de direction par place mouvante coûterait cher : chemins individuels.
        agent.mode = NavMode::Path;
        if *id != leader && tx.get::<NavWander>(*id)?.is_some() {
            tx.remove::<NavWander>(*id)?;
        }
        tx.set(*id, agent)?;
        let group = NavGroup {
            abreast,
            gap,
            pace: old.and_then(|g| g.pace),
            ..NavGroup::new(leader)
        };
        tx.set(*id, group)?;
    }
    Ok(json!({ "leader": leader, "members": ids.len() }))
}

fn s_take_cover(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let ids = ids(a, "entities")?;
    let threats = self::ids(a, "from")?;
    for t in &threats {
        tx.check(*t)?;
    }
    let cover = NavCover {
        radius: between(a, "radius", 20.0, 1.0, 100.0)?,
        hide_s: between(a, "hide_s", 3.0, 0.1, 600.0)?,
        peek_s: between(a, "peek_s", 1.5, 0.0, 600.0)?,
        ..NavCover::default()
    };
    for id in &ids {
        let agent = walker(tx, *id)?;
        tx.set(*id, agent)?;
        let threats = threats.iter().copied().filter(|t| t != id).collect();
        tx.set(
            *id,
            NavCover {
                threats,
                ..cover.clone()
            },
        )?;
    }
    Ok(json!({ "entities": ids.len() }))
}

fn s_find_cover(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let hint = "il faut une position 3D";
    let from = tx.require::<Transform3d>(a.id("entity")?, hint)?;
    let mut threats = Vec::new();
    for t in ids(a, "from")? {
        threats.push(tx.require::<Transform3d>(t, hint)?.translation);
    }
    let radius = between(a, "radius", 20.0, 1.0, 100.0)?;
    let (Some(nav), Some(physics)) = (tx.resource::<NavWorld>(), tx.resource::<Physics3d>()) else {
        return Err(GameplayError::arg(
            "entity",
            "un monde 3D avec un terrain de marche : nav.build (Luau) ou nav_build (MCP) d'abord",
        ));
    };
    let found = find_cover(physics, &nav.mesh, from.translation, &threats, radius, &[]);
    Ok(match found {
        Some(c) => json!({
            "found": true,
            "position": c.position.to_array(),
            "peek": c.peek.map(|p| p.to_array()),
            "low": c.low,
        }),
        None => json!({ "found": false }),
    })
}

/// Retire un PNJ de sa file et lui rend sa route.
fn release(tx: &mut Tx<'_>, id: EntityId, exit: Option<Vec3>) -> GameResult<bool> {
    let Some(ticket) = tx.get::<NavQueueTicket>(id)? else {
        return Ok(false);
    };
    if let Some(mut agent) = tx.get::<NavAgent>(id)? {
        leave_queue(&mut agent, &ticket, exit);
        tx.set(id, agent)?;
    }
    tx.remove::<NavQueueTicket>(id)?;
    Ok(true)
}

fn s_leave(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let mut left = 0;
    for id in ids(a, "entities")? {
        tx.check(id)?;
        let mut was = release(tx, id, None)?;
        if let Some(group) = tx.get::<NavGroup>(id)? {
            if let (Some(pace), Some(mut agent)) = (group.pace, tx.get::<NavAgent>(id)?) {
                agent.speed = pace;
                if group.leader != id {
                    agent.destination = None;
                }
                tx.set(id, agent)?;
            }
            tx.remove::<NavGroup>(id)?;
            was = true;
        }
        if tx.get::<NavCover>(id)?.is_some() {
            tx.remove::<NavCover>(id)?;
            was = true;
        }
        left += usize::from(was);
    }
    Ok(json!({ "left": left }))
}

fn s_style(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let d = NavCrowd::default();
    let style = NavCrowd {
        avoidance: a.bool_or("avoidance", d.avoidance)?,
        horizon: between(a, "horizon", d.horizon, 0.2, 10.0)?,
        body_radius: between(a, "body_radius", d.body_radius, 0.1, 2.0)?,
        keep_side: between(a, "keep_side", d.keep_side, -1.0, 1.0)?,
    };
    let id = tx.singleton::<NavCrowd>();
    tx.set(id, style)?;
    Ok(json!(style))
}

/// Rayon d'un joueur vu par la foule (m).
const PLAYER_RADIUS: f32 = 0.35;

type Players<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static EntityId, &'static Transform3d),
    (With<Player>, Without<NavAgent>),
>;

/// Système : la foule contourne les joueurs.
pub fn crowd_players_system(
    players: Players,
    bodies: Option<ResMut<CrowdBodies>>,
    step: Option<Res<FixedStep>>,
    mut last: Local<Vec<(Entity, Vec3)>>,
) {
    let Some(mut bodies) = bodies else { return };
    let dt = step.map_or(0.05, |s| s.0).max(1e-3);
    bodies.0.clear();
    for (entity, id, t) in &players {
        let before = last.iter().find(|(e, _)| *e == entity);
        let moved = before.map_or(Vec3::ZERO, |(_, p)| t.translation - *p) / dt;
        // Une téléportation n'est pas une vitesse.
        let velocity = Vec2::new(moved.x, moved.z);
        bodies.0.push(CrowdBody {
            id: id.0,
            position: t.translation,
            velocity: if velocity.length() < 15.0 {
                velocity
            } else {
                Vec2::ZERO
            },
            radius: PLAYER_RADIUS,
        });
    }
    last.clear();
    last.extend(players.iter().map(|(e, _, t)| (e, t.translation)));
    bodies.0.sort_unstable_by_key(|b| b.id);
}
