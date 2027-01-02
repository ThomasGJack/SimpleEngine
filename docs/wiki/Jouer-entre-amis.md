# Jouer entre amis avec un code

À la fin de cette page, tu sauras inviter un ami dans ta partie, ou dans l'éditeur, en lui dictant six caractères. Aucune adresse à chercher, aucun port à ouvrir sur la box.

> Prévu pour la version 0.3. Par internet, un jeu en ligne neuf passe par le relais de SimpleEngine : voir [plus bas](#par-internet--le-relais).

## Inviter

1. Dans le jeu, ouvre le menu de pause (**Échap**) et clique sur **Inviter des amis**. **F6** y va directement.
2. Donne le code affiché : dicte-le, envoie le lien, ou fais scanner le QR code avec un téléphone.
3. Ton ami choisit **Jouer entre amis** à l'accueil du même jeu, tape le code et clique sur **Rejoindre**. Un lien reçu se colle dans le même champ avec **Ctrl+V**.

Un code vaut pour une partie et expire au bout de quatre heures ; un nouveau le remplace alors. L'écran d'invitation permet de le changer, de l'annuler, et de retirer quelqu'un. Le code change aussi quand tu retires un ami, pour qu'il ne revienne pas avec.

Tous les modèles de jeu à plusieurs ont ce bouton dès leur création, comme les jeux passés en ligne par `make_multiplayer`.

## Quand l'hôte s'en va

La partie tourne sur l'ordinateur de celui qui invite. S'il quitte, ou si sa connexion est coupée, elle reprend chez un autre joueur, avec les scores, les objets et les positions. Le code reste le même, et l'ancien hôte peut revenir avec.

Une copie de la partie est gardée chez l'ami qui la reprendra. Lors d'une coupure brutale, on perd au plus la dernière seconde. Si personne ne peut la reprendre (tout le monde joue dans un navigateur, par exemple), elle reste en pause.

## Créer à deux

Dans l'éditeur, **Fichier > Collaboration… > Inviter à créer** donne un code du même genre. Ton ami ouvre son éditeur, tape le code dans la même fenêtre et clique sur **Créer avec lui** : il voit ta scène, et vous la modifiez ensemble.

**Inviter à jouer** ouvre plutôt la partie d'essai en cours.

Par l'IA : « ouvre ma partie à deux amis » (`invite_open`), « qui est là ? » (`invite_status`), « rejoins le code 8E9EC9 » (`invite_join`).

## Ce qu'il faut savoir

- **Tout est chiffré** d'un joueur à l'autre. Le relais transporte les paquets sans pouvoir les lire.
- **Le lien est plus sûr que le code dicté.** Il contient un secret que le relais ne voit pas, et qui prouve que l'on parle au bon hôte. Avec un code tapé, on fait confiance au relais.
- **Le jeu ne montre jamais l'adresse d'un joueur.** Une connexion directe relie pourtant deux ordinateurs : quelqu'un qui surveille son propre réseau peut voir l'adresse de l'autre. L'option `--hide-address` fait tout passer par le relais en ligne du jeu, même entre deux joueurs de la même maison.
- **Un hôte peut tricher.** Les règles tournent chez lui. Entre amis, cela suffit. Pour un jeu avec classement, garde un [vrai serveur](Deployer-un-serveur).
- **Un code ne se devine pas** : il y en a un milliard, il expire, et les essais sont comptés.

## Régler son jeu

Dans le `.seproj` :

```toml
[multiplayer]
server = "serveur.seserver"
friends = true        # le jeu s'ouvre sur « Jouer entre amis » ; inutile avec un menu à toi
relay = "serelais://relais.exemple.fr:4700/CLÉ?web=wss://relais.exemple.fr/"
page = "https://exemple.fr/mon-jeu/"   # le lien ouvre le jeu dans un navigateur
```

Un jeu en ligne neuf a déjà la ligne `relay` du relais de SimpleEngine. Sans `relay`, les codes marchent dans la même maison. Sans `page`, le lien ouvre le jeu installé.

Dans un écran à toi, trois actions de bouton suffisent :

| Action | Effet |
|---|---|
| `invite` | Ouvre la partie, au besoin, et montre le code |
| `join` | Rejoint le code du champ `online.code` (code, lien ou adresse) |
| `server` | Rejoint le serveur du jeu, à l'adresse de `[multiplayer]` |
| `open:entre_amis` | Montre l'écran tout prêt ; il propose le serveur du jeu quand le jeu en a un |

## Par internet : le relais

Deux box ne se trouvent pas toutes seules. Un petit programme, `serelais`, les présente l'une à l'autre. Ensuite les joueurs se parlent en direct ; quand leurs réseaux l'interdisent, le relais transporte la partie. Selon une [mesure publiée](https://arxiv.org/abs/2510.27500v1), c'est le cas d'environ trois connexions sur dix.

SimpleEngine en tient un, que les jeux en ligne neufs utilisent. Pour un jeu plus ancien, ajoute cette ligne dans `[multiplayer]` :

```toml
relay = "serelais://se.simplegames.fr:4700/024c8fd472f812f6807e35db6a9131657413fd3dc892f12875b0c405a31b0044?web=wss://se.simplegames.fr/relais"
```

Il est offert sans garantie de place ni de disponibilité. Pour un jeu très joué, prends le tien.

Pour essayer le tien sur ton ordinateur :

```
cargo run --release -p se_invite --features relay --bin serelais
```

Il affiche l'adresse à mettre dans `relay`. La variable `SE_RELAY` la remplace le temps d'un essai.

Pour tes joueurs, lance-le sur un serveur avec une adresse publique : `serelais --name relais.exemple.fr --web wss://relais.exemple.fr/`. Il écoute sur le port 4700, en UDP et en TCP. Un navigateur sur une page `https` exige une adresse `wss://` : place un serveur web comme Caddy devant le port TCP. Garde le fichier `serelais.key` : sans lui, l'adresse du relais change.

Le relais ne garde rien sur le disque, à part cette clé. Un joueur relayé reçoit en général moins de 20 Ko/s ; au-delà de 64 Ko/s dans la durée, le relais freine.

## Dans un navigateur

`sebuild mon-jeu.seproj --web` met le relais du projet dans la page. Avec un code dans l'adresse, elle rejoint la partie ; sans code ni serveur, elle le demande. Un joueur dans un navigateur passe toujours par le relais et ne peut pas devenir l'hôte.

**Suite :** [Multijoueur](Multijoueur) · [Créer en équipe](Creer-en-equipe) · [Déployer un serveur](Deployer-un-serveur)
