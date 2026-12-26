//! Lien vivant entre un prefab et ses copies : poser, régler, changer le modèle, revenir.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use se_command::prefab::*;
use se_command::{Command, CommandHistory, CommandSource, EntityId, IdAllocator, entity_by_id};
use se_core::{PrefabFile, load_prefab, load_scene_str, scene_to_string};
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_ecs::{ComponentRegistry, PREFAB_LINK};
use serde_json::{Map, Value, json};

struct Rig {
    dir: PathBuf,
    world: World,
    registry: ComponentRegistry,
    history: CommandHistory,
}

const DOOR: &str = "prefabs/porte.seprefab";

impl Rig {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("se_live_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("prefabs")).unwrap();
        std::fs::create_dir_all(dir.join("scenes")).unwrap();
        let rig = Self {
            dir,
            world: World::new(),
            registry: ComponentRegistry::with_base_components(),
            history: CommandHistory::default(),
        };
        rig.file(DOOR, &door());
        rig
    }

    fn file(&self, rel: &str, value: &Value) {
        std::fs::write(self.dir.join(rel), value.to_string()).unwrap();
    }

    fn run(&mut self, commands: Vec<Command>) {
        let batch = Command::Batch {
            label: "essai".into(),
            commands,
        };
        self.history
            .execute(
                &mut self.world,
                &self.registry,
                CommandSource::Editor,
                batch,
            )
            .unwrap();
    }

    fn undo(&mut self) {
        self.history
            .undo(&mut self.world, &self.registry, CommandSource::Editor)
            .unwrap();
    }

    fn place(&mut self, rel: &str, name: &str, at: Value, settings: Value) -> Entity {
        let mut alloc = (self.world.get_resource::<IdAllocator>().copied()).unwrap_or_default();
        let mut commands = Vec::new();
        let empty = Map::new();
        prefab_commands(
            (&self.dir, &self.registry),
            rel,
            name,
            Some(&at),
            settings.as_object().unwrap_or(&empty),
            &mut || alloc.allocate(),
            &mut commands,
        )
        .unwrap();
        let Some(Command::CreateEntity { id: Some(id), .. }) = commands.first() else {
            panic!("{commands:?}");
        };
        let id = *id;
        self.run(commands);
        entity_by_id(&mut self.world, id).unwrap()
    }

    /// Change le prefab `rel` par `edit`, copies comprises.
    fn change(
        &mut self,
        rel: &str,
        edit: impl FnOnce(&mut Value),
    ) -> (usize, Vec<(String, usize)>) {
        let mut value = json!(load_prefab(&self.dir, rel).unwrap());
        edit(&mut value);
        let file: PrefabFile = serde_json::from_value(value).unwrap();
        let change = change_prefab(&self.dir, &mut self.world, &self.registry, rel, &file).unwrap();
        assert!(change.skipped.is_empty(), "{:?}", change.skipped);
        self.run(change.commands);
        (change.open, change.scenes)
    }

    fn set(&mut self, e: Entity, name: &str, value: Value) {
        let id = *self.world.get::<EntityId>(e).unwrap();
        self.run(vec![Command::SetComponent {
            id,
            name: name.into(),
            value,
        }]);
    }

    fn part(&self, root: Entity, part: &str) -> Option<Entity> {
        let (parts, _) = instance_parts(&self.world, root);
        parts.into_iter().find(|(n, _)| n == part).map(|(_, e)| e)
    }

    fn get(&self, root: Entity, part: &str, path: &str) -> Value {
        let (component, rest) = path.split_once('/').unwrap_or((path, ""));
        let e = self.part(root, part).unwrap();
        let value = self.registry.get(&self.world, e, component).unwrap();
        let value = value.unwrap_or_default();
        if rest.is_empty() {
            value
        } else {
            value
                .pointer(&format!("/{rest}"))
                .cloned()
                .unwrap_or_default()
        }
    }

    fn diffs(&self, rel: &str, root: Entity) -> Vec<String> {
        let model = prefab_parts(&self.dir, &self.registry, rel, None)
            .unwrap()
            .unwrap();
        let (parts, _) = instance_parts(&self.world, root);
        let mine = capture(&self.world, &self.registry, &parts).unwrap();
        differences(&model, &mine)
            .into_iter()
            .inspect(|d| eprintln!("{d:?}"))
            .map(|d| format!("{}:{}", d.part, d.field))
            .collect()
    }
}

impl Drop for Rig {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Une porte : le cadre porte le battant et une lampe ; le battant regarde le cadre (lien).
fn door() -> Value {
    json!({
        "version": 3,
        "settings": {
            "portée": { "entity": "lampe", "field": "PointLight.range", "min": 1, "max": 30 },
            "modèle": { "field": "Model3d.model" }
        },
        "entities": [
            { "name": "cadre", "components": { "Model3d": { "model": "@porte" } } },
            { "name": "battant", "parent": "cadre", "local": { "translation": [0.5, 0, 0], "rotation": [0, 30, 0] },
              "components": { "Model3d": { "model": "battant.glb" }, "LookAt": { "target": "@part:cadre" } } },
            { "name": "lampe", "parent": "cadre", "local": { "translation": [0, 2.5, 0] },
              "components": { "PointLight": { "intensity": 3.0, "range": 6.0 } } }
        ]
    })
}

fn close(a: &Value, b: [f64; 3]) -> bool {
    let a = a.as_array().unwrap();
    a.iter()
        .zip(b)
        .all(|(a, b)| (a.as_f64().unwrap() - b).abs() < 1e-3)
}

const TURNED: [f64; 3] = [10.0, 1.0, -4.0];

fn turned() -> Value {
    json!({ "translation": TURNED, "rotation": [0.0, 90.0, 0.0], "scale": [2.0, 2.0, 2.0] })
}

#[test]
fn a_copy_is_one_object_that_matches_its_prefab() {
    let mut r = Rig::new("pose");
    let a = r.place(DOOR, "porte 1", turned(), json!({ "portée": 12 }));
    assert_eq!(r.get(a, "cadre", "Name"), json!("porte 1"));
    assert_eq!(r.get(a, "lampe", "Name"), json!("porte 1/lampe"));
    assert_eq!(r.get(a, "cadre", PREFAB_LINK)["path"], json!(DOOR));
    // Le lien interne désigne le cadre de CETTE porte.
    let id = r.world.get::<EntityId>(a).unwrap().0;
    assert_eq!(r.get(a, "battant", "LookAt/target"), json!(id));
    assert!(close(
        &r.get(a, "lampe", "Transform3d/translation"),
        [10.0, 6.0, -4.0]
    ));
    // Un script retrouve une partie par son nom, depuis n'importe quelle autre.
    let lamp = r.part(a, "lampe");
    let leaf = r.part(a, "battant").unwrap();
    assert_eq!(part_of(&r.world, leaf, "lampe"), lamp);
    assert_eq!(part_of(&r.world, a, "cadre"), Some(a));
    assert_eq!(part_of(&r.world, a, "ampe"), None);
    // Tournée, agrandie, réglée : seul le réglage compte comme une différence.
    assert_eq!(r.diffs(DOOR, a), ["lampe:PointLight.range"]);

    let place = |r: &Rig, settings: Value| {
        let mut n = 0;
        let mut id = || {
            n += 1;
            EntityId(n)
        };
        let settings = settings.as_object().unwrap().clone();
        prefab_commands(
            (&r.dir, &r.registry),
            DOOR,
            "x",
            None,
            &settings,
            &mut id,
            &mut Vec::new(),
        )
        .unwrap_err()
    };
    assert!(place(&r, json!({ "vitesse": 1 })).contains("modèle, portée"));
    assert!(place(&r, json!({ "portée": 99 })).contains("de 1 à 30"));
}

#[test]
fn changing_the_prefab_updates_every_copy_and_keeps_their_settings() {
    let mut r = Rig::new("change");
    let a = r.place(DOOR, "a", turned(), json!({}));
    let b = r.place(
        DOOR,
        "b",
        json!({ "translation": [0, 0, 0] }),
        json!({ "portée": 12 }),
    );
    // Une autre scène du projet, fermée.
    let text = scene_to_string(&mut r.world, &r.registry).unwrap();
    std::fs::write(r.dir.join("scenes/autre.sescene"), &text).unwrap();

    let (open, scenes) = r.change(DOOR, |p| {
        let parts = p["entities"].as_array_mut().unwrap();
        parts[2]["components"]["PointLight"] = json!({ "intensity": 5.0, "range": 8.0 });
        parts[2]["local"]["translation"] = json!([0, 3, 0]);
        parts[1]["components"]["Model3d"]["tint"] = json!([1, 0, 0, 1]);
        parts.push(json!({ "name": "poignee", "parent": "battant", "local": { "translation": [1, 1, 0] },
            "components": { "Model3d": { "model": "poignee.glb" }, "LookAt": { "target": "@part:battant" } } }));
    });
    assert_eq!(
        (open, scenes),
        (2, vec![("scenes/autre.sescene".to_owned(), 2)])
    );
    for (e, range) in [(a, 8.0), (b, 12.0)] {
        assert_eq!(r.get(e, "lampe", "PointLight/intensity"), json!(5.0));
        assert_eq!(r.get(e, "lampe", "PointLight/range"), json!(range));
        assert_eq!(
            r.get(e, "battant", "Model3d/tint"),
            json!([1.0, 0.0, 0.0, 1.0])
        );
        let leaf = *r
            .world
            .get::<EntityId>(r.part(e, "battant").unwrap())
            .unwrap();
        assert_eq!(r.get(e, "poignee", "LookAt/target"), json!(leaf.0));
    }
    // La copie tournée et agrandie l'est encore ; la partie neuve est à sa place.
    assert!(close(&r.get(a, "cadre", "Transform3d/translation"), TURNED));
    assert!(close(
        &r.get(a, "lampe", "Transform3d/translation"),
        [10.0, 7.0, -4.0]
    ));
    assert_eq!(r.diffs(DOOR, a), Vec::<String>::new());
    assert_eq!(r.diffs(DOOR, b), ["lampe:PointLight.range"]);

    let saved = std::fs::read_to_string(r.dir.join("scenes/autre.sescene")).unwrap();
    let mut other = World::new();
    load_scene_str(&mut other, &r.registry, &saved, "autre").unwrap();
    assert_eq!(instances_of(&mut other, DOOR).len(), 2);
    assert_eq!(saved.matches("poignee.glb").count(), 2);

    // Une seule annulation remet tout, fichiers compris.
    r.undo();
    assert!(r.part(a, "poignee").is_none());
    assert_eq!(r.get(a, "lampe", "PointLight/range"), json!(6.0));
    let back = std::fs::read_to_string(r.dir.join("scenes/autre.sescene")).unwrap();
    assert_eq!(back, text);
    assert_eq!(load_prefab(&r.dir, DOOR).unwrap().entities.len(), 3);

    // Partie retirée du prefab, puis racine renommée.
    r.change(DOOR, |p| {
        p["entities"].as_array_mut().unwrap().remove(2);
        p["settings"] = json!({});
    });
    assert!(r.part(a, "lampe").is_none() && r.part(b, "lampe").is_none());
    r.change(DOOR, |p| {
        p["entities"][0]["name"] = json!("bati");
        p["entities"][1]["parent"] = json!("bati");
        p["entities"][1]["components"]["LookAt"]["target"] = json!("@part:bati");
    });
    assert_eq!(r.diffs(DOOR, a), Vec::<String>::new());
    assert!(r.part(a, "battant").is_some());
}

#[test]
fn what_the_user_removed_stays_removed_until_reset() {
    let mut r = Rig::new("retire");
    let a = r.place(DOOR, "a", turned(), json!({}));
    let lamp = r.part(a, "lampe").unwrap();
    let id = *r.world.get::<EntityId>(lamp).unwrap();
    r.run(vec![Command::DeleteEntity { id }]);
    let leaf = r.part(a, "battant").unwrap();
    let id = *r.world.get::<EntityId>(leaf).unwrap();
    r.run(vec![Command::RemoveComponent {
        id,
        name: "LookAt".into(),
    }]);
    r.change(DOOR, |p| {
        p["entities"][2]["components"]["PointLight"]["range"] = json!(9);
        p["entities"][1]["components"]["Model3d"]["model"] = json!("chene.glb");
    });
    assert!(r.part(a, "lampe").is_none());
    assert_eq!(r.get(a, "battant", "LookAt"), Value::Null);
    assert_eq!(r.get(a, "battant", "Model3d/model"), json!("chene.glb"));
    assert_eq!(r.diffs(DOOR, a), ["battant:LookAt", "lampe:"]);

    // Revenir au modèle.
    let commands = revert_instance(&r.dir, &r.world, &r.registry, a, false).unwrap();
    r.run(commands);
    assert_eq!(r.diffs(DOOR, a), Vec::<String>::new());
    assert!(close(
        &r.get(a, "lampe", "Transform3d/translation"),
        [10.0, 6.0, -4.0]
    ));
}

#[test]
fn variants_and_containers_follow_the_prefab_they_use() {
    let mut r = Rig::new("chaine");
    r.file(
        "prefabs/rouge.seprefab",
        &json!({ "version": 3, "base": DOOR, "overrides": { "battant": { "Model3d": { "tint": [1, 0, 0, 1] } } }, "entities": [] }),
    );
    r.file(
        "prefabs/maison.seprefab",
        &json!({ "version": 3, "entities": [
            { "name": "murs", "components": {} },
            { "name": "entree", "prefab": "prefabs/rouge.seprefab", "parent": "murs", "transform": { "translation": [0, 0, 3] } }
        ] }),
    );
    let house = r.place("prefabs/maison.seprefab", "m", turned(), json!({}));
    let frame = r.part(house, "entree/cadre").unwrap();
    let frame = r.world.get::<EntityId>(frame).unwrap().0;
    assert_eq!(
        r.get(house, "entree/battant", "LookAt/target"),
        json!(frame)
    );
    let (open, _) = r.change(DOOR, |p| {
        p["entities"][1]["components"]["Model3d"] =
            json!({ "model": "chene.glb", "tint": [0, 1, 0, 1] });
    });
    assert_eq!(open, 1);
    assert_eq!(
        r.get(house, "entree/battant", "Model3d/model"),
        json!("chene.glb")
    );
    assert_eq!(
        r.get(house, "entree/battant", "Model3d/tint"),
        json!([1.0, 0.0, 0.0, 1.0]),
        "la variante garde sa couleur"
    );
    // Casser un prefab utilisé ailleurs est refusé, en nommant celui qui l'utilise.
    let mut file = load_prefab(&r.dir, DOOR).unwrap();
    file.entities.remove(1);
    let e = change_prefab(&r.dir, &mut r.world, &r.registry, DOOR, &file).unwrap_err();
    assert!(e.contains("rouge.seprefab") && e.contains("battant"), "{e}");

    assert_eq!(
        r.diffs("prefabs/maison.seprefab", house),
        Vec::<String>::new()
    );
    // Ce qui est changé sur la maison posée revient dans la maison, pas dans la porte.
    let leaf = r.part(house, "entree/battant").unwrap();
    r.set(
        leaf,
        "Model3d",
        json!({ "model": "verre.glb", "tint": [1, 0, 0, 1] }),
    );
    let (file, links, left) = prefab_from_instance(
        &r.dir,
        &r.world,
        &r.registry,
        "prefabs/maison.seprefab",
        house,
        true,
    )
    .unwrap();
    assert!(links.is_empty() && left.is_empty(), "{left:?}");
    assert_eq!(
        json!(file.entities[1].overrides),
        json!({ "battant": { "Model3d": { "model": "verre.glb" } } })
    );
}

#[test]
fn a_modified_copy_becomes_the_model_of_the_others() {
    let mut r = Rig::new("appliquer");
    let a = r.place(DOOR, "a", turned(), json!({}));
    let b = r.place(
        DOOR,
        "b",
        json!({ "translation": [0, 0, 0] }),
        json!({ "portée": 20 }),
    );
    let lamp = r.part(a, "lampe").unwrap();
    r.set(
        lamp,
        "PointLight",
        json!({ "intensity": 9.0, "range": 7.0 }),
    );
    let leaf = *r
        .world
        .get::<EntityId>(r.part(a, "battant").unwrap())
        .unwrap();
    // Un panneau accroché au battant de `a`.
    r.run(vec![Command::CreateEntity {
        id: None,
        components: serde_json::from_value(json!({
            "Name": "a/panneau", "Model3d": { "model": "panneau.glb" }, "Transform3d": {},
            "Parent": { "id": leaf.0, "local": { "translation": [0, 1, 0.1] } }
        }))
        .unwrap(),
        scene_order: None,
    }]);
    let (change, left) = apply_instance(&r.dir, &mut r.world, &r.registry, a, false).unwrap();
    assert!(left.is_empty(), "{left:?}");
    r.run(change.commands);
    for e in [a, b] {
        assert_eq!(r.get(e, "lampe", "PointLight/intensity"), json!(9.0));
        assert_eq!(r.get(e, "panneau", "Model3d/model"), json!("panneau.glb"));
    }
    assert_eq!(r.get(b, "lampe", "PointLight/range"), json!(20.0));
    // Le réglage de `a` reste le sien.
    assert_eq!(r.get(a, "lampe", "PointLight/range"), json!(7.0));
    assert_eq!(r.diffs(DOOR, a), ["lampe:PointLight.range"]);
    assert_eq!(se_ecs::descendants_of(&r.world, a).len(), 3);
    r.undo();
    assert!(r.part(b, "panneau").is_none() && r.part(a, "panneau").is_none());
    assert_eq!(se_ecs::descendants_of(&r.world, a).len(), 3);
}

#[test]
fn an_object_of_the_scene_becomes_a_prefab() {
    let mut r = Rig::new("scene");
    let a = r.place(DOOR, "a", turned(), json!({ "portée": 12 }));
    let rel = "prefabs/ma_porte.seprefab";
    let (file, links) = prefab_from_object(&r.world, &r.registry, a).unwrap();
    std::fs::write(r.dir.join(rel), file.to_json().unwrap()).unwrap();
    r.run(link_commands(rel, &links));
    assert_eq!(r.diffs(rel, a), Vec::<String>::new());
    let copy = r.place(rel, "copie", json!({ "translation": [1, 0, 0] }), json!({}));
    assert_eq!(r.diffs(rel, copy), Vec::<String>::new());
    // Même taille, posée droite.
    assert!(close(
        &r.get(copy, &file.entities[0].name, "Transform3d/scale"),
        [2.0; 3]
    ));
    let lamp = &file.entities[2].name;
    assert_eq!(lamp, "lampe");
    assert!(close(
        &r.get(copy, lamp, "Transform3d/translation"),
        [1.0, 5.0, 0.0]
    ));
    assert!(Path::new(&r.dir.join(rel)).is_file());
}

#[test]
fn a_setting_changes_one_copy() {
    let mut r = Rig::new("reglage");
    let a = r.place(DOOR, "a", turned(), json!({}));
    let known = load_prefab(&r.dir, DOOR).unwrap().settings;
    let set =
        |r: &Rig, name: &str, v: Value| setting_command(&r.world, &r.registry, a, &known, name, &v);
    let command = set(&r, "portée", json!(15)).unwrap();
    r.run(vec![command]);
    assert_eq!(r.get(a, "lampe", "PointLight/range"), json!(15.0));
    let (parts, _) = instance_parts(&r.world, a);
    let mine = capture(&r.world, &r.registry, &parts).unwrap();
    assert_eq!(setting_value(&mine, &known["portée"]), Some(&json!(15.0)));
    assert!(
        set(&r, "portée", json!("loin"))
            .unwrap_err()
            .contains("portée")
    );
    assert!(
        set(&r, "portée", json!(0))
            .unwrap_err()
            .contains("hors limites")
    );
    // Revenir au modèle garde les réglages, sauf demande.
    let keep = revert_instance(&r.dir, &r.world, &r.registry, a, false).unwrap();
    assert!(keep.is_empty(), "{keep:?}");
    let all = revert_instance(&r.dir, &r.world, &r.registry, a, true).unwrap();
    r.run(all);
    assert_eq!(r.get(a, "lampe", "PointLight/range"), json!(6.0));
    let detach = detach_commands(&r.world, a);
    r.run(detach);
    assert!(prefab_of(&r.world, a).is_err());
    assert!(instances_of(&mut r.world, DOOR).is_empty());
}
