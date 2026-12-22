# Installer SimpleEngine

## Avec l'installeur (recommandé)

1. Va sur la page des [releases](https://github.com/ThomasGJack/SimpleEngine/releases/latest).
2. Télécharge **`SimpleEngine-Setup-<version>-windows-x64.exe`**.
3. Lance-le et clique sur **Installer**. C'est tout.

<p align="center"><img src="https://raw.githubusercontent.com/ThomasGJack/SimpleEngine/main/docs/images/installeur.jpg" alt="SimpleEngine Setup" width="100%"></p>

- **Aucun droit administrateur** : SimpleEngine s'installe pour ton compte, dans `%LOCALAPPDATA%\Programs\SimpleEngine`.
- **Options avancées** (en bas à droite) : changer de dossier, choisir les composants (serveur headless, exemples, outils Blender), raccourcis bureau et menu Démarrer, ouverture des fichiers `.seproj` par double-clic.
- Pendant la copie, chaque fichier est **vérifié** (empreinte SHA-256).

> **Windows affiche « Windows a protégé votre ordinateur » ?** L'installeur n'est pas encore signé numériquement. Clique sur **Informations complémentaires**, puis **Exécuter quand même**.

### Le hub : mettre à jour, réparer, désinstaller

Relance **SimpleEngine Setup** depuis le menu Démarrer : il devient un gestionnaire de versions.

| Bouton | Effet |
|---|---|
| **Mettre à jour** | Télécharge la dernière version depuis GitHub, la vérifie et l'installe |
| **Lancer** | Ouvre l'éditeur |
| **Projets** | Crée un projet à partir d'un modèle, ouvre un projet récent ou un exemple |
| **Réparer** | Revérifie chaque fichier et remplace ceux qui sont abîmés |
| **Installer à côté** | Garde plusieurs versions installées en même temps (pratique pour un vieux projet) |
| **Stable / Préversion** | Choisis de voir aussi les versions de test |
| **Désinstaller** | Retire tout proprement (tes projets ne sont jamais touchés) |

Un fichier `.seproj` s'ouvre dans l'éditeur d'un double-clic.

On peut aussi désinstaller depuis **Paramètres → Applications → SimpleEngine**.

### Installation sans fenêtre (salles de classe, entreprises)

```
SimpleEngine-Setup-0.1.0-windows-x64.exe --silent --dir D:\Outils\SimpleEngine --components server,examples
SimpleEngine-Setup-0.1.0-windows-x64.exe --uninstall --silent
```

## Version portable

Chaque release contient `SimpleEngine-<version>-windows-x64.zip`. Décompresse et lance `bin\editor.exe`. Rien n'est écrit ailleurs.

## Linux

Télécharge `SimpleEngine-Setup-<version>-linux-x64`, rends-le exécutable (`chmod +x`) et lance-le. Installation dans `~/.local/share/SimpleEngine`, avec une entrée dans le menu des applications.

## Depuis le code source

Pour modifier le moteur, voir [Contribuer](Contribuer). En bref :

```bash
git clone https://github.com/ThomasGJack/SimpleEngine.git
cd SimpleEngine
cargo run -p editor
```

Pré-requis : [rustup](https://rustup.rs) (il installe tout seul Rust 1.100, la version épinglée par `rust-toolchain.toml`) et, sous Windows, Visual Studio Build Tools (C++). Le code source exact de chaque version est aussi dans la release (`SimpleEngine-<version>-sources.zip`).

## Configuration minimale

| | Minimum | Conseillé |
|---|---|---|
| Système | Windows 10 64 bits, Linux | Windows 11 |
| Carte graphique | Compatible Vulkan ou DirectX 12 (GPU intégré récent) | GPU dédié pour la 3D lourde |
| Disque | 500 Mo | 2 Go avec tes projets |

L'installeur lui-même fonctionne sans carte graphique (rendu logiciel).
