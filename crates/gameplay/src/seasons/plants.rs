//! `plants.*` : forêts, champs, vergers et prairies vivants.

use std::collections::BTreeMap;

use glam::Vec2;
use se_command::EntityId;
use se_ecs::world::World;
use se_ecs::{
    Climate, Cohort, Environment, LivingSky, Name, PlantLife, PlantView, PlantZone, Planting, Soil,
    Sown, Transform3d, Wildfire, WildfireView,
};
use se_seasons::place::{Places, zones_near};
use se_seasons::system::{catch_up, new_life, pour, scene_climate};
use se_seasons::view::encode;
use se_seasons::wildfire::{Blaze, Cells, FireWeather, burnt_cells, flame_length, part, zone_fuel};
use se_seasons::{Ground, Growth, SPECIES, Species, species};
use serde_json::{Value, json};

use super::{between, place, round};
use crate::service::{Args, ServiceDef, opt, req};
use crate::tx::{Tx, staged};
use crate::{GameResult, GameplayError, service};

/// Plantes enlevées une à une dans une zone ; au-delà, la zone entière est coupée.
const MAX_REMOVED: usize = 5000;

pub(super) fn services() -> Vec<ServiceDef> {
    vec![
        service!(
            "plants",
            "create",
            Write,
            "Crée une forêt, un champ, un verger, une prairie ou un potager vivants : une seule entité, jusqu'à des millions de plantes. Elles germent, poussent, fleurissent, donnent, jaunissent et meurent selon l'eau, la lumière, la température et le sol. Lancer les saisons avec season.set.",
            [
                opt(
                    "kind",
                    "string",
                    "forest (défaut), field, orchard, meadow, garden"
                ),
                opt("x", "number", "centre X"),
                opt("y", "number", "hauteur (défaut : le sol)"),
                opt("z", "number", "centre Z"),
                opt("width", "number", "taille sur X (m)"),
                opt("length", "number", "taille sur Z (m)"),
                opt(
                    "species",
                    "array",
                    "espèces, ex. [\"oak\", \"birch\"] (défaut selon kind et climat ; liste : plants.species)"
                ),
                opt(
                    "density",
                    "number",
                    "multiplie la densité habituelle (défaut 1)"
                ),
                opt("soil", "string", "sand, loam (défaut), clay ou rocky"),
                opt("irrigation", "number", "arrosage par jour (mm, défaut 0)"),
                opt(
                    "maturity",
                    "number",
                    "âge au départ : 0 semis, 1 adulte (défaut selon kind)"
                ),
                opt("rows", "number", "écart entre les rangs (m) ; 0 : naturel"),
                opt(
                    "regrows",
                    "boolean",
                    "repousse seule après une coupe ou un incendie (défaut : vrai, sauf champ et potager)"
                ),
                opt("seed", "integer", "graine des emplacements"),
                opt("name", "string", "nom de l'entité")
            ],
            s_create
        ),
        service!(
            "plants",
            "set",
            Write,
            "Change l'arrosage, le sol, la repousse ou la distance d'affichage d'une plantation.",
            [
                req("entity", "integer", "ID de la plantation"),
                opt("irrigation", "number", "arrosage par jour (mm)"),
                opt("soil", "string", "sand, loam, clay ou rocky"),
                opt("regrows", "boolean", "repousse seule"),
                opt("draw_distance", "number", "distance d'affichage (m)")
            ],
            s_set
        ),
        service!(
            "plants",
            "state",
            Read,
            "Santé d'une plantation, à jour : par espèce, nombre, taille, étape (seed, growing, flowering, ripe, leafy, autumn, bare, dry), récolte possible ; eau du sol, neige, feuilles mortes.",
            [
                req("entity", "integer", "ID de la plantation"),
                opt("x", "number", "limiter autour de ce point (X)"),
                opt("z", "number", "limiter autour de ce point (Z)"),
                opt("radius", "number", "rayon (m)")
            ],
            s_state
        ),
        service!(
            "plants",
            "water",
            Write,
            "Arrose une plantation, en entier ou autour d'un point.",
            [
                req("entity", "integer", "ID de la plantation"),
                opt(
                    "mm",
                    "number",
                    "eau versée (1 mm = 1 litre par m² ; défaut 20)"
                ),
                opt("x", "number", "centre X"),
                opt("z", "number", "centre Z"),
                opt("radius", "number", "rayon (m)")
            ],
            s_water
        ),
        service!(
            "plants",
            "harvest",
            Write,
            "Récolte ce qui est mûr, en entier ou autour d'un point, et rend les kilos par produit. Les plantes d'un an sont coupées, les arbres restent.",
            [
                req("entity", "integer", "ID de la plantation"),
                opt("x", "number", "centre X"),
                opt("z", "number", "centre Z"),
                opt("radius", "number", "rayon (m)")
            ],
            s_harvest
        ),
        service!(
            "plants",
            "cut",
            Write,
            "Coupe des plantes, en entier ou autour d'un point. Une forêt ou une prairie repousse aux printemps suivants. Rend le nombre et le bois (kg).",
            [
                req("entity", "integer", "ID de la plantation"),
                opt("species", "string", "seulement cette espèce"),
                opt("x", "number", "centre X"),
                opt("z", "number", "centre Z"),
                opt("radius", "number", "rayon (m)")
            ],
            s_cut
        ),
        service!(
            "plants",
            "burn",
            Write,
            "Brûle une plantation, en entier ou autour d'un point : certaines espèces résistent, le reste repousse aux printemps suivants.",
            [
                req("entity", "integer", "ID de la plantation"),
                opt("x", "number", "centre X"),
                opt("z", "number", "centre Z"),
                opt("radius", "number", "rayon (m)")
            ],
            s_burn
        ),
        service!(
            "plants",
            "ignite",
            Write,
            "Met vraiment le feu : l'incendie avance seul selon l'herbe, les feuilles mortes, l'humidité, le vent et la pente, gagne les cimes des conifères, et s'arrête devant un terrain sans plantes, l'eau, la neige ou la pluie. plants.state donne fire et fire_risk. Le jeu doit tourner.",
            [
                req("entity", "integer", "ID de la plantation"),
                opt("x", "number", "départ X (défaut : le centre)"),
                opt("z", "number", "départ Z"),
                opt("radius", "number", "rayon du départ (m, défaut 3)")
            ],
            s_ignite
        ),
        service!(
            "plants",
            "extinguish",
            Write,
            "Éteint l'incendie d'une plantation, en entier ou autour d'un point. Un jet d'eau (spray.create) l'éteint aussi, comme en vrai.",
            [
                req("entity", "integer", "ID de la plantation"),
                opt("x", "number", "centre X"),
                opt("z", "number", "centre Z"),
                opt("radius", "number", "rayon (m)")
            ],
            s_extinguish
        ),
        service!(
            "plants",
            "sow",
            Write,
            "Ressème une plantation à la date du jour : mêmes espèces, ou d'autres. Ce qui poussait est retourné.",
            [
                req("entity", "integer", "ID de la plantation"),
                opt("species", "array", "espèces, ex. [\"corn\"]"),
                opt(
                    "density",
                    "number",
                    "multiplie la densité habituelle (défaut 1)"
                )
            ],
            s_sow
        ),
        service!(
            "plants",
            "species",
            Read,
            "Liste des espèces : nom, taille, densité, besoins en eau, gel supporté, produit.",
            [],
            s_species
        ),
    ]
}

/// Où agir dans une plantation.
struct Spot {
    id: EntityId,
    planting: Planting,
    life: PlantLife,
    zones: Vec<usize>,
    /// Centre relatif et rayon ; absent : partout.
    disc: Option<(Vec2, f32)>,
    altitude: f32,
}

impl Spot {
    /// Plantation de l'argument `entity`, rattrapée jusqu'à aujourd'hui.
    fn read(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Self> {
        let id = a.id("entity")?;
        let planting: Planting = tx.require(id, "plants.create en crée une")?;
        let at = tx
            .get::<Transform3d>(id)?
            .map_or(glam::Vec3::ZERO, |t| t.translation);
        let grid = planting.grid();
        let all = grid[0] * grid[1];
        let given = |n: &str| a.value(n).is_some_and(|v| !v.is_null());
        let disc = if ["x", "z", "radius"].iter().any(|n| given(n)) {
            if !(given("x") && given("z")) {
                return Err(GameplayError::arg("x", "x et z ensemble, avec radius"));
            }
            let center = Vec2::new(
                a.f64_or("x", 0.0)? as f32 - at.x,
                a.f64_or("z", 0.0)? as f32 - at.z,
            );
            Some((center, between(a, "radius", 5.0, 0.1, 100_000.0)?))
        } else {
            None
        };
        let zones = match disc {
            Some((c, r)) => zones_near(&planting, c.x, c.y, r),
            None => (0..all).collect(),
        };
        if zones.is_empty() {
            return Err(GameplayError::refused(format!(
                "aucune plante ici : la plantation {id} couvre {} × {} m autour de ({:.1}, {:.1})",
                planting.area[0], planting.area[1], at.x, at.z
            )));
        }
        let entity = crate::tx::find_entity(tx.world_mut(), id);
        let life = match entity {
            Some(e) => catch_up(tx.world_mut(), e, &zones).map_err(GameplayError::Refused)?,
            None => PlantLife::default(),
        };
        Ok(Self {
            id,
            planting,
            life,
            zones,
            disc,
            altitude: at.y,
        })
    }

    /// Enregistre l'état, et ce que les joueurs en voient.
    fn write(self, tx: &mut Tx<'_>) -> GameResult<()> {
        let mut view = tx.get::<PlantView>(self.id)?.unwrap_or_default();
        for &zone in &self.zones {
            view.zones
                .insert(zone as u32, encode(&self.life.zones[zone]));
        }
        tx.set(self.id, view)?;
        tx.set(self.id, self.life)
    }

    /// La zone est-elle entièrement concernée ?
    fn whole(&self, zone: usize) -> bool {
        let Some((c, r)) = self.disc else {
            return true;
        };
        let (grid, size) = (self.planting.grid(), self.planting.zone_size());
        let low = Vec2::new(
            (zone % grid[0]) as f32 * size[0] - self.planting.area[0] / 2.0,
            (zone / grid[0]) as f32 * size[1] - self.planting.area[1] / 2.0,
        );
        let far = (low - c).abs().max((low + Vec2::from(size) - c).abs());
        far.length() <= r
    }

    /// Part de la zone concernée.
    fn share(&self, zone: usize) -> f32 {
        let size = self.planting.zone_size();
        match self.disc {
            Some((_, r)) if !self.whole(zone) => {
                (std::f32::consts::PI * r * r / (size[0] * size[1])).min(1.0)
            }
            _ => 1.0,
        }
    }

    /// Enlève les plantes concernées pour lesquelles `gone` dit oui (espèce, fragilité) ;
    /// `keep` : part gardée quand toute la zone est concernée. Appelle `count` avec l'espèce,
    /// la hauteur (m) et le nombre.
    fn fell(
        &mut self,
        only: Option<usize>,
        keep: impl Fn(&Species) -> f32,
        mut count: impl FnMut(&'static Species, f32, f32),
    ) -> GameResult<()> {
        let kinds = kinds(&self.planting)?;
        for &z in &self.zones {
            let whole = self.whole(z);
            let zone = &mut self.life.zones[z];
            let removed = std::mem::take(&mut zone.removed);
            let mut now_removed = removed.clone();
            for c in &mut zone.cohorts {
                let rank = usize::from(c.plant);
                if only.is_some_and(|o| o != rank) {
                    continue;
                }
                let kind = kinds[rank];
                let height = c.height * kind.height;
                let already: std::collections::BTreeSet<u32> = removed
                    .iter()
                    .filter(|r| r.0 == c.id)
                    .map(|r| r.1)
                    .collect();
                let kept = keep(kind);
                let mut all = whole;
                if let (false, Some((center, r))) = (whole, self.disc) {
                    let places = Places::of(&self.planting, z, c);
                    let hit: Vec<u32> = places
                        .iter()
                        .filter(|p| p.rank < c.alive && !already.contains(&p.index))
                        .filter(|p| Vec2::from(p.at).distance(center) <= r)
                        // Second tirage, indépendant de la fragilité : qui résiste.
                        .filter(|p| (p.rank * 1021.0).fract() >= kept)
                        .map(|p| p.index)
                        .collect();
                    if hit.len() > MAX_REMOVED {
                        all = true;
                    } else {
                        count(kind, height, hit.len() as f32);
                        now_removed.extend(hit.into_iter().map(|i| (c.id, i)));
                    }
                }
                if all {
                    let living = (c.count as f32 * c.alive - already.len() as f32).max(0.0);
                    count(kind, height, living * (1.0 - kept));
                    c.alive *= kept;
                }
            }
            zone.cohorts.retain(|c| c.alive * c.count as f32 >= 0.5);
            now_removed.retain(|(id, _)| zone.cohorts.iter().any(|c| c.id == *id));
            zone.removed = now_removed;
            zone.charred
                .retain(|(id, _)| zone.cohorts.iter().any(|c| c.id == *id));
        }
        Ok(())
    }
}

fn kinds(planting: &Planting) -> GameResult<Vec<&'static Species>> {
    planting
        .plants
        .iter()
        .map(|p| species(&p.species).map_err(GameplayError::Refused))
        .collect()
}

/// Espèces demandées, ou celles du genre de plantation et du climat.
fn chosen(a: &Args<'_>, kind: &str, climate: &Climate) -> GameResult<Vec<Sown>> {
    let boost = between(a, "density", 1.0, 0.001, 100.0)?;
    let named: Option<Vec<String>> = match a.value("species") {
        Some(Value::String(one)) => Some(vec![one.clone()]),
        Some(v) if !v.is_null() => Some(a.parse("species", "une liste, ex. [\"oak\"]")?),
        _ => None,
    };
    let list: Vec<(String, f32)> = if let Some(names) = named {
        if names.is_empty() || names.len() > 8 {
            return Err(GameplayError::arg("species", "de 1 à 8 espèces"));
        }
        let part = 1.0 / names.len() as f32;
        names.into_iter().map(|n| (n, part)).collect()
    } else {
        let mix: &[(&str, f32)] = match kind {
            "forest" if climate.temperature < 6.0 => &[
                ("spruce", 0.55),
                ("pine", 0.25),
                ("birch", 0.2),
                ("bush", 0.2),
            ],
            "forest" if climate.temperature > 20.0 => &[("palm", 1.0), ("bush", 0.6)],
            "forest" if climate.summer_rain < -0.4 => &[("pine", 0.6), ("oak", 0.3), ("bush", 0.8)],
            "forest" => &[
                ("oak", 0.35),
                ("beech", 0.25),
                ("birch", 0.2),
                ("maple", 0.2),
                ("bush", 0.25),
            ],
            "field" => &[("wheat", 1.0)],
            "orchard" => &[("apple", 1.0)],
            "meadow" => &[("grass", 0.8), ("poppy", 0.4)],
            _ => &[("tomato", 0.5), ("potato", 0.5)],
        };
        mix.iter().map(|(n, d)| ((*n).to_owned(), *d)).collect()
    };
    list.into_iter()
        .map(|(name, part)| {
            let kind = species(&name).map_err(GameplayError::Refused)?;
            Ok(Sown {
                species: name,
                density: kind.density * part * boost,
            })
        })
        .collect()
}

pub(super) fn s_create(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let kind = a.opt_str("kind")?.unwrap_or("forest");
    // Côtés, maturité, écart entre les rangs, repousse.
    let (side, maturity, rows, regrows) = match kind {
        "forest" => (200.0, 0.7, 0.0, true),
        "field" => (80.0, 0.0, 0.5, false),
        "orchard" => (60.0, 0.9, 6.0, true),
        "meadow" => (80.0, 1.0, 0.0, true),
        "garden" => (12.0, 0.0, 0.7, false),
        _ => {
            return Err(GameplayError::arg(
                "kind",
                "forest, field, orchard, meadow ou garden",
            ));
        }
    };
    let (clock, climate) = scene_climate(tx.world_mut());
    let width = between(a, "width", side, 1.0, 100_000.0)?;
    let planting = Planting {
        rows: between(a, "rows", rows, 0.0, 100.0)?,
        soil: Soil::parse(a.opt_str("soil")?.unwrap_or("loam")).map_err(GameplayError::Refused)?,
        irrigation: between(a, "irrigation", 0.0, 0.0, 200.0)?,
        regrows: a.bool_or("regrows", regrows)?,
        maturity: between(a, "maturity", maturity, 0.0, 1.0)?,
        seed: a.u64_or("seed", 1)?,
        ..Planting::new(
            [width, between(a, "length", width, 1.0, 100_000.0)?],
            chosen(a, kind, &climate)?,
        )
    };
    let at = place(tx, a)?;
    let ground = Ground::new(&planting, at.y).map_err(GameplayError::Refused)?;
    let life = new_life(
        &planting,
        &ground,
        &climate,
        clock.latitude,
        clock.day.floor() as i64,
    );
    let count: u64 = life
        .zones
        .iter()
        .flat_map(|z| &z.cohorts)
        .map(|c| u64::from(c.count))
        .sum();
    let label = match kind {
        "forest" => "forêt",
        "field" => "champ",
        "orchard" => "verger",
        "meadow" => "prairie",
        _ => "potager",
    };
    let name = a.opt_str("name")?.unwrap_or(label).to_owned();
    let sown: Vec<String> = planting.plants.iter().map(|p| p.species.clone()).collect();
    let zones = life.zones.len();
    let id = tx.create(vec![
        staged(Name(name)),
        staged(Transform3d {
            translation: at,
            ..Transform3d::default()
        }),
        staged(view_of(&life)),
        staged(planting),
        staged(life),
    ]);
    Ok(json!({ "entity": id, "plants": count, "species": sown, "zones": zones }))
}

fn view_of(life: &PlantLife) -> PlantView {
    PlantView {
        zones: life
            .zones
            .iter()
            .enumerate()
            .map(|(i, z)| (i as u32, encode(z)))
            .collect(),
    }
}

fn s_set(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    // Rattrapée avec les anciens réglages avant d'en changer.
    let mut spot = Spot::read(tx, a)?;
    let p = &mut spot.planting;
    p.irrigation = between(a, "irrigation", p.irrigation, 0.0, 200.0)?;
    p.draw_distance = between(a, "draw_distance", p.draw_distance, 1.0, 20_000.0)?;
    p.regrows = a.bool_or("regrows", p.regrows)?;
    if let Some(soil) = a.opt_str("soil")? {
        p.soil = Soil::parse(soil).map_err(GameplayError::Refused)?;
    }
    let out = json!({
        "irrigation": p.irrigation,
        "soil": p.soil,
        "regrows": p.regrows,
        "draw_distance": p.draw_distance,
    });
    tx.set(spot.id, spot.planting.clone())?;
    spot.write(tx)?;
    Ok(out)
}

/// Étape de la vie d'une génération.
fn stage(kind: &Species, c: &Cohort) -> &'static str {
    let annual = kind.growth == Growth::Annual;
    if annual && c.warmth < kind.leaf_at {
        "seed"
    } else if c.thirst > kind.drought_days * 0.5 {
        "dry"
    } else if kind.harvest > 0.0 && (c.fruit > 0.95 || c.fruit > 0.3 && c.warmth >= kind.ripe_at) {
        "ripe"
    } else if c.bloom > 0.15 {
        "flowering"
    } else if annual || c.age < 0.3 {
        "growing"
    } else if c.leaves < 0.05 {
        "bare"
    } else if c.turn > 0.3 && kind.growth == Growth::Deciduous {
        "autumn"
    } else {
        "leafy"
    }
}

/// Récolte possible (kg) d'une génération sur `area` m².
fn yield_of(kind: &Species, c: &Cohort, area: f32) -> f32 {
    c.mass * kind.harvest * c.fruit * c.alive * area / 1000.0
}

fn living(zone: &PlantZone, c: &Cohort) -> f32 {
    let gone = zone.removed.iter().filter(|r| r.0 == c.id).count() as f32;
    (c.count as f32 * c.alive - gone).max(0.0)
}

fn s_state(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let spot = Spot::read(tx, a)?;
    let kinds = kinds(&spot.planting)?;
    let ground = Ground::new(&spot.planting, spot.altitude).map_err(GameplayError::Refused)?;
    let mut out = Vec::new();
    for (rank, kind) in kinds.iter().enumerate() {
        let (mut n, mut height, mut leaves, mut kilos) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
        let mut stages: BTreeMap<&str, f32> = BTreeMap::new();
        for &z in &spot.zones {
            let zone = &spot.life.zones[z];
            for c in &zone.cohorts {
                if usize::from(c.plant) != rank {
                    continue;
                }
                let live = living(zone, c);
                n += live;
                height += c.height * kind.height * live;
                leaves += c.leaves * (1.0 - c.turn) * live;
                kilos += yield_of(kind, c, ground.zone_area * spot.share(z));
                *stages.entry(stage(kind, c)).or_default() += live;
            }
        }
        let most = stages
            .iter()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map_or("none", |s| s.0);
        let each = n.max(1.0);
        out.push(json!({
            "species": kind.name,
            "label": kind.label,
            "plants": n.round() as u64,
            "height_m": round(height / each, 2),
            "green": round(leaves / each, 2),
            "stage": most,
            "product": kind.product,
            "harvest_kg": round(kilos, 1),
        }));
    }
    let zones = spot.zones.len() as f32;
    let mean = |f: fn(&PlantZone) -> f32| {
        spot.zones
            .iter()
            .map(|z| f(&spot.life.zones[*z]))
            .sum::<f32>()
            / zones
    };
    let risk = fire_risk(tx, &spot)?;
    let cells = Cells::new(&spot.planting);
    let area = cells.size[0] * cells.size[1];
    let burning = tx.get::<Wildfire>(spot.id)?.map(|fire| {
        let reached: u32 = fire.reached.iter().map(|r| r[1]).sum();
        let all = (cells.count[0] * cells.count[1]) as f32;
        let power: f32 = fire.burning.iter().map(|b| b.power * area).sum();
        json!({
            "burning_m2": round(fire.burning.len() as f32 * area, 0),
            "burnt_percent": round(reached as f32 / all * 100.0, 1),
            "power_mw": round(power / 1000.0, 2),
            "killed": fire.killed,
            "crowns": fire.burning.iter().any(|b| b.crown),
        })
    });
    Ok(json!({
        "entity": spot.id,
        "species": out,
        "soil_water_percent": round(mean(|z| z.water) / ground.capacity.max(1.0) * 100.0, 0),
        "snow_cm": round(mean(|z| z.snow.depth()) * 100.0, 1),
        "dead_leaves_g_m2": round(mean(|z| z.litter), 0),
        "grass_g_m2": round(mean(|z| z.grass), 0),
        "irrigation": spot.planting.irrigation,
        "fire": burning,
        "fire_risk": risk,
        "zones": spot.zones.len(),
    }))
}

fn s_water(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let mut spot = Spot::read(tx, a)?;
    let mm = between(a, "mm", 20.0, 0.1, 1000.0)?;
    let size = spot.planting.zone_size();
    let mut litres = 0.0;
    for z in spot.zones.clone() {
        // L'eau versée sur un coin s'étale dans sa zone.
        let share = mm * spot.share(z);
        litres += share * size[0] * size[1];
        let zone = &mut spot.life.zones[z];
        pour(zone, zone.day, share);
    }
    let zones = spot.zones.len();
    spot.write(tx)?;
    Ok(json!({ "litres": round(litres, 0), "zones": zones }))
}

fn s_harvest(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let mut spot = Spot::read(tx, a)?;
    let kinds = kinds(&spot.planting)?;
    let size = spot.planting.zone_size();
    let mut kilos: BTreeMap<&str, f32> = BTreeMap::new();
    for z in spot.zones.clone() {
        let share = spot.share(z);
        let zone = &mut spot.life.zones[z];
        for c in &mut zone.cohorts {
            let kind = kinds[usize::from(c.plant)];
            if kind.harvest <= 0.0 || c.fruit < 0.6 {
                continue;
            }
            *kilos.entry(kind.product).or_default() += yield_of(kind, c, size[0] * size[1] * share);
            if kind.growth == Growth::Annual {
                c.alive *= 1.0 - share;
            } else {
                c.fruit *= 1.0 - share;
            }
        }
        zone.cohorts.retain(|c| c.alive * c.count as f32 >= 0.5);
    }
    kilos.retain(|_, kg| *kg >= 0.005);
    let products: BTreeMap<&str, f64> = kilos.iter().map(|(k, v)| (*k, round(*v, 2))).collect();
    let total: f32 = kilos.values().sum();
    if total > 0.0 {
        spot.write(tx)?;
    }
    Ok(json!({ "products": products, "total_kg": round(total, 2) }))
}

fn s_cut(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let mut spot = Spot::read(tx, a)?;
    let only = match a.opt_str("species")? {
        Some(name) => Some(
            spot.planting
                .plants
                .iter()
                .position(|p| p.species == name)
                .ok_or_else(|| {
                    let known: Vec<&String> =
                        spot.planting.plants.iter().map(|p| &p.species).collect();
                    GameplayError::unknown("espèce de la plantation", name, known)
                })?,
        ),
        None => None,
    };
    let (mut plants, mut wood) = (0.0, 0.0);
    spot.fell(
        only,
        |_| 0.0,
        |kind, height, n| {
            plants += n;
            if kind.height > 3.0 && height > 1.0 {
                // Masse sèche d'un arbre (Chave et al., 2014) ; tronc de 1,6 cm par mètre de haut.
                let trunk = height * 1.6;
                wood += n * 0.0673 * (0.6 * trunk * trunk * height).powf(0.976);
            }
        },
    )?;
    spot.write(tx)?;
    Ok(json!({ "plants": plants.round() as u64, "wood_kg": round(wood, 0) }))
}

fn s_burn(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let mut spot = Spot::read(tx, a)?;
    let mut plants = 0.0;
    spot.fell(None, |kind| kind.fire, |_, _, n| plants += n)?;
    for z in spot.zones.clone() {
        let left = 1.0 - spot.share(z);
        let zone = &mut spot.life.zones[z];
        zone.litter *= left;
        zone.grass *= left;
        for c in &mut zone.cohorts {
            c.leaves *= left;
            c.fruit *= left;
            c.bloom *= left;
        }
    }
    spot.write(tx)?;
    Ok(json!({ "burnt": plants.round() as u64 }))
}

/// Air de la scène et vent moyen à hauteur de flamme (m/s, X et Z).
fn scene_air(world: &mut World) -> (FireWeather, [f32; 2]) {
    /// Part du vent mesuré à 10 m qui reste à 1 m du sol, dans l'herbe.
    const NEAR_GROUND: f32 = 0.6;
    let mut q = world.query::<(&Environment, Option<&Climate>, Option<&LivingSky>)>();
    q.iter(world).next().map_or_else(
        || (FireWeather::default(), [0.0; 2]),
        |(env, climate, sky)| {
            let weather = FireWeather {
                raining: env.rain_rate() > 0.0,
                ..FireWeather::now(env, climate, sky)
            };
            (weather, env.wind.map(|w| w * NEAR_GROUND))
        },
    )
}

fn s_ignite(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let id = a.id("entity")?;
    let planting: Planting = tx.require(id, "plants.create en crée une")?;
    let at = tx
        .get::<Transform3d>(id)?
        .map_or(glam::Vec3::ZERO, |t| t.translation);
    let x = a.f64_or("x", f64::from(at.x))? as f32 - at.x;
    let z = a.f64_or("z", f64::from(at.z))? as f32 - at.z;
    let radius = between(a, "radius", 3.0, 0.1, 1000.0)?;
    let cells = Cells::new(&planting);
    let near = cells.within(x, z, radius);
    if near.is_empty() {
        return Err(GameplayError::refused(format!(
            "aucune plante ici : la plantation {id} couvre {} × {} m autour de ({:.1}, {:.1})",
            planting.area[0], planting.area[1], at.x, at.z
        )));
    }
    let mut fire = tx.get::<Wildfire>(id)?.unwrap_or_default();
    let mut lit = 0;
    for cell in near {
        lit += u32::from(fire.approach(cell, 1.0));
    }
    tx.set(id, fire)?;
    let spot = Spot::read(tx, a)?;
    let risk = fire_risk(tx, &spot)?;
    Ok(json!({ "cells": lit, "fire_risk": risk }))
}

fn s_extinguish(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let spot = Spot::read(tx, a)?;
    let mut fire = tx.get::<Wildfire>(spot.id)?.unwrap_or_default();
    let before = fire.burning.len();
    if let Some((c, r)) = spot.disc {
        let near = Cells::new(&spot.planting).within(c.x, c.y, r);
        let here = |cell: u32| near.binary_search(&cell).is_ok();
        fire.burning.retain(|b| !here(b.cell));
        fire.warming.retain(|w| !here(w.0));
    } else {
        fire.burning.clear();
        fire.warming.clear();
    }
    let out = before - fire.burning.len();
    if fire.burning.is_empty() && fire.warming.is_empty() {
        tx.remove::<Wildfire>(spot.id)?;
        tx.remove::<WildfireView>(spot.id)?;
    } else {
        tx.set(spot.id, fire)?;
    }
    Ok(json!({ "cells": out }))
}

/// Ce que ferait un feu ici, avec l'air et le vent du moment.
fn fire_risk(tx: &mut Tx<'_>, spot: &Spot) -> GameResult<Value> {
    let ground = Ground::new(&spot.planting, spot.altitude).map_err(GameplayError::Refused)?;
    let (weather, wind) = scene_air(tx.world_mut());
    let cells = Cells::new(&spot.planting);
    let burnt = tx
        .get::<Wildfire>(spot.id)?
        .map(|fire| burnt_cells(&cells, &fire))
        .unwrap_or_default();
    let blazes: Vec<_> = (spot.zones.iter())
        .filter_map(|z| {
            let done = burnt.get(z).map_or(0.0, |n| part(&cells, *n));
            zone_fuel(&ground, &spot.life.zones[*z], done, &weather)
        })
        .filter_map(|f| f.blaze(wind, [0.0; 2]))
        .collect();
    let most = |f: fn(&Blaze) -> f32| blazes.iter().map(f).fold(0.0, f32::max);
    Ok(json!({
        "burns_percent": round(blazes.len() as f32 / spot.zones.len() as f32 * 100.0, 0),
        "speed_m_min": round(most(|b| b.front.speed) * 60.0, 2),
        "flame_m": round(most(|b| flame_length(b.front.intensity(b.front.speed))), 1),
        "crowns": blazes.iter().any(|b| b.crown),
        "air_c": round(weather.air, 1),
        "humidity_percent": round(weather.humidity, 0),
    }))
}

fn s_sow(tx: &mut Tx<'_>, a: &Args<'_>) -> GameResult<Value> {
    let mut spot = Spot::read(tx, a)?;
    let (_, climate) = scene_climate(tx.world_mut());
    if a.value("species").is_some_and(|v| !v.is_null()) {
        spot.planting.plants = chosen(a, "field", &climate)?;
    } else {
        let boost = between(a, "density", 1.0, 0.001, 100.0)?;
        for p in &mut spot.planting.plants {
            p.density *= boost;
        }
    }
    let ground = Ground::new(&spot.planting, spot.altitude).map_err(GameplayError::Refused)?;
    let mut count = 0u64;
    for (z, zone) in spot.life.zones.iter_mut().enumerate() {
        ground.sow(z, zone);
        count += zone.cohorts.iter().map(|c| u64::from(c.count)).sum::<u64>();
    }
    let sown: Vec<String> = spot
        .planting
        .plants
        .iter()
        .map(|p| p.species.clone())
        .collect();
    tx.set(spot.id, spot.planting.clone())?;
    spot.write(tx)?;
    Ok(json!({ "plants": count, "species": sown }))
}

fn s_species(_: &mut Tx<'_>, _: &Args<'_>) -> GameResult<Value> {
    let list: Vec<Value> = SPECIES
        .iter()
        .map(|s| {
            json!({
                "name": s.name,
                "label": s.label,
                "lives": match s.growth {
                    Growth::Annual => "one year",
                    Growth::Deciduous => "years, bare in winter",
                    Growth::Evergreen => "years, evergreen",
                },
                "height_m": s.height,
                "per_m2": s.density,
                "years_to_grow": s.mature_years,
                "frost_c": s.frost,
                "drought_days": s.drought_days,
                "product": s.product,
            })
        })
        .collect();
    Ok(json!({ "species": list }))
}
