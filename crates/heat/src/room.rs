//! Air d'une pièce : chaleur, oxygène et fumée.

use se_ecs::RoomAir;
use se_matter::HEAT_PER_OXYGEN;

/// Capacité thermique de l'air (J/(kg.K)).
const AIR_HEAT: f64 = 1005.0;
/// Échange avec les murs (W/(m².K)).
const WALLS: f64 = 15.0;
/// Air qui passe sous une porte fermée : un renouvellement en deux heures (1/s).
const LEAK: f64 = 1.0 / 7200.0;

/// Avance l'air d'une pièce où des feux dégagent `power` W et `soot` kg/s.
///
/// L'ouverture laisse passer `0,5 A √H` kg d'air par seconde (Kawagoe) quand la pièce est chaude.
pub fn step(room: &mut RoomAir, power: f64, radiated: f64, soot: f64, outside: f64, dt: f64) {
    let [x, y, z] = room.size.map(f64::from);
    let volume = (x * y * z).max(0.1);
    let kelvin = f64::from(room.temperature);
    let density = 353.0 / kelvin.max(100.0);
    let mass = density * volume;
    let [width, height] = room.opening.map(f64::from);
    let push = ((kelvin - outside).abs() / 150.0).min(1.0).sqrt();
    let vent = if room.open {
        0.5 * width * height * height.max(0.0).sqrt() * push.max(0.02)
    } else {
        0.0
    } + LEAK * mass;
    let walls = 2.0 * (x * y + y * z + z * x);
    // Implicite : stable quel que soit le pas.
    let loss = WALLS * walls + vent * AIR_HEAT;
    let capacity = mass * AIR_HEAT;
    let next =
        (kelvin * capacity + dt * (power - radiated + loss * outside)) / (capacity + dt * loss);
    room.temperature = next.clamp(100.0, 1500.0) as f32;

    // Fractions en masse : l'oxygène pèse 32 g/mol, l'air 29.
    let free = f64::from(RoomAir::FREE_OXYGEN);
    let used = power / HEAT_PER_OXYGEN / mass * (29.0 / 32.0);
    let renewal = vent / mass;
    let oxygen = (f64::from(room.oxygen) + dt * (renewal * free - used)) / (1.0 + dt * renewal);
    room.oxygen = oxygen.clamp(0.0, free) as f32;
    let smoke = (f64::from(room.smoke) + dt * soot * 1000.0 / volume) / (1.0 + dt * renewal);
    room.smoke = if smoke < 1e-4 { 0.0 } else { smoke as f32 };
}
