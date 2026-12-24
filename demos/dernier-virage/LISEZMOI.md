# Dernier Virage

Démo multijoueur de SimpleEngine : trois voitures modélisées dans Blender, une route de montagne, une course à six.
Le plus simple sous Windows : double-cliquer sur `JOUER.bat` (course).

À la main, depuis ce dossier, avec les programmes compilés dans le `PATH` :

```
server --config assets/course.seserver --bind 127.0.0.1
client --connect 127.0.0.1:5000 --name Joueur1 --assets assets
```

Relancer la seconde commande avec un autre nom pour ajouter un joueur. Les places libres sont tenues par l'IA.
Refaire une voiture : `blender --background --factory-startup --python blender/voitures.py -- orvane <dossier>`. Contrôler : `python blender/controle.py <dossier>`. Voir : `blender --background --factory-startup --python blender/apercu.py -- orvane <dossier> [vue …]`.
Voir aussi `CONCEPT.md`, `CONVENTIONS.md` et `CONSTATS.md`.

## La carte libre

`JOUER.bat`, puis 2. Souris pour regarder, F pour monter dans un véhicule, E pour agir. Départ au parking, au centre ; x vers l'est, z vers le sud.

| Lieu (x, z) | Pour commencer |
|---|---|
| Casse (130, 50) | E sur un levier rouge |
| Atelier gaz (185, 50) | E sur la manette jaune |
| Chalet en feu (230, 50) | Prendre une lance (E) |
| Hameau électrique (330, 50) | E sur la manette jaune de la centrale |
| Marché et son voleur (−110, 50) | E sur la cloche |
| Soufflerie (−210, 50) | E sur un levier |
| Maison des sons (−310, 50) | E sur le levier de départ |
| Ferme des saisons (60, −170) | E sur la cloche |
| Barrage (−60, −230) | E sur le levier rouge |
| Aérodrome (0, 200) | F près d'un avion ou d'un hélicoptère |
| Port (−380, 260) | F près d'un bateau |
| Chrono, départ sous l'arche (20, −60) | Passer les sept portes en voiture |

Refaire la carte, moteur lancé avec son MCP (voir `outils/client_mcp.py`) : `python outils/decorer.py`, puis `python outils/assembler.py`, qui écrit `assets/scenes/demo.sescene` et `assets/demo.seserver`.
