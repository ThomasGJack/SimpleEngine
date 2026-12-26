//! Phase 223 : plusieurs éditeurs dans un salon, sans réseau : le serveur est une simple file.
#![allow(clippy::unwrap_used)]

use std::collections::VecDeque;

use se_collab::{CollabEvent, CollabSession, RoomEntity, room_scene};
use se_command::{Command, CommandHistory, CommandSource, Guard, world_snapshot};
use se_ecs::world::World;
use se_ecs::{ComponentRegistry, EntityId};
use serde_json::json;

enum Said {
    Do(u32, Command),
    No(u32),
}

struct Editor {
    world: World,
    registry: ComponentRegistry,
    history: CommandHistory,
    session: CollabSession,
    read: usize,
    me: u32,
}

impl Editor {
    fn new(me: u32, scene: Option<Vec<RoomEntity>>) -> Self {
        let mut e = Self {
            world: World::new(),
            registry: ComponentRegistry::with_base_components(),
            history: CommandHistory::default(),
            session: CollabSession::room(me, scene).unwrap(),
            read: 0,
            me,
        };
        e.session.pump(&mut e.world, &e.registry);
        e.session.after_local(&mut e.world, &mut e.history);
        e.session.before_local(&mut e.world);
        e
    }

    fn run(&mut self, command: Command) {
        let _ = self.history.execute(
            &mut self.world,
            &self.registry,
            CommandSource::Editor,
            command,
        );
    }

    fn undo(&mut self) {
        let _ = self
            .history
            .undo(&mut self.world, &self.registry, CommandSource::Editor);
    }

    /// Envoie, puis lit au plus `n` messages : chacun avance à son rythme.
    fn frame(&mut self, order: &mut Vec<Said>, refuse: impl Fn(&Command) -> bool, n: usize) {
        self.session.after_local(&mut self.world, &mut self.history);
        if let Some(unsent) = self.session.take_unsent() {
            for (_, command) in unsent.items {
                order.push(if refuse(&command) {
                    Said::No(self.me)
                } else {
                    Said::Do(self.me, command)
                });
            }
        }
        for said in order.iter().skip(self.read).take(n) {
            self.read += 1;
            let events = match said {
                Said::Do(who, c) => {
                    self.session
                        .room_apply(&mut self.world, &self.registry, *who, c.clone())
                }
                Said::No(who) if *who == self.me => {
                    self.session
                        .room_refuse(&mut self.world, &self.registry, "réservé".into())
                }
                Said::No(_) => Vec::new(),
            };
            for e in events {
                if let CollabEvent::Undone { serial, .. } = e {
                    self.history.forget(serial);
                }
            }
        }
        self.session.pump(&mut self.world, &self.registry);
        self.session.before_local(&mut self.world);
    }

    fn scene(&mut self) -> String {
        serde_json::to_string(&room_scene(&mut self.world, &self.registry)).unwrap()
    }
}

fn color(id: u64, r: f64) -> Command {
    Command::SetComponent {
        id: EntityId(id),
        name: "Name".into(),
        value: json!(format!("objet {r}")),
    }
}

fn thing(name: &str) -> Command {
    serde_json::from_value(json!({ "type": "create_entity", "components": {
        "Name": name, "Transform": { "translation": [1.0, 2.0] } } }))
    .unwrap()
}

/// Dix éditeurs, des milliers de gestes au hasard, des refus, des annulations, des retards :
/// tous finissent avec la même scène, dans le même ordre.
#[test]
fn ten_editors_end_with_the_same_scene() {
    let mut first = Editor::new(1, None);
    for n in 0..20 {
        first.run(thing(&format!("départ {n}")));
    }
    let start = room_scene(&mut first.world, &first.registry);
    let mut all: Vec<Editor> = (1..=10)
        .map(|n| Editor::new(n, Some(start.clone())))
        .collect();
    let mut order = Vec::new();
    let mut x = 88_172_645_463_325_252_u64;
    let mut dice = |n: u64| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x % n
    };
    // Une commande sur neuf est refusée par le serveur.
    let refuse = |c: &Command| serde_json::to_string(c).unwrap().len().is_multiple_of(9);
    for _ in 0..4000 {
        let e = &mut all[dice(10) as usize];
        let ids: Vec<EntityId> = world_snapshot(&mut e.world, &e.registry)
            .unwrap()
            .into_keys()
            .collect();
        let id = ids.get(dice(ids.len().max(1) as u64) as usize).copied();
        match (dice(10), id) {
            (0 | 1, _) => e.run(thing(&format!("neuf {}", dice(1000)))),
            (2, Some(id)) => e.run(Command::DeleteEntity { id }),
            (3, _) => e.undo(),
            (4, Some(id)) => {
                let parent = ids[dice(ids.len() as u64) as usize];
                e.run(Command::SetComponent {
                    id,
                    name: "Parent".into(),
                    value: json!({ "id": parent.0 }),
                });
            }
            (_, Some(id)) => e.run(color(id.0, dice(100) as f64)),
            _ => {}
        }
        let lag = dice(4) as usize;
        e.frame(&mut order, refuse, lag);
    }
    // Tout le monde envoie ce qu'il lui reste, puis lit la suite.
    for e in &mut all {
        e.frame(&mut order, refuse, 0);
    }
    let expected = {
        let e = &mut all[0];
        e.frame(&mut order, refuse, usize::MAX);
        assert!(e.session.settled());
        e.scene()
    };
    assert!(order.len() > 3000);
    for e in &mut all {
        e.frame(&mut order, refuse, usize::MAX);
        assert!(e.session.settled());
        assert_eq!(e.scene(), expected, "éditeur {}", e.me);
    }
    // Quelqu'un qui arrive après voit la même chose.
    let e = &mut all[0];
    let snap = room_scene(&mut e.world, &e.registry);
    assert_eq!(Editor::new(11, Some(snap)).scene(), expected);
}

/// Une connexion reprise ne renvoie que ce que le serveur n'a pas pris.
#[test]
fn a_cut_sends_only_what_is_missing() {
    let mut e = Editor::new(1, None);
    for n in 0..4 {
        e.run(thing(&format!("{n}")));
    }
    e.session.after_local(&mut e.world, &mut e.history);
    let sent = e.session.take_unsent().unwrap();
    assert_eq!((sent.first, sent.items.len()), (0, 4));
    assert!(e.session.take_unsent().is_none());
    e.session
        .room_apply(&mut e.world, &e.registry, 1, sent.items[0].1.clone());
    // Le serveur en avait pris trois ; deux n'étaient pas encore revenues.
    e.session.resumed(3);
    let again = e.session.take_unsent().unwrap();
    assert_eq!((again.first, again.items), (3, sent.items[3..].to_vec()));
    let left: VecDeque<_> = sent.items[1..].iter().cloned().collect();
    for (_, c) in left {
        e.session.room_apply(&mut e.world, &e.registry, 1, c);
    }
    assert!(e.session.settled());
    assert_eq!(room_scene(&mut e.world, &e.registry).len(), 4);
}

/// La garde refuse avant de toucher au monde, et laisse les piles d'annulation intactes.
#[test]
fn the_guard_refuses_first() {
    let mut e = Editor::new(1, None);
    e.run(thing("tour"));
    e.run(color(ID, 1.0));
    e.undo();
    let before = e.scene();
    e.history
        .set_guard(Some(Guard::new(|_, _, _| Err("réservé par Léa".into()))));
    let r = e.history.execute(
        &mut e.world,
        &e.registry,
        CommandSource::Editor,
        color(ID, 2.0),
    );
    assert_eq!(r.unwrap_err().to_string(), "réservé par Léa");
    let r = e
        .history
        .redo(&mut e.world, &e.registry, CommandSource::Editor);
    assert!(r.is_err());
    assert_eq!((e.scene(), e.history.redo_len()), (before, 1));
    e.history.set_guard(None);
    e.history
        .redo(&mut e.world, &e.registry, CommandSource::Editor)
        .unwrap();
    assert!(e.scene().contains("objet 1"));
}

const ID: u64 = se_collab::ID_RANGE + 1;

/// Enregistrer relit les IDs de la scène : ceux des autres ne doivent pas nous faire sortir de
/// notre plage, sinon deux éditeurs donneraient le même numéro à deux objets.
#[test]
fn saving_keeps_each_editor_in_its_own_ids() {
    let mut a = Editor::new(1, Some(Vec::new()));
    a.run(thing("À nous"));
    let theirs = Command::CreateEntity {
        id: Some(EntityId(2 * se_collab::ID_RANGE + 7)),
        components: std::iter::once(("Name".to_owned(), json!("À eux"))).collect(),
        scene_order: None,
    };
    a.session.room_apply(&mut a.world, &a.registry, 2, theirs);
    a.session.after_local(&mut a.world, &mut a.history);
    a.session.before_local(&mut a.world);
    se_ecs::assign_ids(&mut a.world, &a.registry);
    a.run(thing("Encore à nous"));
    let mut ids: Vec<u64> = a
        .world
        .query::<&EntityId>()
        .iter(&a.world)
        .map(|i| i.0 / se_collab::ID_RANGE)
        .collect();
    ids.sort_unstable();
    assert_eq!(ids, [1, 1, 2]);
}
