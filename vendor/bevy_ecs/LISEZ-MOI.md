# bevy_ecs pour SimpleEngine

Copie de [bevy_ecs](https://github.com/bevyengine/bevy) 0.20.1, écrit par les contributeurs de
Bevy (licence MIT ou Apache 2.0, voir [`LICENSE-MIT`](LICENSE-MIT) et
[`LICENSE-APACHE`](LICENSE-APACHE)), avec les améliorations ci-dessous. Seul `crates/ecs` en dépend,
par son chemin ; le reste du moteur écrit `se_ecs`.

Règle : même résultat que l'original pour le jeu, bit pour bit, quel que soit le nombre de fils. Seul
le temps de calcul change. Chaque endroit modifié porte un commentaire « SimpleEngine ».

## Ce qui change

| Fichier | Avant | Maintenant |
|---|---|---|
| `src/schedule/executor/multi_threaded.rs` | Chaque système devient une tâche confiée à un autre fil, même s'il ne dure rien ; le réveil de ce fil coûte bien plus que le système | Chaque fil prend lui-même le prochain système prêt. Le fil appelant suffit tant que les systèmes sont courts ; il demande de l'aide quand plusieurs systèmes longs (plus de 30 µs) peuvent tourner ensemble, ou quand les courts font assez de travail. La durée retenue est celle des derniers passages |
| `src/world/entity_access/world_mut.rs`, `src/storage/prefetch.rs` et les `prefetch` de `storage`, `archetype` et `entity` | Supprimer un objet attend plusieurs lectures en mémoire, l'une après l'autre | Au-delà de 16 384 objets de même composition, ces lectures sont demandées ensemble, dès le début (processeurs x86-64 ; sans effet ailleurs) |
| `src/schedule/executor/launch_cost.rs` | Rien ne dit ce que coûte l'ECS autour des systèmes | `measure_launch_cost` le mesure à la demande ; `get_tick_profile` (MCP) le rend |

Ce que le nouveau répartiteur garde : un système attend ses prédécesseurs, deux systèmes en conflit
ne tournent jamais ensemble, un système exclusif ou `!Send` reste sur le fil appelant, une panne
remonte de la même façon. Ce qu'il ne promet pas : que deux systèmes sans conflit tournent *en même
temps*. Un système ne doit donc jamais en attendre un autre (barrière, canal) ; aucun ne le fait
dans SimpleEngine.

## `unsafe` ajouté

Un seul endroit, `prefetch.rs` : demander une ligne de mémoire d'avance ne lit rien du point de vue
du programme et ne peut pas échouer. Le répartiteur récrit garde les mêmes accès au monde que
l'original ; chacun dit pourquoi il est sûr.

## Ce qui est retiré

- `src/reflect/`, les exemples, et les dépendances facultatives `bevy_reflect`, `serde`, `tracing`
  et `subsecond` : SimpleEngine ne s'en sert pas. Le moteur compile cinq paquets de moins.
  `bevy_reflect` ne sert plus qu'aux essais de la copie.
- `rustfmt.toml` garde le style de Bevy, pour comparer ligne à ligne.
- Le code qui dépend de ces fonctions reste en place, jamais compilé, pour comparer facilement avec
  une nouvelle version de l'original.

`bevy_ptr`, `bevy_utils`, `bevy_platform`, `bevy_tasks` et `bevy_ecs_macros` viennent toujours de
crates.io, sans changement.

## Mesures

Machine de 4 cœurs dans le nuage, le 25 décembre 2026, passages alternés entre l'original et la
copie. À refaire sur le PC fixe avant la livraison.

| Mesure | Original | Copie | Écart |
|---|---|---|---|
| 100 systèmes vides pendant 20 ticks, 2 fils | 10,8 ms | 0,34 ms | -97 % |
| 100 systèmes vides pendant 20 ticks, 4 fils | 12,6 ms | 0,32 ms | -97 % |
| Supprimer 1 000 000 d'objets dans le désordre | 433 ms | 349 ms | -19 % |
| Supprimer 100 000 objets dans le désordre | 23,8 ms | 19,8 ms | -17 % |
| Ville RP, 4 fils : ce qu'ajoute au tick le lancement en parallèle | 34 à 38 % | environ 1 % | |
| Tick de Ville RP et de `banc_cpu`, réglage automatique | | | dans le bruit |

Les autres lignes de `banc_ecs` restent dans le bruit de mesure. Le tick de Ville RP ne raccourcit
pas : ses systèmes les plus longs dépendent les uns des autres, et le réglage automatique les lançait
déjà l'un après l'autre.

## Essayer

```
cd vendor/bevy_ecs
cargo test --lib --features std,debug,bevy_debug_stepping,multi_threaded
```

998 essais : ceux de l'original, plus trois des nôtres. Puis `scripts/mesures-ecs.ps1`, qui compare
l'original et la copie sur le même commit : compilation, vitesse, et même résultat à 1, 4 et 16 fils.

## Mettre à jour

Lire le journal de la nouvelle version, copier `src/` (sans `reflect/`) et les licences, reporter les
dépendances dans `Cargo.toml`, refaire les modifications du tableau, puis lancer tout ce qui est
ci-dessus. Les corrections utiles de l'original se reprennent même sans changer de version.
