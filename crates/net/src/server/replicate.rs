//! Préparation des paquets de chaque spectateur (zone d'intérêt, apparitions, instantané).
//!
//! Chaque spectateur est traité seul, à partir d'un état du monde en lecture seule : les
//! fils de `se_core::par` se partagent les spectateurs, et le résultat est le même quel que
//! soit leur nombre. L'envoi se fait ensuite dans l'ordre, sur le fil du serveur.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use super::*;

/// Spectateurs traités au moins par un même fil : en dessous, un seul fil va plus vite.
pub(super) const MIN_VIEWERS_PER_THREAD: usize = 8;

thread_local! {
    /// Contexte zstd de chaque fil (son dictionnaire est long à préparer).
    pub(super) static CODEC: RefCell<PacketCodec> = RefCell::new(PacketCodec::new());
}

/// Un spectateur à servir pendant un tick.
pub(super) struct ViewerJob {
    pub(super) id: u32,
    pub(super) viewer: Viewer,
    /// État piloté, pour la prédiction du client.
    pub(super) control: Option<ControlState>,
    /// Pertes mesurées de sa connexion (0 à 1).
    pub(super) loss: f64,
    pub(super) out: Outgoing,
}

/// Paquets préparés pour un spectateur.
#[derive(Default)]
pub(super) struct Outgoing {
    /// Octets du tick, surcoût des paquets compris.
    pub(super) bytes: usize,
    pub(super) reliable: Vec<Vec<u8>>,
    pub(super) snapshot: Option<Vec<u8>>,
    /// Messages fiables gardés pour entraîner le dictionnaire zstd.
    pub(super) captured: Vec<Vec<u8>>,
}

/// Message d'apparition d'une entité, écrit une fois.
pub(super) type SpawnMessage = Arc<OnceLock<Vec<u8>>>;

/// État du monde partagé, en lecture seule, par les fils qui préparent les paquets.
pub(super) struct Replicator<'a> {
    pub(super) world: &'a World,
    pub(super) registry: &'a ComponentRegistry,
    pub(super) changes: &'a Changes,
    /// Apparitions déjà écrites ce tick. Le verrou ne protège que la liste : chaque message est
    /// écrit hors du verrou, par le premier fil qui en a besoin.
    pub(super) spawns: Mutex<HashMap<u32, SpawnMessage>>,
    /// Entités marquées [`crate::Everywhere`].
    pub(super) everywhere: &'a HashSet<u32>,
    pub(super) watched: &'a Watched<'a>,
    pub(super) replication: &'a ReplicationRegistry,
    pub(super) tracked: &'a IdMap<Seen>,
    pub(super) grid: &'a AoiGrid,
    /// Entités connues de plus loin que la zone d'intérêt.
    pub(super) far_reaching: &'a [u32],
    pub(super) links: &'a NetLinks,
    pub(super) tick: u32,
    pub(super) tick_rate: f64,
    pub(super) dimension: u8,
    pub(super) optimized: bool,
    pub(super) compress_snapshots: bool,
    pub(super) capturing: bool,
}

/// Distance (m) servie par les instantanés : ils n'écrivent une position qu'à ± 256 m de leur
/// origine. Plus loin, une entité garde la dernière pose exacte reçue : grande portée, ou cellules
/// d'intérêt plus larges que cela.
pub(super) const SNAPSHOT_RANGE: f32 = 250.0;

fn in_snapshot_range(position: Vec2, origin: Vec2) -> bool {
    (position - origin).abs().max_element() < SNAPSHOT_RANGE
}

impl Replicator<'_> {
    /// Prépare la réplication d'un spectateur pour ce tick.
    pub(super) fn replicate_to(&self, job: &mut ViewerJob, codec: &mut PacketCodec) -> Outgoing {
        let (viewer_id, viewer) = (job.id, &mut job.viewer);
        let (changes, control) = (self.changes, job.control.take());
        let Some(me) = self.tracked.get(&viewer_id) else {
            return Outgoing::default();
        };
        let (my_position, my_rotation, my_layer) = (me.position, me.rotation, me.layer);
        if viewer.layer != my_layer {
            // Changement de couche : zone d'intérêt recalculée entièrement.
            viewer.layer = my_layer;
            viewer.cell = None;
        }
        let cell = self.grid.cell_of(my_position);
        let second = self.world.get::<AlsoSees>(viewer.entity).map(|s| {
            let at = NetPose::from_3d(&Transform3d::at(s.0));
            self.grid.cell_of(at.transform.translation)
        });
        if viewer.second != second {
            viewer.second = second;
            viewer.cell = None;
        }
        let origin = self.grid.cell_center(cell);
        let mut reliable: Vec<Vec<u8>> = Vec::new();
        let despawn = |net_id: u32| encode_json(&ServerMessage::Despawn { net_id });

        // Zone d'intérêt, incrémentale : rescan complet seulement si le spectateur change de
        // cellule ; sinon on ne regarde que les entités qui ont changé de cellule ce tick.
        for net_id in &changes.removed {
            if viewer.known.remove(net_id).is_some() {
                reliable.push(despawn(*net_id));
            }
            viewer.pending.retain(|id| id != net_id);
        }
        let mut entering: Vec<u32> = Vec::new();
        if viewer.cell == Some(cell) {
            for (net_id, _) in &changes.moved {
                let Some(t) = self.tracked.get(net_id) else {
                    continue;
                };
                let other_layer = t.layer != my_layer;
                if viewer.known.contains_key(net_id) {
                    if (!t.in_view(cell, second, LEAVE_RADIUS) || other_layer)
                        && *net_id != viewer_id
                    {
                        viewer.known.remove(net_id);
                        reliable.push(despawn(*net_id));
                    }
                } else if (t.in_view(cell, second, ENTER_RADIUS) && !other_layer)
                    || *net_id == viewer_id
                {
                    entering.push(*net_id);
                }
            }
        } else {
            let tracked = self.tracked;
            viewer.known.retain(|net_id, _| {
                let keep = tracked.get(net_id).is_some_and(|t| {
                    *net_id == viewer_id
                        || (t.in_view(cell, second, LEAVE_RADIUS) && t.layer == my_layer)
                });
                if !keep {
                    reliable.push(despawn(*net_id));
                }
                keep
            });
            viewer.pending.retain(|net_id| {
                tracked
                    .get(net_id)
                    .is_some_and(|t| t.in_view(cell, second, LEAVE_RADIUS))
            });
            entering.extend(
                std::iter::once(cell)
                    .chain(second)
                    .flat_map(|c| self.grid.around(c, ENTER_RADIUS))
                    .map(|(id, _)| id)
                    .chain(self.far_reaching.iter().copied())
                    .filter(|id| {
                        tracked
                            .get(id)
                            .is_some_and(|t| t.in_view(cell, second, ENTER_RADIUS))
                    })
                    .filter(|id| !viewer.known.contains_key(id))
                    .filter(|id| tracked.get(id).is_some_and(|t| t.layer == my_layer)),
            );
            if !viewer.known.contains_key(&viewer_id) {
                entering.push(viewer_id);
            }
            viewer.cell = Some(cell);
        }
        entering.sort_unstable();
        entering.dedup();
        let optimized = self.optimized;
        let per_tick = if optimized {
            // Phase 100 : contrôle de congestion d'après les pertes mesurées par renet2.
            let factor = match viewer.kind {
                ViewerKind::Remote { .. } => viewer
                    .congestion
                    .observe(job.loss, ring_ticks(self.tick_rate)),
                ViewerKind::Bot { .. } => 1.0,
            };
            viewer.budget.refill_scaled(self.tick_rate, factor);
            f64::from(viewer.budget.bytes_per_sec) * f64::from(factor) / self.tick_rate
        } else {
            f64::MAX
        };
        let control_len = control.as_ref().map_or(0, |c| {
            c.data.len().min(crate::protocol::CONTROL_STATE_MAX) + 7
        });
        let far = self
            .tracked
            .get(&viewer_id)
            .is_some_and(|t| t.fine != Vec3::ZERO);
        let header = DELTA_HEADER_BYTES + if far { OWN_FINE_BYTES } else { 0 };
        let fixed = PACKET_OVERHEAD + header + control_len;
        // Véhicule conduit : sans lui, l'état joint à chaque instantané ne sert à rien.
        let driven = control.as_ref().map(|c| c.net_id);
        if optimized {
            // Phase 35 : les apparitions attendent leur tour (les plus proches d'abord) au
            // lieu d'arriver toutes d'un coup ; seuls le joueur local et le véhicule qu'il
            // conduit apparaissent tout de suite.
            for net_id in entering.drain(..) {
                if net_id == viewer_id {
                    viewer.pending.insert(0, net_id);
                } else if !viewer.pending.contains(&net_id) {
                    viewer.pending.push(net_id);
                }
            }
            // Beaucoup d'apparitions en retard (arrivée dans une foule) : elles passent avant
            // les mises à jour d'entités que le client ne connaît pas encore.
            let share = if viewer.pending.len() > 100 {
                0.75
            } else {
                0.25
            };
            viewer.spawns.refill(
                &mut viewer.budget,
                self.tick_rate,
                per_tick - fixed as f64,
                share,
                !viewer.pending.is_empty(),
            );
            entering = self.pick_spawns(viewer_id, driven, viewer, my_position, cell);
        }
        // Phase 110 : une voiture apparaît avec ses roues et ses phares, dans le même lot.
        let entering = self.links.with_family(entering, |id| {
            !viewer.known.contains_key(&id)
                && self.tracked.get(&id).is_some_and(|t| t.layer == my_layer)
        });
        if !self.links.parent.is_empty() {
            viewer.pending.retain(|id| !entering.contains(id));
        }
        let (mut spawned, mut spawned_raw) = (0usize, 0usize);
        for net_id in entering {
            let Some(t) = self.tracked.get(&net_id) else {
                continue;
            };
            let message = self.spawn_message(net_id, t.entity);
            spawned += 1;
            spawned_raw += message.len();
            reliable.push(message);
            // L'apparition porte l'état actuel : les mises à jour retenues sont caduques.
            viewer.held.remove(&net_id);
            viewer.known.insert(
                net_id,
                Known {
                    sent: None,
                    redundant: 0,
                    priority: 0.0,
                    fields_left: [0; 4],
                },
            );
        }
        let tick = self.tick;
        // Entités sorties de la vue : leurs mises à jour retenues ne partiront plus.
        viewer.held.retain(|id, _| viewer.known.contains_key(id));
        let mut detail = TickDetail::default();
        let three_d = self.dimension == SNAPSHOT_DIMENSION_3D;
        let view = if three_d {
            ViewPoint::facing_yaw(my_position, my_rotation)
        } else {
            ViewPoint::top_down(my_position)
        };
        for (net_id, change) in &changes.updated {
            if !viewer.known.contains_key(net_id) {
                continue;
            }
            if !optimized {
                reliable.push(encode_json(&ServerMessage::Update {
                    net_id: *net_id,
                    components: change.all.clone(),
                }));
                continue;
            }
            detail.patch_saved_bytes += change.saved as u32;
            // Phase 100 : une entité ni proche ni visible attend un peu pour que ses mises à
            // jour partent avec d'autres (un lot zstd au lieu de plusieurs petits messages).
            let urgent = change.prompt
                || self.tracked.get(net_id).is_none_or(|t| {
                    matches!(
                        view.classify(t.position, t.audible),
                        InterestLayer::Near | InterestLayer::Visible
                    )
                });
            let held = viewer.held.entry(*net_id).or_insert_with(|| HeldUpdate {
                since: tick,
                ..HeldUpdate::default()
            });
            held.merge(change);
            if !urgent {
                detail.held_updates += 1;
            } else if let Some(held) = viewer.held.remove(net_id) {
                held.messages(*net_id, &mut reliable);
            }
        }
        if optimized && !viewer.held.is_empty() {
            // Les retenues partent avec le lot du tick s'il y en a un, sinon au plus tard
            // après MAX_HOLD_TICKS.
            let flush_all = !reliable.is_empty();
            let due: Vec<u32> = viewer
                .held
                .iter()
                .filter(|(_, h)| flush_all || tick.wrapping_sub(h.since) >= MAX_HOLD_TICKS)
                .map(|(id, _)| *id)
                .collect();
            for id in due {
                if let Some(held) = viewer.held.remove(&id) {
                    held.messages(id, &mut reliable);
                }
            }
        }
        detail.reliable_messages = reliable.len() as u32;
        let captured = if self.capturing && matches!(viewer.kind, ViewerKind::Remote { .. }) {
            reliable.clone()
        } else {
            Vec::new()
        };

        // Messages fiables : un lot compressé (phase 35) ou un message par entité (phase 9).
        let mut reliable_out: Vec<Vec<u8>> = Vec::new();
        let (mut raw_bytes, mut wire_bytes) = (0usize, 0usize);
        if optimized && !reliable.is_empty() {
            let (batch, raw) = codec.pack_reliable(&reliable);
            raw_bytes += raw;
            wire_bytes += batch.len();
            reliable_out.push(batch);
        } else {
            let n: usize = reliable.iter().map(Vec::len).sum();
            raw_bytes += n;
            wire_bytes += n;
            reliable_out = reliable;
        }
        detail.reliable_bytes = wire_bytes as u32;
        // Part du lot due aux apparitions : payée par leur compte.
        let spawned_bytes = wire_bytes * spawned_raw / raw_bytes.max(1);
        if optimized {
            viewer.spawns.spend(spawned, spawned_bytes);
        }

        let (snapshot, snapshot_raw, entity_count, entity_bytes) = if optimized {
            let available = viewer
                .budget
                .available()
                .saturating_sub(wire_bytes - spawned_bytes + fixed)
                .max(viewer.budget.moves_floor(self.tick_rate));
            self.delta_snapshot(
                viewer_id,
                viewer,
                &view,
                origin,
                control,
                available,
                &mut detail,
                codec,
            )
        } else {
            self.legacy_snapshot(viewer_id, viewer, my_position, my_rotation, origin, control)
        };
        raw_bytes += snapshot_raw + PACKET_OVERHEAD;
        wire_bytes += snapshot.len() + PACKET_OVERHEAD;
        detail.snapshot_bytes = (snapshot.len() + PACKET_OVERHEAD) as u32;
        if optimized {
            viewer.budget.spend(wire_bytes - spawned_bytes);
        }
        viewer
            .stats
            .record(self.tick, raw_bytes, wire_bytes, entity_count, entity_bytes);
        viewer.stats.record_detail(self.tick, detail);
        Outgoing {
            bytes: wire_bytes,
            reliable: reliable_out,
            snapshot: Some(snapshot),
            captured,
        }
    }

    /// Message d'apparition, écrit une fois par tick pour tous les spectateurs.
    fn spawn_message(&self, net_id: u32, entity: Entity) -> Vec<u8> {
        let message = {
            let mut spawns = self.spawns.lock().unwrap_or_else(PoisonError::into_inner);
            Arc::clone(spawns.entry(net_id).or_default())
        };
        let written = message.get_or_init(|| {
            encode_json(&ServerMessage::Spawn {
                net_id,
                components: self.replication.serialize_watched(
                    self.world,
                    self.registry,
                    self.watched,
                    entity,
                    true,
                ),
            })
        });
        written.clone()
    }

    /// Phase 35 : choisit les apparitions en attente qui tiennent dans le budget (les plus
    /// proches d'abord). Le reste attend les ticks suivants.
    fn pick_spawns(
        &self,
        viewer_id: u32,
        driven: Option<u32>,
        viewer: &mut Viewer,
        my_position: Vec2,
        cell: Cell,
    ) -> Vec<u32> {
        if viewer.pending.is_empty() {
            return Vec::new();
        }
        let tracked = self.tracked;
        let known = &viewer.known;
        let second = viewer.second;
        // Un seul passage : mille joueurs attendent chacun un millier d'objets en arrivant.
        let mut by_distance: Vec<(f32, u32)> = Vec::with_capacity(viewer.pending.len());
        viewer.pending.retain(|id| {
            let Some(t) = tracked.get(id).filter(|_| !known.contains_key(id)) else {
                return false;
            };
            let distance = if *id == viewer_id || Some(*id) == driven {
                -1.0
            } else if !t.in_view(cell, second, LEAVE_RADIUS) {
                return false;
            } else if self.everywhere.contains(id) {
                // Une voie ferrée sert à prédire le train qu'on conduit, un vaisseau porte
                // la cabine où l'on marche : ils passent avant le décor, même si leur repère
                // est loin. Un conducteur les reçoit avec son véhicule : sans sa voie, son
                // train se corrigerait à chaque instantané.
                if driven.is_some() { -1.0 } else { 0.0 }
            } else {
                t.position.distance(my_position)
            };
            by_distance.push((distance, *id));
            true
        });
        let order = |a: &(f32, u32), b: &(f32, u32)| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1));
        // Le joueur lui-même et le véhicule qu'il conduit n'attendent jamais.
        let urgent = by_distance.iter().filter(|(d, _)| *d < 0.0).count();
        // Ce qui est tout près part avec eux, comme dans un lot ordinaire : sinon leur dette
        // cachait pendant des secondes la voiture d'à côté.
        let count = if urgent > 0 {
            viewer.spawns.batch().max(urgent + 1)
        } else {
            viewer.spawns.allowed()
        };
        if by_distance.len() > count {
            by_distance.select_nth_unstable_by(count, order);
            by_distance.truncate(count);
        }
        by_distance.sort_by(order);
        let chosen: Vec<u32> = by_distance.into_iter().map(|(_, id)| id).collect();
        if !chosen.is_empty() {
            viewer.pending.retain(|id| !chosen.contains(id));
        }
        chosen
    }

    /// Phase 100 : instantané à delta par champ (2D et 3D), sous le budget du client.
    ///
    /// Pour chaque entité connue : champs modifiés depuis le dernier envoi (répétés 3 fois),
    /// couche d'intérêt (cadence et poids), priorité accumulée ; puis les plus prioritaires
    /// qui tiennent dans le budget. Renvoie `(paquet, octets avant compression, entités,
    /// octets des entités)`.
    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    fn delta_snapshot(
        &self,
        viewer_id: u32,
        viewer: &mut Viewer,
        view: &ViewPoint,
        origin: Vec2,
        control: Option<ControlState>,
        entity_budget: usize,
        detail: &mut TickDetail,
        codec: &mut PacketCodec,
    ) -> (Vec<u8>, usize, usize, usize) {
        let tick = self.tick;
        let dimension = self.dimension;
        let three_d = dimension == SNAPSHOT_DIMENSION_3D;
        let allowed = delta::dimension_fields(dimension);
        let controlled = control.as_ref().map(|c| c.net_id);
        let (my_height, my_flags, my_rotation) = self
            .tracked
            .get(&viewer_id)
            .map_or((0.0, 0, 0.0), |t| (t.height, t.flags, t.rotation));
        let my_fine = self.tracked.get(&viewer_id).map_or(Vec3::ZERO, |t| t.fine);
        let my_position = view.position;
        let mut candidates: Vec<Candidate> = Vec::new();
        let mut max_coord = 0u32;
        let mut height_bits = 1u32;
        // Phase 110 : le client place lui-même un objet attaché d'après son parent.
        let follows: HashSet<u32> = self
            .links
            .announced
            .iter()
            .filter(|(_, parent)| viewer.known.contains_key(parent))
            .map(|(child, _)| *child)
            .collect();
        for (net_id, known) in &mut viewer.known {
            if *net_id == viewer_id || Some(*net_id) == controlled {
                continue;
            }
            if !follows.is_empty() && follows.contains(net_id) {
                // Ses champs repartent en entier quand il sera détaché.
                known.sent = None;
                continue;
            }
            let Some(t) = self.tracked.get(net_id) else {
                continue;
            };
            if !in_snapshot_range(t.position, origin) {
                known.sent = None;
                continue;
            }
            let key = t.key;
            let mut pending = 0u8;
            match known.sent {
                None => pending = allowed,
                Some(sent) => {
                    let changed = [
                        (sent.0, sent.1) != (key.0, key.1),
                        sent.3 != key.3,
                        three_d && sent.2 != key.2,
                        three_d && sent.4 != key.4,
                    ];
                    for (i, c) in changed.iter().enumerate() {
                        if *c {
                            known.fields_left[i] = REDUNDANT_SENDS + 1;
                        }
                        if known.fields_left[i] > 0 {
                            pending |= 1 << i;
                        }
                    }
                }
            }
            // Diviseurs constants (pas de vraie division : appelé pour chaque entité de
            // chaque spectateur).
            let phase = tick.wrapping_add(*net_id);
            let refresh = if t.idle_ticks > crate::priority::DECOR_AFTER_TICKS {
                phase % DECOR_REFRESH_TICKS == 0
            } else {
                phase % REFRESH_TICKS == 0
            };
            if refresh {
                pending = allowed;
            }
            if pending == 0 {
                known.priority = 0.0;
                continue;
            }
            let offset = t.position - my_position;
            let distance_sq = offset.length_squared();
            let layer = view.classify_offset(offset, distance_sq, t.audible);
            let error = known.sent.map_or(4.0, |s| {
                let dx = (key.0 - s.0) as f32 * POSITION_STEP;
                let dy = (key.1 - s.1) as f32 * POSITION_STEP;
                let dh = (key.2 - s.2) as f32 * POSITION_STEP;
                (dx * dx + dy * dy + dh * dh).sqrt() + if pending & !1 != 0 { 0.25 } else { 0.0 }
            });
            // Cadence réduite pour les entités lentes seulement : un véhicule rapide envoyé à
            // 10 Hz laisserait l'interpolation (≈ 100 ms) à court d'échantillons.
            let interval = if error > FAST_ERROR {
                1
            } else {
                layer.interval_ticks_sq(distance_sq)
            };
            // `interval` vaut 1 ou 2 : un tick sur deux selon la parité.
            if known.sent.is_some() && interval > 1 && phase & 1 != 0 {
                continue; // pas son tour : la priorité est gardée
            }
            known.priority += priority_gain_sq(t.importance * layer.weight(), distance_sq, error);
            if pending & crate::protocol::FIELD_POSITION != 0 {
                let qx = zigzag(i32::from(quantize_coord(t.position.x, origin.x)));
                let qy = zigzag(i32::from(quantize_coord(t.position.y, origin.y)));
                max_coord = max_coord.max(qx).max(qy);
            }
            if three_d && pending & crate::protocol::FIELD_HEIGHT != 0 {
                let dh = ((t.height - my_height) / POSITION_STEP).round() as i32;
                height_bits = height_bits.max(bits_needed(zigzag(dh)));
            }
            candidates.push(Candidate {
                priority: known.priority,
                net_id: *net_id,
                fields: pending,
                layer,
            });
        }
        // Estimation du nombre d'entrées qui tiennent, puis ajustement exact après tri.
        let width = bits_needed(max_coord).max(1);
        let budget_bits = entity_budget * 8;
        let mut keep = 0;
        if !candidates.is_empty() && budget_bits > 0 {
            let n = candidates.len();
            let avg_fields: usize = candidates
                .iter()
                .map(|c| delta::entry_bits(c.fields, 1, dimension, width, height_bits))
                .sum::<usize>()
                / n;
            let span = candidates.iter().map(|c| c.net_id).max().unwrap_or(1);
            let mut guess = (budget_bits / avg_fields.max(1)).max(1);
            for _ in 0..2 {
                let id_bits = gamma_len(span / guess.max(1) as u32) as usize;
                guess = (budget_bits / (avg_fields + id_bits).max(1)).max(1);
            }
            keep = guess.min(n);
        }
        let order = |a: &Candidate, b: &Candidate| {
            b.priority
                .total_cmp(&a.priority)
                .then(a.net_id.cmp(&b.net_id))
        };
        if candidates.len() > keep {
            candidates.select_nth_unstable_by(keep, order);
            candidates.truncate(keep);
        }
        // Les moins prioritaires sortent jusqu'à tenir dans le budget.
        let mut bits;
        let mut entities: Vec<SnapshotEntity>;
        loop {
            let tracked = self.tracked;
            entities = candidates
                .iter()
                .filter_map(|c| {
                    let t = tracked.get(&c.net_id)?;
                    Some(SnapshotEntity {
                        net_id: c.net_id,
                        position: t.position,
                        rotation: t.rotation,
                        height: t.height,
                        flags: t.flags,
                        fields: c.fields,
                    })
                })
                .collect();
            entities.sort_unstable_by_key(|e| e.net_id);
            let (b, full) =
                delta::entities_bits_vs_full(&entities, origin, my_height, dimension, allowed);
            bits = b;
            if bits <= budget_bits || candidates.is_empty() {
                detail.field_delta_saved_bits += full.saturating_sub(bits) as u32;
                break;
            }
            candidates.sort_by(order);
            let drop = (candidates.len() / 10).max(1);
            candidates.truncate(candidates.len() - drop);
        }
        for c in &candidates {
            let (Some(known), Some(t)) =
                (viewer.known.get_mut(&c.net_id), self.tracked.get(&c.net_id))
            else {
                continue;
            };
            detail.layer_entities[c.layer.index()] += 1;
            known.priority = 0.0;
            let (key, fields) = (t.key, c.fields);
            let mut sent = known.sent.unwrap_or(key);
            for (i, left) in known.fields_left.iter_mut().enumerate() {
                if fields & (1 << i) != 0 {
                    *left = left.saturating_sub(1);
                }
            }
            if fields & crate::protocol::FIELD_POSITION != 0 {
                (sent.0, sent.1) = (key.0, key.1);
            }
            if fields & crate::protocol::FIELD_ROTATION != 0 {
                sent.3 = key.3;
            }
            if fields & crate::protocol::FIELD_HEIGHT != 0 {
                sent.2 = key.2;
            }
            if fields & crate::protocol::FIELD_FLAGS != 0 {
                sent.4 = key.4;
            }
            known.sent = Some(sent);
        }
        let count = entities.len();
        let raw = delta::encode_delta(&Snapshot {
            dimension,
            tick,
            ack_input: viewer.last_applied,
            origin,
            own: Some(SnapshotEntity {
                net_id: viewer_id,
                position: my_position,
                rotation: my_rotation,
                height: viewer.forgiven().map_or(my_height, |fall| fall.pose.height),
                flags: my_flags,
                fields: allowed,
            }),
            own_fine: my_fine,
            entities,
            control,
        });
        let raw_len = raw.len();
        let wire = if self.compress_snapshots && viewer.zstd_backoff == 0 {
            let wire = codec.pack_unreliable(raw);
            if wire.len() == raw_len {
                viewer.zstd_backoff = ZSTD_BACKOFF_TICKS;
            }
            wire
        } else {
            viewer.zstd_backoff = viewer.zstd_backoff.saturating_sub(1);
            raw
        };
        (wire, raw_len, count, bits.div_ceil(8))
    }

    /// Instantané de la phase 9 (format type 3, budget fixe, priorité par distance) :
    /// gardé pour comparer avant / après (`set_legacy_replication`).
    fn legacy_snapshot(
        &self,
        viewer_id: u32,
        viewer: &mut Viewer,
        my_position: Vec2,
        my_rotation: f32,
        origin: Vec2,
        control: Option<ControlState>,
    ) -> (Vec<u8>, usize, usize, usize) {
        let controlled = control.as_ref().map(|c| c.net_id);
        let near = self.grid.cell_size();
        let tick = self.tick;
        let dimension = self.dimension;
        let (my_height, my_flags) = self
            .tracked
            .get(&viewer_id)
            .map_or((0.0, 0), |t| (t.height, t.flags));
        let my_fine = self.tracked.get(&viewer_id).map_or(Vec3::ZERO, |t| t.fine);
        let mut candidates: Vec<(f32, u32)> = Vec::new();
        for (net_id, known) in &mut viewer.known {
            if *net_id == viewer_id || Some(*net_id) == controlled {
                continue;
            }
            let Some(t) = self.tracked.get(net_id) else {
                continue;
            };
            if !in_snapshot_range(t.position, origin) {
                known.sent = None;
                continue;
            }
            let distance = t.position.distance(my_position);
            let changed = known.sent != Some(t.key);
            let refresh = (tick.wrapping_add(*net_id)) % REFRESH_TICKS == 0;
            if !(changed || known.redundant > 0 || refresh) {
                continue;
            }
            let far_skip = distance > near && (tick.wrapping_add(*net_id)) % 2 != 0;
            if far_skip && known.sent.is_some() {
                continue;
            }
            candidates.push((distance, *net_id));
        }
        // Seuls les plus proches tiennent dans le budget : sélection partielle (O(n)) puis tri
        // de ceux-là seulement, au lieu de trier toute la foule.
        let fits = SNAPSHOT_BUDGET / entry_size_for(1, dimension) + 1;
        let by_distance = |a: &(f32, u32), b: &(f32, u32)| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1));
        if candidates.len() > fits {
            candidates.select_nth_unstable_by(fits, by_distance);
            candidates.truncate(fits);
        }
        candidates.sort_by(by_distance);
        let mut budget = SNAPSHOT_BUDGET;
        let mut entities = Vec::with_capacity(candidates.len());
        for (_, net_id) in candidates {
            let size = entry_size_for(net_id, dimension);
            if size > budget {
                break; // les plus lointains attendent le tick suivant
            }
            budget -= size;
            let (Some(t), Some(known)) = (self.tracked.get(&net_id), viewer.known.get_mut(&net_id))
            else {
                continue;
            };
            if known.sent == Some(t.key) {
                known.redundant = known.redundant.saturating_sub(1);
            } else {
                known.redundant = REDUNDANT_SENDS;
                known.sent = Some(t.key);
            }
            entities.push(SnapshotEntity {
                fields: crate::protocol::FIELDS_ALL,
                net_id,
                position: t.position,
                rotation: t.rotation,
                height: t.height,
                flags: t.flags,
            });
        }
        let count = entities.len();
        let snapshot = Snapshot {
            dimension,
            tick,
            ack_input: viewer.last_applied,
            origin,
            own: Some(SnapshotEntity {
                fields: crate::protocol::FIELDS_ALL,
                net_id: viewer_id,
                position: my_position,
                rotation: my_rotation,
                height: viewer.forgiven().map_or(my_height, |fall| fall.pose.height),
                flags: my_flags,
            }),
            own_fine: my_fine,
            entities,
            control,
        }
        .encode();
        let header = if dimension == SNAPSHOT_DIMENSION_3D {
            SNAPSHOT_HEADER_BYTES_3D + OWN_FINE_BYTES
        } else {
            SNAPSHOT_HEADER_BYTES
        };
        debug_assert!(
            snapshot.len() <= header + SNAPSHOT_BUDGET + 6 + crate::protocol::CONTROL_STATE_MAX
        );
        let len = snapshot.len();
        (snapshot, len, count, len.saturating_sub(header))
    }
}
