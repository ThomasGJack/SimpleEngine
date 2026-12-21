# Réalité virtuelle

SimpleEngine affiche une scène 3D dans tout casque compatible **OpenXR** : Steam Frame, Index et Vive par SteamVR, Quest par Meta Quest Link, casques Windows. Le joueur n'installe que le logiciel de son casque.

> La partie logicielle est testée avec un casque simulé. Les essais sur casque réel sont en cours : vos retours sont les bienvenus.

## Essayer

Dans un casque, branché et allumé :

```
cargo run --release -p client -- assets/scenes/immersion.sescene --vr
```

Sans casque, dans une fenêtre qui montre les deux yeux :

```
cargo run --release -p client -- assets/scenes/immersion.sescene --vr-simulated
```

| Touche (casque simulé) | Effet |
|---|---|
| ZQSD | Stick gauche |
| Flèches | Regarder |
| `T` tenu puis relâché | Viser, puis se téléporter |
| `C` / `V` | Tourner à gauche / à droite |
| `E` / `F` | Serrer la main droite / gauche |
| Maj | Tendre les bras |

`--vr-screenshot image.png` enregistre les deux yeux en quittant, `--vr-no-mirror` retire la fenêtre du PC.

## Faire un jeu VR

Dans le fichier `.seproj` :

```toml
vr = true
```

Le jeu démarre dans le casque, et à l'écran si le joueur n'en a pas (`--no-vr` force l'écran).

- **Départ :** le joueur commence à la caméra de la scène, les pieds sur le sol.
- **Prendre un objet :** ajouter le composant `Grabbable` (`{"reach": 0.4}`) à un objet.
- **Manettes :** elles se présentent comme une manette classique. Les actions d'`input.toml` marchent sans changement.

## Confort

Fichier `xr.toml` dans le dossier des assets (tout est optionnel) :

```toml
version = 1
locomotion = "teleport"   # ou "smooth" : marche continue
snap_turn_degrees = 30.0  # 0 = rotation continue
vignette = 0.6            # resserre l'image pendant un mouvement
seated = false            # jeu assis
dominant_hand = "right"
resolution_scale = 1.0    # 0.8 = plus fluide, 1.2 = plus net
```

## À plusieurs, avec ou sans casque

```
cargo run --release -p server -- --config assets/immersion.seserver
cargo run --release -p client -- --connect 127.0.0.1:5000 --name Vera --vr
cargo run --release -p client -- --connect 127.0.0.1:5000 --name Paul
```

Tout le monde voit la tête et les mains des joueurs VR. Sur PC, `E` prend l'objet le plus proche, ou donne le sien à une main VR serrée. Le serveur décide de chaque prise.

## Limites actuelles

- L'interface du jeu (menus `.seui`, chat) ne s'affiche pas encore dans le casque.
- Les scènes 2D ne s'affichent pas en VR.
- Windows et Linux seulement.
