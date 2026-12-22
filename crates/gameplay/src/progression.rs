//! Compétences (expérience, niveaux) et métiers (salaire, compétence principale).

use std::collections::BTreeMap;

use bevy_ecs::component::Component;
use bevy_ecs::world::World;
use se_command::EntityId;
use se_core::FixedStep;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::economy::reward_coins;
use crate::inventory::data;
use crate::service::{Args, ServiceDef, req};
use crate::tx::{GameComponent, Tx};
use crate::{GameData, GameResult, GameplayError, GameplayRegistry, service};

/// Niveau minimal d'une compétence.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkillReq {
    /// Compétence.
    pub skill: String,
    /// Niveau minimal.
    pub level: u32,
}

fn default_max_level() -> u32 {
    100
}
fn default_xp_base() -> u64 {
    100
}

/// Définition d'une compétence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkillDef {
    /// Identifiant.
    pub id: String,
    /// Nom affiché.
    #[serde(default)]
    pub name: String,
    /// Niveau maximal.
    #[serde(default = "default_max_level")]
    pub max_level: u32,
    /// Expérience pour passer du niveau 0 au niveau 1 ; le niveau n coûte `n × base`.
    #[serde(default = "default_xp_base")]
    pub xp_base: u64,
}

impl SkillDef {
    /// Niveau atteint avec `xp` points (total pour le niveau n : base × n(n+1)/2).
    #[must_use]
    pub fn level_for(&self, xp: u64) -> u32 {
        let base = self.xp_base.max(1);
        // Total pour le niveau n, sur 128 bits : aucun réglage ne peut le faire déborder.
        let total = |n: u32| u128::from(base) * u128::from(n) * (u128::from(n) + 1) / 2;
        let (mut low, mut high) = (0u32, self.max_level);
        while low < high {
            let mid = low + (high - low).div_ceil(2);
            if total(mid) <= u128::from(xp) {
                low = mid;
            } else {
                high = mid - 1;
            }
        }
        low
    }
}

/// Progrès dans une compétence.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkillProgress {
    /// Niveau.
    pub level: u32,
    /// Expérience totale.
    pub xp: u64,
}

/// Compétences d'une entité.
#[derive(Component, Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Skills {
    /// Par compétence.
    #[serde(default)]
    pub skills: BTreeMap<String, SkillProgress>,
}

impl GameComponent for Skills {
    const NAME: &'static str = "Skills";
}

impl Skills {
    /// Niveau dans une compétence (0 si jamais pratiquée).
    #[must_use]
    pub fn level(&self, skill: &str) -> u32 {
        self.skills.get(skill).map_or(0, |p| p.level)
    }
}

/// Vérifie un niveau minimal.
///
/// # Errors
/// Niveau insuffisant.
pub fn check_skill(tx: &mut Tx<'_>, id: EntityId, need: &SkillReq) -> GameResult<()> {
    let have = tx.get::<Skills>(id)?.unwrap_or_default().level(&need.skill);
    if have < need.level {
        return Err(GameplayError::refused(format!(
            "niveau {} en « {} » nécessaire, l'entité {id} est niveau {have}",
            need.level, need.skill
        )));
    }
    Ok(())
}

/// Ajoute de l'expérience ; renvoie le nouveau niveau.
///
/// # Errors
/// Compétence inconnue.
pub fn add_xp(tx: &mut Tx<'_>, id: EntityId, skill: &str, xp: u64) -> GameResult<u32> {
    let data = data(tx);
    let def = data.skill(skill)?.clone();
    let mut skills = tx.get::<Skills>(id)?.unwrap_or_default();
    let p = skills.skills.entry(skill.to_owned()).or_default();
    let before = p.level;
    p.xp = p.xp.saturating_add(xp);
    p.level = def.level_for(p.xp);
    let level = p.level;
    tx.set(id, skills)?;
    if level > before {
        tx.emit(
            "skill_level_up",
            json!({ "entity": id.0, "skill": skill, "level": level }),
        );
    }
    Ok(level)
}

fn default_pay_every() -> f32 {
    60.0
}

/// Définition d'un métier.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JobDef {
    /// Identifiant.
    pub id: String,
    /// Nom affiché.
    #[serde(default)]
    pub name: String,
    /// Compétence principale (gagne de l'expérience à chaque paie).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill: Option<String>,
    /// Niveau minimal pour être embauché.
    #[serde(default)]
    pub min_level: u32,
    /// Salaire par paie (pièces créées).
    #[serde(default)]
    pub salary: i64,
    /// Secondes de jeu entre deux paies.
    #[serde(default = "default_pay_every")]
    pub pay_every: f32,
    /// Expérience donnée à chaque paie.
    #[serde(default)]
    pub xp_per_pay: u64,
}

/// Métier exercé par une entité.
#[derive(Component, Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Job {
    /// Métier.
    pub job: String,
    /// Secondes avant la prochaine paie.
    pub next_pay: f32,
    /// Paies reçues.
    #[serde(default)]
    pub paychecks: u64,
}

impl GameComponent for Job {
    const NAME: &'static str = "Job";
}

/// Système à pas fixe : verse les salaires.
pub fn job_system(world: &mut World) {
    let dt = world.get_resource::<FixedStep>().map_or(0.05, |s| s.0);
    let mut due = Vec::new();
    let mut q = world.query::<(&EntityId, &mut Job)>();
    for (id, mut job) in q.iter_mut(world) {
        job.next_pay -= dt;
        if job.next_pay <= 0.0 {
            due.push(*id);
        }
    }
    if due.is_empty() {
        return;
    }
    let registry = world
        .get_resource::<GameplayRegistry>()
        .map(|r| r.0.clone())
        .unwrap_or_default();
    for id in due {
        let mut tx = Tx::new(world, "salaire");
        if pay(&mut tx, id).is_ok() {
            let _ = tx.finish().apply(world, &registry);
        }
    }
}

fn pay(tx: &mut Tx<'_>, id: EntityId) -> GameResult<()> {
    let mut job = tx.require::<Job>(id, "")?;
    let data = data(tx);
    let def = data.job(&job.job)?.clone();
    job.next_pay = def.pay_every.max(1.0);
    job.paychecks += 1;
    tx.set(id, job)?;
    // Porte-monnaie plein : la paie est perdue, mais le métier continue (pas de nouvel essai
    // à chaque tick).
    if tx.attempt(|tx| reward_coins(tx, id, def.salary)).is_err() {
        tx.emit(
            "salary_refused",
            json!({ "entity": id.0, "job": def.id, "coins": def.salary }),
        );
        return Ok(());
    }
    if let (Some(skill), true) = (&def.skill, def.xp_per_pay > 0) {
        add_xp(tx, id, skill, def.xp_per_pay)?;
    }
    tx.emit(
        "salary",
        json!({ "entity": id.0, "job": def.id, "coins": def.salary }),
    );
    Ok(())
}

fn s_skills(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let skills = tx.get::<Skills>(id)?.unwrap_or_default();
    Ok(serde_json::to_value(&skills.skills).unwrap_or(Value::Null))
}

fn s_add_xp(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let skill = a.str("skill")?;
    let xp = a.u64_or("xp", 0)?;
    let level = add_xp(tx, id, skill, xp)?;
    Ok(json!({ "skill": skill, "level": level }))
}

fn list<T: Serialize>(map: &BTreeMap<String, T>) -> Value {
    serde_json::to_value(map.values().collect::<Vec<_>>()).unwrap_or(Value::Null)
}

fn s_skill_list(tx: &mut Tx<'_>, _a: &Args<'_>) -> GameResult<Value> {
    Ok(list(&data(tx).skills))
}

fn s_job_list(tx: &mut Tx<'_>, _a: &Args<'_>) -> GameResult<Value> {
    Ok(list(&data(tx).jobs))
}

/// Embauche une entité (quitte son métier précédent).
///
/// # Errors
/// Métier inconnu, niveau insuffisant.
pub fn join_job(tx: &mut Tx<'_>, id: EntityId, job: &str) -> GameResult<()> {
    let data: GameData = data(tx);
    let def = data.job(job)?.clone();
    if let Some(skill) = &def.skill {
        check_skill(
            tx,
            id,
            &SkillReq {
                skill: skill.clone(),
                level: def.min_level,
            },
        )?;
    }
    tx.set(
        id,
        Job {
            job: job.to_owned(),
            next_pay: def.pay_every.max(1.0),
            paychecks: 0,
        },
    )?;
    tx.emit("job_joined", json!({ "entity": id.0, "job": job }));
    Ok(())
}

fn s_join(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let job = a.str("job")?;
    join_job(tx, id, job)?;
    Ok(json!({ "entity": id.0, "job": job }))
}

fn s_leave(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let job = tx.require::<Job>(id, "l'entité n'a pas de métier")?;
    tx.remove::<Job>(id)?;
    Ok(json!({ "entity": id.0, "left": job.job }))
}

fn s_job_get(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    Ok(serde_json::to_value(tx.get::<Job>(id)?).unwrap_or(Value::Null))
}

/// Services des compétences et des métiers.
#[must_use]
pub fn services() -> Vec<ServiceDef> {
    vec![
        service!(
            "skill",
            "list",
            Read,
            "Compétences définies (niveau max, coût en expérience).",
            [],
            s_skill_list
        ),
        service!(
            "skill",
            "get",
            Read,
            "Niveaux et expérience d'une entité, par compétence.",
            [req("entity", "integer", "ID de l'entité")],
            s_skills
        ),
        service!(
            "skill",
            "add_xp",
            Write,
            "Donne de l'expérience dans une compétence ; renvoie le niveau (évènement skill_level_up au passage de niveau).",
            [
                req("entity", "integer", "ID de l'entité"),
                req("skill", "string", "compétence"),
                req("xp", "integer", "points d'expérience")
            ],
            s_add_xp
        ),
        service!(
            "job",
            "list",
            Read,
            "Métiers définis (salaire, fréquence de paie, compétence, niveau minimal).",
            [],
            s_job_list
        ),
        service!(
            "job",
            "join",
            Write,
            "Embauche une entité dans un métier (remplace l'ancien) ; salaire versé automatiquement.",
            [
                req("entity", "integer", "ID de l'entité"),
                req("job", "string", "métier")
            ],
            s_join
        ),
        service!(
            "job",
            "leave",
            Write,
            "Quitte le métier actuel.",
            [req("entity", "integer", "ID de l'entité")],
            s_leave
        ),
        service!(
            "job",
            "get",
            Read,
            "Métier actuel d'une entité (null si aucun), paies reçues.",
            [req("entity", "integer", "ID de l'entité")],
            s_job_get
        ),
    ]
}
