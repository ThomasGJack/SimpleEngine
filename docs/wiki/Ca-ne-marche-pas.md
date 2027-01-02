# Ça ne marche pas

Cherche ton problème dans la liste, fais les étapes dans l'ordre et arrête-toi dès que c'est réglé. Si rien ne marche, la fin de la page explique comment demander de l'aide.

- [L'installation](#linstallation)
- [L'éditeur ou le jeu ne s'ouvre pas](#léditeur-ou-le-jeu-ne-souvre-pas)
- [Dans l'éditeur](#dans-léditeur)
- [L'assistant IA](#lassistant-ia)
- [L'export](#lexport)
- [Le jeu en ligne](#le-jeu-en-ligne)

## L'installation

### « Windows a protégé votre ordinateur »

Windows affiche ce message pour les programmes sans signature numérique, ce qui est le cas de l'installeur.

1. Vérifie que le fichier vient de la page des [versions officielles](https://github.com/ThomasGJack/SimpleEngine/releases/latest).
2. Clique sur **Informations complémentaires**, puis sur **Exécuter quand même**.

### L'antivirus bloque ou supprime un fichier

Un programme récent et peu répandu peut être signalé à tort.

1. Télécharge de nouveau l'installeur depuis la page officielle.
2. Compare son empreinte, une suite de caractères propre à chaque fichier, avec celle de `SHA256SUMS.txt` sur la même page. Pour l'obtenir, ouvre PowerShell dans le dossier du fichier et tape `Get-FileHash` suivi de son nom.
3. Si les empreintes sont différentes, supprime le fichier. Si elles sont identiques, restaure-le depuis l'historique de l'antivirus et autorise le dossier `%LOCALAPPDATA%\Programs\SimpleEngine`.
4. Dans la [gestion des versions](Installer-SimpleEngine#mettre-à-jour-réparer-désinstaller), clique sur **Réparer** pour remettre les fichiers supprimés.

Ne désactive pas ton antivirus.

### L'installation s'arrête

- **Pas assez de place** : libère au moins 500 Mo.
- **« SimpleEngine est ouvert »** ou fichier utilisé : ferme l'éditeur et les jeux ouverts, puis recommence. Rien n'a été modifié.
- **Téléchargement coupé** : relance l'opération.

### Je ne trouve ni le tutoriel ni les modèles

La version 0.1.0 ne les contient pas. Ouvre la [gestion des versions](Installer-SimpleEngine#mettre-à-jour-réparer-désinstaller) et clique sur **Mettre à jour**.

### La compilation des sources échoue

Les messages courants sont expliqués dans [Compiler depuis les sources](Compiler-depuis-les-sources#si-la-compilation-échoue).

## L'éditeur ou le jeu ne s'ouvre pas

### Message sur la carte graphique, écran noir ou fermeture immédiate

SimpleEngine a besoin de **DirectX 12** ou de **Vulkan**, deux systèmes qui permettent aux jeux d'utiliser la carte graphique.

1. Mets le pilote à jour depuis le site du fabricant : [NVIDIA](https://www.nvidia.com/drivers), [AMD](https://www.amd.com/fr/support) ou [Intel](https://www.intel.fr/content/www/fr/fr/support/detect.html). Windows Update installe souvent une version ancienne.
2. Redémarre l'ordinateur.
3. Sur un portable avec deux cartes graphiques, ouvre les paramètres de Windows, **Système**, **Affichage**, **Graphiques**. Ajoute `editor.exe` ou ton jeu et choisis **Performances élevées**.

Sans Vulkan, le moteur a besoin du fichier `dxcompiler.dll`, à côté de `editor.exe` ou de ton jeu. S'il manque, **Réparer** le remet pour l'éditeur ; pour un jeu, refais le build.

Dans une machine virtuelle ou par bureau à distance, la carte graphique n'est souvent pas disponible.

### Mon projet vient d'une version plus récente

Un projet enregistré avec une version récente ne s'ouvre pas dans une plus ancienne. Ouvre la [gestion des versions](Installer-SimpleEngine#mettre-à-jour-réparer-désinstaller) et clique sur **Mettre à jour**.

### Rien ne se passe au double-clic

1. Si tu as utilisé l'installeur, ouvre la [gestion des versions](Installer-SimpleEngine#mettre-à-jour-réparer-désinstaller) et clique sur **Réparer**.
2. Cherche un rapport d'erreur :
   - pour l'éditeur, dans `%LOCALAPPDATA%\SimpleEngine\editor\crashes` ;
   - pour un jeu, le fichier `last_error.txt` ou le dossier `crashes` dans `%LOCALAPPDATA%\SimpleEngine\`, sous le nom du jeu.
3. Joins ce fichier à une [demande d'aide](https://github.com/ThomasGJack/SimpleEngine/issues/new/choose).

### Sous Linux, « il manque la bibliothèque système »

Le message nomme la bibliothèque et donne la commande à taper dans un terminal. Sur Ubuntu, Debian ou Mint, pour `libxkbcommon-x11.so.0` :

```
sudo apt install libxkbcommon-x11-0
```

### C'est lent

- Ferme les autres jeux et le navigateur, et branche le portable sur secteur.
- Si tu as compilé les sources, lance l'éditeur avec `cargo run --release -p editor`. Sans `--release`, il est nettement plus lent.
- Dans l'éditeur, le bouton **Qualité de l'image** de la barre d'outils allège la vue de la scène (**Faible**) sans changer le jeu.
- Dans une scène 3D, sélectionne un objet, clique sur **+ Ajouter un composant** et choisis **Qualité de l'image** (`RenderSettings`). Mets la qualité à `low`. Un seul objet de la scène doit porter ce réglage.

## Dans l'éditeur

### Mon objet ne bouge pas quand je clique sur Jouer

1. Regarde le panneau **Messages** : une erreur de script y apparaît en rouge, avec le fichier et la ligne.
2. Sélectionne l'objet : a-t-il un composant **Script** ? Le fichier indiqué existe-t-il dans `assets/scripts` ?
3. As-tu enregistré le script ? **Jouer** s'en charge à partir de la 0.2.1. Avant, clique d'abord sur **Enregistrer le script**.

### Les touches ne répondent pas

- Place la souris sur la vue du jeu. La barre du bas affiche alors « le clavier va au jeu ».
- Si le script utilise une action, comme `jump`, vérifie qu'elle est dans `assets/input.toml`.

### « attempt to index nil »

Le script lit quelque chose qui n'existe pas : un objet qui porte un autre nom, ou un composant absent. Vérifie le nom dans le panneau **Objets**, accents compris, puis la ligne indiquée dans **Messages**.

### Mes changements ont disparu après Arrêter

C'est normal : **Arrêter** remet la scène d'avant **Jouer**. Fais tes changements quand le jeu est arrêté.

### Ctrl+S n'enregistre pas la scène

L'enregistrement est refusé pendant que le jeu tourne ou qu'il est en pause. Clique sur **Arrêter**, puis recommence.

### L'éditeur s'est fermé avant que j'enregistre

Rouvre le projet. L'éditeur propose de **Restaurer** la sauvegarde automatique, faite toutes les deux minutes.

### Un panneau a disparu

Menu **Affichage**, **Réinitialiser la disposition**.

## L'assistant IA

### « IA : erreur » en haut à droite

Un autre programme utilise déjà le port de l'éditeur, le plus souvent un deuxième éditeur ouvert. Ferme-le, puis clique sur l'étiquette et sur **Autoriser les IA**. Tu peux aussi changer le port dans **Paramètres**, **IA (MCP)…**.

### L'assistant ne voit pas SimpleEngine

1. Ouvre l'éditeur, puis le menu **Aide > Brancher une IA**, et choisis ton logiciel.
2. Clique sur **Essayer la connexion** : l'éditeur dit ce qui bloque et quoi faire.
3. Si l'essai réussit, ferme complètement ton assistant et rouvre-le : il lit ses réglages à son démarrage.

« Jeton MCP inconnu » n'arrive qu'avec une configuration copiée à la main. Refais le branchement avec l'assistant de l'éditeur, qui n'a pas besoin de jeton.

Le détail pour chaque assistant est dans [Connecter une IA](Connecter-une-IA).

## L'export

Le résultat de **Exporter → Jeu pour ordinateur** s'affiche dans le panneau **Messages**.

| Message | Solution |
|---|---|
| « scène de départ introuvable » | Ouvre la bonne scène, puis menu **Fichier**, **Définir comme scène de départ** |
| « runtime du jeu introuvable » | Ouvre la [gestion des versions](Installer-SimpleEngine#mettre-à-jour-réparer-désinstaller) et clique sur **Réparer** |
| Accès refusé, ou fichier utilisé | Ferme le jeu compilé, puis relance **Exporter → Jeu pour ordinateur** |
| « lancement de cargo impossible » | L'éditeur a besoin de Rust pour fabriquer le jeu. Installe les outils de [Compiler depuis les sources](Compiler-depuis-les-sources). À partir de la 0.2.0, un éditeur installé s'en passe : mets-le à jour |

Avec un éditeur compilé depuis les sources, le premier export est long : le bouton affiche « Export en cours… » tant qu'il travaille.

## Le jeu en ligne

- **Personne ne peut rejoindre** : la fenêtre du serveur doit rester ouverte, et l'adresse dans `multijoueur.toml` doit être celle de l'ordinateur qui l'héberge. Le serveur l'affiche au démarrage, à la ligne « à donner aux joueurs du même réseau ».
- **Ça marche chez moi, pas sur un autre ordinateur** : autorise le serveur dans le pare-feu Windows. Par Internet, il faut aussi ouvrir le port UDP du serveur sur la box (5000 dans le modèle Arène multijoueur), ou louer un serveur.
- **« Ton jeu n'est plus à jour » ou « Le serveur n'est pas encore à jour »** : le jeu et le serveur viennent de deux versions différentes du moteur. Relance **Exporter → Jeu pour ordinateur** et redistribue les deux.

## Demander de l'aide

Sur le [Discord](https://discord.gg/WWAdCtxHwz) ou dans une [demande d'aide](https://github.com/ThomasGJack/SimpleEngine/issues/new/choose), donne :

1. ce que tu voulais faire et ce qui s'est passé ;
2. le message exact, ou une capture ;
3. la version de SimpleEngine, écrite en haut de l'écran d'accueil, ton système et ta carte graphique ;
4. le rapport d'erreur s'il y en a un.

> [!WARNING]
> Ne publie jamais le fichier `mcp.toml` : il contient le jeton secret qui donne accès à ton éditeur.

**Suite** : [FAQ](FAQ), [Glossaire](Glossaire).
