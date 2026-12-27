//! Blocs moteur complets : une phrase, « un V8 6,2 L avec double sortie sport », donne d'un coup
//! la pièce 3D, la puissance et le son.
//!
//! Tout part des mêmes réglages ([`EngineSound`]) : le son en est calculé, la mécanique visible en
//! est dessinée ([`crate::mechanism::works`]), et [`Figures`] en tire le couple, la puissance et le
//! poids. Changer une pièce change donc les trois.

mod describe;
mod heat;
mod install;
mod stand;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use se_audio::motor::{EngineLayout, EngineSound, Exhaust};

pub use describe::{BLOCKS, Block, Family, block, describe_engine};
pub use heat::{EngineHeat, warm_engines};
pub use install::{FIELDS, engine_command, engine_report, stand_command};
pub use stand::{STAND_PREFIX, stand_glb, stand_path};

/// Tours par minute pour un radian par seconde.
const RPM: f32 = 30.0 / std::f32::consts::PI;

/// Ce que donne un moteur sur le banc.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Figures {
    /// Puissance maximale (kW).
    pub power_kw: f32,
    /// Régime de puissance maximale (tr/min).
    pub power_rpm: f32,
    /// Couple maximal (N·m).
    pub torque_nm: f32,
    /// Régime de couple maximal (tr/min).
    pub torque_rpm: f32,
    /// Moteur nu, sans la ligne d'échappement (kg).
    pub mass: f32,
}

impl Figures {
    /// Ce que donne le moteur `e`. Le couple suit la cylindrée : une centaine de newtons-mètres par
    /// litre pour un moteur à essence qui respire seul, plus quand un turbo ou un compresseur le
    /// gave. L'échappement et l'usure en retiennent une part. `None` : électrique.
    #[must_use]
    pub fn of(e: &EngineSound) -> Option<Self> {
        if e.electric() {
            return None;
        }
        let e = e.safe();
        let litres = e.displacement;
        let diesel = e.diesel > 0.3;
        // Un moteur qui monte haut a des soupapes et des arbres à cames de sport.
        let tuned = ((e.redline_rpm - 5500.0) / 4000.0).clamp(0.0, 1.0);
        let (per_litre, blown) = if diesel {
            (88.0, 1.0 + 1.6 * e.turbo + 0.6 * e.supercharger)
        } else {
            (
                95.0 + 22.0 * tuned,
                1.0 + 0.75 * e.turbo + 0.5 * e.supercharger,
            )
        };
        let breathing = e.exhaust_parts().flow(litres, e.redline_rpm) / USUAL_FLOW;
        let torque_nm = per_litre * blown * litres * breathing * (1.0 - 0.15 * e.wear);
        let (power_at, torque_at, kept) = match (diesel, e.turbo > 0.05 || e.supercharger > 0.05) {
            (true, _) => (0.84, 0.48, 0.76),
            (_, true) => (0.86, 0.5, 0.86),
            _ => (0.91, 0.66, 0.87),
        };
        let power_rpm = power_at * e.redline_rpm;
        let mass = if diesel {
            60.0 + 65.0 * litres
        } else if e.redline_rpm > 8500.0 && litres < 2.0 {
            // Moto : tout en aluminium, boîte comprise.
            22.0 + 45.0 * litres
        } else {
            70.0 + 24.0 * litres
        };
        Some(Self {
            power_kw: torque_nm * kept * power_rpm / RPM / 1000.0,
            power_rpm,
            torque_nm,
            torque_rpm: torque_at * e.redline_rpm,
            mass: mass + 15.0 * e.turbo + 35.0 * e.supercharger,
        })
    }

    /// Puissance (ch).
    #[must_use]
    pub fn horsepower(&self) -> f32 {
        self.power_kw / HORSE
    }
}

/// Un cheval, en kilowatts.
pub(crate) const HORSE: f32 = 0.7355;
/// Part de la puissance que laisse passer une ligne d'usine.
const USUAL_FLOW: f32 = 0.96;

/// Même échappement, avec une ou deux sorties : la section et les volumes sont partagés.
#[must_use]
pub fn with_outlets(e: Exhaust, outlets: u32, rows: usize) -> Exhaust {
    let outlets = outlets.clamp(1, 2);
    if outlets == e.outlets {
        return e;
    }
    let half = std::f32::consts::FRAC_1_SQRT_2;
    let ratio = if outlets == 2 { half } else { 1.0 / half };
    // Une seule rangée garde une seule ligne : seule la sortie se partage.
    let line = if rows == 2 { ratio } else { 1.0 };
    Exhaust {
        pipe_mm: e.pipe_mm * line,
        catalyst_l: e.catalyst_l * line * line,
        resonator_l: e.resonator_l * line * line,
        muffler_l: e.muffler_l * line * line,
        outlet_mm: e.outlet_mm * ratio,
        outlets,
        ..e
    }
    .safe()
}

/// Nom d'usage d'un moteur : « V8 6,2 L à compresseur ».
#[must_use]
pub fn title(e: &EngineSound) -> String {
    let n = e.cylinders;
    let shape = match e.layout {
        EngineLayout::Electrique => return "moteur électrique".to_owned(),
        _ if n == 1 => "monocylindre".to_owned(),
        EngineLayout::V => format!("V{n}"),
        EngineLayout::EnLigne => format!("{n} cylindres en ligne"),
        EngineLayout::APlat => format!("{n} cylindres à plat"),
    };
    // Au-dessous d'un litre, on parle au centième près : 0,45 L.
    let mut litres = format!("{:.2}", e.displacement);
    if e.displacement >= 1.0 || litres.ends_with('0') {
        litres = format!("{:.1}", e.displacement);
    }
    let litres = litres.replace('.', ",");
    let mut out = format!("{shape} {litres} L");
    for (on, word) in [
        (e.diesel > 0.3, " diesel"),
        (e.turbo > 0.05, " turbo"),
        (e.supercharger > 0.05, " à compresseur"),
    ] {
        if on {
            out.push_str(word);
        }
    }
    out
}

/// Change des réglages de `e` : les champs d'[`EngineSound`], et `exhaust`, dont seules les pièces
/// nommées changent (`null` : ligne d'usine).
///
/// # Errors
/// Réglage inconnu, ou ordre d'allumage qui oublie un cylindre.
pub fn changed(e: &EngineSound, fields: &Map<String, Value>) -> Result<EngineSound, String> {
    let of = |v: serde_json::Error| format!("réglage de moteur : {v}");
    let mut all = serde_json::to_value(e).map_err(of)?;
    let mut fields = fields.clone();
    let line = fields.remove("exhaust");
    if let Value::Object(all) = &mut all {
        // Un autre nombre de cylindres : l'ancien ordre d'allumage ne veut plus rien dire.
        if fields.contains_key("cylinders") {
            all.remove("firing_order");
        }
        all.extend(fields);
    }
    let mut out: EngineSound = serde_json::from_value(all).map_err(of)?;
    match line {
        None => {}
        Some(Value::Null) => out.exhaust = None,
        Some(Value::Object(parts)) => {
            let mut now = out.exhaust_parts();
            if let Some(n) = parts.get("outlets") {
                let n = n
                    .as_u64()
                    .filter(|n| (1..=2).contains(n))
                    .ok_or("`outlets` : 1 ou 2 sorties")?;
                now = with_outlets(now, n as u32, out.rows());
            }
            let mut line = json!(now);
            if let Value::Object(line) = &mut line {
                line.extend(parts);
            }
            let line: Exhaust = serde_json::from_value(line).map_err(|e| {
                format!("échappement : {e} (les volumes sont en litres, 0 retire la pièce)")
            })?;
            out.exhaust = Some(line.safe());
        }
        Some(_) => {
            return Err("`exhaust` : objet attendu, ex. {\"muffler_l\": 0, \"outlets\": 2}".into());
        }
    }
    if !out.order_fits() {
        return Err(format!(
            "ordre d'allumage {:?} : nommer une fois chacun des {} cylindres, de 1 à {}",
            out.firing_order, out.cylinders, out.cylinders
        ));
    }
    Ok(out.safe())
}

#[cfg(test)]
mod tests;
