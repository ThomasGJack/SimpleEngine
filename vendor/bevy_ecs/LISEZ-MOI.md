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
| `src/storage/table/mod.rs` | Lire un composant par son entité passe par un appel de fonction | Ces quelques instructions sont mises sur place |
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

PC fixe (Ryzen 7 9800X3D, Windows 11, 16 fils), le 28 décembre 2026, même commit (a700f6279) compilé
avec l'original puis avec la copie, passages alternés :

| Mesure | Original | Copie | Écart |
|---|---|---|---|
| 100 systèmes vides pendant 20 ticks, 1 fil | 0,051 ms | 0,051 ms | +1 % |
| 100 systèmes vides pendant 20 ticks, 4 fils | 1,34 ms | 0,21 ms | -84 % |
| 100 systèmes vides pendant 20 ticks, 16 fils | 1,41 ms | 0,21 ms | -85 % |
| Supprimer 1 000 000 d'objets dans le désordre | 142 ms | 127 ms | -11 % |
| `banc_cpu`, ville, 16 fils | 0,734 ms | 0,730 ms | -0,5 % |
| `banc_cpu`, 20 000 piétons, 16 fils | 1,99 ms | 2,03 ms | +1,6 % |
| Tick de Ville RP, 16 fils | 1,85 ms | 1,83 ms | -0,9 % |
| Compilation complète du serveur et des bancs | 403 s | 402 s | -0,4 % |

Neuf parties et Ville RP donnent le même état à chaque tick, à 1, 4 et 16 fils. 41 lignes sur 42
étaient sous la limite de +2 %.

La dernière, lire 1 000 000 d'objets au hasard, était à +4,0 % (40 lancements). La lecture se fait
depuis sur place, sans appel. Mesurée de nouveau le même jour (commit 3d546143e, 100 lancements de
chaque moteur, règle fixée d'avance, un seul essai) : 20,1 ms à 19,2 ms, soit -4,6 %, et aucune des
treize lignes de cet essai au-dessus de +2 %. À lire comme une égalité : la durée change de quelques
pour cent d'une compilation à l'autre, selon la place des données et du code. Pour la même raison,
les 10 % gagnés en écriture à la première mesure ne comptent pas, ils ont disparu à la seconde.

Une ville ne va pas plus vite : son temps part dans les règles du jeu, pas dans l'ECS.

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
