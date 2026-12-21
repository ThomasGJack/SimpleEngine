# Rendu 2D et 3D

Le rendu de SimpleEngine repose sur **wgpu** (Vulkan et DirectX 12 sous Windows, Vulkan sous Linux). Il fonctionne sur un GPU intégré récent : la forêt d'un million d'arbres tourne à plus de 60 images par seconde sur une Radeon 780M.

## 2D

- Sprites dessinés **par lots** (des milliers en un seul appel au GPU).
- Filtrage par projet ou par asset : `nearest` (pixel art net) ou `linear` (HD lissé), mélangeables.
- **Tilemaps**, **lumières et ombres 2D**, mode **2.5D** (décor 3D vu de dessus avec des sprites).
- Éditeur **pixel art** intégré (`.sesprite`, `.seanim`, `.sepalette`), import Aseprite.

## 3D

- Modèles **`.glb`** (export direct de Blender), matériaux **PBR**, squelettes animés.
- Pipeline **HDR** : bloom, tonemapping, étalonnage des couleurs (LUT), préréglages.
- **Ombres** en cascades, éclairage global par sondes, reflets, cycle jour/nuit.
- **Géométrie massive** instanciée et niveaux de détail : forêts, foules, villes.
- **Ciel** physique, saisons, 6 météos (clair, nuageux, brouillard, pluie, neige, orage), eau.
- **Styles** : réaliste, toon, peint, PS1.
- Shaders **WGSL** validés hors GPU par `naga` : l'IA peut écrire un shader et vérifier qu'il compile.
- Upscaling (FSR 1) pour les petites cartes graphiques.

## Performance des scènes chargées (Tamis)

- Chaque vue ne dessine que ce qu'elle voit : la caméra, chaque cascade d'ombre, chaque face de lumière et de sonde trient les objets (grille au sol, pyramide de vue). Les objets plus petits qu'un pixel sont écartés. Réglage `culling` (`enabled`, `min_screen_px`, `shadow_min_texels`) dans `RenderSettings`, ou par MCP : `set_render_effect {"effect": "culling", ...}`.
- **Profil de l'image** : temps GPU de chaque passe, temps CPU par étape, objets dessinés et écartés. L'IA le lit avec `get_render_profile` après un `screenshot` pour savoir ce qui coûte dans une scène lente.
- Banc d'essai : `cargo run --release -p se_render --example tamis -- --scene ville` (50 000 objets ; `--no-cull` pour comparer, `--capture` pour mesurer des captures isolées).
- **Ombres en cache** (phase 95) : une carte d'ombre n'est redessinée que si quelque chose a bougé dedans. Les cascades lointaines restent fixes quand la caméra bouge un peu et sont redessinées une image sur `far_cascade_interval` ; les faces des lumières ponctuelles sont redessinées par priorité (`point_faces_per_frame` par image, 0 = sans limite). `set_render_effect {"effect": "shadows", "cache": false}` pour comparer ; le profil compte les cartes redessinées, gardées et différées.
- Attention aux mesures : une capture isolée (`screenshot`) recalcule tout l'éclairage global à chaque fois, elle est bien plus lente qu'une image en jeu.

## Monde ouvert

- **Terrain** sculptable avec grottes, **streaming** par tuiles autour du joueur.
- **Peuplement** automatique (végétation, villes, rues) et **navigation** des PNJ.
- **Construction** par les joueurs (murs, meubles, cultures), **véhicules**.

## Personnages

- Animation avancée : graphes d'animation, IK (pieds qui suivent les marches), retargeting, émotes.
- **Créateur de personnage**, vêtements et **tissu** (cape) simulés.
- **Foules** de 1000 personnages animés, **ragdoll actif** (le personnage se rattrape en tombant).

## Captures

Toute vue peut être capturée en PNG (`screenshot` via MCP), y compris sans fenêtre (`--headless`) : c'est ainsi que l'IA vérifie ce qu'elle a construit.
