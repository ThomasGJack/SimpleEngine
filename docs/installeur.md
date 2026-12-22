# SimpleEngine Setup — l'installeur

L'installeur officiel de SimpleEngine, **made by SimpleGames**. Un seul programme (`crates/installer`, binaire `simpleengine-setup`) sert à installer, mettre à jour, réparer et désinstaller le moteur.

Design retenu le 2026-12-20 : écrans **B + C + D** (Braise, Atelier, Hub).

## Les écrans

| Écran | Quand | Ce qu'on y fait |
|---|---|---|
| **Braise** | Premier lancement de l'installeur téléchargé | Un gros bouton **Installer**. « Modifier » et « Options avancées » ouvrent le dossier, les composants et les raccourcis |
| **Atelier** | Pendant la copie ou un téléchargement | Rendus du moteur en diaporama, pourcentage, temps restant, progression par composant, journal des fichiers vérifiés |
| **Hub** | Après l'installation, ou en relançant « SimpleEngine Setup » | Mise à jour vers la dernière release, **Lancer**, **Réparer**, **Désinstaller**, canal Stable / Préversion, installer une autre version côte à côte, zip des sources de chaque version |

Captures : `simpleengine-setup --screenshot <braise|options|atelier|hub|projets|confirm|erreur> capture.png`.

L'interface est dessinée en **rendu logiciel** (`tiny-skia` + `softbuffer`) : aucun GPU, pilote Vulkan ou DirectX n'est nécessaire pour installer. Polices : Manrope et JetBrains Mono (OFL), embarquées.

## Où s'installe SimpleEngine

Pour l'utilisateur courant, **sans droits administrateur** :

- Windows : `%LOCALAPPDATA%\Programs\SimpleEngine`
- Linux : `~/.local/share/SimpleEngine`

```
SimpleEngine/
  install.json                 état : versions, version courante, canal, options
  SimpleEngine Setup.exe       le hub (l'installeur sans sa charge utile)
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
simpleengine-setup --open projet.seproj
simpleengine-setup --pack dist/SimpleEngine-0.1.0-windows-x64 --version 0.1.0 --target windows-x64 --out dist
```

## Format de la charge utile

Une archive zip avec `payload.json` (`"version": 1`, version du moteur, cible, composants, fichiers + SHA-256 + taille + composant, exécutable principal) et les fichiers sous `files/`. Collée au bout de l'installeur, suivie d'un pied de 24 octets : `SEPAYLD1` + position (u64 LE) + taille (u64 LE). La même archive est publiée seule comme version portable et sert aux mises à jour.

Composants : `editor` et `client` (obligatoires), `server`, `examples`, `blender` (rangés par `installer::pack::component_for`).
