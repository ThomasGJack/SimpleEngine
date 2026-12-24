# L'installeur et l'accueil de SimpleEngine

L'installeur officiel de SimpleEngine, **made by SimpleGames**. Un seul programme (`crates/installer`, binaire `simpleengine-setup`) sert à installer le moteur, puis devient la première page à chaque lancement : il dit s'il y a une mise à jour, l'installe si on le demande, et ouvre l'éditeur. Il répare et désinstalle aussi.

Design retenu le 2026-12-20 : écrans **B + C + D** (Braise, Atelier, Hub). Accueil et animations ajoutés le 2026-12-24.

## Les écrans

| Écran | Quand | Ce qu'on y fait |
|---|---|---|
| **Braise** | Premier lancement de l'installeur téléchargé | Un gros bouton **Installer**. « Modifier » et « Options avancées » ouvrent le dossier, les composants et les raccourcis |
| **Atelier** | Pendant la copie ou un téléchargement | Rendus du moteur en diaporama, pourcentage, temps restant, progression par composant, journal des fichiers vérifiés |
| **Accueil** | À chaque lancement de SimpleEngine | « SimpleEngine est à jour », ou la nouvelle version avec **Mettre à jour**, **Ouvrir la X** et ses nouveautés ; **Ouvrir SimpleEngine** (touche Entrée), projets récents, nouveau projet |
| **Ouverture** | Après « Ouvrir SimpleEngine » ou un projet | Reste affiché jusqu'à la première image de l'éditeur, puis la fenêtre se ferme. Si l'éditeur s'arrête avant, un message le dit |
| **Hub** (« Versions et réparation ») | Lien en bas de l'accueil, ou `--versions` | Mise à jour vers la dernière release, **Lancer**, **Réparer**, **Désinstaller**, canal Stable / Préversion, installer une autre version côte à côte, zip des sources de chaque version |

Captures : `simpleengine-setup --screenshot <accueil|nouvelle-version|hors-ligne|ouverture|braise|options|atelier|mise-a-jour|hub|projets|confirm|message|erreur> capture.png`. Film de tout le parcours : `cargo run --release -p installer --example film` (commande complète en tête du fichier).

L'interface est dessinée en **rendu logiciel** (`tiny-skia` + `softbuffer`) : aucun GPU, pilote Vulkan ou DirectX n'est nécessaire pour installer. Polices : Manrope et JetBrains Mono (OFL), embarquées.

## Mises à jour

L'accueil demande la liste des versions à GitHub à chaque lancement, dix secondes au plus. « Ouvrir SimpleEngine » marche sans attendre la réponse, et sans Internet. Une mise à jour ne s'installe jamais toute seule, et l'ancienne version reste sur le disque. Une version dont l'archive n'est pas encore en ligne n'est pas proposée.

## Un seul raccourci

Le raccourci du bureau et celui du menu Démarrer ouvrent l'accueil. « SimpleEngine Setup » n'en a plus. Une installation plus ancienne est reprise une fois (`one_shortcut` dans `install.json`) par l'accueil, ou par l'éditeur si la mise à jour vient d'une version qui ne connaît pas l'accueil : les raccourcis présents sont redirigés, ceux que l'utilisateur a retirés ne reviennent pas. Un double-clic sur un `.seproj` va droit à l'éditeur.

## Animations

`ui/fx.rs` tient l'horloge, les étincelles, les glissements et le fondu entre deux écrans ; les écrans dessinent leur état à l'instant demandé. Sans animation, `draw` donne directement l'état final (captures, tests).

- 60 images par seconde pendant un mouvement, 30 pour les braises seules. Le décor s'arrête après 30 s sans geste, ou quand la fenêtre n'est plus active.
- L'interrupteur **Animations** de l'accueil les coupe ; le choix est gardé dans `install.json` (`animations`).

## Où s'installe SimpleEngine

Pour l'utilisateur courant, **sans droits administrateur** :

- Windows : `%LOCALAPPDATA%\Programs\SimpleEngine`
- Linux : `~/.local/share/SimpleEngine`

```
SimpleEngine/
  install.json                 état : versions, version courante, canal, options
  SimpleEngine Setup.exe       l'accueil et le hub (l'installeur sans sa charge utile)
  versions/0.1.0/bin/editor.exe ...
  versions/0.1.0/.se-install/payload.json   manifeste (SHA-256 de chaque fichier)
```

Intégration Windows : raccourcis bureau et menu Démarrer, entrée dans **Paramètres → Applications** (avec Modifier et Désinstaller), double-clic sur un `.seproj` = ouvrir le projet dans l'éditeur. Linux : fichiers `.desktop`.

Plusieurs versions vivent côte à côte dans `versions/`. Un double-clic sur un `.seproj` ouvre celle qui a enregistré le projet (clé `engine`) si elle est installée, sinon une plus récente.

Tes projets ne sont jamais dans ce dossier : désinstaller ne les touche pas.

## Sécurité

- Chaque fichier est vérifié (SHA-256) pendant l'écriture ; une version s'extrait dans `versions/X.partial` puis est renommée : une coupure ne laisse jamais une version à moitié copiée.
- Les mises à jour téléchargées depuis GitHub sont vérifiées avec `SHA256SUMS.txt` avant d'être installées.
- Les chemins de l'archive sont contrôlés (pas de `..`, pas de chemin absolu).
- Le manifeste Windows demande `asInvoker` : jamais de fenêtre « Autoriser cette application à apporter des modifications ».

## Ligne de commande

```
simpleengine-setup --silent [--dir D] [--components server,examples] [--no-shortcuts]
simpleengine-setup --uninstall [--silent]
simpleengine-setup --verify | --info
simpleengine-setup --versions
simpleengine-setup --one-shortcut
simpleengine-setup --open projet.seproj
simpleengine-setup --pack dist/SimpleEngine-0.1.0-windows-x64 --version 0.1.0 --target windows-x64 --out dist
```

## Format de la charge utile

Une archive zip avec `payload.json` (`"version": 1`, version du moteur, cible, composants, fichiers + SHA-256 + taille + composant, exécutable principal) et les fichiers sous `files/`. Collée au bout de l'installeur, suivie d'un pied de 24 octets : `SEPAYLD1` + position (u64 LE) + taille (u64 LE). La même archive est publiée seule comme version portable et sert aux mises à jour.

Composants : `editor` et `client` (obligatoires), `server`, `examples`, `blender` (rangés par `installer::pack::component_for`).
