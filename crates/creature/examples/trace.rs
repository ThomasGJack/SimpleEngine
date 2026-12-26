use std::sync::Arc;
use se_creature::train::{Ground, Trial, Yard};
use se_creature::{Brains, brain_spec, newborn};
fn main() {
    let a: Vec<String> = std::env::args().collect();
    let plan = Arc::new(se_creature::describe(&a[1]).unwrap().plan);
    println!("{}", plan.to_json().unwrap());
    println!("stand {} leg {} com {}", plan.stand_height(), plan.leg_length(), plan.centre_of_mass());
    let g = Ground { seed: 1, bumps: 0.0, width: 1.0 };
    let mut y = Yard::new(plan.clone(), g, 40.0).unwrap();
    let net = newborn(&brain_spec("x"), 1);
    let b = Brains { walk: Arc::new(net), rise: None };
    let o = y.run(&b, &Trial { seconds: 3.0, pace: a[2].parse().unwrap(), turn: 0.0, shove: 0.0, shove_at: 0.0, shove_from: 0.0, distance: 0.0 }, |rig, w| {
        let mut f = se_creature::Felt::default();
        rig.feel(w.resource::<se_physics::Physics3d>().rapier(), &mut f);
        println!("y {:.3} up {:.3} v {:.2} belly {} feet {:?}", f.at.y, (f.rotation * glam::Vec3::Y), f.velocity, f.belly, f.legs.iter().map(|l| (l.touches as u8, (l.foot.y * 100.0).round())).collect::<Vec<_>>());
    });
    println!("{o:?}");
}
