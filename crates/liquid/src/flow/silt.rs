//! Érosion et dépôt : ce que le courant arrache au sol, porte et repose.
//!
//! Le débit de matière qu'un courant peut porter suit Engelund et Hansen (1967) pour le sable et
//! Meyer-Peter et Müller (1948) pour le gravier ; rien ne bouge sous le seuil de Shields, mesuré
//! par Soulsby. Une terre qui colle part moins vite (Hanson et Simon, 2001). Les grains
//! retombent à la vitesse de Ferguson et Church (2004). Ce qui quitte le sol est dans l'eau, ce
//! qui quitte l'eau est au sol : rien n'est créé ni perdu.

use std::collections::BTreeSet;

use se_terrain::WearKey;
use se_terrain::exact::exp;

use super::grid::{CELLS, FlowGrid, Flowing, TILE, UNITS};
use super::step::{
    AREA, Block, HALO, INSIDE, Marks, SPAN, cube_root, gather, marked, marks, rows, spots,
};

/// Densité des grains (kg/m³) : quartz.
const GRAIN: f32 = 2650.0;
/// Part de vide dans un sol déposé.
const VOID: f32 = 0.4;
/// Sous cette épaisseur d'eau (m), les grains restent posés.
const THIN: f32 = 1e-3;
/// Part de grains au plus dans l'eau.
const THICKEST: f32 = 0.3;
/// Reste de grains négligé (m), posé d'un coup.
const TRACE: f32 = 1e-7;
/// Changement du sol au plus en un tick (m).
const SPADE: f32 = 0.05;
/// Épaisseur retenue par les racines (m).
const TURF: f32 = 0.1;

/// Ce dont est fait un sol.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Soil {
    /// Nom, comme les couches peintes du terrain.
    pub name: &'static str,
    /// Taille des grains (m).
    pub grain: f32,
    /// Frottement sous lequel une terre qui colle ne part pas (Pa) ; 0 : grains libres.
    pub hold: f32,
    /// Pente (hauteur sur longueur) où il s'éboule.
    pub slope: f32,
}

/// Sols que l'eau peut creuser. Une couche inconnue est de la terre.
pub const SOILS: [Soil; 5] = [
    Soil {
        name: "dirt",
        grain: 1e-4,
        hold: 3.0,
        slope: 1.2,
    },
    Soil {
        name: "sand",
        grain: 3e-4,
        hold: 0.0,
        slope: 0.65,
    },
    Soil {
        name: "gravel",
        grain: 0.02,
        hold: 0.0,
        slope: 0.8,
    },
    Soil {
        name: "clay",
        grain: 2e-5,
        hold: 15.0,
        slope: 1.7,
    },
    // Tenue par ses racines ; dessous, c'est de la terre.
    Soil {
        name: "grass",
        grain: 1e-4,
        hold: 50.0,
        slope: 1.7,
    },
];
const DIRT: u8 = 0;
const SAND: usize = 1;
const GRAVEL: u8 = 2;
const GRASS: u8 = 4;
/// Sol que l'eau ne creuse pas, mais où elle dépose.
pub(super) const ROCK: u8 = 254;
/// Pas du terrain (toit, pont) : rien ne s'y pose.
pub(super) const BUILT: u8 = 255;

/// Nom d'un sol, tel que `LiquidFlow::soil` l'attend.
///
/// # Errors
/// Sol inconnu, avec la liste.
pub fn soil_name(name: &str) -> Result<&'static str, String> {
    let known = match name.trim().to_lowercase().as_str() {
        "terre" | "earth" | "soil" => "dirt",
        "sable" => "sand",
        "gravier" | "galets" | "stones" => "gravel",
        "argile" => "clay",
        "herbe" => "grass",
        "roche" | "pierre" | "stone" | "concrete" | "béton" => "rock",
        other => {
            return (SOILS.iter().map(|s| s.name).chain(["rock"]))
                .find(|s| *s == other)
                .ok_or_else(|| {
                    format!(
                        "sol « {name} » inconnu ; possibles : dirt (terre), sand (sable), gravel (gravier), clay (argile), grass (herbe), rock (roche, jamais creusée)"
                    )
                });
        }
    };
    Ok(known)
}

/// Numéro du sol d'une couche peinte.
pub(super) fn soil_of(layer: &str) -> u8 {
    match layer {
        "rock" | "road" | "snow" | "stone" | "concrete" => ROCK,
        // Un éboulis est fait de cailloux.
        "scree" => GRAVEL,
        _ => (SOILS.iter().position(|s| s.name == layer)).map_or(DIRT, |i| i as u8),
    }
}

/// Pente où un sol s'éboule ; `None` pour la roche.
pub(super) fn talus(soil: u8) -> Option<f32> {
    SOILS.get(soil as usize).map(|s| s.slope)
}

/// Ce qu'un courant fait aux grains d'un sol.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Carrying {
    /// Matière portée à l'équilibre, en part du volume d'eau.
    pub share: f32,
    /// Vitesse de chute des grains (m/s).
    pub fall: f32,
    /// Vitesse à laquelle le sol peut partir (m de grains par seconde), au plus.
    pub pace: f32,
}

/// Ce que porte un courant de vitesse `speed` (m/s) et d'épaisseur `depth` (m) sur `soil`.
#[must_use]
pub fn carrying(flowing: &Flowing, soil: &Soil, depth: f32, speed: f32) -> Carrying {
    Grain::new(flowing, soil).carried(soil.hold, depth, speed)
}

/// Ce qui ne dépend que des grains et du liquide : calculé une fois par tick, pas par case.
#[derive(Clone, Copy, Default)]
struct Grain {
    /// Vitesse de chute (m/s) ; 0 : le liquide est plus lourd que les grains.
    fall: f32,
    /// Seuil de Shields sous lequel rien ne bouge.
    start: f32,
    /// Poids d'un grain dans le liquide, rapporté à sa surface (Pa).
    weight: f32,
    /// Débit de matière qui sert d'unité (m²/s).
    unit: f32,
    /// Densité (kg/m³) et trois fois la viscosité (Pa·s) du liquide.
    density: f32,
    slime: f32,
    /// Pesanteur fois le carré de la rugosité.
    rough: f32,
}

impl Grain {
    fn new(flowing: &Flowing, soil: &Soil) -> Self {
        let Flowing {
            density,
            viscosity,
            roughness,
            gravity,
            ..
        } = *flowing;
        // Un liquide plus lourd que les grains ne les laisse pas retomber : loi hors de propos.
        let heavier = GRAIN / density - 1.0;
        if heavier <= 0.05 {
            return Self::default();
        }
        let d = soil.grain;
        let thickness = viscosity / density;
        let pull = heavier * gravity;
        let size = d * cube_root(pull / (thickness * thickness));
        Self {
            fall: pull * d * d / (18.0 * thickness + (0.75 * pull * d * d * d).sqrt()),
            start: 0.30 / (1.0 + 1.2 * size) + 0.055 * (1.0 - exp(-0.020 * size)),
            weight: density * pull * d,
            unit: (pull * d * d * d).sqrt(),
            density,
            slime: 3.0 * viscosity,
            rough: gravity * roughness * roughness,
        }
    }

    /// Voir [`carrying`]. `hold` : ce qui retient la terre (Pa).
    fn carried(&self, hold: f32, depth: f32, speed: f32) -> Carrying {
        if self.fall <= 0.0 || depth <= 0.0 {
            return Carrying::default();
        }
        // Frottement sur le fond : Manning, plus la part visqueuse.
        let rub = self.rough / cube_root(depth);
        let shear = self.density * rub * speed * speed + self.slime * speed / depth;
        let shields = shear / self.weight;
        if shields <= self.start || shear <= hold || speed <= 0.0 {
            return Carrying {
                share: 0.0,
                fall: self.fall,
                pace: 0.0,
            };
        }
        let above = shields - self.start;
        let rolling = 8.0 * above * above.sqrt();
        let total = 0.05 * shields * shields * shields.sqrt() / rub.max(1e-6);
        let load = rolling.max(total) * self.unit;
        let pace = if hold > 0.0 {
            2e-7 / hold.sqrt() * (shear - hold) * (1.0 - VOID)
        } else {
            f32::MAX
        };
        Carrying {
            share: (load / (speed * depth)).min(THICKEST),
            fall: self.fall,
            pace,
        }
    }
}

/// Blocs de trouble par côté de carreau.
pub(super) const MURK_SIDE: usize = 4;
pub(super) const MURK: usize = MURK_SIDE * MURK_SIDE;
const MURK_SPAN: usize = TILE / MURK_SIDE;
/// Part de grains à peine visible.
const CLEAREST: f32 = 2e-6;

/// Vase fine d'une rivière à son débit ordinaire, en part du volume d'eau (environ 13 mg/L).
const HAZE: f32 = 5e-6;
/// Au plus : 2,6 g/L, un torrent de montagne en grande crue.
const MUDDY: f32 = 1e-3;

/// Vase fine que la pluie arrache aux versants et que la rivière porte sans la déposer, en part
/// du volume d'eau : elle croît comme le carré du débit (`rate`, en nombre de fois l'ordinaire),
/// au milieu des courbes relevées sur de vraies rivières (exposants de 1,5 à 2,5).
#[must_use]
pub(super) fn wash_load(rate: f32) -> f32 {
    if rate <= 1.0 {
        return 0.0;
    }
    (HAZE * rate * rate).min(MUDDY)
}

/// Part de grains → 1 (claire) à 255 : échelle logarithmique, seize pas par doublement.
fn murk_code(share: f32) -> u8 {
    if share <= CLEAREST {
        return 1;
    }
    ((share / CLEAREST).log2() * 16.0).clamp(1.0, 255.0) as u8
}

/// Part de grains dans le volume d'eau d'un code de trouble.
#[must_use]
pub fn murk_share(code: u8) -> f32 {
    if code <= 1 {
        0.0
    } else {
        CLEAREST * (f32::from(code) / 16.0).exp2()
    }
}

/// Matière partie du terrain, en m³ de sol.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SiltVolumes {
    /// Portée par l'eau.
    pub afloat: f64,
    /// Déposée (ou creusée, si négatif) mais pas encore reportée sur le terrain.
    pub settling: f64,
    /// Sortie par les bords.
    pub gone: f64,
}

/// Grains d'un carreau.
#[derive(Debug, Clone)]
pub(super) struct SiltTile {
    /// Sol de chaque case, une fois lu.
    pub soil: Option<Box<[u8; CELLS]>>,
    /// Altitude du sol d'origine, par rapport à la grille (m).
    pub first: [f32; CELLS],
    /// Grains portés par l'eau : épaisseur qu'ils feraient, sans vide (m).
    pub load: [f32; CELLS],
    /// Changement du sol qui attend d'être reporté sur le terrain (m).
    pub owed: [f32; CELLS],
}

impl SiltTile {
    pub fn clean() -> Self {
        Self {
            soil: None,
            first: [0.0; CELLS],
            load: [0.0; CELLS],
            owed: [0.0; CELLS],
        }
    }

    /// `true` s'il reste de la matière qui n'est ni au sol, ni sortie.
    pub fn holds(&self) -> bool {
        self.is_busy() || self.owed.iter().any(|o| *o != 0.0)
    }

    pub fn is_busy(&self) -> bool {
        self.load.iter().any(|l| *l > 0.0)
    }
}

/// Grains portés par toute une étendue.
#[derive(Debug, Clone, Default)]
pub(super) struct Silt {
    pub tiles: Vec<Option<Box<SiltTile>>>,
    /// Grains sortis par les bords (m³, sans vide).
    pub gone: f64,
    /// Carreaux du terrain qui peuvent encore s'ébouler.
    pub loose: BTreeSet<WearKey>,
    /// Révision de l'usure laissée au dernier tick.
    pub left_at: u64,
    pub clock: u32,
    /// Vase fine venue des versants (voir [`wash_load`]). Elle ne se dépose pas : elle n'entre pas
    /// dans le compte de ce que le lit perd et gagne.
    pub wash: f32,
    /// Accélération du sol au dernier tick : un grain dans l'eau en vaut autant au sol.
    pub(super) hurry: f32,
}

/// Ce qu'un tick change à un carreau. Dans une boîte : la mémoire resservira au tick suivant.
struct Worked {
    load: [f32; CELLS],
    /// Changement du sol (m).
    rise: [f32; CELLS],
}

struct Flood {
    load: Block<f32>,
    before: Block<i32>,
    depth: Block<i32>,
    moved: [Block<i32>; 2],
    speed: [Block<f32>; 2],
    /// Chute des grains du lit (m/s).
    fall: f32,
    /// Part des grains d'une case que l'eau n'emmène pas pendant le tick.
    stays: Block<f32>,
    /// Cases par mètre.
    per_cell: f32,
}

impl Silt {
    /// Trouble de l'eau vu de loin : la part de grains de chaque quart de quart de carreau, de 1
    /// (claire) à 255 ; 0 au sec. Un pas double tous les seize : un voile se voit, une boue aussi.
    pub fn murk(&self, grid: &FlowGrid, tile: usize) -> [u8; MURK] {
        let mut out = [0; MURK];
        let Some(known) = self.tiles.get(tile).and_then(|t| t.as_deref()) else {
            return out;
        };
        let (mut held, mut water) = ([0.0f32; MURK], [0.0f32; MURK]);
        for c in 0..CELLS {
            let block = (c / TILE / MURK_SPAN) * MURK_SIDE + c % TILE / MURK_SPAN;
            held[block] += known.load[c];
            water[block] += grid.depth[tile][c] as f32 / UNITS;
        }
        let corner = [tile % grid.tiles[0], tile / grid.tiles[0]].map(|t| (t * TILE) as u32);
        for (block, out) in out.iter_mut().enumerate() {
            if water[block] <= 0.0 {
                continue;
            }
            let mut share = held[block] / water[block];
            if self.wash > 0.0 {
                // La vase suit le courant ; la mer et les trous d'eau restent clairs.
                let half = MURK_SPAN / 2;
                let at = |b: usize| (b * MURK_SPAN + half) as u32;
                let [vx, vz] = grid.velocity(
                    corner[0] + at(block % MURK_SIDE),
                    corner[1] + at(block / MURK_SIDE),
                );
                share += self.wash * (vx.hypot(vz) / 0.3).min(1.0);
            }
            *out = murk_code(share);
        }
        out
    }

    /// Carreaux à calculer : l'eau y bouge, ou des grains y retombent.
    pub fn busy(&mut self, grid: &FlowGrid) -> Vec<usize> {
        self.tiles.resize(grid.depth.len(), None);
        (0..self.tiles.len())
            .filter(|t| grid.awake[*t] || self.tiles[*t].as_ref().is_some_and(|t| t.is_busy()))
            .collect()
    }

    /// Un tick : les grains suivent l'eau, puis le sol et l'eau échangent. `hurry` accélère le
    /// changement du sol.
    pub fn step(
        &mut self,
        grid: &FlowGrid,
        flowing: &Flowing,
        (dt, hurry): (f32, f32),
        busy: &[usize],
    ) {
        // Un carreau sec à côté de l'eau peut recevoir des grains.
        for tile in busy {
            self.tiles[*tile].get_or_insert_with(|| Box::new(SiltTile::clean()));
        }
        // L'accélération change : les mêmes grains au sol, portés par une autre quantité dans l'eau.
        if self.hurry > 0.0 && hurry > 0.0 && self.hurry != hurry {
            let part = self.hurry / hurry;
            for tile in self.tiles.iter_mut().flatten() {
                tile.load.iter_mut().for_each(|l| *l *= part);
            }
        }
        self.hurry = hurry;
        let grains = SOILS.each_ref().map(|soil| Grain::new(flowing, soil));
        // Passages du dernier pas de l'eau, ramenés à tout le tick.
        let ticks = dt / grid.last_dt.max(1e-6);
        let done = se_core::par_map(busy, 1, |_, tile| {
            let known = self.tiles[*tile].as_deref()?;
            work(
                grid,
                known,
                &self.tiles,
                (flowing, &grains),
                (dt, ticks, hurry),
                *tile,
            )
        });
        // `busy` est trié : on y avance avec les carreaux.
        let mut left = busy.iter().zip(done).peekable();
        for (tile, known) in self.tiles.iter_mut().enumerate() {
            let Some((_, done)) = left.next_if(|(t, _)| **t == tile) else {
                continue;
            };
            if let (Some(known), Some(done)) = (known, done) {
                known.load = done.load;
                for (owed, rise) in known.owed.iter_mut().zip(done.rise) {
                    *owed += rise;
                }
            }
        }
        let area = f64::from(grid.cell()) * f64::from(grid.cell()) * f64::from(hurry);
        for side in 0..4 {
            for ((t, c), _) in grid.border(side) {
                if let Some(tile) = &mut self.tiles[t] {
                    self.gone += f64::from(std::mem::take(&mut tile.load[c])) * area;
                }
            }
        }
    }

    /// Où sont les grains.
    pub fn volumes(&self, cell: f32) -> SiltVolumes {
        let area = f64::from(cell) * f64::from(cell);
        let sum = |of: fn(&SiltTile) -> &[f32; CELLS]| -> f64 {
            (self.tiles.iter().flatten())
                .flat_map(|t| of(t).iter())
                .map(|l| f64::from(*l))
                .sum()
        };
        let solid = 1.0 - f64::from(VOID);
        SiltVolumes {
            afloat: sum(|t| &t.load) * area / solid * f64::from(self.hurry),
            settling: sum(|t| &t.owed) * area,
            gone: self.gone / solid,
        }
    }

    /// Oublie de quoi est fait le sol : le décor a changé.
    pub fn forget_soil(&mut self) {
        for tile in self.tiles.iter_mut().flatten() {
            tile.soil = None;
        }
    }
}

/// Grains portés et changement du sol d'un carreau ; `None` : ni eau ni grains.
fn work(
    grid: &FlowGrid,
    known: &SiltTile,
    loads: &[Option<Box<SiltTile>>],
    (flowing, grains): (&Flowing, &[Grain; SOILS.len()]),
    (dt, ticks, hurry): (f32, f32, f32),
    tile: usize,
) -> Option<Box<Worked>> {
    let tiles = grid.tiles;
    let mut a = Flood {
        load: [0.0; AREA],
        before: [0; AREA],
        depth: [0; AREA],
        moved: [[0; AREA]; 2],
        speed: [[0.0; AREA]; 2],
        // Le même pour toute l'étendue : deux carreaux voisins échangent alors le même compte.
        fall: grains[SAND].fall,
        stays: [1.0; AREA],
        per_cell: 1.0 / grid.cell(),
    };
    gather(&mut a.depth, 0..SPAN, 0, tiles, tile, &grid.depth, |d| d);
    gather(&mut a.load, 0..SPAN, 0.0, tiles, tile, loads, |t| {
        t.as_ref().map_or(&[0.0; CELLS], |t| &t.load)
    });
    let (wet, laden) = (marks(&a.depth, |d| d != 0), marks(&a.load, |l| l > 0.0));
    // Il se passe quelque chose dans l'eau, et à côté d'une case qui porte des grains.
    let cells = |row: usize| {
        wet[row] | laden[row] | laden[row] << 1 | laden[row] >> 1 | laden[row - 1] | laden[row + 1]
    };
    let near = rows(cells);
    if near.is_empty() {
        return None;
    }
    let old = &grid.next_depth;
    gather(&mut a.before, near.clone(), 0, tiles, tile, old, |d| d);
    let faces = &grid.faces;
    let [fx, fz] = &mut a.moved;
    gather(fx, near.clone(), 0, tiles, tile, faces, |f| &f.fx);
    gather(fz, near.clone(), 0, tiles, tile, faces, |f| &f.fz);
    let [u, v] = &mut a.speed;
    gather(u, near.clone(), 0.0, tiles, tile, faces, |f| &f.u);
    gather(v, near.clone(), 0.0, tiles, tile, faces, |f| &f.v);
    let [fx, fz] = &a.moved;
    // Part des grains d'une case par unité d'eau qui en sort.
    let mut part: Block<f32> = [0.0; AREA];
    for i in spots(near.start + 1..near.end, |row| laden[row]) {
        let out = |f: i32| i64::from(f.max(0));
        let leaving = out(fx[i]) + out(fz[i]) + out(-fx[i - 1]) + out(-fz[i - SPAN]);
        // Une case ne donne pas plus que ce qu'elle a.
        let has = (a.before[i] as f32 / ticks).max(leaving as f32).max(1.0);
        part[i] = a.load[i] / has;
        a.stays[i] = (1.0 - leaving as f32 / has).max(0.0);
    }
    let through = |flow: i32, from: usize, to: usize| {
        flow as f32 * if flow > 0 { part[from] } else { part[to] }
    };
    let drift = inward(&a, (&wet, &laden), flowing, dt / grid.cell());
    // Ce qui glisse d'une case à la suivante : ce que la première donne vers l'avant, moins ce
    // que l'autre donne vers l'arrière.
    let slide = |axis: usize, from: usize, to: usize| {
        if a.depth[from] == 0 || a.depth[to] == 0 {
            return 0.0;
        }
        drift[axis][from].max(0.0) + drift[axis][to].min(0.0)
    };
    let mut done = Box::new(Worked {
        load: [0.0; CELLS],
        rise: [0.0; CELLS],
    });
    for (c, i) in marked(cells) {
        let mut held = a.load[i] - through(fx[i], i, i + 1) - through(fz[i], i, i + SPAN)
            + through(fx[i - 1], i - 1, i)
            + through(fz[i - SPAN], i - SPAN, i)
            - slide(0, i, i + 1)
            - slide(1, i, i + SPAN)
            + slide(0, i - 1, i)
            + slide(1, i - SPAN, i);
        held = held.max(0.0);
        let soil = known.soil.as_ref().map_or(BUILT, |s| s[c]);
        if soil == BUILT || (held == 0.0 && a.depth[i] == 0) {
            done.load[c] = held;
            continue;
        }
        let depth = a.depth[i] as f32 / UNITS;
        let u = 0.5 * (a.speed[0][i] + a.speed[0][i - 1]);
        let v = 0.5 * (a.speed[1][i] + a.speed[1][i - SPAN]);
        let worn = grid.bed[tile][c] as f32 / UNITS - known.first[c] + known.owed[c];
        let new = settle(
            grains,
            soil,
            worn,
            (held, depth, (u * u + v * v).sqrt()),
            dt,
        );
        let most = SPADE * (1.0 - VOID) / hurry.max(1.0);
        let taken = (new - held).clamp(-most, most);
        done.load[c] = held + taken;
        done.rise[c] = -taken / (1.0 - VOID) * hurry;
    }
    Some(done)
}

/// Dans un virage, l'eau du fond, plus lente, file vers l'intérieur : elle y pousse les grains, et
/// c'est ainsi que les bancs se bâtissent. Le courant de fond s'écarte de l'axe de `11 h / r`
/// (Rozovskii, 1957) ; seuls les grains assez lourds pour rester au fond le suivent (nombre de
/// Rouse). Renvoie la charge qui quitte chaque case vers +X et +Z ; nulle hors du voisinage.
fn inward(
    a: &Flood,
    (wet, laden): (&Marks, &Marks),
    flowing: &Flowing,
    pace: f32,
) -> [Block<f32>; 2] {
    const TURN: f32 = 11.0;
    let mut out = [[0.0; AREA]; 2];
    let [u, v] = &a.speed;
    let along = |i: usize| 0.5 * (u[i] + u[i - 1]);
    let across = |i: usize| 0.5 * (v[i] + v[i - SPAN]);
    // Contre une rive, la vitesse tombe d'un coup : ce n'est pas un virage.
    let open = |row: usize| {
        let all =
            laden[row] & wet[row] & wet[row] << 1 & wet[row] >> 1 & wet[row - 1] & wet[row + 1];
        all & (INSIDE | INSIDE << 1 | INSIDE >> 1)
    };
    for i in spots(HALO - 1..HALO + TILE + 1, open) {
        let (cu, cv) = (along(i), across(i));
        let speed = (cu * cu + cv * cv).sqrt();
        if speed < 0.05 {
            continue;
        }
        let (ux, vz) = (u[i] - u[i - 1], v[i] - v[i - SPAN]);
        let uz = 0.5 * (along(i + SPAN) - along(i - SPAN));
        let vx = 0.5 * (across(i + 1) - across(i - 1));
        // Accélération en travers du courant, fois le côté d'une case.
        let pull = cu * (cu * vx + cv * vz) - cv * (cu * ux + cv * uz);
        let depth = a.depth[i] as f32 / UNITS;
        let bend = pull / (speed * speed * speed);
        let rub = flowing.gravity * flowing.roughness * flowing.roughness / cube_root(depth);
        let sinking = (a.fall / (0.4 * speed * rub.sqrt()).max(1e-4)).min(1.0);
        let lean = (TURN * depth * a.per_cell * bend).clamp(-0.5, 0.5) * sinking;
        // Vers la gauche du courant quand il tourne à gauche ; jamais plus d'un quart à la fois.
        let part = (lean * pace).clamp(-0.125 / speed, 0.125 / speed) * a.load[i] * a.stays[i];
        out[0][i] = -cv * part;
        out[1][i] = cu * part;
    }
    out
}

/// Grains portés par une case après `dt` secondes. `worn` : sol déposé (positif) ou creusé.
fn settle(
    grains: &[Grain; SOILS.len()],
    soil: u8,
    worn: f32,
    (held, depth, speed): (f32, f32, f32),
    dt: f32,
) -> f32 {
    if depth < THIN {
        return 0.0;
    }
    let bare = match soil {
        GRASS if worn < -TURF => DIRT,
        soil => soil,
    };
    let made = SOILS.get(bare as usize);
    let ground = if made.is_some() { bare } else { DIRT } as usize;
    let mut hold = SOILS[ground].hold;
    // Un dépôt frais n'a plus de racines ni de colle ; la roche dessous arrête l'eau.
    let mut stock = f32::MAX;
    if worn > 1e-4 {
        hold = 0.0;
        stock = worn * (1.0 - VOID);
    } else if made.is_none() {
        stock = 0.0;
    }
    let force = grains[ground].carried(hold, depth, speed);
    let goal = force.share * depth;
    let rate = dt * force.fall / depth;
    let new = (held + rate * goal) / (1.0 + rate);
    let new = if new > held {
        held + (new - held).min(force.pace * dt).min(stock)
    } else {
        new
    };
    if new < TRACE { 0.0 } else { new }
}
