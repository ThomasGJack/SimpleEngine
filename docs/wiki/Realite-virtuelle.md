# Réalité virtuelle

SimpleEngine affiche une scène 3D dans tout casque compatible **OpenXR** : Steam Frame, Index et Vive par SteamVR, Quest par Meta Quest Link, casques Windows. Le joueur n'installe que le logiciel de son casque.

> Testé avec un casque simulé seulement. L'essai sur un vrai casque (Meta Quest 3) reste à faire : vos retours sont les bienvenus.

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

## Essayer avec un Meta Quest 3

Le jeu tourne sur le PC Windows et le casque l'affiche. Il ne s'installe pas dans le casque.

1. Vérifier que le PC et sa carte graphique sont acceptés : [liste de Meta](https://www.meta.com/help/quest/140991407990979/).
2. Installer l'application Meta Horizon Link (ex Meta Quest Link) sur le PC, puis relier le casque par câble USB-C ou par Wi-Fi (Air Link) : [guide de Meta](https://www.meta.com/help/quest/509273027107091/).
3. Dans l'application du PC, ouvrir **Settings > General** et choisir Meta comme runtime **OpenXR** actif. Le nom exact du bouton peut changer d'une version à l'autre.
4. Lancer Link dans le casque, puis le jeu sur le PC avec `--vr`.

Autre chemin : l'application Steam Link du casque avec SteamVR sur le PC. Choisir alors SteamVR dans **SteamVR > Settings > OpenXR**.

Si le jeu ne trouve pas le casque, son message dit ce qui manque : le plus souvent, Link n'est pas lancé ou un autre runtime OpenXR est actif.

À vérifier pendant l'essai :

- [ ] l'image est nette, à la bonne échelle, et le sol est à la bonne hauteur ;
- [ ] tourner la tête ne fait ni trembler ni traîner l'image ;
- [ ] les mains suivent les manettes ; la poignée prend un cube et fait vibrer la manette ;
- [ ] le stick droit téléporte et tourne par crans ;
- [ ] avec un joueur PC sur le même serveur (voir « À plusieurs »), chacun voit l'autre et un cube passe de l'un à l'autre.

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
