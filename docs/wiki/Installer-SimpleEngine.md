# Installer SimpleEngine

Cette page t'aide à choisir entre la version à télécharger et la version en développement, puis à installer, mettre à jour ou retirer SimpleEngine.

## Quelle version choisir ?

La version à télécharger est la **0.2.2**, sortie le 25 décembre 2026. Elle contient tout ce que ce wiki décrit, sauf ce qui a été ajouté depuis dans la branche `main` du dépôt.

| | Version 0.2.2 | Branche `main` |
|---|---|---|
| Installation | Un programme à télécharger | Des outils à installer, puis une longue première compilation |
| Contenu | Tutoriel, modèles, exemples, outils pour l'IA | Le même, avec les derniers changements |
| **Exporter → Jeu pour ordinateur** (fabriquer le jeu à distribuer) | Fonctionne sans rien installer d'autre | Fonctionne, avec les outils déjà installés pour compiler |

Choisis la 0.2.2 pour créer un jeu. Choisis les [sources](Compiler-depuis-les-sources) pour modifier le moteur, ou pour essayer une nouveauté avant la prochaine version.

## Installer la 0.2.2 sous Windows

1. Ouvre la page des [versions officielles](https://github.com/ThomasGJack/SimpleEngine/releases/latest).
2. Télécharge **SimpleEngine-Setup-0.2.2-windows-x64.exe**.
3. Lance-le. Si Windows affiche « Windows a protégé votre ordinateur », clique sur **Informations complémentaires**, puis sur **Exécuter quand même** : l'installeur n'a pas encore de signature numérique.
4. Clique sur **Installer**, puis lance **SimpleEngine** depuis le menu Démarrer.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/installeur-accueil.jpg" alt="L'installeur de SimpleEngine et son bouton Installer" width="760"></p>

Aucun droit administrateur n'est nécessaire. Le moteur s'installe pour ton compte, dans `%LOCALAPPDATA%\Programs\SimpleEngine`, et chaque fichier copié est vérifié.

**Options avancées**, en bas à droite, permet de changer de dossier et de choisir les composants : serveur, exemples, outils Blender, raccourcis.

L'écran d'accueil propose le tutoriel, les modèles et les exemples : la suite est dans [Premiers pas](Premiers-pas).

## Installer la 0.2.2 sous Linux

Télécharge **SimpleEngine-Setup-0.2.2-linux-x64** sur la même page, puis dans un terminal :

```bash
chmod +x SimpleEngine-Setup-0.2.2-linux-x64
./SimpleEngine-Setup-0.2.2-linux-x64
```

Le moteur s'installe dans `~/.local/share/SimpleEngine`, avec une entrée dans le menu des applications. Un double-clic sur le fichier `.seproj` d'un projet l'ouvre dans l'éditeur (à partir de la 0.2.1).

## Version portable

La page des versions propose aussi une archive `.zip` pour Windows et pour Linux. Décompresse-la et lance `bin\editor.exe` (`bin/editor` sous Linux). Elle ne crée ni raccourci ni entrée dans le menu.

## Mettre à jour, réparer, désinstaller

Lance **SimpleEngine** depuis le menu Démarrer. Ce raccourci ouvre l'accueil, qui te dit si une mise à jour est sortie et te laisse l'installer ou ouvrir le moteur tel quel. Les autres boutons sont dans **Versions et réparation**, en bas de l'accueil.

Tu as encore la 0.2.1 ou une version plus ancienne ? Lance **SimpleEngine Setup** depuis le menu Démarrer, puis clique sur **Mettre à jour**. Les deux anciens raccourcis deviennent un seul.

| Bouton | Effet |
|---|---|
| **Mettre à jour** | Télécharge et installe la dernière version, quand il y en a une nouvelle |
| **Lancer** | Ouvre l'éditeur |
| **Réparer** | Vérifie chaque fichier et remplace ceux qui sont abîmés |
| **Installer à côté** | Garde plusieurs versions en même temps |
| **Stable** / **Préversion** | Affiche ou non les versions de test |
| **Désinstaller** | Retire le moteur et ses raccourcis |

> [!WARNING]
> La désinstallation supprime tout le dossier d'installation. Garde tes projets ailleurs, par exemple dans tes documents. La 0.1.0, elle, travaillait dans ce dossier par défaut : déplace tes projets avant de la retirer.

## Installer sans fenêtre

Pour une salle de classe ou plusieurs ordinateurs, l'installeur accepte des options :

```
SimpleEngine-Setup-0.2.2-windows-x64.exe --silent --dir D:\Outils\SimpleEngine --components server,examples
SimpleEngine-Setup-0.2.2-windows-x64.exe --uninstall --silent --dir D:\Outils\SimpleEngine
```

## Configuration nécessaire

| | Minimum |
|---|---|
| Système | Windows 10 ou 11, ou Linux, en 64 bits |
| Carte graphique | Compatible DirectX 12 ou Vulkan. Une puce intégrée récente suffit pour la 2D, une carte dédiée est conseillée pour les grandes scènes 3D |
| Disque | 500 Mo pour la version installée, beaucoup plus pour compiler les sources |

Il n'y a pas d'installeur pour macOS.

**Suite** : [Compiler depuis les sources](Compiler-depuis-les-sources), [Premiers pas](Premiers-pas) ou, en cas de problème, [Ça ne marche pas](Ca-ne-marche-pas).
