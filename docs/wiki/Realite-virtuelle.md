# Réalité virtuelle

Tu sauras lancer une scène 3D dans un casque, l'essayer sans casque, régler le confort et jouer avec des amis restés devant leur écran.

SimpleEngine passe par **OpenXR**, la norme commune des casques de PC : Index et Vive par SteamVR, Quest relié au PC par Meta Quest Link, casques Windows. Le joueur n'installe que le logiciel de son casque.

> [!WARNING]
> Testé avec un casque simulé seulement. L'essai sur un vrai casque reste à faire : ton retour est le bienvenu sur le [Discord](https://discord.gg/WWAdCtxHwz).

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/vr-deux-yeux.jpg" alt="Les images de l'œil gauche et de l'œil droit côte à côte : un village, des cubes à prendre et les mains du joueur" width="760"></p>

## Essayer

Avec un casque branché et allumé, depuis le dossier du moteur :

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

## Avec un Meta Quest 3

Le jeu tourne sur le PC Windows et le casque l'affiche. Il ne s'installe pas dans le casque.

1. Vérifie que ton PC et sa carte graphique sont acceptés : [liste de Meta](https://www.meta.com/help/quest/140991407990979/).
2. Installe l'application Meta Horizon Link (anciennement Meta Quest Link) sur le PC, puis relie le casque par câble USB-C ou par Wi-Fi (Air Link) : [guide de Meta](https://www.meta.com/help/quest/509273027107091/).
3. Dans l'application du PC, ouvre **Settings > General** et choisis Meta comme logiciel **OpenXR** actif. Le nom exact du bouton peut changer d'une version à l'autre.
4. Lance Link dans le casque, puis le jeu sur le PC avec `--vr`.

Autre chemin : l'application Steam Link du casque avec SteamVR sur le PC. Choisis alors SteamVR dans **SteamVR > Settings > OpenXR**.

Si le jeu ne trouve pas le casque, son message dit ce qui manque. Le plus souvent, Link n'est pas lancé ou un autre logiciel OpenXR est actif.

<details>
<summary>À vérifier pendant un essai sur un vrai casque</summary>

- [ ] L'image est nette, à la bonne échelle, et le sol est à la bonne hauteur.
- [ ] Tourner la tête ne fait ni trembler ni traîner l'image.
- [ ] Les mains suivent les manettes ; la poignée prend un cube et fait vibrer la manette.
- [ ] Le stick droit téléporte et tourne par crans.
- [ ] Avec un joueur PC sur le même serveur, chacun voit l'autre et un cube passe de l'un à l'autre.

</details>

## Faire un jeu VR

Dans le fichier `.seproj` :

```toml
vr = true
```

Le jeu démarre dans le casque, et à l'écran si le joueur n'en a pas (`--no-vr` force l'écran).

- **Départ.** Le joueur commence à la caméra de la scène, les pieds sur le sol.
- **Prendre un objet.** Ajoute le composant `Grabbable` à un objet : `{ "reach": 0.4 }` le rend saisissable à 40 cm. Tu peux le demander à l'IA : « rends les outils de l'établi saisissables en VR ».
- **Manettes.** Elles se présentent comme une manette classique. Les actions d'`input.toml` marchent sans changement : voir [Commandes et manettes](Commandes-et-manettes).

## Confort

Crée `xr.toml` dans le dossier des assets. Chaque ligne est facultative :

```toml
version = 1
locomotion = "teleport"   # ou "smooth" : marche continue
snap_turn_degrees = 30.0  # 0 = rotation continue
vignette = 0.6            # resserre l'image pendant un mouvement
seated = false            # jeu assis
dominant_hand = "right"
resolution_scale = 1.0    # 0.8 = plus fluide, 1.2 = plus net
```

La téléportation et la rotation par crans donnent moins souvent la nausée que la marche continue. Garde-les par défaut.

## À plusieurs, avec ou sans casque

```
cargo run --release -p server -- --config assets/immersion.seserver
cargo run --release -p client -- --connect 127.0.0.1:5000 --name Vera --vr
cargo run --release -p client -- --connect 127.0.0.1:5000 --name Paul
```

Tout le monde voit la tête et les mains des joueurs VR. Sur PC, `E` prend l'objet le plus proche, ou donne le sien à une main VR serrée. Le serveur décide de chaque prise.

## Limites

- L'interface du jeu (menus `.seui`, chat) ne s'affiche pas encore dans le casque.
- Les scènes 2D ne s'affichent pas en VR.
- Windows et Linux seulement.

Suite : [Commandes et manettes](Commandes-et-manettes) · [Physique et matières](Physique-et-matieres) · [Performances](Performances)
