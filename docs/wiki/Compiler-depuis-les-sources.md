# Compiler depuis les sources

Compiler, c'est transformer le code du moteur en programme pour ton ordinateur. À la fin de cette page, tu auras l'éditeur en développement, avec le tutoriel intégré et les modèles de projet. Aucune connaissance en programmation n'est nécessaire : il y a trois outils à installer et deux commandes à copier.

Prévois une bonne connexion, plusieurs dizaines de gigaoctets libres et du temps pour la première compilation. Les suivantes ne refont que ce qui a changé.

## 1. Installer les outils

### Windows

1. **Git**, qui télécharge le code : [git-scm.com](https://git-scm.com/downloads). Garde les choix proposés.
2. **Visual Studio Build Tools**, le compilateur C++ de Microsoft : [page de téléchargement](https://visualstudio.microsoft.com/fr/visual-cpp-build-tools/). Dans l'installeur, coche **Développement Desktop en C++**. Le moteur est en Rust, mais son langage de script, Luau, a besoin de ce compilateur.
3. **rustup**, qui installe Rust : [rustup.rs](https://rustup.rs). Garde les choix proposés.

Ferme ensuite les terminaux ouverts : ils ne connaissent pas encore les nouveaux outils.

### Linux (Debian, Ubuntu)

```bash
sudo apt update
sudo apt install git curl build-essential pkg-config libasound2-dev libudev-dev libxkbcommon-x11-0 mesa-vulkan-drivers
```

Puis installe [rustup](https://rustup.rs) avec la commande affichée sur son site et ouvre un nouveau terminal. Sur une autre distribution, les paquets ont d'autres noms : il faut un compilateur C++, `pkg-config`, et les fichiers de développement d'ALSA (le son) et d'udev (les manettes).

Avec une carte NVIDIA, installe aussi le pilote du fabricant.

> [!NOTE]
> Tu n'as pas à choisir une version de Rust. Le projet indique la sienne, la 1.100, et rustup l'installe au premier lancement.

## 2. Télécharger le code

Ouvre un terminal (PowerShell sous Windows) dans le dossier où tu veux ranger le moteur, puis :

```bash
git clone https://github.com/ThomasGJack/SimpleEngine.git
cd SimpleEngine
```

## 3. Lancer l'éditeur

```bash
cargo run --release -p editor
```

`cargo` est l'outil de Rust qui télécharge les dépendances et compile. Il affiche sa progression, puis l'éditeur s'ouvre sur l'écran d'accueil. `--release` demande une version optimisée : la compilation dure plus longtemps, l'éditeur est plus fluide.

La même commande relance l'éditeur les fois suivantes. Tu peux aussi ouvrir directement `target\release\editor.exe` (`target/release/editor` sous Linux) et en faire un raccourci. Laisse ce fichier à sa place : l'éditeur retrouve les exemples et le code du moteur à partir de son dossier.

Sous Windows, si ton PC n'a pas de pilote Vulkan, lance une fois `.\scripts\dxc.ps1`, puis copie `target\dxc\dxcompiler.dll` à côté de `editor.exe`. Les jeux Windows que tu construis la reçoivent alors aussi.

Clique sur **Faire mon premier jeu** et passe à [Premiers pas](Premiers-pas).

> [!NOTE]
> Le premier clic sur **Exporter → Jeu pour ordinateur**, le bouton qui fabrique ton jeu, compile aussi le programme qui fait tourner les jeux. Attends la fin du message « Préparation du jeu… » du tutoriel : cette étape est longue une seule fois.

## Mettre à jour

Ferme l'éditeur, puis dans le dossier `SimpleEngine` :

```bash
git pull
cargo run --release -p editor
```

Tes projets ne sont pas touchés : par défaut, ils sont dans `Documents/SimpleEngine`. La branche `main` change souvent, garde une copie de tes projets avant une mise à jour.

Le dossier `target` contient tout ce qui a été compilé et grossit avec le temps. `cargo clean` le vide ; la compilation suivante repart alors de zéro.

## Si la compilation échoue

Lis la première ligne qui commence par `error`, pas la dernière.

| Message | Cause et solution |
|---|---|
| `cargo` ou `git` n'est pas reconnu, ou `command not found` | L'outil n'est pas installé, ou le terminal était ouvert avant son installation. Ouvre un nouveau terminal |
| `linker link.exe not found` (Windows) | Il manque **Développement Desktop en C++** dans Visual Studio Build Tools |
| `linker cc not found` (Linux) | Installe `build-essential` |
| Erreur dans `alsa-sys` ou `libudev-sys` (Linux) | Installe `pkg-config`, `libasound2-dev` et `libudev-dev` |
| `requires rustc 1.100` | Le Rust utilisé vient de ta distribution et non de rustup. Installe rustup, puis ouvre un nouveau terminal |
| Plus de place sur le disque | Libère de l'espace, puis relance la commande : elle reprend où elle s'est arrêtée |

Pour une autre erreur, copie le message complet sur le [Discord](https://discord.gg/WWAdCtxHwz) ou dans une [demande d'aide](https://github.com/ThomasGJack/SimpleEngine/issues/new/choose).

**Suite** : [Premiers pas](Premiers-pas) pour créer un jeu, ou [Contribuer](Contribuer) pour modifier le moteur.
