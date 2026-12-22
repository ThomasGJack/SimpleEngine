use se_vehicle::controls::drive_input;
use se_vehicle::real::RealCarParams;
use se_vehicle::real::bench::{Bench, Road};
use se_vehicle::*;
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let p = RealCarParams::preset(&a[1]).unwrap();
    let b = Bench::new(p, Road::default());
    for s in b.repeated_stops(100.0, 10) {
        print!("{:.1}/{:.0} ", s.metres, s.disc);
    }
    println!();
    let mut s = b.rolling(100.0);
    let g = SimpleGround::flat();
    let vp = VehicleParams::RealCar(p);
    let mut thr = -1;
    for t in 0..700 {
        if s.speed < 0.3 {
            thr = 1
        }
        if s.speed > 27.8 {
            thr = -1
        }
        s = step(&vp, &s, drive_input(thr, 0, 0), &g, 0.05);
        if t % 25 == 0 {
            println!(
                "{t:3} thr {thr} v{:6.1} gear{} yaw{:.2} rate{:.3} vlat {:.2} w {:.0?} T {:.0?} wear {:.2?} burst{} rpm {:.0}",
                s.speed * 3.6,
                s.car.gear,
                s.yaw,
                s.yaw_rate,
                (s.rotation().inverse() * s.velocity).x,
                s.car.wheel_speed,
                s.car.tyre_temp,
                s.car.tyre_wear,
                s.car.burst,
                s.car.rpm
            );
        }
    }
}
