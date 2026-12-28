//! Ce qu'on demande aux arbres : `trees.grow`, `trees.strike`, `trees.saw`…

use glam::{Vec2, Vec3};
use se_command::EntityId;
use se_ecs::{Model3d, Name, ScatterField, Transform3d};
use se_physics::Collider3d;
use se_tree::{Recipe, Season, TREES};
use serde_json::{Value, json};

use super::{
    BLOW, Blow, GrownTree, LOG, Struck, TreeStage, fell, life, notch, place_of, regrow_left, saw,
    shake, show, strike, tree_of, wrong,
};
use crate::seasons::place;
use crate::service::{Args, ServiceDef, opt, req};
use crate::tx::{GameComponent, Tx, staged};
use crate::{GameResult, GameplayError, service};

impl GameComponent for ScatterField {
    const NAME: &'static str = "ScatterField";
}

/// Tous les services de la phase 178.
#[must_use]
pub(crate) fn services() -> Vec<ServiceDef> {
    vec![
        service!(
            "trees",
            "grow",
            Write,
            "Fait pousser un arbre à partir d'une phrase, en français ou en anglais : « un vieux sapin enneigé », « a windswept young oak in autumn ». Espèce, âge, saison, santé, neige et vent se lisent dans la phrase ; tout ce qui manque a une valeur crédible. Même phrase et même graine : même arbre. Il bouge au vent, se coupe, tombe et repousse sans autre réglage.",
            [
                opt("phrase", "string", "ce qu'on veut, en mots"),
                opt("x", "number", "place X"),
                opt("y", "number", "hauteur (défaut : le sol)"),
                opt("z", "number", "place Z"),
                opt("yaw", "number", "orientation (degrés)"),
                opt(
                    "seed",
                    "integer",
                    "graine : une autre donne un autre arbre de la même famille"
                ),
                opt(
                    "species",
                    "string",
                    "espèce, à la place de celle de la phrase (liste : trees.species)"
                ),
                opt("age", "number", "âge (années)"),
                opt("season", "string", "spring, summer, autumn ou winter"),
                opt("health", "number", "santé, de 0 (mort) à 1"),
                opt("snow", "number", "neige sur les branches (cm, 0 à 100)"),
                opt("wind", "number", "force du vent qui l'a penché, de 0 à 1"),
                opt(
                    "height",
                    "number",
                    "hauteur imposée (m) ; défaut : celle de l'espèce à cet âge"
                ),
                opt("regrows", "boolean", "la souche repousse (défaut vrai)"),
                opt("name", "string", "nom de l'entité")
            ],
            s_grow
        ),
        service!(
            "trees",
            "change",
            Write,
            "Change un arbre déjà posé : une nouvelle phrase, ou seulement ce qui est donné (saison, neige, âge…). Il redevient entier et debout.",
            [
                req("entity", "integer", "ID de l'arbre"),
                opt("phrase", "string", "ce qu'on veut, en mots"),
                opt(
                    "seed",
                    "integer",
                    "graine : une autre donne un autre arbre de la même famille"
                ),
                opt(
                    "species",
                    "string",
                    "espèce, à la place de celle de la phrase (liste : trees.species)"
                ),
                opt("age", "number", "âge (années)"),
                opt("season", "string", "spring, summer, autumn ou winter"),
                opt("health", "number", "santé, de 0 (mort) à 1"),
                opt("snow", "number", "neige sur les branches (cm, 0 à 100)"),
                opt("wind", "number", "force du vent qui l'a penché, de 0 à 1"),
                opt(
                    "height",
                    "number",
                    "hauteur imposée (m) ; défaut : celle de l'espèce à cet âge"
                ),
                opt("regrows", "boolean", "la souche repousse (défaut vrai)"),
            ],
            s_change
        ),
        service!(
            "trees",
            "state",
            Read,
            "Un arbre en détail : espèce, âge, hauteur, tronc, stade (standing, falling, lying, stump, log), part déjà coupée, bois, temps avant la repousse. Sans `entity`, la liste des arbres de la scène.",
            [opt("entity", "integer", "ID de l'arbre")],
            s_state
        ),
        service!(
            "trees",
            "species",
            Read,
            "Espèces connues, avec leur taille publiée à trois âges et la source.",
            [],
            s_species
        ),
        service!(
            "trees",
            "strike",
            Write,
            "Un coup de hache. Debout, l'arbre s'entaille là où il est frappé et tombe de ce côté quand le bois cède ; couché, il se débite en bûches ; une bûche se fend et rend du bois. Sans `entity`, frappe l'arbre le plus proche de (x, z).",
            [
                opt(
                    "entity",
                    "integer",
                    "ID de l'arbre, du tronc couché ou de la bûche"
                ),
                opt("x", "number", "où se tient celui qui frappe (X)"),
                opt("z", "number", "où se tient celui qui frappe (Z)"),
                opt("reach", "number", "portée sans `entity` (m, défaut 2.5)"),
                opt("height", "number", "hauteur du coup (m, défaut 1)"),
                opt(
                    "damage",
                    "number",
                    "force du coup (défaut 25, un coup de hache)"
                ),
                opt("by", "integer", "ID de celui qui frappe")
            ],
            s_strike
        ),
        service!(
            "trees",
            "fell",
            Write,
            "Abat un arbre d'un coup : entaille, chute et souche.",
            [
                req("entity", "integer", "ID de l'arbre"),
                opt(
                    "side",
                    "number",
                    "côté où il tombe (degrés, 0 : -Z, 90 : +X ; défaut 90)"
                ),
                opt("height", "number", "hauteur de coupe (m, défaut 0.6)")
            ],
            s_fell
        ),
        service!(
            "trees",
            "saw",
            Write,
            "Débite un arbre couché : une bûche par appel, ou tout le tronc avec `all`.",
            [
                req("entity", "integer", "ID du tronc couché"),
                opt("length", "number", "longueur des bûches (m, défaut 2)"),
                opt("all", "boolean", "tout débiter (défaut faux)")
            ],
            s_saw
        ),
        service!(
            "trees",
            "shake",
            Write,
            "Secoue un arbre : la neige de ses branches tombe.",
            [req("entity", "integer", "ID de l'arbre")],
            s_shake
        ),
        service!(
            "trees",
            "forest",
            Write,
            "Plante une forêt décorative, jusqu'à des millions d'arbres : un champ par phrase, chacun avec plusieurs arbres différents. Pour une forêt qui vit et change avec les saisons : plants.create.",
            [
                req(
                    "phrases",
                    "array",
                    "arbres voulus, ex. [\"un vieux sapin\", \"un bouleau\"]"
                ),
                req("count", "integer", "nombre total d'arbres"),
                opt("x", "number", "centre X"),
                opt("z", "number", "centre Z"),
                opt("width", "number", "taille sur X (m, défaut 200)"),
                opt("length", "number", "taille sur Z (m, défaut 200)"),
                opt(
                    "variants",
                    "integer",
                    "arbres différents par phrase (défaut 8, 16 au plus)"
                ),
                opt("seed", "integer", "graine des emplacements")
            ],
            s_forest
        ),
    ]
}

fn season(name: &str) -> GameResult<Season> {
    serde_json::from_value(json!(name))
        .map_err(|_| GameplayError::arg("season", "spring, summer, autumn ou winter"))
}

/// Applique à `recipe` ce qui est donné en plus de la phrase.
fn adjust(recipe: &mut Recipe, a: &Args<'_>) -> GameResult<()> {
    if let Some(species) = a.opt_str("species")? {
        let fresh = Recipe::new(species, recipe.seed).map_err(|e| wrong(&e))?;
        // L'âge suit l'espèce, au même point de sa vie.
        if fresh.species != recipe.species {
            let old = recipe.kind().map_err(|e| wrong(&e))?;
            let kind = fresh.kind().map_err(|e| wrong(&e))?;
            recipe.age = (recipe.age * kind.ages[1] / old.ages[1]).clamp(1.0, kind.oldest);
            recipe.species = fresh.species;
        }
    }
    let number = |name: &str, default: f32| -> GameResult<f32> {
        Ok(a.f64_or(name, f64::from(default))? as f32)
    };
    recipe.age = number("age", recipe.age)?;
    recipe.health = number("health", recipe.health)?;
    recipe.snow = number("snow", recipe.snow)?;
    recipe.wind = number("wind", recipe.wind)?;
    if let Some(name) = a.opt_str("season")? {
        recipe.season = season(name)?;
    }
    if a.value("height").is_some() {
        recipe.height = Some(number("height", 0.0)?);
    }
    recipe.validate().map_err(|e| wrong(&e))
}

fn s_grow(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    raise(tx, a, None)
}

fn s_change(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    raise(tx, a, Some(id))
}

/// Pose un arbre, ou change celui de l'entité `changed`.
fn raise(tx: &mut Tx<'_>, a: &Args<'_>, changed: Option<EntityId>) -> GameResult<Value> {
    let seed = match a.value("seed") {
        Some(_) => Some(a.u64_or("seed", 0)?),
        None => None,
    };
    let old = match changed {
        Some(id) => Some(tree_of(tx, id)?),
        None => None,
    };
    let mut recipe = match (a.opt_str("phrase")?, &old) {
        (Some(phrase), _) => Recipe::from_phrase(phrase, seed).map_err(|e| wrong(&e))?,
        (None, Some(old)) => Recipe {
            seed: seed.unwrap_or(old.recipe.seed),
            ..old.recipe.clone()
        },
        (None, None) => {
            let species = a.opt_str("species")?.ok_or_else(|| {
                GameplayError::arg("phrase", "ce qu'on veut, ex. « un vieux chêne »")
            })?;
            Recipe::from_phrase(species, seed).map_err(|e| wrong(&e))?
        }
    };
    adjust(&mut recipe, a)?;
    let mut tree = GrownTree::standing(recipe, tx.tick());
    tree.regrows = a.bool_or("regrows", old.is_none_or(|o| o.regrows))?;
    let collider = tree.trunk_collider()?;
    let kind = tree.recipe.kind().map_err(|e| wrong(&e))?;
    let id = if let Some(id) = changed {
        tx.set::<Collider3d>(id, collider)?;
        show(tx, id, &tree)?;
        id
    } else {
        let mut at = Transform3d::IDENTITY;
        at.set_position(place(tx, a)?.as_dvec3());
        at.rotation.y = a.f64_or("yaw", 0.0)? as f32;
        let name = a.opt_str("name")?.unwrap_or(kind.label).to_owned();
        tx.create(vec![
            staged(Name(name)),
            staged(at),
            staged(Model3d::new(tree.model())),
            staged(collider),
            staged(tree.clone()),
        ])
    };
    let mut out = describe(tx, &tree)?;
    out["entity"] = json!(id.0);
    Ok(out)
}

fn cm(v: f32) -> f64 {
    (f64::from(v) * 100.0).round() / 100.0
}

fn describe(tx: &mut Tx<'_>, tree: &GrownTree) -> GameResult<Value> {
    let kind = tree.recipe.kind().map_err(|e| wrong(&e))?;
    let (height, trunk) = tree.recipe.stature().map_err(|e| wrong(&e))?;
    let size = kind.size_at(tree.recipe.age);
    let need = tree.toughness()?
        * if tree.stage == TreeStage::Lying {
            0.25
        } else {
            1.0
        };
    let mut out = json!({
        "species": kind.name,
        "label": kind.label,
        "age": cm(tree.recipe.age),
        "season": tree.recipe.season,
        "health": cm(tree.recipe.health),
        "snow_cm": cm(tree.recipe.snow),
        "seed": tree.recipe.seed,
        "height": cm(height),
        "trunk_cm": cm(trunk * 100.0),
        "published": {
            "height": size.height.map(cm),
            "trunk_cm": size.trunk.map(cm),
            "source": kind.source,
        },
        "stage": tree.stage,
        "stage_label": tree.stage.label(),
        "cut": cm((tree.damage / need).min(1.0)),
        "blows_left": ((need - tree.damage) / BLOW).ceil().max(0.0) as u32,
        "wood": tree.wood()?.round() as u32,
    });
    if tree.stage == TreeStage::Stump
        && let Some(ticks) = regrow_left(tx, tree)?
    {
        out["regrows_in_s"] = json!(ticks as f64 / 20.0);
    }
    Ok(out)
}

fn s_state(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    if let Some(id) = a.opt_id("entity")? {
        let tree = tree_of(tx, id)?;
        let mut out = describe(tx, &tree)?;
        out["entity"] = json!(id.0);
        return Ok(out);
    }
    let mut trees = Vec::new();
    let mut count = 0usize;
    for id in tx.ids_with::<Model3d>() {
        let model = tx.get::<Model3d>(id)?.map(|m| m.model).unwrap_or_default();
        if !super::is_tree_model(&model) {
            continue;
        }
        count += 1;
        if trees.len() < 50
            && let Ok(tree) = tree_of(tx, id)
        {
            let at = place_of(tx, id)?.translation;
            trees.push(json!({
                "entity": id.0,
                "species": tree.recipe.species,
                "stage": tree.stage,
                "position": [cm(at.x), cm(at.y), cm(at.z)],
            }));
        }
    }
    Ok(json!({ "count": count, "trees": trees }))
}

fn s_species(_: &mut Tx<'_>, _: &Args<'_>) -> GameResult<Value> {
    let list: Vec<Value> = (TREES.iter())
        .map(|kind| {
            let sizes = kind.ages.map(|age| {
                let size = kind.size_at(age);
                json!({
                    "age": age,
                    "height": size.height.map(cm),
                    "trunk_cm": size.trunk.map(cm),
                })
            });
            json!({
                "name": kind.name,
                "label": kind.label,
                "evergreen": kind.evergreen,
                "sizes": sizes,
                "source": kind.source,
            })
        })
        .collect();
    Ok(json!({ "species": list }))
}

fn struck(id: EntityId, done: &Struck) -> Value {
    json!({
        "entity": id.0,
        "summary": done.summary,
        "cut": cm(done.cut),
        "piece": done.piece.map(|p| p.0),
        "wood": done.wood,
    })
}

fn s_strike(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let by = a.opt_id("by")?;
    let from = match (a.value("x"), a.value("z"), by) {
        (Some(_), Some(_), _) => Some(Vec2::new(
            a.f64_or("x", 0.0)? as f32,
            a.f64_or("z", 0.0)? as f32,
        )),
        (_, _, Some(by)) => {
            let at = place_of(tx, by)?.translation;
            Some(Vec2::new(at.x, at.z))
        }
        _ => None,
    };
    let id = match (a.opt_id("entity")?, from) {
        (Some(id), _) => id,
        (None, Some(from)) => {
            let reach = a.f64_or("reach", 2.5)? as f32;
            let foot = life::level(tx.world(), from);
            life::nearest(tx.world_mut(), foot, Vec3::NEG_Z, reach, 360.0)
                .map(|(id, _)| id)
                .ok_or_else(|| {
                    GameplayError::refused(format!(
                        "aucun arbre à moins de {reach} m de ({:.1}, {:.1}) ; trees.state donne leur place",
                        from.x, from.y
                    ))
                })?
        }
        (None, None) => {
            return Err(GameplayError::arg(
                "entity",
                "l'ID d'un arbre, ou x et z de celui qui frappe",
            ));
        }
    };
    let foot = place_of(tx, id)?.translation;
    let side = from.map_or(Vec3::X, |f| Vec3::new(f.x - foot.x, 0.0, f.y - foot.z));
    let blow = Blow {
        height: a.f64_or("height", 1.0)? as f32,
        side,
        damage: a.f64_or("damage", f64::from(BLOW))? as f32,
        by,
    };
    let done = strike(tx, id, blow)?;
    Ok(struck(id, &done))
}

fn s_fell(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let mut tree = tree_of(tx, id)?;
    if tree.stage != TreeStage::Standing {
        return Err(GameplayError::refused(format!(
            "cet arbre n'est plus debout ({})",
            tree.stage.label()
        )));
    }
    let side = (a.f64_or("side", 90.0)? as f32).to_radians();
    let blow = Blow {
        height: a.f64_or("height", 0.6)? as f32,
        side: Vec3::new(side.sin(), 0.0, -side.cos()),
        damage: BLOW,
        by: None,
    };
    if !matches!(tree.piece, se_tree::Piece::Notched { .. }) {
        notch(tx, id, &mut tree, blow, 1.0)?;
    }
    shake(tx, id, &mut tree)?;
    let done = fell(tx, id, tree, None)?;
    Ok(struck(id, &done))
}

fn s_saw(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let length = a.f64_or("length", f64::from(LOG))? as f32;
    if !(0.5..=20.0).contains(&length) {
        return Err(GameplayError::arg("length", "un nombre de 0.5 à 20"));
    }
    let all = a.bool_or("all", false)?;
    let mut logs = Vec::new();
    loop {
        let tree = tree_of(tx, id)?;
        if tree.stage != TreeStage::Lying {
            return Err(GameplayError::refused(format!(
                "ce n'est pas un arbre couché ({}) ; l'abattre avec trees.fell, puis attendre qu'il soit au sol",
                tree.stage.label()
            )));
        }
        let done = saw(tx, id, tree, length, None)?;
        logs.extend(done.piece.map(|p| p.0));
        if !all || done.piece.is_none() || !tx.exists(id) {
            break;
        }
    }
    Ok(json!({ "logs": logs, "left": tx.exists(id) }))
}

fn s_shake(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let mut tree = tree_of(tx, id)?;
    let fallen = shake(tx, id, &mut tree)?;
    if fallen > 0.0 {
        show(tx, id, &tree)?;
    }
    Ok(json!({ "entity": id.0, "fallen_cm": cm(fallen) }))
}

fn s_forest(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let phrases: Vec<String> = a.parse("phrases", "une liste de phrases")?;
    let count = a.count("count")?;
    if phrases.is_empty() || phrases.len() > 16 {
        return Err(GameplayError::arg("phrases", "de 1 à 16 phrases"));
    }
    let variants = a.u64_or("variants", 0)?;
    let area = [
        a.f64_or("width", 200.0)? as f32,
        a.f64_or("length", 200.0)? as f32,
    ];
    let seed = a.u64_or("seed", 1)?;
    let at = place(tx, a)?;
    let share = count.div_ceil(phrases.len() as u32);
    let mut fields = Vec::new();
    for (i, phrase) in phrases.iter().enumerate() {
        let recipe = Recipe::from_phrase(phrase, None).map_err(|e| wrong(&e))?;
        let label = recipe.kind().map_err(|e| wrong(&e))?.label;
        let mut field = ScatterField::new(
            se_tree::Shape::from(recipe).model(),
            share.min(count - (share * i as u32).min(count)),
            area[0],
        );
        field.area = area;
        field.seed = seed.wrapping_add(i as u64);
        field.variants = u32::try_from(variants).unwrap_or(u32::MAX);
        field.validate().map_err(GameplayError::refused)?;
        let mut center = Transform3d::IDENTITY;
        center.set_position(at.as_dvec3());
        let id = tx.create(vec![
            staged(Name(format!("forêt : {label}"))),
            staged(center),
            staged(field),
        ]);
        fields.push(json!({ "entity": id.0, "phrase": phrase, "species": label }));
    }
    Ok(json!({ "fields": fields, "count": count }))
}
