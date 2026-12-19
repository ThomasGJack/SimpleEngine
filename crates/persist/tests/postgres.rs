//! Test PostgreSQL réel. Ignoré si `SE_TEST_DATABASE_URL` est absente (sauf `SE_REQUIRE_DB=1`).
//!
//! ```text
//! ./scripts/dev-postgres.sh start
//! SE_TEST_DATABASE_URL=$(./scripts/dev-postgres.sh url) cargo test -p se_persist
//! ```

use std::time::Duration;

use glam::Vec2;
use se_persist::{BatchSaver, PlayerRecord, PlayerStore, PostgresStore};

fn database_url() -> Option<String> {
    match std::env::var("SE_TEST_DATABASE_URL") {
        Ok(url) if !url.is_empty() => Some(url),
        _ => {
            assert!(
                std::env::var("SE_REQUIRE_DB").as_deref() != Ok("1"),
                "SE_REQUIRE_DB=1 mais SE_TEST_DATABASE_URL est absente"
            );
            eprintln!("SE_TEST_DATABASE_URL absente : test PostgreSQL ignoré");
            None
        }
    }
}

fn unique(prefix: &str) -> String {
    format!(
        "test-{prefix}-{}-{}",
        std::process::id(),
        se_persist::now_millis()
    )
}

#[test]
fn postgres_round_trip_and_batch_upsert() {
    let Some(url) = database_url() else { return };
    let mut store = PostgresStore::connect(&url).unwrap();
    // Une deuxième connexion ne recrée rien et ne casse rien.
    drop(PostgresStore::connect(&url).unwrap());

    let token = unique("rt");
    assert_eq!(store.load(&token).unwrap(), None);
    let mut rec = PlayerRecord::new(&token, "Élodie", Vec2::new(12.5, -3.25));
    rec.data = serde_json::json!({"Vie": {"pv": 80}});
    store.save_now(&rec).unwrap();
    assert_eq!(store.load(&token).unwrap(), Some(rec.clone()));

    // Lot avec doublon : le dernier gagne, pas d'erreur d'upsert.
    let other = unique("rt2");
    let mut moved = rec.clone();
    moved.position = Vec2::new(100.0, 200.0);
    store
        .save_batch(&[
            rec.clone(),
            PlayerRecord::new(&other, "B", Vec2::ZERO),
            moved.clone(),
        ])
        .unwrap();
    assert_eq!(
        store.load(&token).unwrap().unwrap().position,
        moved.position
    );
    assert!(store.count().unwrap() >= 2);

    assert!(store.delete(&token).unwrap());
    assert!(store.delete(&other).unwrap());
    assert!(!store.delete(&token).unwrap());
}

#[test]
fn batch_saver_on_postgres_survives_restart() {
    let Some(url) = database_url() else { return };
    let tokens: Vec<String> = (0..1000).map(|i| unique(&format!("bs{i}"))).collect();
    {
        let saver = BatchSaver::connect_postgres(&url, Duration::from_secs(3600)).unwrap();
        for (i, token) in tokens.iter().enumerate() {
            saver.queue(PlayerRecord::new(
                token,
                format!("bot {i}"),
                Vec2::new(i as f32, 1.0),
            ));
        }
        saver.shutdown().unwrap();
    }
    // « Redémarrage » : nouvelle connexion, les 1000 joueurs sont là.
    let mut store = PostgresStore::connect(&url).unwrap();
    for (i, token) in tokens.iter().enumerate().step_by(97) {
        let rec = store.load(token).unwrap().unwrap();
        assert_eq!(rec.position, Vec2::new(i as f32, 1.0));
    }
    for token in &tokens {
        store.delete(token).unwrap();
    }
}
