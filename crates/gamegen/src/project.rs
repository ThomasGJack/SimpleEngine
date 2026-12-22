//! Projet complet sur disque, depuis une description ou un modèle :
//!
//! ```text
//! <dossier>/
//!   <nom>.seproj                 projet (build, scène de départ)
//!   assets/scenes/<nom>.sescene  niveau + PNJ
//!   assets/server.seserver       serveur multijoueur
//!   assets/test/…, assets/net/…  images utilisées
//!   resources/<nom>/             ressource serveur (coeur.luau généré depuis data/)
//!   data/spec.json, economy.json, npcs/*.json, quests/*.json   source de vérité (JSON)
//! ```
//!
//! Les fichiers JSON de `data/` sont la source ; `coeur.luau` en est régénéré
//! ([`write_core_script`]) après chaque changement, puis `restart <ressource>`.

use std::path::{Path, PathBuf};

use se_build::ProjectFile;
use se_resources::ResourceManifest;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::economy::{BalanceReport, Economy, balance_game};
use crate::error::{GameGenError, read_json, write_file, write_json};
use crate::level::{Level, generate_level};
use crate::npc::{Npc, create_npc};
use crate::quest::{Quest, QuestStep, create_quest, validate_quest};
use crate::spec::{GameSpec, Setting, base_wage, zone_of};

/// Image des joueurs (fixée par le serveur généré, reconnue par le script).
pub const PLAYER_SPRITE: &str = "net/player_16.png";

/// Jeu généré, en mémoire.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameProject {
    /// Ce qui a été compris de la description.
    pub spec: GameSpec,
    /// Niveau.
    pub level: Level,
    /// PNJ.
    pub npcs: Vec<Npc>,
    /// Quêtes.
    pub quests: Vec<Quest>,
    /// Économie.
    pub economy: Economy,
    /// Équilibrage appliqué.
    pub balance: BalanceReport,
}

impl GameProject {
    /// Construit tout le jeu depuis la spécification.
    #[must_use]
    pub fn from_spec(spec: GameSpec) -> Self {
        let mut zones: Vec<String> = spec.roles.iter().map(|r| zone_of(r).to_owned()).collect();
        zones.dedup();
        if !zones.iter().any(|z| z == "mairie") {
            zones.push("mairie".to_owned());
        }
        let level = generate_level(&zones, spec.setting, spec.seed);
        let mut npcs: Vec<Npc> = Vec::new();
        let mut guide = create_npc("le maire, guide des nouveaux", &level, 0);
        if spec.roles.iter().any(|r| r == "maire") {
            guide.job_offer = Some("maire".to_owned());
        } else {
            guide.job_offer = None;
            guide.id = "pnj_guide".to_owned();
            guide.dialogue = vec![
                format!(
                    "Bienvenue à {} ! Je suis {}, je guide les nouveaux.",
                    spec.title, guide.name
                ),
                "Va voir les employeurs de la ville : chacun te proposera un métier.".to_owned(),
            ];
        }
        npcs.push(guide);
        for (i, role) in spec.roles.iter().enumerate() {
            if role != "maire" {
                npcs.push(create_npc(role, &level, i + 1));
            }
        }
        // Quête d'accueil : faire le tour des employeurs puis revenir au guide.
        let mut welcome = create_quest("Découvrir la ville", &npcs, &level);
        welcome.id = "quete_accueil".to_owned();
        welcome.title = "Bienvenue en ville".to_owned();
        welcome.steps = npcs
            .iter()
            .skip(1)
            .map(|n| QuestStep::Talk { npc: n.id.clone() })
            .collect();
        welcome.steps.push(QuestStep::Talk {
            npc: npcs[0].id.clone(),
        });
        let mut quests = vec![welcome];
        for npc in npcs.iter().skip(1) {
            let mut q = create_quest(
                &format!("Rendre service au {} puis revenir à la mairie", npc.role),
                &npcs,
                &level,
            );
            q.giver.clone_from(&npc.id);
            q.steps = vec![
                QuestStep::Talk {
                    npc: npc.id.clone(),
                },
                QuestStep::GoTo {
                    zone: "mairie".into(),
                },
            ];
            quests.push(q);
        }
        let mut economy = Economy::for_roles(&spec.roles);
        let balance = balance_game(&mut economy, &mut quests);
        let mut project = Self {
            spec,
            level,
            npcs,
            quests,
            economy,
            balance,
        };
        project.sync_scene();
        project
    }

    /// Remet les PNJ dans la scène (entités `pnj_*` remplacées).
    pub fn sync_scene(&mut self) {
        self.level.scene.entities.retain(|e| {
            !e.components
                .get("Name")
                .and_then(Value::as_str)
                .is_some_and(|n| n.starts_with("pnj_"))
        });
        self.level
            .scene
            .entities
            .extend(self.npcs.iter().map(Npc::entity));
    }

    /// Régénère le niveau (décor et graine au choix, lieux en plus) et replace chaque PNJ
    /// devant la porte de son lieu.
    pub fn regenerate_level(
        &mut self,
        setting: Option<Setting>,
        seed: u64,
        extra_zones: &[String],
    ) {
        if let Some(setting) = setting {
            self.spec.setting = setting;
        }
        self.spec.seed = seed;
        let mut zones: Vec<String> = Vec::new();
        let wanted = self
            .npcs
            .iter()
            .map(|n| n.zone.clone())
            .chain(extra_zones.iter().cloned());
        for z in wanted.chain(std::iter::once("mairie".to_owned())) {
            if z != "place" && !zones.contains(&z) {
                zones.push(z);
            }
        }
        self.level = generate_level(&zones, self.spec.setting, seed);
        for (i, npc) in self.npcs.iter_mut().enumerate() {
            npc.position = self
                .level
                .zone(&npc.zone)
                .map_or([3.0 + i as f32 * 1.5, -3.0], |z| z.door);
        }
        self.sync_scene();
    }

    /// Ajoute un PNJ décrit en une phrase ; son métier devient disponible (salaire de base).
    pub fn add_npc(&mut self, description: &str) -> &Npc {
        let mut npc = create_npc(description, &self.level, self.npcs.len());
        let base = npc.id.clone();
        let mut n = 2;
        while self.npcs.iter().any(|o| o.id == npc.id) {
            npc.id = format!("{base}_{n}");
            n += 1;
        }
        if let Some(job) = &npc.job_offer {
            self.economy
                .wages
                .entry(job.clone())
                .or_insert_with(|| base_wage(job));
            if !self.spec.roles.contains(job) {
                self.spec.roles.push(job.clone());
            }
        }
        self.npcs.push(npc);
        self.sync_scene();
        let last = self.npcs.len() - 1;
        &self.npcs[last]
    }

    /// Ajoute une quête décrite en une phrase, donnée par `giver` (sinon le guide).
    /// La récompense est fixée par l'équilibrage.
    ///
    /// # Errors
    /// Message lisible si le PNJ donneur n'existe pas ou si une étape est invalide.
    pub fn add_quest(&mut self, description: &str, giver: Option<&str>) -> Result<&Quest, String> {
        if description.trim().is_empty() {
            return Err(
                "description de quête vide : ex. « parler au pêcheur puis aller au marché »"
                    .to_owned(),
            );
        }
        let mut quest = create_quest(description, &self.npcs, &self.level);
        if let Some(g) = giver {
            if !self.npcs.iter().any(|n| n.id == g) {
                return Err(format!(
                    "PNJ donneur « {g} » introuvable ; PNJ existants : {}",
                    self.npcs
                        .iter()
                        .map(|n| n.id.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
            g.clone_into(&mut quest.giver);
        }
        let base = quest.id.clone();
        let mut n = 2;
        while self.quests.iter().any(|q| q.id == quest.id) {
            quest.id = format!("{base}_{n}");
            n += 1;
        }
        let issues = validate_quest(&quest, &self.npcs, &self.level);
        if !issues.is_empty() {
            return Err(issues.join(" ; "));
        }
        self.quests.push(quest);
        self.rebalance();
        let last = self.quests.len() - 1;
        Ok(&self.quests[last])
    }

    /// Rééquilibre salaires, prix et récompenses.
    pub fn rebalance(&mut self) -> &BalanceReport {
        self.balance = balance_game(&mut self.economy, &mut self.quests);
        &self.balance
    }

    /// Problèmes de cohérence (quêtes vers des PNJ ou lieux absents…).
    #[must_use]
    pub fn issues(&self) -> Vec<String> {
        self.quests
            .iter()
            .flat_map(|q| validate_quest(q, &self.npcs, &self.level))
            .collect()
    }
}

fn lua(value: &Value) -> String {
    match value {
        Value::Null => "nil".to_owned(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => format!("{s:?}"),
        Value::Array(a) => format!("{{ {} }}", a.iter().map(lua).collect::<Vec<_>>().join(", ")),
        Value::Object(o) => format!(
            "{{ {} }}",
            o.iter()
                .map(|(k, v)| format!("[{k:?}] = {}", lua(v)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

/// Script serveur du jeu, généré depuis les données (aucun état dans Luau : tout est dans
/// le composant `Data` des joueurs).
#[must_use]
pub fn core_script(project: &GameProject, tick_rate: f64) -> String {
    let npcs: Vec<Value> = project
        .npcs
        .iter()
        .map(|n| json!({ "id": n.id, "prenom": n.name, "x": n.position[0], "y": n.position[1], "metier": n.job_offer }))
        .collect();
    let zones: Vec<Value> = project
        .level
        .zones
        .iter()
        .map(|z| json!({ "nom": z.name, "x": z.door[0], "y": z.door[1] }))
        .collect();
    let quests: Vec<Value> = project
        .quests
        .iter()
        .map(|q| {
            let steps: Vec<Value> = q
                .steps
                .iter()
                .map(|s| match s {
                    QuestStep::Talk { npc } => json!({ "type": "parler", "cible": npc }),
                    QuestStep::GoTo { zone } => json!({ "type": "aller", "cible": zone }),
                })
                .collect();
            json!({ "id": q.id, "titre": q.title, "recompense": q.reward, "etapes": steps })
        })
        .collect();
    let pays: serde_json::Map<String, Value> = project
        .economy
        .wages
        .keys()
        .map(|r| (r.clone(), json!(project.economy.pay(r))))
        .collect();
    let pay_ticks = (f64::from(project.economy.pay_interval_secs) * tick_rate)
        .round()
        .max(1.0);
    format!(
        r#"--!strict
-- Généré par SimpleEngine (se_gamegen) depuis data/*.json : ne pas modifier à la main.
-- Régénérez avec les outils MCP (create_npc, create_quest, balance_game) puis
-- « restart {name} ». L'état des joueurs vit dans leur composant Data (ECS).

local SPRITE_JOUEUR: string = {sprite:?}
local DEPART: number = {start}
local TICKS_PAIE: number = {pay_ticks}
local PAIES = {pays}
local PNJ = {npcs}
local LIEUX = {zones}
local QUETES = {quests}

local function distance(a: {{ number }}, x: number, y: number): number
    local dx, dy = a[1] - x, a[2] - y
    return math.sqrt(dx * dx + dy * dy)
end

local function quete(id: string)
    for _, q in QUETES do
        if q.id == id then
            return q
        end
    end
    return nil
end

local function suivante(id: string): string
    for i, q in QUETES do
        if q.id == id and QUETES[i + 1] then
            return QUETES[i + 1].id
        end
    end
    return ""
end

local function atteinte(etape, pos: {{ number }}): boolean
    if etape.type == "parler" then
        for _, p in PNJ do
            if p.id == etape.cible then
                return distance(pos, p.x, p.y) < 2.0
            end
        end
    else
        for _, l in LIEUX do
            if l.nom == etape.cible then
                return distance(pos, l.x, l.y) < 3.0
            end
        end
    end
    return false
end

function on_tick(dt: number)
    local tick = world.tick()
    for _, id in world.query("Name", "Transform", "Sprite") do
        local sprite = entity.get(id, "Sprite")
        if sprite.image == SPRITE_JOUEUR then
            local d = entity.get(id, "Data")
            if d == nil then
                d = {{ argent = DEPART, metier = "sans emploi", quete = QUETES[1] and QUETES[1].id or "", etape = 1, quetes_finies = 0, paies = 0 }}
                log.info("nouveau joueur " .. entity.get(id, "Name") .. " : " .. DEPART .. " d'argent")
            end
            local pos = entity.get(id, "Transform").translation
            for _, p in PNJ do
                if p.metier ~= nil and d.metier ~= p.metier and distance(pos, p.x, p.y) < 2.0 then
                    d.metier = p.metier
                    log.info(entity.get(id, "Name") .. " devient " .. p.metier .. " (embauché par " .. p.prenom .. ")")
                end
            end
            local q = quete(d.quete)
            if q ~= nil then
                local etape = q.etapes[d.etape]
                if etape ~= nil and atteinte(etape, pos) then
                    d.etape += 1
                    if d.etape > #q.etapes then
                        d.argent += q.recompense
                        d.quetes_finies += 1
                        log.info(entity.get(id, "Name") .. " termine « " .. q.titre .. " » : +" .. q.recompense)
                        d.quete = suivante(q.id)
                        d.etape = 1
                    end
                end
            end
            if tick % TICKS_PAIE == 0 and PAIES[d.metier] ~= nil then
                d.argent += PAIES[d.metier]
                d.paies += 1
            end
            entity.set(id, "Data", d)
        end
    end
end
"#,
        name = project.spec.name,
        sprite = PLAYER_SPRITE,
        start = project.economy.start_money,
        pays = lua(&Value::Object(pays)),
        npcs = lua(&Value::Array(npcs)),
        zones = lua(&Value::Array(zones)),
        quests = lua(&Value::Array(quests)),
    )
}

/// Fichiers écrits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WrittenProject {
    /// Dossier du projet.
    pub dir: PathBuf,
    /// Fichier `.seproj`.
    pub project_file: PathBuf,
    /// Configuration du serveur.
    pub server_config: PathBuf,
    /// Dossier des ressources.
    pub resources: PathBuf,
    /// Scène de départ.
    pub scene: PathBuf,
    /// Tous les fichiers écrits, relatifs au dossier.
    pub files: Vec<String>,
}

/// Tick du serveur généré.
pub const TICK_RATE: f64 = 20.0;

/// Régénère `resources/<nom>/server/coeur.luau` depuis le projet.
///
/// # Errors
/// [`GameGenError`] si l'écriture échoue.
pub fn write_core_script(project: &GameProject, dir: &Path) -> Result<PathBuf, GameGenError> {
    let path = dir
        .join("resources")
        .join(&project.spec.name)
        .join("server/coeur.luau");
    write_file(&path, &core_script(project, TICK_RATE))?;
    Ok(path)
}

/// Écrit tout le projet dans `dir`. `engine_assets` : dossier d'assets du moteur où prendre
/// les images de base (`test/box_16.png`, `test/circle_32.png`, `net/player_16.png`).
///
/// # Errors
/// [`GameGenError`] si un fichier ne peut être écrit.
pub fn write_project(
    project: &GameProject,
    dir: &Path,
    engine_assets: Option<&Path>,
) -> Result<WrittenProject, GameGenError> {
    let name = &project.spec.name;
    let mut files = Vec::new();
    let mut put = |rel: &str, text: &str| -> Result<(), GameGenError> {
        write_file(&dir.join(rel), text)?;
        files.push(rel.to_owned());
        Ok(())
    };
    let scene_rel = format!("scenes/{name}.sescene");
    let seproj = ProjectFile {
        version: 1,
        engine: Some(se_core::ENGINE_VERSION.to_owned()),
        name: project.spec.title.clone(),
        description: String::new(),
        game_version: "0.1.0".to_owned(),
        executable: Some(name.clone()),
        assets: "assets".to_owned(),
        start_scene: scene_rel.clone(),
        filter: "nearest".to_owned(),
        vr: false,
        steam: None,
        pipeline: se_build::PipelineSettings::default(),
        resources: Vec::new(),
        mods: se_build::ModsSettings::default(),
        multiplayer: None,
        creator: Default::default(),
        mobile: se_build::MobileSettings::default(),
    };
    let seproj_text = seproj
        .to_toml()
        .map_err(|e| GameGenError::Request(e.to_string()))?;
    put(&format!("{name}.seproj"), &seproj_text)?;
    let scene_text = serde_json::to_string_pretty(&project.level.scene)
        .map_err(|e| GameGenError::Request(e.to_string()))?;
    put(&format!("assets/{scene_rel}"), &(scene_text + "\n"))?;
    let server = format!(
        "# Serveur généré par SimpleEngine depuis : « {desc} »\nversion = 1\nname = {title:?}\nbind = \"127.0.0.1\"\nport = 5000\nslots = {slots}\ntick_rate = {TICK_RATE:.1}\nscene = {scene:?}\nplayer_sprite = {PLAYER_SPRITE:?}\nplayer_speed = 5.0\nspawn = [{sx:.1}, {sy:.1}]\nrespawn_mode = \"last_position\"\n\n# Joueurs dans un navigateur (build_game, platform = \"web\").\n[web]\nwebsocket_port = 5001\n",
        desc = project.spec.description.replace('\n', " "),
        title = project.spec.title,
        slots = project.spec.slots,
        scene = scene_rel,
        sx = project.level.spawn[0],
        sy = project.level.spawn[1],
    );
    put("assets/server.seserver", &server)?;
    let mut manifest = ResourceManifest::new(name.clone());
    manifest.description = format!(
        "Cœur du jeu {} ({}) : métiers, salaires, quêtes",
        project.spec.title,
        project.spec.template.as_str()
    );
    manifest.server_scripts = vec!["server/coeur.luau".to_owned()];
    let manifest_text = manifest.to_toml();
    put(&format!("resources/{name}/{name}.seres"), &manifest_text)?;
    put(
        &format!("resources/{name}/server/coeur.luau"),
        &core_script(project, TICK_RATE),
    )?;

    let data = dir.join("data");
    write_json(
        &data.join("spec.json"),
        &json!({ "version": 1, "spec": project.spec }),
    )?;
    write_json(&data.join("economy.json"), &project.economy)?;
    files.push("data/spec.json".into());
    files.push("data/economy.json".into());
    for n in &project.npcs {
        write_json(&data.join(format!("npcs/{}.json", n.id)), n)?;
        files.push(format!("data/npcs/{}.json", n.id));
    }
    for q in &project.quests {
        write_json(&data.join(format!("quests/{}.json", q.id)), q)?;
        files.push(format!("data/quests/{}.json", q.id));
    }
    write_json(
        &data.join("level.json"),
        &json!({ "version": 1, "zones": project.level.zones, "spawn": project.level.spawn, "half_extent": project.level.half_extent }),
    )?;
    files.push("data/level.json".into());
    if let Some(src) = engine_assets {
        for rel in ["test/box_16.png", "test/circle_32.png", PLAYER_SPRITE] {
            let to = dir.join("assets").join(rel);
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent).map_err(|e| GameGenError::io(parent, &e))?;
            }
            std::fs::copy(src.join(rel), &to).map_err(|e| GameGenError::io(src.join(rel), &e))?;
            files.push(format!("assets/{rel}"));
        }
    }
    Ok(WrittenProject {
        dir: dir.to_path_buf(),
        project_file: dir.join(format!("{name}.seproj")),
        server_config: dir.join("assets/server.seserver"),
        resources: dir.join("resources"),
        scene: dir.join("assets").join(scene_rel),
        files,
    })
}

/// Relit un projet écrit par [`write_project`] (données JSON de `data/`).
///
/// # Errors
/// [`GameGenError`] si un fichier manque ou est invalide.
pub fn load_project(dir: &Path) -> Result<GameProject, GameGenError> {
    let data = dir.join("data");
    let spec: Value = read_json(&data.join("spec.json"))?;
    let spec: GameSpec = serde_json::from_value(spec["spec"].clone())
        .map_err(|e| GameGenError::format(data.join("spec.json"), e))?;
    let level_meta: Value = read_json(&data.join("level.json"))?;
    let scene_path = dir.join(format!("assets/scenes/{}.sescene", spec.name));
    let scene = read_json(&scene_path)?;
    let level = Level {
        scene,
        zones: serde_json::from_value(level_meta["zones"].clone())
            .map_err(|e| GameGenError::format(data.join("level.json"), e))?,
        spawn: serde_json::from_value(level_meta["spawn"].clone()).unwrap_or([0.0, 0.0]),
        half_extent: serde_json::from_value(level_meta["half_extent"].clone())
            .unwrap_or([40.0, 24.0]),
    };
    let read_dir = |sub: &str| -> Result<Vec<PathBuf>, GameGenError> {
        let d = data.join(sub);
        let mut v: Vec<PathBuf> = std::fs::read_dir(&d)
            .map_err(|e| GameGenError::io(&d, &e))?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "json"))
            .collect();
        v.sort();
        Ok(v)
    };
    let mut npcs: Vec<Npc> = read_dir("npcs")?
        .iter()
        .map(|p| read_json(p))
        .collect::<Result<_, _>>()?;
    // Le guide (premier PNJ créé) reste en tête : c'est lui que vise la quête d'accueil.
    npcs.sort_by_key(|n| (n.job_offer.is_some() && n.role != "maire", n.id.clone()));
    let mut quests: Vec<Quest> = read_dir("quests")?
        .iter()
        .map(|p| read_json(p))
        .collect::<Result<_, _>>()?;
    quests.sort_by_key(|q| (q.id != "quete_accueil", q.id.clone()));
    let economy = read_json(&data.join("economy.json"))?;
    Ok(GameProject {
        spec,
        level,
        npcs,
        quests,
        economy,
        balance: BalanceReport::default(),
    })
}

/// Un jeu complet depuis une description, écrit dans `dir`.
///
/// # Errors
/// [`GameGenError`] : description vide, écriture impossible, incohérence détectée.
pub fn create_game(
    description: &str,
    dir: &Path,
    seed: u64,
    engine_assets: Option<&Path>,
) -> Result<(GameProject, WrittenProject), GameGenError> {
    let spec = GameSpec::from_description(description, seed).map_err(GameGenError::Request)?;
    let project = GameProject::from_spec(spec);
    let issues = project.issues();
    if !issues.is_empty() {
        return Err(GameGenError::Request(format!(
            "jeu incohérent : {}",
            issues.join(" ; ")
        )));
    }
    let written = write_project(&project, dir, engine_assets)?;
    Ok((project, written))
}
