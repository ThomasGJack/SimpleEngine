# Interface et caméras : constats

## Ce qui manquait au moteur, ajouté dans le lot 8

- Caméra du joueur : `PlayerCamera`, vues à pied et en véhicule, accident au ralenti, options `options.camera.*`. Avant, la caméra en ligne avait un décalage fixe et traversait les murs.
- Menu en ligne : pseudo, adresse, héberger, message d'échec (`player.name`, `online.*`, actions `host`, `online`, `menu`).
- Garage : `race.car`, `race.color`, vérifiés par le serveur en ligne.
- Écrans : cadran rond `gauge`, condition `visible_if`, valeurs `Joueur local.PlayerHud`, touches `Touches.<action>`, écrans ouverts d'office (`hud`, `joueurs`, `pause`, `aide_touches`).
- Vue de course : une tribune ne cache plus la caméra à côté d'elle, seulement là où elle est construite.

## Ajouté dans `feat/carte-de-course` (après le gel du lot 8)

- Mini-carte des courses : route, ligne de départ et adversaires, en solo et en ligne.
- En ligne, les compteurs de la carte libre ne restent plus par-dessus ceux de la course.
- Les voitures de l'ordinateur contournent un joueur qui ne démarre pas. Avant, elles attendaient toutes derrière lui, en solo comme en ligne.

## Ce qui manque encore

- « Héberger » lance toujours la course (`[multiplayer] server`). La carte libre s'héberge avec `HEBERGER.bat` : elle a besoin de `--resources zones`, que le menu ne sait pas passer.
- Le menu ne demande pas le mot de passe d'un serveur protégé : `REJOINDRE.bat` le fait.
- Sur la carte libre, les touches sont fixes : l'écran Contrôles ne change que celles de la course.
- Chrono de la carte libre : seul le meilleur tour est affiché, pas le tour en cours.
- Le test `server --test course` dépasse parfois sa limite de correction (0,9 à 1,35 m pour 0,8 m) sur la machine de développement sans carte graphique, avec ou sans ce travail.
