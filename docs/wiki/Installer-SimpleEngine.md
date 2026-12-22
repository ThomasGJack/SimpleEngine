# Installer SimpleEngine

Cette page t'aide à choisir entre la version à télécharger et la version en développement, puis à installer, mettre à jour ou retirer SimpleEngine.

## Quelle version choisir ?

La version à télécharger est la **0.1.0**, sortie le 20 décembre 2026. Le moteur a beaucoup avancé depuis, et ce wiki décrit la version en développement, celle de la branche `main` du dépôt.

> [!WARNING]
> La 0.1.0 n'a ni le tutoriel intégré, ni l'écran d'accueil, ni les modèles de projet. Pour suivre [Premiers pas](Premiers-pas) et les tutoriels de ce wiki avant la prochaine version, il faut [compiler les sources](Compiler-depuis-les-sources).

| | Version 0.1.0 | Branche `main` |
|---|---|---|
| Installation | Un programme à télécharger | Des outils à installer, puis une longue première compilation |
| Au lancement | Une scène vide | Un écran d'accueil : tutoriel, modèles, exemples, projets récents |
| Exemples | Pong et Quête | Huit petits jeux, à ouvrir d'un clic |
| Écrire un script | Dans ton propre éditeur de texte | Dans l'onglet **Code** de l'éditeur |
| Connecter une IA | Oui, avec moins d'outils | Oui |
| Bouton **Exporter → Jeu pour ordinateur** (fabriquer le jeu à distribuer) | Demande le code source et Rust | Fonctionne, avec les outils déjà installés pour compiler |
| Pages de ce wiki | Beaucoup ne s'appliquent pas | Toutes s'appliquent |

Choisis la 0.1.0 pour jeter un coup d'œil à l'éditeur sans rien préparer. Choisis les sources pour créer un jeu dès maintenant. Si tu ne veux rien compiler, attends la prochaine version : elle sera annoncée sur [Discord](https://discord.gg/WWAdCtxHwz) et proposée par le programme d'installation.

## Installer la 0.1.0 sous Windows

1. Ouvre la page des [versions officielles](https://github.com/ThomasGJack/SimpleEngine/releases/latest).
2. Télécharge **SimpleEngine-Setup-0.1.0-windows-x64.exe** (88 Mo).
3. Lance-le. Si Windows affiche « Windows a protégé votre ordinateur », clique sur **Informations complémentaires**, puis sur **Exécuter quand même** : l'installeur n'a pas encore de signature numérique.
4. Clique sur **Installer**, puis lance **SimpleEngine** depuis le menu Démarrer.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/installeur-accueil.jpg" alt="L'installeur de SimpleEngine et son bouton Installer" width="760"></p>

Aucun droit administrateur n'est nécessaire. Le moteur s'installe pour ton compte, dans `%LOCALAPPDATA%\Programs\SimpleEngine`, et chaque fichier copié est vérifié.

**Options avancées**, en bas à droite, permet de changer de dossier et de choisir les composants : serveur, exemples, outils Blender, raccourcis.

### Essayer Pong dans la 0.1.0

L'éditeur s'ouvre sur une scène vide. Pour ouvrir l'exemple Pong, lance PowerShell depuis le menu Démarrer et colle ces trois lignes. La deuxième copie l'exemple dans ton dossier personnel, pour garder l'original intact.

```powershell
cd "$env:LOCALAPPDATA\Programs\SimpleEngine\versions\0.1.0"
Copy-Item -Recurse examples\pong "$HOME\pong"
bin\editor.exe --project "$HOME\pong" --scene "$HOME\pong\assets\scenes\pong.sescene"
```

Clique sur **Jouer** et place la souris sur la vue. Le joueur de gauche utilise les touches marquées W et S, celui de droite les flèches haut et bas.

## Installer la 0.1.0 sous Linux

Télécharge **SimpleEngine-Setup-0.1.0-linux-x64** sur la même page, puis dans un terminal :

```bash
chmod +x SimpleEngine-Setup-0.1.0-linux-x64
./SimpleEngine-Setup-0.1.0-linux-x64
```

Le moteur s'installe dans `~/.local/share/SimpleEngine`, avec une entrée dans le menu des applications.

## Version portable

La page des versions propose aussi une archive `.zip` pour Windows et pour Linux. Décompresse-la et lance `bin\editor.exe` (`bin/editor` sous Linux). Elle ne crée ni raccourci ni entrée dans le menu.

## Mettre à jour, réparer, désinstaller

Lance **SimpleEngine Setup** depuis le menu Démarrer. Une fois le moteur installé, ce programme gère tes versions.

| Bouton | Effet |
|---|---|
| **Mettre à jour** | Télécharge et installe la dernière version, quand il y en a une nouvelle |
| **Lancer** | Ouvre l'éditeur |
| **Réparer** | Vérifie chaque fichier et remplace ceux qui sont abîmés |
| **Installer à côté** | Garde plusieurs versions en même temps |
| **Stable** / **Préversion** | Affiche ou non les versions de test |
| **Désinstaller** | Retire le moteur et ses raccourcis |

> [!WARNING]
> La désinstallation supprime tout le dossier d'installation. Avec la 0.1.0, l'éditeur ouvert depuis le menu Démarrer travaille dans ce dossier : enregistre tes projets ailleurs, comme dans l'exemple de Pong ci-dessus.

## Installer sans fenêtre

Pour une salle de classe ou plusieurs ordinateurs, l'installeur accepte des options :

```
SimpleEngine-Setup-0.1.0-windows-x64.exe --silent --dir D:\Outils\SimpleEngine --components server,examples
SimpleEngine-Setup-0.1.0-windows-x64.exe --uninstall --silent --dir D:\Outils\SimpleEngine
```

## Configuration nécessaire

| | Minimum |
|---|---|
| Système | Windows 10 ou 11, ou Linux, en 64 bits |
| Carte graphique | Compatible DirectX 12 ou Vulkan. Une puce intégrée récente suffit pour la 2D, une carte dédiée est conseillée pour les grandes scènes 3D |
| Disque | 500 Mo pour la version installée, beaucoup plus pour compiler les sources |

Il n'y a pas d'installeur pour macOS.

**Suite** : [Compiler depuis les sources](Compiler-depuis-les-sources), [Premiers pas](Premiers-pas) ou, en cas de problème, [Ça ne marche pas](Ca-ne-marche-pas).
