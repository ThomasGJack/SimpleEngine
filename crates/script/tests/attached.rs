//! Phase 110 : un script Luau attache, lit et détache des objets.

#![allow(clippy::unwrap_used)]

use se_command::{EntityId, entity_by_id};
use se_core::Engine;
use se_ecs::{Name, Transform3d, parent_of};
use se_script::{Script, ScriptHost, register_script_component, run_scripts};

const SCRIPT: &str = r#"--!strict
function on_tick(self: number, dt: number)
    local boat = entity.get(1, "Transform3d")
    if boat.translation[1] == 0 then
        entity.attach(self, 1, { translation = { 0, 2, 0 } })
        assert(entity.parent(self) == 1, "parent")
        local children = entity.children(1)
        assert(#children == 1 and children[1] == self, "enfants")
    end
    boat.translation[1] += 1
    entity.set(1, "Transform3d", boat)
    -- L'enfant a déjà suivi, sans attendre la fin du tick.
    local me = entity.get(self, "Transform3d")
    assert(math.abs(me.translation[1] - boat.translation[1]) < 0.001, "l'enfant ne suit pas")
    if boat.translation[1] >= 5 and entity.parent(self) then
        entity.detach(self)
        assert(entity.parent(self) == nil, "toujours attaché")
    end
end
"#;

#[test]
fn luau_attaches_moves_and_detaches() {
    let dir = std::env::temp_dir().join(format!("se_script_attach_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("marin.luau"), SCRIPT).unwrap();
    let mut engine = Engine::new(20.0).unwrap();
    register_script_component(&mut engine.registry).unwrap();
    let host = ScriptHost::new(dir.clone(), engine.registry.clone()).unwrap();
    engine.world.insert_non_send(host);
    engine.add_fixed_systems(run_scripts);
    engine
        .world
        .spawn((EntityId(1), Name::new("bateau"), Transform3d::IDENTITY));
    engine.world.spawn((
        EntityId(2),
        Name::new("marin"),
        Transform3d::from_xyz(9.0, 9.0, 9.0),
        Script::new("marin.luau"),
    ));
    let sailor = entity_by_id(&mut engine.world, EntityId(2)).unwrap();
    engine.run_ticks(3);
    let logs = format!("{:?}", engine.world.non_send::<ScriptHost>().logs);
    assert!(parent_of(&engine.world, sailor).is_some(), "{logs}");
    let t = engine.world.get::<Transform3d>(sailor).unwrap();
    assert_eq!(t.translation.to_array(), [3.0, 2.0, 0.0]);
    engine.run_ticks(2);
    assert!(parent_of(&engine.world, sailor).is_none());
    let t = engine.world.get::<Transform3d>(sailor).unwrap();
    assert_eq!(t.translation.to_array(), [5.0, 2.0, 0.0]);
    let _ = std::fs::remove_dir_all(&dir);
}
