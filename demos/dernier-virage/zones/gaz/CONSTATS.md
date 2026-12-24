# L'atelier gaz : fiche et constats

## Le jeu

La manette jaune ouvre le gaz. Pendant 90 secondes, les vannes rouges lâchent l'une après
l'autre, puis par deux. E referme une vanne. E sur une manette bleue lance un ventilateur, qui
s'arrête seul au bout de 10 secondes. Une flamme brûle au milieu : dès que l'air contient 1,7 %
de propane, l'atelier explose. Il est reconstruit 12 secondes plus tard.

Le moteur calcule la pression des bouteilles, le débit des fuites, le mélange avec l'air,
l'allumage par la flamme, l'onde de choc et les murs brisés. Le script n'écrit aucune explosion.

## Placement (E2, avec la zone du feu)

- Emprise : 12 m sur 13 m autour de l'atelier, règles dans un carré de 34 m de côté. Entrée côté +Z.
  Les cibles sont vers −Z, dans le champ de la caméra en ligne.
- Déplacer ou tourner toutes les entités `gaz/…` ensemble. Aucune position n'est écrite dans le
  script.
- Retirer `essai/ciel`, `essai/sol` et `essai/camera`, qui ne servent qu'à l'essai seul.
- L'heure et le vent sont partagés : la zone est réglée pour 17 h 54, elle est plus belle le soir.
- Le dossier est une ressource : `--resources demos/dernier-virage/zones`.
- Seule depuis la racine : `server --config demos/dernier-virage/zones/gaz.seserver --resources demos/dernier-virage/zones`.
- Lot 8 nécessaire en ligne pour voir le nuage des fuites, la flamme et les lampes.

## Ce qui marche

- `gas_volume` (`kind = "room"`, `"tank"`), `gas_link` (fuite, ouverture, ventilateur par `pump`) et
  `gas.link` / `gas.volume` en Luau : tout se règle en jeu.
- Une flamme de `fire_create` posée dans le volume allume seule le mélange, au bon moment.
- L'explosion brise les murs de `destruction_object` et `destruction.object({ repair = true })` les
  relève. `gas_state` donne l'énergie, l'équivalent TNT et la surpression sur chaque objet.
- `gas.volume({ gas = "air", pressure = 0 })` répare la pièce éclatée et la remplit d'air pur.

## Ce qui casse

- **`GasLink` perd ses volumes au chargement d'une scène.** `save_scene` écrit `from` et `to` avec les
  numéros du moment ; au chargement les entités changent de numéro, pas ces champs. `gas_state` dit
  alors : « ouverture 45 : le volume 1158 n'existe pas ou n'a pas de composant « GasVolume » », et
  aucun gaz ne passe. Cause lue dans le code : `crates/ecs/src/registry.rs` déclare
  `link_entities("Cable", …)` mais rien pour `GasLink`, ni pour `GasPiston.chamber`. En attendant,
  `plug_all()` dans `server/main.luau` rebranche les tuyaux par leur nom.
- **Un feu ou une explosion reste figé chez un joueur en ligne.** La boule de feu garde la même
  forme sur les douze images prises en 14 s, jusqu'à ce que le serveur la retire (30 s). Les débris,
  eux, bougent. Cause probable, lue dans le code : `effect_time` (`crates/core/src/effects.rs`) et
  l'image 3D prennent le temps dans `Tick`, qui n'avance pas dans le client en ligne (son journal
  affiche « tick 0 »). Les effets de `ParticleEmitter` ne sont pas touchés.
- **Pic au moment de l'explosion** : un tick de 440 à 530 ms pour 19 murs et vitres brisés à la fois.
- **L'onde de choc ne bouge pas les joueurs** : deux joueurs à 5 m de l'explosion restent debout à
  leur place, alors que `gas_state` donne plus de 60 kPa à cette distance.
- Un objet brisé perd son composant `Breakable`, donc
  `world.query("Breakable")` ne le trouve plus au moment de le réparer. Chercher par le nom.
- « script lent » : 2 à 6 ms pour un budget de 2 ms, surtout sur une machine chargée.

## Ce qui manque

- Le gaz se mélange d'un coup dans tout le volume : pas de nappe de propane au sol, pas de zone
  plus dangereuse près d'une fuite.
- Le nuage blanc des fuites est un effet du script : `GasLink` ne dessine rien.

## Mesures

Lot 8 (914937d6), deux joueurs dans deux vraies fenêtres, au clavier, conteneur de 4 cœurs sans
carte graphique :

| | Fréquence | Tick moyen | Tick le plus long | Par joueur |
|---|---|---|---|---|
| Garde gagnée (90 s, 96 % du seuil à la fin) | 20 Hz | 5,4 à 6,4 ms | 27 ms | 3 à 5,6 Ko/s |
| Garde perdue | 20 Hz | 6 à 7,4 ms | 22 ms avant l'explosion | 3 à 4,7 Ko/s |
| Les 5 s après l'explosion | 18,3 Hz | 12 à 24 ms | 468 ms | 6 à 13 Ko/s |

L'explosion mesurée par `gas_state` : 16,7 MJ, soit 3,6 kg de TNT. Sans personne, l'atelier
explose après 41 s. La remise en état des 20 murs est vérifiée par `destruction_state`.

## Enseigne

L'écran `ui/atelier_gaz.seui` de l'enseigne est dans `zones/ui/` : à copier dans le dossier `ui/` des assets du jeu assemblé. Sans lui, l'enseigne reste sans texte. Les flammes et la fumée figées en ligne (défaut 2) sont corrigées dans le lot 8 (301bae43), pas réessayé dans cette zone.
