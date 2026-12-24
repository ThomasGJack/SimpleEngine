# Constats : « Le port »

Hors-bord, voilier et petit sous-marin modélisés avec Blender (environ 10 000 triangles chacun), scène construite par MCP avec `outils/port.py`. Chaque ligne a été vue à l'exécution, sur la tête du lot 8.

## Jouer

Prendre un bateau (F) au ponton lance une partie de cinq minutes, « Le trésor englouti » : six coffres à ramener au quai.

- **Hors-bord et voilier** : passer près d'un coffre qui flotte le hisse à bord, deux au plus.
- **Sous-marin** : Ctrl pour plonger, Maj pour remonter. S'approcher d'un coffre du fond lui accroche un ballon, qui le remonte. Il vaut trois points.
- Un coffre compte quand le bateau s'approche du quai, entre les deux pontons.

Essai seul, depuis la racine du dépôt : `server --config demos/dernier-virage/zones/port.seserver --resources demos/dernier-virage/zones`, puis `client --connect 127.0.0.1:5016 --assets demos/dernier-virage/assets`.

## Assembler

- La zone occupe 166 × 116 m autour de `port/origine` ; quai à y = 0, eau à y = -0,9, fond à y = -12. Emplacement proposé : (-380, 260).
- Le terrain doit être plat à 0 autour et creusé à -13 sous le bassin (x de -78 à 78, z de -42 à 62).
- Ne pas reprendre les entités `essai/…` ni `port/essai_…` : elles ne servent qu'à l'essai seul.
- La place d'amarrage d'un bateau est celle qu'il a au démarrage : il suit la zone si elle est déplacée ou tournée.

## Vérifié sur un vrai serveur avec deux joueurs simulés

Marcher sur les pontons, passer de l'un à l'autre par le quai, monter à bord, conduire, hisser deux coffres, les livrer, plonger, accrocher un ballon au fond. Pour la livraison, le bateau a été posé près du quai par l'essai : le pilote automatique ne savait pas y rentrer seul. Voilier, zone tournée et fin de partie : pas essayés en ligne.

## Défauts du moteur

| Constat | Suite |
|---|---|
| `vehicle_design` ne permettait pas de donner son propre `.glb` | Corrigé, lot 8 (`model`) |
| Eau noire et pointillés là où le fond sort de l'image | Corrigé, lot 8 |
| Taches d'écume sur un clapot de 5 cm | Corrigé, lot 8 |
| Un sous-marin en plongée blanchissait la surface ; sillage en bande toute blanche | Corrigé, lot 8 |
| Un bateau vide dérive au vent : il n'existe pas d'amarre | Contourné : le script le retient à sa place |
| Moteur à fond contre un quai, un hors-bord peut chavirer en une dizaine de secondes | Contourné : ramené au ponton après 5 s |
| Un bateau lancé peut monter sur un quai de moins d'un mètre et y rester | Contourné, de même |
| L'hélice, le safran et les voiles d'un modèle Blender ne bougent pas | À faire |
| Le sonar n'entend que les véhicules, pas un coffre | Contourné : le script donne la distance et la direction |
| À l'arrivée d'un joueur, l'eau s'affiche après le reste du décor | À faire |
