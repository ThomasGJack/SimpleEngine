# L'incendie (E2, partie feu)

Prendre une lance (E) donne l'alerte : le chalet s'embrase, puis le feu reprend à 14, 28, 42 et 58 s. La lance arrose devant celui qui la porte, à 8 m au plus. Les bouteilles de gaz se portent aussi : à plus de 9 m du chalet, chacune vaut 100 points. Plus les foyers durent, moins l'équipe marque. Le chalet est perdu après 240 s ou sous 45 % de bois, puis il est rebâti en 15 s.

## Placement

- Sol à y = 0, chalet vers −Z (de z = −2 à −9), entrée côté +Z. Partage le disque de E2 (230, 50) avec la zone `gaz`.
- Ne pas reprendre les entités `essai/…` (ciel, sol, caméra).
- Heure d'essai : 17 h 12. Quatre mâts éclairent la zone la nuit. La zone ne change ni l'heure ni la météo.
- Le dossier est une ressource, chargée avec `--resources demos/dernier-virage/zones`.
- Le jet part vers −Z quand le porteur a un lacet nul : le script lit l'orientation du joueur, pas celle de la zone.

Essai seul : `server --config demos/dernier-virage/zones/feu.seserver --resources demos/dernier-virage/zones`

## Essayé

Serveur du lot 8 (914937d6), 22 décembre 2026, conteneur de 4 cœurs.

- Deux fenêtres, au clavier : marcher, prendre une lance, alerte, arrosage, même affichage chez les deux joueurs.
- Deux clients sans fenêtre, déplacés par le MCP vers les foyers : feu éteint en 66 s, 880 points. Sans arroser, temps avancé à 232 s : chalet perdu, 56 pièces rebâties, deuxième manche lancée.
- Une manche entière n'a pas été gagnée au clavier.
- 20 Hz tenus. Tick moyen de 4 à 9 ms, pire tick 19 ms sans fenêtre et 31 ms avec deux fenêtres sur la même machine. De 2 à 4,5 Ko/s par joueur.

## Construit par le MCP avec

`create_entity`, `matter_apply`, `action_object_add`, `gas_*`, `save_scene`. En jeu : `heat.object`, `heat.spray`, `gas.volume`.

## Défauts et manques du moteur

- **Particules figées en ligne.** Le jet restait dessiné là où il était apparu : le client en ligne n'avançait pas `Tick`. Corrigé dans le lot 8 (301bae43) après signalement.
- **Le lot 7 n'envoie ni `ParticleEmitter` ni `PointLight` aux joueurs** (lu dans le code) : cette zone demande le lot 8.
- **L'eau de `heat.spray` n'est pas dessinée** : le script ajoute un `ParticleEmitter` sur la lance.
- **`heat.object{ id, stop = true }` arrête le script** quand l'objet n'est plus une source : « heat.object : l'entité 99 n'a pas de source de chaleur ». La zone retire `Heat` à la place.
- **Une planche épaisse allumée seule s'éteint aussitôt** : conforme au bois réel. Les reprises se font donc sur des tentures de coton.
- **Script au-dessus de son budget** par moments : « script lent : 4043 µs ce tick pour un budget de 2000 µs ». Moyenne 0,25 à 0,5 ms (`script_budget`).
- Une capture MCP (`screenshot`) d'une scène en feu a dépassé 30 s sur la carte graphique logicielle.

## Pas essayé

Les bouteilles mises à l'abri ou qui éclatent, plus de deux joueurs, une vraie carte graphique, la zone déplacée ou tournée, avec la zone `gaz`.
