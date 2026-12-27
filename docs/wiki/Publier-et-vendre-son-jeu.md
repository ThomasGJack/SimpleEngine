# Publier et vendre son jeu

À la fin de cette page, tu auras un dossier prêt à distribuer et tu sauras ce que la licence te demande.

## Ton jeu t'appartient

Tu peux vendre ton jeu où tu veux et comme tu veux : achat, abonnement, publicité, achats dans le jeu. Tu ne dois **aucune redevance**, quel que soit ton revenu. Ton code, tes scènes et tes images restent à toi, et tu n'as pas à les publier.

Le moteur, lui, est un logiciel libre : licence [GNU GPL v3](https://github.com/ThomasGJack/SimpleEngine/blob/main/LICENSE) avec l'[exception « Jeux libres »](https://github.com/ThomasGJack/SimpleEngine/blob/main/EXCEPTION-JEUX.md).

| Situation | Ce que tu dois faire |
|---|---|
| Tu distribues un jeu | garder le fichier `LICENCES.txt` du build |
| Tu as modifié le moteur utilisé par ton jeu | en plus, publier tes modifications du moteur sous la même licence |
| Tu distribues un moteur ou un outil tiré de SimpleEngine | publier tout son code source, lui donner un autre nom et écrire « Basé sur SimpleEngine », avec le lien du dépôt |

Ce résumé n'a pas de valeur juridique : seuls les deux textes de licence font foi.

### La mention de licence

Le build l'écrit pour toi dans `LICENCES.txt`, à côté du jeu : laisse ce fichier dans ce que tu distribues. Il cite aussi les logiciels, polices et données d'autres auteurs contenus dans le jeu, avec leurs licences ; toutes permettent de vendre ton jeu. Tu peux aussi mettre ce texte dans les crédits :

```text
Ce jeu utilise SimpleEngine.
Required Notice: Copyright (c) 2026 Thomas G. (SimpleGames) et les contributeurs de SimpleEngine — https://github.com/ThomasGJack/SimpleEngine
Code source du moteur : https://github.com/ThomasGJack/SimpleEngine
```

Pour citer aussi des polices, des sons ou des images, crée un `LICENCES.txt` à côté de ton `.seproj` : le build y ajoute la mention. Si tu as modifié le moteur, écris-y toi-même la mention avec l'adresse du code de ta version ; le build la garde telle quelle. Tu peux aussi afficher « Fait avec SimpleEngine » et le logo, sans le déformer ni laisser croire à un partenariat : voir [les règles du nom et du logo](https://github.com/ThomasGJack/SimpleEngine/blob/main/TRADEMARK.md).

Vérifie aussi la licence des images, sons et modèles que tu n'as pas faits toi-même.

## Donner un lien vers ton jeu

Tes joueurs ouvrent un lien et jouent dans leur navigateur, sans rien installer.

1. Dans l'éditeur, ouvre **Exporter → Publier…**.
2. Relis la page du jeu. Titre, présentation, âge et commandes sont déjà proposés ; **Prendre l'image du jeu** photographie la scène ouverte.
3. Choisis qui peut y jouer :

| Choix | Qui trouve ton jeu |
|---|---|
| Privé | ceux à qui tu donnes le lien, impossible à deviner |
| À partager | ceux qui ont le lien, plus court ; il n'est dans aucune liste |
| Public | tout le monde, une fois le jeu relu par une personne |

4. Clique sur **Vérifier le jeu**. L'éditeur le lance quelques secondes et montre ce qui empêcherait d'y jouer : un fichier absent, une erreur dans un script, un jeu trop lourd.
5. Clique sur **Oui, publier**. Rien ne part avant ce clic.

Publier de nouveau garde le même lien et les parties de tes joueurs. Une version précédente se remet en ligne d'un bouton, et **Retirer le jeu…** efface tout du service.

> L'hébergement public n'est pas encore ouvert. Pour l'instant, le jeu est publié sur ton propre ordinateur et le lien ne marche que depuis lui. Pour le montrer à d'autres, utilise l'export ci-dessous.

Avec une IA : « publie mon jeu en lien privé ». Elle prépare la page et la vérification, et c'est toi qui réponds.

### Chez ton propre hébergeur

**Exporter la page** écrit le dossier `dist/page` à côté de ton projet. Dépose tout son contenu chez un hébergeur de pages web : il ne dépend d'aucun service.

### Ce qu'il faut savoir

- Un jeu en 3D demande WebGPU : Chrome ou Edge à jour, sur ordinateur et sur Android, ou Safari 26. Un jeu en 2D marche aussi sans.
- Un jeu qui rejoint un serveur au lancement ne se publie pas ainsi : voir [Multijoueur](Multijoueur).
- Un jeu pèse 200 Mo au plus. En dessous de 45 Mo, il s'ouvre en quelques secondes avec une bonne connexion.
- Les parties restent dans le navigateur du joueur, sur son appareil.

## Construire ton jeu

Dans l'éditeur, clique sur **Exporter → Jeu pour ordinateur** (Ctrl+B). Le résultat est dans `dist`, dans le dossier de ton projet : le programme du jeu, sans éditeur ni accès pour une IA, et tes fichiers réunis dans `data.sepak`. Il se lance sur un PC où rien d'autre n'est installé.

Le build est fait pour ton système. Pour les autres, voir [Plateformes](Plateformes).

Un jeu en ligne donne deux dossiers :

| Dossier | Pour qui |
|---|---|
| `game` | les joueurs ; l'adresse du serveur est dans `multijoueur.toml` |
| `serveur` | la machine qui accueille la partie, voir [Déployer un serveur](Deployer-un-serveur) |

Pour automatiser, depuis les sources du moteur :

```bash
cargo run --release -p se_build --bin sebuild -- mon_jeu.seproj --out dist/MonJeu
```

Les chemins de ton ordinateur, donc le nom de ton compte, sont retirés des programmes. Pour un programme que tu compiles toi-même, utilise `sebuild --cargo build --release -p …`, puis `sebuild --check fichier`.

### Avant de distribuer

1. Copie le dossier sur un autre ordinateur et joue une partie entière.
2. Vérifie que `LICENCES.txt` est bien dans le dossier.
3. Compresse le dossier en `.zip` pour un site comme itch.io, ou suis la partie Steam.

## Steam

Renseigne ton identifiant dans le `.seproj` :

```toml
[steam]
app_id = 480              # 480 est l'identifiant de test de Steam
depot_id = 481            # dépôt Windows
linux_depot_id = 482      # facultatif
require_steam = false     # true : le jeu doit être lancé par Steam
```

Puis construis avec l'option `--steam`. Le build ajoute la bibliothèque de Steam et des scripts pour `steamcmd`, l'outil de Valve qui envoie une version. Le compte Steamworks et ses frais sont à ta charge.

Le moteur sait utiliser les succès, les sauvegardes Steam Cloud et l'overlay. Les achats dans le jeu avec de l'argent réel ne sont pas actifs.

## Android

1. Choisis l'identifiant de ton application avant la première publication, car il ne change plus ensuite : voir [les réglages du téléphone](Formats-de-fichiers#téléphone).
2. Clique sur **Exporter → Jeu pour Android**. Le fichier `.apk` est dans `dist/android/game`. Depuis les sources du moteur, il faut le NDK d'Android ; un moteur installé contient déjà le nécessaire.
3. Copie le fichier sur ton téléphone et ouvre-le. Android demande d'autoriser l'installation depuis cette source.

> [!IMPORTANT]
> Garde une copie de ta clé de signature, hors de ton projet. Elle est créée au premier build, qui indique son dossier. Sans elle, tes joueurs ne pourront plus mettre ton jeu à jour.

Il faut Android 9 ou plus récent. Google Play demande un autre format, `.aab`, que le moteur ne produit pas encore : distribue l'`.apk` toi-même.

Pour un jeu en ligne, `address` dans `[multiplayer]` doit être l'adresse de ton serveur. `127.0.0.1` désigne le téléphone lui-même.

## Après la sortie

Tu peux savoir où tes joueurs s'arrêtent et ce qui fait planter ton jeu, avec leur accord : voir [Suivre son jeu](Suivre-son-jeu). Pour accepter les créations des joueurs, voir [Mods](Mods).

**Suite :** [Plateformes](Plateformes) · [Suivre son jeu](Suivre-son-jeu) · [Déployer un serveur](Deployer-un-serveur)
