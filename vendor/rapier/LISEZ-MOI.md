# Rapier pour SimpleEngine

Copie de [Rapier](https://github.com/dimforge/rapier) 0.36.1 (Dimforge, licence Apache 2.0, voir
[`LICENSE`](LICENSE)), avec des corrections pour les grands mondes. `src/` sert aux deux paquets,
`rapier2d` et `rapier3d-f64` (3D en double précision, phase 113), comme dans le dépôt d'origine ;
`[patch.crates-io]` du `Cargo.toml` principal les substitue à ceux de crates.io.

Règle : le résultat de la simulation reste identique, au bit près, à celui de Rapier 0.36.1. Seul
le temps de calcul change. Trois exceptions, voulues et mesurées : la résolution des contacts en 3D, les
corps mous et le vol des corps libres en 3D, décrites plus bas. Chaque endroit modifié porte un commentaire « SimpleEngine ».

## Ce qui change

| Fichier | Avant | Maintenant |
|---|---|---|
| `src/data/graph.rs` | Ajouter ou retirer une paire parcourait toutes les paires du sol, donc tous les objets du monde | On parcourt les paires des deux objets à la fois et on s'arrête à la plus courte liste |
| `src/geometry/narrow_phase/mod.rs` | La liste des paires à revoir se faisait sur un seul fil, puis se triait | Chaque fil parcourt une partie des corps éveillés, et un tableau de bits remplace le tri |
| `src/pipeline/physics_pipeline/substep.rs` | Une plateforme mobile faisait relire tous les objets du monde à chaque pas dès qu'un objet allait vite | La liste des décors fixes n'est refaite que si un décor fixe change |
| `src/pipeline/collision_pipeline.rs`, `src/pipeline/physics_world.rs` | `PhysicsWorld::detect_collisions`, appelé entre deux pas, avalait les changements sans prévenir les îlots : corps déplacé jamais réveillé, contact retiré resté lié | Les îlots et les articulations suivent, comme pendant un vrai pas (`step` ne change pas) |
| `src/geometry/narrow_phase/contacts.rs`, `src/data/arena.rs` | Chaque paire attendait que la mémoire lui apporte ses deux objets | Les objets des paires suivantes sont demandés d'avance : environ 10 % de temps en moins par pas |
| `src/geometry/broad_phase_bvh/`, `src/pipeline/physics_pipeline/solve.rs` | Les paires qui apparaissent ou disparaissent étaient notées deux fois à la suite, par la recherche des voisins puis par celle des contacts | Les deux carnets se remplissent en même temps |
| `src/pipeline/physics_pipeline/mod.rs`, `solve.rs` | Un pas attendait que la remise en ordre de son arbre passe sur un autre fil : plusieurs mondes sur la même réserve de fils s'attendaient pour toujours | Si aucun fil ne l'a commencée, le pas la fait lui-même |
| `src/geometry/narrow_phase/pair_management.rs`, `src/geometry/interaction_graph.rs` | Chaque paire ajoutée ou retirée était cherchée sur un seul fil | Tous les fils les cherchent d'avance ; une place qui a bougé depuis est revérifiée |
| `src/dynamics/island_manager/manager.rs` | Un corps rendu fixe restait dans la liste des corps éveillés, donc parcouru à chaque pas pour toujours | Il en sort aussitôt : un tas de gravats posé ne coûte plus rien |
| `src/geometry/collider.rs`, `src/dynamics/ccd/sweeps.rs` | La boîte d'un polyèdre était refaite pour chacun de ses voisins, et sa masse à chaque passe de collision continue | Le collisionneur garde les deux tant que sa forme et sa pose ne changent pas ; `ColliderBuilder::unit_mass` les reçoit déjà calculées |
| `src/dynamics/solver/staged_island_solver/` | Les couleurs de peu de contacts se résolvaient sur un seul fil, à chaque passe | Elles se partagent à partir de 8 paquets, dans le même ordre |
| `src/dynamics/solver/staged_island_solver/`, `src/dynamics/solver/solver_body.rs` | À chaque pas, un seul fil relisait tous les contacts pour les compter et remettait à zéro des tampons aussitôt réécrits | Les fils comptent les contacts en les préparant, et les tampons réécrits ne sont plus effacés |
| `src/dynamics/solver/staged_island_solver/{mod,init,joints,solve}.rs` | Les articulations à moteur, toutes celles d'un ragdoll, n'entrent dans aucun paquet : un seul fil les résolvait pendant que les autres attendaient | `split_joint_lots` les range par lots qui ne partagent aucun corps mobile, dans le même ordre ; les fils se partagent les lots. Même résultat au bit près |
| `src/dynamics/solver/contact_constraint/contact_with_twist_friction.rs` | Le frottement total d'un appui n'était rendu nulle part : la force au sol ne pouvait pas se mesurer | Il est écrit dans `tangent_impulse`, resté inutilisé avec ce frottement (le résultat des chocs ne change pas) |
| `src/pipeline/physics_pipeline/glide.rs`, `src/geometry/broad_phase_bvh/`, `src/pipeline/physics_world.rs` | Des corps cinématiques seuls éveillés coûtaient un pas entier : solveur, arbres, îlots | `PhysicsWorld::glide` les pose à leur place s'ils n'approchent de rien qu'ils pourraient toucher ; sinon il ne change rien et demande un vrai pas |

## Contacts 3D : positions en 64 bits, efforts en 32 bits

En double précision, un vecteur du processeur porte moitié moins de nombres, et la physique 3D
coûtait 39 % de plus qu'en simple précision. Or seules les positions ont besoin de 64 bits. Avec le
modèle de frottement par défaut (`FrictionModel::Simplified`), les contacts sont donc résolus en
32 bits, quatre à la fois, dans un repère centré sur l'un des deux corps : les nombres y restent
petits, donc précis, à 100 km du centre du monde comme au centre. Les positions, les vitesses
gardées d'un pas à l'autre, la recherche des contacts et les articulations restent en 64 bits. Le
surcoût passe de 39 % à environ 19 %.

- `src/utils/solver_simd.rs` : les types de ce calcul (`SolverReal`, `SolverSimd`). En 2D et en
  simple précision, ce sont les types d'origine : rien n'y change.
- `src/utils/` : les mêmes opérations que pour les autres types, pour ces vecteurs.
- `src/dynamics/solver/solver_body.rs` : lecture des corps dans le repère du contact, écriture des
  vitesses.
- `src/dynamics/solver/contact_constraint/contact_with_twist_friction.rs` : le calcul lui-même.

Le résultat ne dépend toujours pas du nombre de fils. Il diffère de l'original par les arrondis.

## Corps mous : ne recalculer que ce qui a changé

Un corps mou recalculait à chaque sous-pas sa matrice de rigidité et sa factorisation, même
immobile. Le calcul suit maintenant une **marge** choisie par corps (`SoftBody::set_elastic_slack`,
en radian ou en déformation relative) :

- **la matrice est gardée dans le repère du corps qui tourne** : une balle qui roule sans se
  déformer garde la sienne ;
- **chaque cellule garde sa droite** (`f = l − K d`) : elle n'est recalculée exactement que quand
  elle a changé de plus que la marge depuis son dernier calcul exact. L'erreur est du second ordre ;
- **la matrice et sa factorisation** servent tant qu'aucune cellule n'a changé de plus de
  `max(0,005, marge × 10/3)`.

Plusieurs corps se répartissent mieux entre les fils :

- **un corps mou qui ne touche rien de mobile est résolu en entier par un seul fil**
  (`SolveGroup::solo`) : les autres n'attendent plus à chaque étape de chaque sous-pas ;
- **ces corps mous et le reste du monde avancent côte à côte** (`solve_lone_groups`, `solo_sync`) : le
  fil 0 commence aussitôt les personnages et les caisses, les autres prennent les corps mous puis le
  rejoignent. Avant, tous attendaient le corps mou le plus long. Le résultat est le même au bit près ;
- la préparation des systèmes et la mise à jour des formes de contact se font corps par corps, côte à
  côte.

Un choc demande jusqu'à quatre sous-pas de plus : `SoftBody::set_impact_substeps` en borne le nombre
par corps, pour les niveaux de détail les plus grossiers. `extra_substeps` et `is_touching` disent ce
que le dernier pas a réclamé, et donc ce que le corps coûte.

Avec une marge nulle (la valeur par défaut), les forces restent exactes à chaque sous-pas. La marge
est choisie par le détail variable (`crates/destruction/src/soft.rs`). L'idée de ne pas recalculer ce
qui bouge comme un solide est aussi celle de « Adaptive Rigidification of Elastic Solids »
(Mercier-Aubin et al., 2022) ; la matière est celle de « Stable Neo-Hookean Flesh Simulation »
(Smith et al., 2018).

- `src/dynamics/solver/soft_fem/system/` : matrice, droites (`soft_fem_system_lines.rs`),
  factorisation et réponses gardées.
- `src/dynamics/solver/soft_fem/soft_fem_skyline.rs` : factorisation et résolutions en simple
  précision quand les pivots le permettent (rapport au carré sous 1e5), huit points à la fois. AVX2
  sert s'il existe, avec les mêmes opérations dans le même ordre : le résultat est le même sans lui.
- `src/dynamics/solver/soft_constraint/narrow.rs` et `soft_contact.rs` : réponses des contacts en
  simple précision, additionnées une seule fois par paquet de contacts.
- `system/soft_fem_system_assemble.rs` et `soft_fem_sparse.rs` : la matrice et son produit se calculent
  par colonnes entières, avec AVX2 s'il existe, dans le même ordre : résultat identique.
- `soft_contact.rs` : un contact dont la poussée ne change pas ne touche plus à tout le corps, et les
  deux sens du frottement s'ajoutent en un seul passage.
- `src/dynamics/soft_body/soft_body_shape_matching.rs` : rotation d'une cellule par la méthode de
  Newton, deux ou trois passages au lieu de huit.
- `src/dynamics/soft_body/soft_body_accessors.rs` : lecture de la charge des contacts, marge.

## Corps mous : même résultat avec plusieurs fils

Défaut de la version d'origine : les paquets de contacts étaient répartis entre les fils avant de
savoir qu'une poussée sur un corps mou bouge tous ses points. Deux paquets qui poussaient le même
corps étaient donc résolus en même temps, et un tas de corps mous donnait un résultat différent à
chaque lancement. `chunk_contacts` est maintenant appelé après `plan_responses`
(`src/dynamics/solver/staged_island_solver/init.rs`). Le test `detail` de `se_destruction` compare
1, 2, 5 et 16 fils bit pour bit.

## Vol exact d'un corps libre (3D)

Le solveur avance la vitesse, puis la position avec cette nouvelle vitesse : un corps en vol prenait
un retard d'un demi-sous-pas interne. Quand ni contact ni articulation n'a changé sa vitesse (à 1 %
près de l'effet de la gravité), sa position avance maintenant à la vitesse moyenne du sous-pas. Sous
une force constante, la parabole est exacte. Les particules des corps mous ne sont pas concernées.

- `src/dynamics/solver/velocity_solver.rs`, `staged_island_solver/helpers.rs` : vitesse qu'aurait
  chaque corps sans contact (`free_linvels`).
- `src/dynamics/solver/staged_island_solver/worker.rs` : comparaison et avance de la position.

## Solveur maison branché sur les contacts (phase 174)

`IntegrationParameters::grouped_solver` choisit le solveur de `crates/solver` ; faux par défaut, et alors rien
ne change. Seule la 3D est concernée, avec la feature `grouped-solver`.

- `src/dynamics/solver/grouped_solver.rs` : réunit les îlots, les lit, les résout chacun sur un fil et
  écrit le résultat.
- `src/dynamics/solver/mod.rs`, `solver_contact_graph.rs`, `src/pipeline/physics_pipeline/solve.rs` :
  aiguillage ; les îlots avec corps mous, articulations réduites ou cônes restent à Rapier.
- `src/dynamics/rigid_body_components.rs` : axe des corps ronds, trouvé avec leur masse.

- `src/dynamics/joint/generic_joint.rs` : `staged`, une articulation dont le groupe reste à Rapier (muscles des
  ragdolls et des créatures, réglés avec lui).

Avec ce solveur, la collision continue (`src/dynamics/ccd/`) passe les paires déjà en contact ce pas-ci :
leur écart est tenu pendant tout le pas. Les corps laissés à Rapier restent surveillés comme d'habitude
(`RigidBodyCcd::contacts_held`). Les maillages, les formes composées et les capteurs restent balayés.

Pour les deux solveurs, sans changer un résultat : les paires retirées libèrent leurs contacts sur tous les
fils (`release`), et les listes de paires demandent leur mémoire à l'avance (`register_pairs`,
`apply_pair_transitions`).

Objets mous (phase 184) :

- `src/geometry/narrow_phase/contacts.rs` : les paires qui touchent une surface molle passent d'abord et
  sont distribuées une par une entre les fils ; les autres restent par lots de 64.
- `soft_fem/soft_fem_skyline.rs` : `solve_rows` lit ensemble les lignes d'une même particule
  (`particle_rows`, `dots`, `subtract_rows`). Des boucles et non des fermetures : le compilateur peut
  laisser une fermeture à part, sans les instructions AVX2 de la fonction qui l'appelle.
- `soft_fem/system/soft_fem_system_assemble.rs` : `KEPT_ON_LINES`, écart d'une cellule au-delà duquel la
  matrice est refaite.
- `soft_body/soft_body_shape_matching.rs` : `extract_rotation` s'arrête après un pas de Newton minuscule.

Deux défauts de la version d'origine, corrigés pour les deux solveurs :

- `src/dynamics/island_manager/manager.rs` : retirer beaucoup de corps avant le premier pas arrêtait
  tout (indice hors du tableau), car les îlots venaient d'être renumérotés.
- `src/pipeline/physics_world.rs` : `detect_collisions` gardait une liste de décors fixes périmée.

## Changer de version

1. Remplacer `src/` par celui de la nouvelle version de `rapier3d-f64` sur crates.io (le même dans
   les deux paquets) et reporter les dépendances dans les deux `Cargo.toml`.
2. Reprendre les modifications ci-dessus, si la nouvelle version ne les contient pas.
3. Lancer les tests d'origine sur cette copie : copier `tests/` et les `[dev-dependencies]` du
   paquet de crates.io dans un dossier à part, puis `cargo test --features
   parallel,enhanced-determinism`. Pour `rapier3d-f64`, partir des tests de `rapier3d` et y
   remplacer `f32` par `f64` ; seul `simd_backend_determinism` échoue alors, car il compare à une
   empreinte calculée en simple précision.
4. Lancer `cargo test -p se_physics` et `cargo run --release -p se_physics --example banc_physique`.
