use se_vehicle::controls::drive_input;
use se_vehicle::real::RealCarParams;
use se_vehicle::real::bench::{Bench, Road};
use se_vehicle::*;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let p = RealCarParams::preset(&a[1]).unwrap();
    let kmh: f32 = a[2].parse().unwrap();
    let b = Bench::new(p, Road::default());
    let mut s = b.rolling(kmh);
    let g = SimpleGround::flat();
    let vp = VehicleParams::RealCar(p);
    for t in 0..70 {
        let v0 = s.velocity;
        let thr = i8::from(s.speed * 3.6 < kmh);
        s = step(
            &vp,
            &s,
            drive_input(thr, if t < 60 { 1 } else { 0 }, 0),
            &g,
            0.05,
        );
        let acc = (s.velocity - v0) / 0.05 / 9.81;
        let l = s.rotation().inverse() * s.velocity;
        if t % 4 == 0 {
            println!(
                "{t:3} v{:6.1} beta{:6.1}° steer{:6.1}° yaw{:6.2} roll{:6.1}° pitch{:5.1} y{:6.2} g{:5.2} gear{} w {:.0?} T {:.0?}",
                s.speed * 3.6,
                l.x.atan2(-l.z).to_degrees(),
                s.steer.to_degrees(),
                s.yaw_rate,
                s.roll.to_degrees(),
                s.pitch.to_degrees(),
                s.position.y,
                acc.length(),
                s.car.gear,
                s.car.wheel_speed,
                s.car.tyre_temp
            );
        }
    }
}
