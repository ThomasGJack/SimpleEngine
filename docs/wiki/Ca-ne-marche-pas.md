# Ça ne marche pas

Cherche ton problème dans la liste, fais les étapes dans l'ordre, et arrête-toi dès que c'est réglé.

## L'installation

### « Windows a protégé votre ordinateur »

C'est SmartScreen. Il affiche ce message pour les programmes sans signature numérique payante, ce qui est le cas de l'installeur.

1. Vérifie que le fichier vient bien de la page des [versions officielles](https://github.com/ThomasGJack/SimpleEngine/releases/latest).
2. Clique sur **Informations complémentaires**, puis sur **Exécuter quand même**.

### L'antivirus bloque ou supprime un fichier

Un programme récent et peu répandu peut être signalé à tort.

1. Télécharge de nouveau l'installeur depuis la page officielle.
2. Compare son empreinte avec le fichier `SHA256SUMS.txt` de la même page. Dans l'Explorateur, clic droit dans le dossier → **Ouvrir dans le Terminal**, puis `Get-FileHash` suivi du nom du fichier. Si l'empreinte est différente, supprime le fichier.
3. Si elle est identique, restaure le fichier depuis l'historique de l'antivirus et autorise le dossier `%LOCALAPPDATA%\Programs\SimpleEngine`.
4. Dans **SimpleEngine Setup**, clique sur **Réparer** pour remettre les fichiers supprimés.

Ne désactive pas ton antivirus.

### L'installation s'arrête

- **Pas assez de place** : il faut 500 Mo libres.
- **Fichier utilisé** : ferme l'éditeur et les jeux ouverts, puis recommence.
- **Téléchargement coupé** : relance l'installeur, il reprend sur une base propre.

## L'éditeur ou le jeu ne s'ouvre pas

### Message sur la carte graphique, écran noir ou fermeture immédiate

SimpleEngine a besoin de **DirectX 12** ou de **Vulkan**. Les cartes et processeurs graphiques sortis depuis 2016 environ conviennent.

1. Mets le pilote à jour depuis le site du fabricant : [NVIDIA](https://www.nvidia.com/drivers), [AMD](https://www.amd.com/fr/support), [Intel](https://www.intel.fr/content/www/fr/fr/support/detect.html). Windows Update installe souvent une version ancienne.
2. Redémarre l'ordinateur.
3. Vérifie ce que gère ta carte : touche Windows, tape `dxdiag`, onglet **Affichage**, ligne « Niveaux de fonctionnalité ». Il faut au moins **12_0**, ou un pilote Vulkan récent.
4. Sur un portable avec deux cartes : **Paramètres → Système → Affichage → Graphiques**, ajoute `editor.exe` et choisis **Performances élevées**.

Dans une machine virtuelle ou par bureau à distance, la carte graphique n'est souvent pas disponible.

### Rien ne se passe au double-clic

1. Relance **SimpleEngine Setup** et clique sur **Réparer**.
2. Cherche un rapport d'erreur : `%LOCALAPPDATA%\SimpleEngine\editor\crashes` pour l'éditeur. Pour un jeu, `%LOCALAPPDATA%\SimpleEngine\<nom du jeu>` contient `last_error.txt`.
3. Joins ce fichier à une [demande d'aide](https://github.com/ThomasGJack/SimpleEngine/issues/new/choose).

### C'est lent

- Ferme les autres jeux et le navigateur.
- Branche le portable sur secteur.
- Dans une scène 3D lourde, baisse la qualité avec le composant **RenderQuality** (`low` ou `medium`).

## Dans l'éditeur

### Mon objet ne bouge pas quand je clique sur Jouer

1. Regarde le panneau **Messages** : une erreur de script y apparaît en rouge, avec le fichier et la ligne.
2. Sélectionne l'objet : a-t-il un composant **Script** ? Son chemin existe-t-il dans `assets/scripts` ?
3. As-tu enregistré le script ? Le bouton **Enregistrer le script** est gris quand tout est enregistré.

### Les touches ne répondent pas

- Place la souris sur la vue : la barre du bas affiche alors « clavier → jeu ».
- Le script utilise une action, par exemple `jump`. Vérifie qu'elle est dans `assets/input.toml`.

### « attempt to index nil »

Le script lit quelque chose qui n'existe pas : un objet au nom différent, ou un composant absent. Vérifie le nom dans la hiérarchie, accents compris, puis la ligne indiquée par la console.

### Mes changements ont disparu après Arrêter

C'est normal : **Arrêter** remet la scène d'avant **Jouer**. Fais tes changements quand le jeu est arrêté.

### L'éditeur s'est fermé avant que j'enregistre

Rouvre le projet : l'éditeur propose de restaurer la sauvegarde automatique, faite toutes les deux minutes.

## Le build

| Message | Solution |
|---|---|
| Scène de départ introuvable | Ouvre la bonne scène, puis **Fichier → Définir comme scène de départ** |
| Fichier utilisé, accès refusé | Ferme le jeu compilé précédent, puis relance **Exporter → Jeu pour ordinateur** |
| Runtime introuvable | Relance **SimpleEngine Setup** → **Réparer** |

## Le jeu en ligne

- **Personne ne peut rejoindre** : le serveur doit rester ouvert, et l'adresse de `multijoueur.toml` doit être celle de l'ordinateur qui le lance. Le serveur l'affiche au démarrage.
- **Ça marche chez moi, pas chez un ami** : autorise `server.exe` dans le pare-feu Windows. Par Internet, il faut aussi ouvrir le port UDP 5000 sur la box, ou louer un serveur.
- **« version de protocole »** : le jeu et le serveur viennent de deux builds différents. Compile de nouveau et redistribue les deux.

## Demander de l'aide

Sur le [Discord](https://discord.gg/WWAdCtxHwz) ou dans une [issue](https://github.com/ThomasGJack/SimpleEngine/issues/new/choose), donne :

1. ce que tu voulais faire et ce qui s'est passé ;
2. le message exact, ou une capture ;
3. la version de SimpleEngine (écran d'accueil), ta version de Windows et ta carte graphique ;
4. le rapport d'erreur s'il y en a un. Ne publie jamais le fichier `mcp.toml` : il contient un jeton secret.
