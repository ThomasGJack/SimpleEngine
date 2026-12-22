//! Le serveur d'un jeu lit et écrit dans les assets de ce jeu.

use std::path::PathBuf;

use se_net::ServerConfig;
use server::asset_root_of;

#[test]
fn the_assets_are_those_of_the_served_scene() {
    let root = |scene: Option<&str>| {
        asset_root_of(&ServerConfig {
            scene: scene.map(PathBuf::from),
            ..ServerConfig::default()
        })
    };
    let game = PathBuf::from("jeux/rallye/assets");
    assert_eq!(root(Some("jeux/rallye/assets/scenes/course.sescene")), game);
    assert_eq!(
        root(Some("jeux/rallye/assets/scenes/nuit/course.sescene")),
        game
    );
    assert_eq!(root(Some("jeux/rallye/assets/course.sescene")), game);
    assert_eq!(
        root(Some("jeux/rallye/scenes/course.sescene")),
        PathBuf::from("jeux/rallye")
    );
    assert_eq!(root(None), PathBuf::from("assets"));
}
