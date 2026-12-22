//! Manettes : actions OpenXR et liaisons proposées pour chaque famille de manettes. Le
//! runtime adapte les autres (Steam Frame se présente comme une Touch, par exemple).

use glam::{Quat, Vec2, Vec3};
use openxr as xr;
use se_xr::{
    BUTTON_MENU, BUTTON_PRIMARY, BUTTON_SECONDARY, BUTTON_STICK, ControllerState, Hand, XrError,
    XrPose,
};

/// Action d'une manette, commune aux deux mains.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Slot {
    Trigger,
    Grip,
    Stick,
    StickClick,
    Primary,
    Secondary,
    Menu,
}

/// Liaisons d'une famille de manettes : chemin du profil, puis (action, mains, entrée).
struct Profile {
    path: &'static str,
    inputs: &'static [(Slot, &'static str, &'static str)],
}

/// « l », « r » ou « lr » : mains qui ont l'entrée.
const PROFILES: &[Profile] = &[
    Profile {
        path: "/interaction_profiles/khr/simple_controller",
        // Un seul bouton : il sert de gâchette et de poignée.
        inputs: &[
            (Slot::Trigger, "lr", "select/click"),
            (Slot::Grip, "lr", "select/click"),
            (Slot::Menu, "lr", "menu/click"),
        ],
    },
    Profile {
        path: "/interaction_profiles/oculus/touch_controller",
        inputs: &[
            (Slot::Trigger, "lr", "trigger/value"),
            (Slot::Grip, "lr", "squeeze/value"),
            (Slot::Stick, "lr", "thumbstick"),
            (Slot::StickClick, "lr", "thumbstick/click"),
            (Slot::Primary, "l", "x/click"),
            (Slot::Primary, "r", "a/click"),
            (Slot::Secondary, "l", "y/click"),
            (Slot::Secondary, "r", "b/click"),
            (Slot::Menu, "l", "menu/click"),
        ],
    },
    Profile {
        path: "/interaction_profiles/valve/index_controller",
        inputs: &[
            (Slot::Trigger, "lr", "trigger/value"),
            (Slot::Grip, "lr", "squeeze/value"),
            (Slot::Stick, "lr", "thumbstick"),
            (Slot::StickClick, "lr", "thumbstick/click"),
            (Slot::Primary, "lr", "a/click"),
            (Slot::Secondary, "lr", "b/click"),
            (Slot::Menu, "l", "trackpad/force"),
        ],
    },
    Profile {
        path: "/interaction_profiles/htc/vive_controller",
        inputs: &[
            (Slot::Trigger, "lr", "trigger/value"),
            (Slot::Grip, "lr", "squeeze/click"),
            (Slot::Stick, "lr", "trackpad"),
            (Slot::StickClick, "lr", "trackpad/click"),
            (Slot::Menu, "lr", "menu/click"),
        ],
    },
    Profile {
        path: "/interaction_profiles/microsoft/motion_controller",
        inputs: &[
            (Slot::Trigger, "lr", "trigger/value"),
            (Slot::Grip, "lr", "squeeze/click"),
            (Slot::Stick, "lr", "thumbstick"),
            (Slot::StickClick, "lr", "thumbstick/click"),
            (Slot::Primary, "lr", "trackpad/click"),
            (Slot::Menu, "lr", "menu/click"),
        ],
    },
];

/// Actions branchées sur la session.
pub struct Controllers {
    set: xr::ActionSet,
    hands: [xr::Path; 2],
    trigger: xr::Action<f32>,
    grip: xr::Action<f32>,
    stick: xr::Action<xr::Vector2f>,
    /// Clic du stick, premier et second bouton, menu, avec leur bit.
    buttons: [(xr::Action<bool>, u8); 4],
    haptic: xr::Action<xr::Haptic>,
    grip_spaces: [xr::Space; 2],
    aim_spaces: [xr::Space; 2],
    /// Garde les poses en vie avec leurs espaces.
    _poses: [xr::Action<xr::Posef>; 2],
    /// Dernière pose connue de chaque main.
    last: [XrPose; 2],
}

fn fail(e: xr::sys::Result) -> XrError {
    XrError::Device(format!("manettes VR : {e}"))
}

impl Controllers {
    /// Crée les actions, propose les liaisons et les attache à la session.
    pub fn new<G>(instance: &xr::Instance, session: &xr::Session<G>) -> Result<Self, XrError> {
        let path = |p: &str| instance.string_to_path(p).map_err(fail);
        let hands = [path("/user/hand/left")?, path("/user/hand/right")?];
        let set = instance.create_action_set("jeu", "Jeu", 0).map_err(fail)?;
        let trigger = set
            .create_action::<f32>("gachette", "Gâchette", &hands)
            .map_err(fail)?;
        let grip = set
            .create_action::<f32>("poignee", "Saisir", &hands)
            .map_err(fail)?;
        let stick = set
            .create_action::<xr::Vector2f>("stick", "Se déplacer et tourner", &hands)
            .map_err(fail)?;
        let button =
            |name: &str, label: &str| set.create_action::<bool>(name, label, &hands).map_err(fail);
        let buttons = [
            (button("clic_stick", "Clic du stick")?, BUTTON_STICK),
            (button("bouton_1", "Bouton A ou X")?, BUTTON_PRIMARY),
            (button("bouton_2", "Bouton B ou Y")?, BUTTON_SECONDARY),
            (button("menu", "Menu")?, BUTTON_MENU),
        ];
        let grip_pose = set
            .create_action::<xr::Posef>("main", "Position de la main", &hands)
            .map_err(fail)?;
        let aim_pose = set
            .create_action::<xr::Posef>("visee", "Direction visée", &hands)
            .map_err(fail)?;
        let haptic = set
            .create_action::<xr::Haptic>("vibration", "Vibration", &hands)
            .map_err(fail)?;

        for profile in PROFILES {
            let mut bindings = Vec::new();
            for (hand, name) in [('l', "left"), ('r', "right")] {
                let input = |input: &str| path(&format!("/user/hand/{name}/{input}"));
                bindings.push(xr::Binding::new(&grip_pose, input("input/grip/pose")?));
                bindings.push(xr::Binding::new(&aim_pose, input("input/aim/pose")?));
                bindings.push(xr::Binding::new(&haptic, input("output/haptic")?));
                for (slot, on, component) in profile.inputs {
                    if !on.contains(hand) {
                        continue;
                    }
                    let to = input(&format!("input/{component}"))?;
                    bindings.push(match slot {
                        Slot::Trigger => xr::Binding::new(&trigger, to),
                        Slot::Grip => xr::Binding::new(&grip, to),
                        Slot::Stick => xr::Binding::new(&stick, to),
                        Slot::StickClick => xr::Binding::new(&buttons[0].0, to),
                        Slot::Primary => xr::Binding::new(&buttons[1].0, to),
                        Slot::Secondary => xr::Binding::new(&buttons[2].0, to),
                        Slot::Menu => xr::Binding::new(&buttons[3].0, to),
                    });
                }
            }
            // Un runtime peut ne pas connaître une famille : les autres restent proposées.
            if let Err(e) =
                instance.suggest_interaction_profile_bindings(path(profile.path)?, &bindings)
            {
                eprintln!("[vr] liaisons « {} » refusées : {e}", profile.path);
            }
        }
        session.attach_action_sets(&[&set]).map_err(fail)?;
        let spaces = |action: &xr::Action<xr::Posef>| -> Result<[xr::Space; 2], XrError> {
            let space = |hand| {
                action
                    .create_space(session, hand, xr::Posef::IDENTITY)
                    .map_err(fail)
            };
            Ok([space(hands[0])?, space(hands[1])?])
        };
        Ok(Self {
            grip_spaces: spaces(&grip_pose)?,
            aim_spaces: spaces(&aim_pose)?,
            _poses: [grip_pose, aim_pose],
            set,
            hands,
            trigger,
            grip,
            stick,
            buttons,
            haptic,
            last: [XrPose::IDENTITY; 2],
        })
    }

    /// État des deux manettes à l'instant `time`, dans `space`.
    pub fn read<G>(
        &mut self,
        session: &xr::Session<G>,
        space: &xr::Space,
        time: xr::Time,
    ) -> Result<[ControllerState; 2], XrError> {
        // Session pas encore au premier plan : le runtime rend des entrées au repos.
        session
            .sync_actions(&[xr::ActiveActionSet::new(&self.set)])
            .map_err(fail)?;
        let mut out = [ControllerState::default(); 2];
        for (i, state) in out.iter_mut().enumerate() {
            let hand = self.hands[i];
            let value = |a: &xr::Action<f32>| {
                a.state(session, hand)
                    .map(|s| if s.is_active { s.current_state } else { 0.0 })
                    .map_err(fail)
            };
            state.trigger = value(&self.trigger)?.clamp(0.0, 1.0);
            state.grip = value(&self.grip)?.clamp(0.0, 1.0);
            let stick = self.stick.state(session, hand).map_err(fail)?;
            if stick.is_active {
                let v = stick.current_state;
                state.stick = Vec2::new(v.x, v.y).clamp(Vec2::NEG_ONE, Vec2::ONE);
            }
            for (action, bit) in &self.buttons {
                let s = action.state(session, hand).map_err(fail)?;
                if s.is_active && s.current_state {
                    state.buttons |= bit;
                }
            }
            // Position de la paume, orientation de la visée : la téléportation part de la
            // main et suit la direction que le casque montre au joueur.
            let grip = locate(&self.grip_spaces[i], space, time)?;
            let aim = locate(&self.aim_spaces[i], space, time)?;
            if let Some(grip) = grip {
                state.tracked = true;
                self.last[i] = XrPose {
                    position: grip.position,
                    orientation: aim.unwrap_or(grip).orientation,
                };
            }
            state.pose = self.last[i];
        }
        Ok(out)
    }

    /// Vibration d'une main.
    pub fn vibrate<G>(&self, session: &xr::Session<G>, hand: Hand, strength: f32, seconds: f32) {
        let nanos = (f64::from(seconds.clamp(0.0, 5.0)) * 1e9) as i64;
        let event = xr::HapticVibration::new()
            .amplitude(strength.clamp(0.0, 1.0))
            .frequency(xr::FREQUENCY_UNSPECIFIED)
            .duration(xr::Duration::from_nanos(nanos));
        // Manette sans moteur ou éteinte : rien à signaler au jeu.
        let _ = self
            .haptic
            .apply_feedback(session, self.hands[hand.index()], &event);
    }
}

/// Pose suivie d'un espace, `None` si elle est inconnue.
pub fn locate(
    space: &xr::Space,
    base: &xr::Space,
    time: xr::Time,
) -> Result<Option<XrPose>, XrError> {
    let location = space.locate(base, time).map_err(fail)?;
    let valid = xr::SpaceLocationFlags::POSITION_VALID | xr::SpaceLocationFlags::ORIENTATION_VALID;
    let pose = pose(location.pose);
    Ok((location.location_flags.contains(valid) && pose.is_valid()).then_some(pose))
}

/// Pose OpenXR (même repère que le moteur : Y vers le haut, regard vers −Z, mètres).
pub fn pose(p: xr::Posef) -> XrPose {
    let (o, t) = (p.orientation, p.position);
    XrPose {
        position: Vec3::new(t.x, t.y, t.z),
        orientation: Quat::from_xyzw(o.x, o.y, o.z, o.w),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_controller_family_can_grab_and_open_the_menu() {
        for p in PROFILES {
            for slot in [Slot::Trigger, Slot::Grip] {
                let hands: String = p
                    .inputs
                    .iter()
                    .filter(|(s, ..)| *s == slot)
                    .map(|(_, on, _)| *on)
                    .collect();
                assert_eq!(hands, "lr", "{} {slot:?}", p.path);
            }
            assert!(
                p.inputs.iter().any(|(s, ..)| *s == Slot::Menu),
                "{}",
                p.path
            );
        }
    }
}
