# Testeur IA (phase 217)

Un testeur joue seul au jeu ouvert dans l'éditeur, cherche ses défauts et les prouve. Guide pour les créateurs : [Tester son jeu](wiki/Tester-son-jeu.md). Cette page dit comment il marche, ce qu'il ne voit pas, et comment le mesurer.

## Comment il joue

1. **Repérage.** Il cherche quel objet le joueur dirige et ce que fait chaque bouton, en essayant.
2. **Exploration.** Cinq joueurs se relaient : curieux, pressé, maladroit, casseur, et celui qui suit la quête. Ils partagent une archive des endroits atteints ; pour repartir d'un endroit, ils refont les gestes qui y mènent. Le testeur ne se téléporte jamais et n'écrit jamais dans le monde.
3. **Bilan.** Ce qui se voit en comparant les parties : objectif jamais rempli, piège, difficulté, bouton sans effet, partie mal recommencée.
4. **Preuve.** Chaque soupçon est rejoué dans une partie neuve. Il n'entre dans le rapport que s'il revient. Une `.sesession`, une image et une place sur la carte l'accompagnent.

Le testeur lit le monde (positions, scripts, sons demandés, textes) pour reconnaître un défaut, mais n'agit que par les boutons du jeu.

Les parties tournent sans image, côte à côte, sur tous les cœurs sauf un. Rapport, carte, images et parties sont dans `.simpleengine/testeur/` du projet : ce dossier n'entre ni dans le jeu exporté ni dans un projet partagé.

## Ses limites

- Il ne dit pas si le jeu est amusant. Le rapport le rappelle.
- Le temps d'affichage n'est pas mesuré, puisqu'il joue sans image. « Ralentissement » parle des scripts, de la physique et des règles du jeu.
- Un défaut qui demande une longue suite d'actions précises peut lui échapper.
- Il teste la scène de départ, à un seul joueur, et la retrouve quand le jeu la recommence (`scene.restart()`). Dans un autre niveau ouvert par le jeu, il relève encore les erreurs de scripts, mais ne reconnaît plus son héros : ouvrir ce niveau dans l'éditeur et relancer le test.
- Les vingt défauts de l'essai ont été choisis par l'auteur du testeur. Une liste secrète, faite par quelqu'un d'autre, dirait mieux ce qu'il vaut.

## Mesurer

En release, machine au repos :

```
cargo test --release -p editor --test testeur vingt_defauts -- --ignored --nocapture
cargo test --release -p editor --test testeur jeux_intacts -- --ignored --nocapture
cargo test --release -p editor --test testeur neuf_zones_sur_dix -- --ignored --nocapture
```

| Essai | Ce qu'il vérifie | Durée au plus |
|---|---|---|
| `vingt_defauts` | 16 défauts sur 20 dans trois jeux, moins de trois fausses alertes par jeu, défauts reproduits, au moins 10 fois la vitesse réelle | 10 min par jeu |
| `jeux_intacts` | Moins de trois fausses alertes sur cinq jeux du moteur, sans défaut caché | 10 min par jeu |
| `neuf_zones_sur_dix` | 90 % des zones qu'un joueur peut atteindre, calculées à part | selon `SE_SECONDES` |

`SE_SECONDES` change la durée de recherche par jeu (600 par défaut), `SE_JEU` garde un seul jeu (`circuit`, `collecte-3d`…) pour les deux derniers essais. Les essais courts font partie de la suite habituelle : `cargo test -p editor --test testeur`.

## Résultats

Dans un conteneur de 4 cœurs, sans optimisation :

| Mesure | Résultat |
|---|---|
| Défauts cachés retrouvés | 18 ou 19 sur 20 selon les essais, en 75 à 150 secondes par jeu |
| Fausses alertes | aucune sur les jeux piégés, aucune sur les cinq jeux intacts (1 à 4 minutes chacun) |
| Zones visitées en moins de 4 minutes | jeu de plateforme 100 %, jeu 3D 98 %, circuit 76 % |
| Vitesse | 12 à 47 fois la vitesse réelle, selon ce qui tourne à côté |

Sur l'exemple « Survie », le testeur a trouvé un vrai défaut : recommencer ne remettait ni les arbres ni les buissons. Il est corrigé.

Sur le PC fixe (Ryzen 7 9800X3D, 8 cœurs), en release, machine au repos, le 27 décembre 2026 :

| Mesure | Résultat | Demandé |
|---|---|---|
| Défauts cachés retrouvés, 500 secondes par jeu | 18 sur 20 : plateforme 6 sur 7, île 6 sur 7, circuit 6 sur 6 | 16 |
| Fausses alertes sur ces trois jeux | aucune | moins de 3 par jeu |
| Zones visitées | 100 % dans les trois jeux (31, 676 et 2 352 zones), en 26 minutes au total | 90 % en une heure |
| Vitesse | 124 à 299 fois la vitesse réelle | 10 fois |
| Cinq jeux intacts, 300 secondes par jeu | aucun reproche sur plateforme, circuit et attrape-étoiles ; « Survie » et l'île après correction | moins de 3 par jeu |

- Les deux défauts manqués sont des endroits fermés : un puits sans sortie et un cristal enfermé entre quatre murs. D'autres essais, plus courts, ont trouvé le cristal.
- Au premier passage, « Survie » recevait 51 fois « Joueur coincé », et l'île une « Sortie du monde » pour un joueur qui nageait au large. Les deux causes sont corrigées, et ces deux jeux remesurés sans reproche.
- Les vingt défauts et les zones ont été mesurés sur le PC juste avant ces corrections. Avec elles, les vingt défauts ont été rejoués dans le conteneur : 18 sur 20, aucune fausse alerte. Un essai plus court (une minute de recherche) a jugé à tort une pièce hors d'atteinte : laisser au testeur ses dix minutes sur une machine lente.
