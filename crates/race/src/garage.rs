//! Choix de la voiture et de sa couleur par le joueur, au menu ou en arrivant en ligne.
//!
//! Les voitures proposées viennent toujours du jeu ([`RaceGame::offered`]) : un joueur envoie un
//! nom et une couleur, jamais un chemin de modèle ni des réglages de conduite.

use std::path::Path;
use std::time::SystemTime;

use se_ecs::Model3d;
use se_ecs::entity::Entity;
use se_ecs::world::World;
use se_gen::write_glb;
use se_vehicle::{Cabin, Vehicle, default_collider, paint};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::RaceError;
use crate::cars::car_model;
use crate::scene::{MODEL_DIR, hash};
use crate::settings::{CarSpec, RaceGame};
use crate::state::{RaceCar, RaceProgress};

/// Valeur d'écran : nom de la voiture choisie.
pub const CAR_KEY: &str = "race.car";
/// Valeur d'écran : couleur choisie (nom français ou anglais, `#rrggbb`, [`ORIGINAL`]).
pub const COLOR_KEY: &str = "race.color";
/// Texte d'écran : raison d'un choix refusé (vide : tout va bien).
pub const STATUS_KEY: &str = "race.garage.status";
/// Couleur d'origine du modèle.
pub const ORIGINAL: &str = "origine";

/// Longueur acceptée d'un nom de voiture ou de couleur reçu d'un joueur.
const MAX_TEXT: usize = 64;

/// Voiture demandée par un joueur. Un champ vide garde ce que le jeu avait prévu.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CarChoice {
    /// Nom d'une voiture proposée.
    pub car: String,
    /// Couleur : nom, `#rrggbb` ou « origine ».
    pub color: String,
}

impl CarChoice {
    /// Rien n'a été choisi.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.car.trim().is_empty() && self.color.trim().is_empty()
    }
}

/// « orvane_sport » → « Orvane sport ».
fn title(text: &str) -> String {
    let text = text.replace('_', " ");
    let mut letters = text.chars();
    letters.next().map_or(String::new(), |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

fn same(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

impl RaceGame {
    /// Voitures que le joueur peut choisir : le `garage` du jeu, sinon les modèles différents de
    /// sa grille, nommés d'après leur fichier ou leur allure.
    #[must_use]
    pub fn offered(&self) -> Vec<CarSpec> {
        if !self.garage.is_empty() {
            return self.garage.clone();
        }
        let mut out: Vec<CarSpec> = Vec::new();
        for car in &self.cars {
            let name = match &car.model {
                Some(path) => {
                    let file = path.rsplit('/').next().unwrap_or(path);
                    title(file.strip_suffix(".glb").unwrap_or(file))
                }
                None => title(car.style.name()),
            };
            if !out.iter().any(|c| same(&c.name, &name)) {
                out.push(CarSpec {
                    name,
                    ..car.clone()
                });
            }
        }
        out
    }

    /// Nom, parmi les voitures proposées, de celle que conduit `car`.
    #[must_use]
    pub fn offered_name(&self, car: &CarSpec) -> Option<String> {
        let offered = self.offered();
        let model =
            |c: &&CarSpec| c.model == car.model && (c.model.is_some() || c.style == car.style);
        offered
            .iter()
            .find(|c| model(c) && c.style == car.style)
            .or_else(|| offered.iter().find(model))
            .map(|c| c.name.clone())
    }

    /// Voiture de `current` après le choix d'un joueur ; le nom du pilote ne change pas.
    ///
    /// # Errors
    /// Voiture ou couleur inconnue, avec la liste de ce qui existe.
    pub fn choose(&self, current: &CarSpec, choice: &CarChoice) -> Result<CarSpec, String> {
        if choice.car.len() > MAX_TEXT || choice.color.len() > MAX_TEXT {
            return Err(format!(
                "choix de voiture trop long ({MAX_TEXT} octets au plus)"
            ));
        }
        let mut car = current.clone();
        if !choice.car.trim().is_empty() {
            let offered = self.offered();
            car = offered
                .iter()
                .find(|c| same(&c.name, &choice.car))
                .cloned()
                .ok_or_else(|| {
                    format!(
                        "voiture « {} » inconnue ; voitures : {}",
                        choice.car.trim(),
                        offered
                            .iter()
                            .map(|c| c.name.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                })?;
            car.name.clone_from(&current.name);
            // La couleur déjà choisie suit le joueur d'une voiture à l'autre.
            if current.paint {
                car.color.clone_from(&current.color);
                car.paint = true;
            }
        }
        if same(&choice.color, ORIGINAL) {
            car.paint = false;
            if car.model.is_none()
                && let Some(original) = self
                    .offered()
                    .into_iter()
                    .find(|c| c.model.is_none() && c.style == car.style)
            {
                car.color = original.color;
            }
        } else if !choice.color.trim().is_empty() {
            car.color = paint::color_of(&choice.color)?;
            car.paint = true;
        }
        Ok(car)
    }
}

impl RaceGame {
    /// Voiture d'un joueur qui n'a rien choisi, à la place prévue pour `plain`. Quand le garage
    /// ne propose pas ce modèle (adversaires allégés, sans habitacle), c'est la première voiture
    /// proposée, de la couleur de la place.
    #[must_use]
    pub fn player_car(&self, plain: &CarSpec) -> CarSpec {
        match self.garage.first() {
            Some(first) if self.garage.iter().all(|c| c.model != plain.model) => CarSpec {
                name: plain.name.clone(),
                color: plain.color.clone(),
                paint: true,
                ..first.clone()
            },
            _ => plain.clone(),
        }
    }
}

/// Peint les adversaires dont la couleur est demandée (`paint`), une voiture par appel : le modèle
/// se fabrique sur le disque au premier lancement. Sans effet quand tout est peint.
///
/// # Errors
/// Modèle illisible ou sans peinture ; la voiture garde alors ses couleurs.
pub(crate) fn paint_rivals(
    world: &mut World,
    assets: &Path,
    game: &RaceGame,
) -> Result<(), String> {
    for (slot, car) in game.cars.iter().enumerate().skip(1).filter(|c| c.1.paint) {
        let (path, _) = car_file(car).map_err(|e| e.to_string())?;
        let Some(entity) = racer(world, slot as u32) else {
            continue;
        };
        if world.get::<Model3d>(entity).is_none_or(|m| m.model == path)
            || world.get::<PaintRefused>(entity).is_some()
        {
            continue;
        }
        if let Err(e) = write_car(assets, car) {
            world.entity_mut(entity).insert(PaintRefused);
            return Err(e);
        }
        return dress(world, entity, car).map_err(|e| e.to_string());
    }
    Ok(())
}

/// Peinture impossible, déjà dite : ne pas recommencer à chaque image.
#[derive(se_ecs::component::Component)]
struct PaintRefused;

/// Le matériau `name` est de la peinture de carrosserie.
fn is_paint(name: &str) -> bool {
    let name = name.to_lowercase();
    ["paint", "peinture", "carrosserie"]
        .iter()
        .any(|word| name.contains(word))
}

/// Repeint un `.glb` : seuls ses matériaux nommés « paint », « peinture » ou « carrosserie »
/// prennent la couleur `rgb` ; vitres, jantes et feux ne changent pas.
///
/// # Errors
/// Fichier qui n'est pas un `.glb`, ou sans matériau de peinture.
pub fn repaint(glb: &[u8], rgb: [u8; 3]) -> Result<Vec<u8>, String> {
    let word = |at: usize| {
        glb.get(at..at + 4)
            .and_then(|b| b.try_into().ok())
            .map(u32::from_le_bytes)
    };
    let broken = || "fichier .glb illisible".to_owned();
    if glb.get(..4) != Some(b"glTF") || glb.get(16..20) != Some(b"JSON") {
        return Err(broken());
    }
    let end = word(12)
        .and_then(|n| usize::try_from(n).ok())
        .and_then(|n| n.checked_add(20))
        .ok_or_else(broken)?;
    let mut doc: Value =
        serde_json::from_slice(glb.get(20..end).ok_or_else(broken)?).map_err(|_| broken())?;
    let [r, g, b] = rgb.map(paint::linear);
    let mut names = Vec::new();
    let mut painted = false;
    for material in doc
        .get_mut("materials")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        let name = material
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        if is_paint(&name)
            && let Some(material) = material.as_object_mut()
        {
            let pbr = material
                .entry("pbrMetallicRoughness")
                .or_insert_with(|| serde_json::json!({}));
            let alpha = pbr
                .pointer("/baseColorFactor/3")
                .cloned()
                .unwrap_or_else(|| 1.0.into());
            if let Some(pbr) = pbr.as_object_mut() {
                pbr.insert(
                    "baseColorFactor".to_owned(),
                    serde_json::json!([r, g, b, alpha]),
                );
                painted = true;
            }
        }
        names.push(name);
    }
    if !painted {
        return Err(format!(
            "aucun matériau de peinture : en nommer un « peinture » ou « paint » ; matériaux : {}",
            names.join(", ")
        ));
    }
    let mut json = serde_json::to_vec(&doc).map_err(|_| broken())?;
    while !json.len().is_multiple_of(4) {
        json.push(b' ');
    }
    let rest = &glb[end..];
    let size = |n: usize| u32::try_from(n).map_err(|_| broken());
    let mut out = Vec::with_capacity(20 + json.len() + rest.len());
    out.extend_from_slice(&glb[..8]);
    out.extend_from_slice(&size(20 + json.len() + rest.len())?.to_le_bytes());
    out.extend_from_slice(&size(json.len())?.to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json);
    out.extend_from_slice(rest);
    Ok(out)
}

/// Modèle à afficher pour `spec` : chemin dans les assets, et contenu si le moteur le fabrique.
pub(crate) fn car_file(spec: &CarSpec) -> Result<(String, Option<Vec<u8>>), RaceError> {
    match &spec.model {
        Some(model) if spec.paint => {
            let file = model.rsplit('/').next().unwrap_or(model);
            // Un nom sûr : ce chemin est écrit sur le disque de chaque joueur.
            let stem: String = file
                .strip_suffix(".glb")
                .unwrap_or(file)
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                .take(40)
                .collect();
            let short = hash(format!("{model}\n{}", spec.color.to_lowercase()).as_bytes()) as u32;
            Ok((format!("{MODEL_DIR}/peinte_{stem}_{short:08x}.glb"), None))
        }
        Some(model) => Ok((model.clone(), None)),
        None => {
            let bytes = write_glb(&car_model(spec)?);
            // Le nom suit le contenu : une couleur changée se voit tout de suite.
            let short = hash(&bytes) as u32;
            Ok((
                format!("{MODEL_DIR}/voiture_{}_{short:08x}.glb", spec.style.name()),
                Some(bytes),
            ))
        }
    }
}

/// Écrit dans `assets` le modèle de `spec` s'il manque ou si l'original a changé depuis. Rend son
/// chemin.
///
/// # Errors
/// Modèle illisible ou sans peinture, dossier impossible à écrire.
pub fn write_car(assets: &Path, spec: &CarSpec) -> Result<String, String> {
    let (path, made) = car_file(spec).map_err(|e| e.to_string())?;
    let full = assets.join(&path);
    let date = |p: &Path| -> Option<SystemTime> { std::fs::metadata(p).ok()?.modified().ok() };
    let bytes = match (made, &spec.model) {
        (Some(bytes), _) if !full.is_file() => bytes,
        (None, Some(model)) if spec.paint => {
            let plain = Path::new(model)
                .components()
                .all(|c| matches!(c, std::path::Component::Normal(_)));
            if !plain {
                return Err(format!("chemin de modèle « {model} » refusé"));
            }
            let source = assets.join(model);
            if full.is_file() && date(&full) >= date(&source) {
                return Ok(path);
            }
            let glb = std::fs::read(&source).map_err(|e| format!("« {model} » : {e}"))?;
            let rgb = spec.rgb().map_err(|e| e.to_string())?;
            repaint(&glb, rgb).map_err(|e| format!("« {model} » : {e}"))?
        }
        _ => return Ok(path),
    };
    if let Some(dir) = full.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("« {} » : {e}", dir.display()))?;
    }
    se_core::write_atomic(&full, bytes).map_err(|e| format!("« {} » : {e}", full.display()))?;
    Ok(path)
}

/// Entité de la voiture de la place `slot`.
pub(crate) fn racer(world: &mut World, slot: u32) -> Option<Entity> {
    world
        .query::<(Entity, &RaceCar)>()
        .iter(world)
        .find(|(_, c)| !c.traffic && c.slot == slot)
        .map(|(e, _)| e)
}

/// Donne à la voiture `entity` le modèle et la conduite de `spec`, à la même place de la grille.
/// Le fichier du modèle doit exister chez ceux qui l'affichent ([`write_car`]).
pub(crate) fn dress(world: &mut World, entity: Entity, spec: &CarSpec) -> Result<(), RaceError> {
    let (model, _) = car_file(spec)?;
    let params = spec.params();
    let Ok(mut car) = world.get_entity_mut(entity) else {
        return Ok(());
    };
    let seats = car.get::<Vehicle>().map_or(1, |v| v.seats);
    let wanted = Vehicle {
        type_name: spec.style.name().to_owned(),
        params,
        seats,
        cabin: Cabin::default(),
    };
    if let Some(mut shown) = car.get_mut::<Model3d>()
        && shown.model != model
    {
        shown.model = model;
    }
    if car.get::<se_audio::EngineSound>() != spec.engine_sound.as_ref() {
        match &spec.engine_sound {
            Some(sound) => car.insert(sound.clone()),
            None => car.remove::<se_audio::EngineSound>(),
        };
    }
    if car.get::<se_vehicle::TyreEffects>() != spec.tyre_effects.as_ref() {
        match spec.tyre_effects {
            Some(tyres) => car.insert(tyres),
            None => car.remove::<se_vehicle::TyreEffects>(),
        };
    }
    if car.get::<Vehicle>() == Some(&wanted) {
        return Ok(());
    }
    car.insert((default_collider(&wanted.params), wanted));
    let at = car.get::<RaceProgress>().map(|p| (p.s, p.lateral));
    crate::systems::settle(world, entity, at);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{CarStyle, Handling};

    fn game() -> RaceGame {
        let car = |name: &str, style, model: &str| CarSpec {
            name: name.to_owned(),
            style,
            model: Some(format!("models/voitures/{model}.glb")),
            handling: Handling::Realistic,
            ..CarSpec::default()
        };
        RaceGame {
            cars: vec![
                car("Joueur", CarStyle::Sport, "orvane"),
                car("Léa", CarStyle::Muscle, "molosse"),
                car("Inès", CarStyle::Muscle, "orvane"),
            ],
            ..RaceGame::default()
        }
    }

    #[test]
    fn a_player_picks_among_the_cars_of_the_game() {
        let game = game();
        let names: Vec<String> = game.offered().into_iter().map(|c| c.name).collect();
        assert_eq!(names, ["Orvane", "Molosse"]);
        let pick = |car: &str, color: &str| {
            let choice = CarChoice {
                car: car.to_owned(),
                color: color.to_owned(),
            };
            game.choose(&game.cars[0], &choice)
        };
        let car = pick(" molosse ", "Bleu").unwrap();
        assert_eq!((car.name.as_str(), car.style), ("Joueur", CarStyle::Muscle));
        assert_eq!((car.color.as_str(), car.paint), ("#1f5fd0", true));
        assert_eq!(game.offered_name(&car).as_deref(), Some("Molosse"));
        // La couleur suit d'une voiture à l'autre, « origine » la rend.
        let back = CarChoice {
            car: "Orvane".to_owned(),
            ..CarChoice::default()
        };
        assert!(game.choose(&car, &back).unwrap().paint);
        assert!(!pick("", "origine").unwrap().paint);
        let err = pick("../../etc", "").unwrap_err();
        assert!(err.contains("Orvane, Molosse"), "{err}");
        assert!(pick("", "bleuté fluo").unwrap_err().contains("rouge"));
        assert!(pick(&"a".repeat(500), "").is_err());
    }

    #[test]
    fn a_player_never_drives_a_car_the_garage_does_not_offer() {
        let mut game = game();
        assert_eq!(game.player_car(&game.cars[1]), game.cars[1]);
        game.garage = vec![game.cars[0].clone()];
        game.cars[1].color = "#1f5fd0".to_owned();
        let car = game.player_car(&game.cars[1]);
        assert_eq!(car.model, game.cars[0].model);
        assert_eq!(
            (car.name.as_str(), car.color.as_str(), car.paint),
            ("Léa", "#1f5fd0", true)
        );
        assert_eq!(game.player_car(&game.cars[0]), game.cars[0]);
    }

    #[test]
    fn rivals_are_painted_one_by_one() {
        let dir = std::env::temp_dir().join(format!("se_rivales_{}", std::process::id()));
        std::fs::create_dir_all(dir.join("models/voitures")).unwrap();
        let glb = write_glb(&car_model(&CarSpec::default()).unwrap());
        std::fs::write(dir.join("models/voitures/orvane.glb"), glb).unwrap();
        let mut game = game();
        for (car, color) in game.cars.iter_mut().zip(["#c96a16", "#1f4fb0", "#1f6b3c"]) {
            car.model = Some("models/voitures/orvane.glb".to_owned());
            car.color = color.to_owned();
            car.paint = true;
        }
        let mut world = World::new();
        for (slot, car) in game.cars.iter().enumerate() {
            world.spawn((
                RaceCar {
                    slot: slot as u32,
                    name: car.name.clone(),
                    traffic: false,
                },
                Model3d {
                    model: car.model.clone().unwrap(),
                    ..Model3d::default()
                },
            ));
        }
        let shown = |world: &mut World| -> Vec<bool> {
            (0..3)
                .map(|slot| {
                    let e = racer(world, slot).unwrap();
                    let model = world.get::<Model3d>(e).unwrap().model.clone();
                    model.contains("peinte_") && dir.join(model).is_file()
                })
                .collect()
        };
        // La voiture du joueur n'est repeinte que par son propre choix.
        paint_rivals(&mut world, &dir, &game).unwrap();
        assert_eq!(shown(&mut world), [false, true, false]);
        paint_rivals(&mut world, &dir, &game).unwrap();
        paint_rivals(&mut world, &dir, &game).unwrap();
        assert_eq!(shown(&mut world), [false, true, true]);
        // Un modèle illisible se dit une fois.
        game.cars[2].model = Some("models/voitures/absente.glb".to_owned());
        assert!(paint_rivals(&mut world, &dir, &game).is_err());
        assert!(paint_rivals(&mut world, &dir, &game).is_ok());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn only_the_paint_changes() {
        let glb = write_glb(&car_model(&CarSpec::default()).unwrap());
        let read = |glb: &[u8]| -> Value {
            let n = u32::from_le_bytes(glb[12..16].try_into().unwrap()) as usize;
            assert_eq!(
                u32::from_le_bytes(glb[8..12].try_into().unwrap()) as usize,
                glb.len()
            );
            serde_json::from_slice(&glb[20..20 + n]).unwrap()
        };
        let blue = repaint(&glb, [0, 0, 255]).unwrap();
        let (before, after) = (read(&glb), read(&blue));
        let pairs = before["materials"].as_array().unwrap().iter();
        let mut changed = Vec::new();
        for (a, b) in pairs.zip(after["materials"].as_array().unwrap()) {
            if a != b {
                changed.push(a["name"].as_str().unwrap().to_owned());
                let c = &b["pbrMetallicRoughness"]["baseColorFactor"];
                assert_eq!((c[0].as_f64(), c[2].as_f64()), (Some(0.0), Some(1.0)));
            }
        }
        assert_eq!(changed, ["carrosserie"]);
        assert!(repaint(b"glTF", [0; 3]).is_err());
        assert!(repaint(&[], [0; 3]).is_err());
    }

    #[test]
    fn a_painted_model_is_written_once_and_never_outside() {
        let dir = std::env::temp_dir().join(format!("se_garage_{}", std::process::id()));
        std::fs::create_dir_all(dir.join("models/voitures")).unwrap();
        let glb = write_glb(&car_model(&CarSpec::default()).unwrap());
        std::fs::write(dir.join("models/voitures/orvane.glb"), glb).unwrap();
        let mut spec = CarSpec {
            paint: true,
            color: "#1f5fd0".to_owned(),
            ..game().cars[0].clone()
        };
        let path = write_car(&dir, &spec).unwrap();
        assert!(path.contains("peinte_orvane_") && dir.join(&path).is_file());
        assert_eq!(write_car(&dir, &spec).unwrap(), path);
        spec.model = Some("../secret.glb".to_owned());
        assert!(write_car(&dir, &spec).unwrap_err().contains("refusé"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
