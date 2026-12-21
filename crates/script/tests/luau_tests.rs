//! Phase 58 : tests Luau (`*.test.luau`) exécutés dans la sandbox.

#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

use se_ecs::ComponentRegistry;
use se_script::{register_script_component, run_tests};

fn registry() -> ComponentRegistry {
    let mut r = ComponentRegistry::with_base_components();
    register_script_component(&mut r).unwrap();
    r
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("se_luau_tests_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn pong_ball_tests_pass() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/pong/assets/scripts");
    let report = run_tests(&root, &registry(), None, None).unwrap();
    assert_eq!(report.failed, 0, "{report:#?}");
    assert_eq!(report.passed, 4);
}

#[test]
fn failures_are_reported_with_line() {
    let root = temp("fail");
    std::fs::write(
        root.join("calc.test.luau"),
        "test(\"ok\", function()\n  expect(1 + 1).to_be(2)\nend)\n\ntest(\"faux\", function()\n  expect({ a = 1 }).to_equal({ a = 2 })\nend)\n\ntest(\"exige une erreur\", function()\n  expect_error(function() end)\nend)\n",
    )
    .unwrap();
    std::fs::write(root.join("casse.test.luau"), "test(\"x\", function()\n").unwrap();
    let report = run_tests(&root, &registry(), None, None).unwrap();
    assert_eq!(report.passed, 1, "{report:#?}");
    assert_eq!(report.failed, 3, "{report:#?}");
    let faux = report.cases.iter().find(|c| c.name == "faux").unwrap();
    assert_eq!(faux.line, Some(6));
    assert!(faux.message.as_ref().unwrap().contains("a = 2"), "{faux:?}");
    let err = report
        .cases
        .iter()
        .find(|c| c.name == "exige une erreur")
        .unwrap();
    assert_eq!(err.line, Some(10));
    let load = report
        .cases
        .iter()
        .find(|c| c.file == "casse.test.luau")
        .unwrap();
    assert_eq!(load.name, "<chargement>");

    // Un seul fichier, filtre par nom.
    let one = run_tests(&root, &registry(), Some("calc.test.luau"), Some("ok")).unwrap();
    assert_eq!((one.passed, one.failed), (1, 0));
    let missing = run_tests(&root, &registry(), Some("absent.test.luau"), None).unwrap_err();
    assert!(missing.to_string().contains("calc.test.luau"), "{missing}");
}

/// Phase 71 : Luau crée et règle des milliers de lumières (Myriade les affiche toutes).
#[test]
fn luau_drives_a_thousand_point_lights() {
    let root = temp("myriade");
    std::fs::write(
        root.join("lumieres.test.luau"),
        r#"test("mille lumières pilotées par Luau", function()
  local ids = {}
  for i = 1, 1000 do
    ids[i] = entity.create({
      Transform3d = { translation = { i * 2, 4, 0 } },
      PointLight = { color = { 1, 0.7, 0.4 }, intensity = 8, range = 9, shadows = true },
    })
  end
  entity.set(ids[500], "PointLight", { color = { 0.2, 0.5, 1 }, intensity = 2, range = 4, shadows = false })
  local l = entity.get(ids[500], "PointLight")
  expect(l.intensity).to_be(2)
  expect(l.shadows).to_be(false)
  expect(entity.get(ids[1000], "PointLight").shadows).to_be(true)
end)
"#,
    )
    .unwrap();
    let report = run_tests(&root, &registry(), None, None).unwrap();
    assert_eq!((report.passed, report.failed), (1, 0), "{report:#?}");
}
