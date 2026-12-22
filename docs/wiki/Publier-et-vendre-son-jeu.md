# Publier et vendre son jeu

## Ce que la licence te permet

SimpleEngine est un **logiciel libre**, sur le modèle de Blender : licence [GNU GPL v3](https://github.com/ThomasGJack/SimpleEngine/blob/main/LICENSE) avec l'[exception « Jeux libres »](https://github.com/ThomasGJack/SimpleEngine/blob/main/EXCEPTION-JEUX.md).

- ✅ Tu peux **vendre ton jeu** partout (Steam, consoles, ton site), de toutes les façons (achat, abonnement, achats en jeu, publicité), **sans redevance**.
- ✅ Le code de ton jeu et tes contenus (scènes, scripts, assets, histoire) **t'appartiennent** : tu n'as pas à les publier.
- 🔁 Si tu **modifies le moteur lui-même** et que tu le distribues (seul ou dans ton jeu), tu publies le code de **tes modifications du moteur** sous la même licence. Ton jeu reste fermé si tu veux.
- 📝 Dans ton jeu : mets « Fait avec SimpleEngine », la ligne `Required Notice:` de l'exception et le lien vers le code source du moteur (dans les crédits ou un fichier de licences).
- 🔀 Un fork du moteur doit garder la mention « Basé sur SimpleEngine » et prendre un autre nom : le nom et le logo sont réservés ([`TRADEMARK.md`](https://github.com/ThomasGJack/SimpleEngine/blob/main/TRADEMARK.md)).

Ce résumé n'a pas de valeur juridique : seuls `LICENSE` et `EXCEPTION-JEUX.md` font foi.

## Construire ton jeu

Dans l'éditeur, clique sur **Exporter → Jeu pour ordinateur**. Le résultat est dans le dossier `dist` du projet : aucun outil à installer.

Pour un projet multijoueur, le build contient deux dossiers : `game`, à donner aux joueurs, et `serveur`, à lancer sur la machine qui accueille la partie. L'adresse que rejoint le jeu est dans `game/multijoueur.toml`.

En ligne de commande, pour automatiser :

```bash
sebuild mon_jeu.seproj --out dist/MonJeu            # Windows
sebuild mon_jeu.seproj --out dist/MonJeu --steam    # avec Steam
```

Le build produit un dossier prêt à distribuer : le runtime du jeu (sans éditeur ni MCP), tes assets dans une archive `data.sepak`, et ce qu'il faut pour Steam. Le jeu se lance sur un PC sans Rust ni outils installés.

L'exécutable ne contient aucun chemin de ton ordinateur, donc pas le nom de ton compte : `sebuild` les remplace et le vérifie. Si tu compiles toi-même un programme à distribuer, passe par `sebuild --cargo build --release -p …`, puis `sebuild --check fichier`.

## Android

1. Dans l'éditeur, clique sur **Build Android**. Le fichier `.apk` est dans `dist/android/game`.
2. Copie-le sur ton téléphone et ouvre-le. Android demande d'autoriser l'installation depuis cette source.
3. Joue. Les manches et les boutons apparaissent dès que tu touches l'écran.

En ligne de commande : `sebuild mon_jeu.seproj --platform android`.

- **Garde une copie de ta clé de signature.** Elle est créée au premier build, et le bilan du build indique son dossier. Sans elle, tes joueurs ne pourront plus mettre ton jeu à jour. Ne la mets pas dans ton projet.
- Choisis l'identifiant de l'application avant de publier : voir [Projet sur téléphone](Formats-de-fichiers#projet-sur-téléphone).
- Il faut Android 9 ou plus récent.
- Un jeu en ligne rejoint le serveur de son `[multiplayer]` : `address` doit être l'adresse de ce serveur, pas `127.0.0.1`, qui désigne le téléphone lui-même.
- Google Play demande un autre format (`.aab`), pas encore produit.

## Steam

L'intégration Steam (succès, Steam Cloud, overlay) est dans `se_platform`, derrière l'option de compilation `steam`. Le build `--steam` ajoute `steam_api64.dll` et des scripts `steamcmd` pour envoyer la version sur Steam.

## Suivre son jeu

Plantages, niveaux abandonnés et parties en ligne sans Steam, avec l'accord des joueurs : voir [Suivre son jeu](Suivre-son-jeu).

## Serveurs en ligne

Pour un jeu multijoueur, déploie ton serveur : voir [Déployer un serveur](Deployer-un-serveur).
