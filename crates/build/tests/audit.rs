//! Une faille ignorée par `cargo audit` parce qu'elle est corrigée dans notre copie du crate ne
//! peut l'être que tant que cette copie est vraiment celle qui sert.

#![allow(clippy::unwrap_used)]

use std::path::Path;

fn read(path: &str) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    std::fs::read_to_string(root.join(path)).unwrap()
}

#[test]
fn the_zbus_flaw_is_ignored_only_with_our_fix() {
    if !read(".cargo/audit.toml").contains("RUSTSEC-2026-0724") {
        return;
    }
    let lock = read("Cargo.lock").replace("\r\n", "\n");
    let packages: Vec<&str> = lock
        .split("[[package]]")
        .filter(|p| p.contains("name = \"zbus\"\n"))
        .collect();
    assert_eq!(packages.len(), 1, "une seule version de zbus attendue");
    assert!(
        !packages[0].contains("\nsource = "),
        "zbus vient de crates.io, sans notre correction : remettre vendor/zbus dans \
         [patch.crates-io], ou retirer RUSTSEC-2026-0724 de .cargo/audit.toml"
    );
    let fields = read("vendor/zbus/src/message/fields.rs");
    assert!(
        fields.contains("FieldCode::Unknown => {}"),
        "la correction manque dans vendor/zbus/src/message/fields.rs"
    );
}
