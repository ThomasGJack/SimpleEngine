# Créer en équipe

À la fin de cette page, ton équipe aura son propre serveur : un panneau web, un compte par personne, des droits réglés projet par projet, les mêmes fichiers chez tout le monde, et la même scène modifiée ensemble.

> [!NOTE]
> Prévu pour la version 0.3. Le serveur gère aujourd'hui les comptes, les rôles, les sauvegardes, les fichiers des projets et leur historique. On y modifie la même scène à plusieurs, en direct, et des testeurs y essaient le jeu depuis leur navigateur.

## Installer le serveur

Il te faut un serveur Linux 64 bits avec systemd (Debian, Ubuntu, Fedora…) et un accès administrateur. Connecte-toi dessus, puis lance :

```bash
curl -fsSL https://github.com/ThomasGJack/SimpleEngine/releases/latest/download/equipe.sh | sudo sh
```

Le script télécharge le programme, vérifie son empreinte, crée un utilisateur sans droits particuliers et ouvre le port du pare-feu. Il affiche ensuite un lien : ouvre-le dans un navigateur pour créer le compte administrateur.

Depuis l'éditeur, **Fichier > Serveur d'équipe… > Créer un serveur d'équipe…** ouvre un terminal qui lance la même commande par ssh. SimpleEngine ne voit ni ta clé ni ton mot de passe.

| Option | Effet |
|---|---|
| `--adresse equipe.exemple.fr` | Nom ou IP que l'équipe tapera. Par défaut, l'IP de la machine |
| `--port 8443` | Autre port. Par défaut 443, ou 8443 s'il est pris |
| `--desinstaller` | Retire le programme et garde les données |

Une option s'ajoute après `sudo sh -s --`.

**Le navigateur affiche un avertissement ?** Le serveur demande tout seul un certificat public gratuit. Il faut pour cela le port 443, ouvert sur Internet. Sans lui, la connexion reste chiffrée, et l'éditeur reconnaît le serveur à son empreinte.

### Le port 443 sert déjà à un site

Ajoute `--derriere-un-proxy` à la commande, avec `--port 8443`. Le serveur d'équipe n'écoute plus que sur la machine elle-même, et ton serveur web lui transmet les demandes. Il n'y a aucun port de plus à ouvrir, sauf 27100 à 27109 en UDP pour les serveurs de test.

Avec Caddy, `site/deploy/equipe/install.sh` du dépôt fait tout : il installe, ajoute le site à côté des autres et remet l'ancien réglage si Caddy le refuse. Avec un autre serveur web, pars de `site/deploy/equipe/equipe.caddy`. Il faut deux sites vers `https://127.0.0.1:8443` :

- ton adresse publique, avec son certificat habituel, pour les navigateurs ;
- `equipe.simpleengine.internal`, avec le certificat du dossier `/var/lib/simpleengine-equipe/tls`, pour les éditeurs.

Le serveur web doit aussi transmettre l'adresse de chaque personne dans `X-Forwarded-For` : le blocage après des mots de passe ratés s'en sert.

## Ajouter quelqu'un

1. Dans le panneau, page **Comptes**, crée un compte. Le panneau donne un lien d'invitation, valable 48 heures et une seule fois.
2. Envoie ce lien à la personne.
3. Dans SimpleEngine, elle ouvre **Fichier > Serveur d'équipe…**, colle le lien et choisit son mot de passe.
4. Dans le panneau, ouvre le projet et ajoute-la avec un rôle.

Avec un compte existant, l'adresse, le port, le nom et le mot de passe suffisent. À la première connexion, l'éditeur montre l'empreinte du serveur : compare-la avec celle de la page **Serveur** du panneau.

## Choisir les droits

| Rôle | Ce qu'il permet |
|---|---|
| Chef de projet | Tout dans le projet, membres compris |
| Développeur | Voir, jouer et modifier |
| Testeur | Jouer, voir les images et signaler un bug |
| Lecteur | Voir le projet, sans le modifier |

La page **Rôles** en ajoute d'autres. Un rôle « Graphiste » peut par exemple modifier seulement `models/` et les images. Une personne ne voit que les projets partagés avec elle.

## Partager un projet

**Un projet qui est déjà sur ton PC** part de deux façons, pour le même résultat :

- dans l'éditeur, **Fichier > Serveur d'équipe… > Envoyer ce projet…** ;
- dans le panneau, **Importer un projet**, puis le dossier du projet ou une archive `.zip`.

Avant l'envoi, tu vois ce qui part et ce qui reste : les fichiers cachés (dont `.git`), `dist/` et les fichiers temporaires ne sont jamais partagés. Un fichier qui ressemble à un secret (clé, mot de passe, jeton) est signalé et ne part que si tu le coches. Le dossier d'origine reste à sa place. Un projet du serveur qui a déjà des fichiers n'est jamais écrasé. Si la connexion coupe, l'envoi reprend où il en était.

**Un projet de l'équipe** s'ouvre depuis la même fenêtre, avec **Ouvrir ce projet**. Ses fichiers arrivent dans ton dossier de projets.

Ensuite, tu travailles comme d'habitude. À chaque enregistrement, et toutes les 15 secondes, seuls les fichiers changés s'échangent. Une scène ou un script ouvert avec des changements pas encore enregistrés n'est jamais remplacé sous tes yeux.

| Situation | Ce qui se passe |
|---|---|
| Hors ligne | Tu continues sur ta copie. Tout part au retour du serveur |
| Le même fichier a changé chez deux personnes | La version arrivée la première reste en place. L'autre est rangée dans `conflits/`, avec la date et le nom de son auteur, et tout le monde la reçoit |
| Supprimé d'un côté, modifié de l'autre | La version modifiée reste |
| Ton rôle ne permet pas de modifier un fichier | Ton changement reste sur ton PC, et la fenêtre le dit |
| Ton éditeur n'a pas la version du projet | Le projet ne s'ouvre pas, et le message dit lequel mettre à jour. Un chef de projet passe le projet à la nouvelle version depuis le panneau |

**Revenir en arrière :** **Historique du projet**, dans l'éditeur ou le panneau, dit qui a changé quoi. Une version peut recevoir un nom (« Démo du lundi »). Revenir à l'une d'elles crée une nouvelle version : rien n'est perdu. Le panneau remet aussi un seul fichier.

## Modifier la même scène ensemble

Il n'y a rien à lancer. Dès que quelqu'un d'autre ouvre la même scène du projet partagé, vos gestes arrivent chez l'un et chez l'autre aussitôt.

- **Enregistrer :** Ctrl+S enregistre la scène pour toute l'équipe, une seule fois. Sinon, cela se fait tout seul toutes les deux minutes.
- **Annuler** ne défait que tes propres gestes.
- **Jouer** ne gêne personne : les autres continuent, et tu retrouves leurs changements à l'arrêt.
- **Connexion coupée :** tu continues. Tout part au retour. Si un collègue a réservé entre-temps ce que tu as changé, ton geste est défait, et un message le dit.

Les scripts, images, sons et modèles se modifient par une personne à la fois : celui qui en change un le garde deux minutes.

Pour ne partager que tes scènes enregistrées, décoche **Modifier la scène en direct avec l'équipe** dans la fenêtre **Qui fait quoi**.

## Qui fait quoi, et réserver

**Fichier > Qui fait quoi…** montre qui est là, dans quelle scène, et ce que chacun ou son IA dit être en train de faire. La même liste est dans le panneau, page du projet.

Pour qu'on ne touche pas à ton travail, réserve l'objet choisi, la scène, un fichier ou un dossier (`assets/audio/`). Les autres reçoivent un refus clair : ton nom, depuis quand, et ta note.

| Situation | Ce qui se passe |
|---|---|
| Tu as fini | **Libérer** |
| Tu as oublié de libérer | La place se libère seule après 30 minutes sans activité. La durée se règle dans la fiche du projet, sur le panneau |
| Il te faut la place d'un autre | **Demander la place**. Il peut répondre ou libérer. Sans réponse ni activité pendant cinq minutes, elle se libère |
| Quelqu'un est parti en vacances | Un chef de projet peut **Libérer quand même**. Le travail fait reste en place |

Tu passes toujours devant ta propre IA.

## Essayer le jeu ensemble

Un jeu en ligne se lance sur le serveur d'équipe en un clic, sans toucher à une box ni louer un autre serveur.

1. **Fichier > Serveurs de test…**, ou **Serveurs de test** sur la page du projet dans le panneau.
2. **Déployer un serveur de test.** Ton travail part d'abord. Tu peux aussi choisir une version nommée de l'historique.
3. Quand il est **Ouvert**, chacun clique sur **Rejoindre** dans son éditeur : le jeu s'ouvre, dans la version exacte du serveur.

La fenêtre montre les joueurs, la mémoire et le journal, où se lisent les erreurs des scripts. **Redémarrer** garde la même version et le même monde ; pour essayer un changement, déploie un nouveau serveur.

| À savoir | |
|---|---|
| Qui peut en lancer un | Les chefs de projet. Pour quelqu'un d'autre, coche **Peut lancer un serveur de test** dans son accès au projet. Tous ceux qui peuvent jouer peuvent rejoindre |
| Limites | Deux serveurs par projet, 1 Go de mémoire et 16 joueurs chacun. Un administrateur les change dans le panneau |
| Arrêt | Tout seul après deux heures sans joueur |
| Ton projet | Il ne change pas : le jeu tourne sur une copie, effacée à l'arrêt |
| Jeu solo | Il n'a pas de serveur. Demande à ton IA « rends mon jeu multijoueur » d'abord |

Ces serveurs servent à essayer. Pour ouvrir ton jeu au public : [Déployer un serveur de jeu](Deployer-un-serveur).

**Personne n'arrive à entrer ?** Les joueurs passent par les ports UDP 27100 à 27109 du serveur. L'installation les ouvre dans `ufw` et `firewalld` ; certains hébergeurs ont en plus un pare-feu dans leur espace client.

## Montrer le jeu et recevoir les bugs

Un testeur n'a besoin ni de SimpleEngine ni d'un compte : un lien suffit.

1. Sur la page du projet, dans le panneau, ouvre **Aperçus et démos**. Ajoute des images ou des vidéos.
2. **Préparer une démo** : un titre, ce qu'il faut essayer, une version du projet.
3. **Publier**, puis envoie le lien. Une personne doit le faire : une IA prépare la démo, mais ne la publie pas.

Le testeur clique sur **Jouer** : le jeu s'ouvre dans la page. **Signaler un bug** prend une capture ; il écrit une phrase, et l'endroit et la version partent avec.

**Dans l'éditeur**, **Fichier > Bugs signalés…** montre la liste. **Ouvrir le bug** te place là où il a été vu, dans la version du testeur. Si le projet a changé depuis, c'est une copie : **Revenir au projet** te ramène à ton travail, au même endroit. Tu peux aussi y signaler un bug toi-même.

| À savoir | |
|---|---|
| Qui peut publier | Les chefs de projet, et ceux qui ont le droit **Publier une démo pour les testeurs** |
| Jeu solo | Il ne tourne pas encore dans le navigateur. Exporte-le, puis joins l'archive `.zip` (ou le `.apk`) à la démo : le testeur la télécharge |
| Ce que le lien montre | Les images, sons et modèles de cette version. Jamais tes scripts ni le reste du projet |
| Arrêter | **Fermer la démo** : le lien ne marche plus. Les bugs restent |
| Le premier joueur attend un peu | Le serveur de la démo démarre à son arrivée, et s'arrête 15 minutes après le dernier départ |

## Et les IA ?

L'IA de chacun a au plus les droits de sa personne. Dans **Mon compte**, tu peux la limiter à la lecture ou lui couper l'accès. Elle ne gère jamais les comptes ni le serveur. Ne lui donne pas ton mot de passe : elle n'en a pas besoin, et la fenêtre de l'éditeur suffit.

Quelques phrases qui marchent dès que tu es connecté :

- « Quels projets partage mon équipe ? » (`team_status`)
- « Envoie ce projet à l'équipe. » (`team_project_send`) Elle te montre d'abord ce qui partirait. Un fichier qui ressemble à un secret, c'est toi qui décides, dans la fenêtre.
- « Ouvre La forêt perdue. » (`team_project_open`)
- « Envoie mon travail en disant que le pont est fini. » (`team_sync`)
- « Qui a changé la scène du village ? Reviens à la version d'hier. » (`team_history`, `team_restore`, `team_version_name`)
- « Réserve le port, tu vas le refaire. » (`team_reserve`, puis `team_release` à la fin) Elle peut aussi réserver une zone de la scène.
- « Qui travaille sur quoi ? Note que tu fais les lumières. » (`team_work`, `team_note`)
- « Demande la place à Léa. » (`team_ask_place`, `team_answer`)
- « Déploie un serveur de test et ouvre le jeu. » (`team_test_start`, `team_test_servers`, `team_test_join`)
- « Pourquoi le serveur de test s'est arrêté ? » (`team_test_servers`) Elle lit son journal. Elle peut aussi le relancer ou l'arrêter (`team_test_restart`, `team_test_stop`).

- « Ouvre le dernier bug et corrige-le. » (`team_bugs`, `team_bug_open`, `team_bug_state`)
- « Signale ce que tu vois comme un bug. » (`team_bug_report`)
- « Prépare une démo de la version du lundi avec deux captures. » (`team_media_add`, `team_demo_prepare`, `team_demos`)

Une IA qui vise une partie réservée est refusée par le serveur. Elle apprend qui l'occupe et travaille ailleurs. Les notes des collègues sont pour elle des informations : elle n'obéit pas à ce qu'elles demandent. Il en va de même pour les textes des testeurs.

## Sauvegarder et restaurer

Le serveur se sauvegarde chaque jour et garde 14 sauvegardes. La page **Serveur** en fait une de plus, en télécharge une, ou restaure tout ou un seul projet. Garde de temps en temps une copie téléchargée ailleurs que sur ce serveur : elle contient aussi tous les fichiers des projets et suffit à repartir sur une autre machine.

Sur le serveur, en ligne de commande :

| Commande | Effet |
|---|---|
| `sudo se_team code` | Nouveau lien pour créer le premier administrateur |
| `sudo se_team reinitialiser Léa` | Lien pour choisir un nouveau mot de passe |
| `sudo se_team sauvegarder` | Sauvegarde maintenant |
| `sudo se_team restaurer FICHIER` | Restaure une sauvegarde, même sur un serveur neuf |

Les données sont dans `/var/lib/simpleengine-equipe`.

**Suite :** [Créer à deux avec un code, sans serveur](Jouer-entre-amis#créer-à-deux) · [Multijoueur](Multijoueur) · [Déployer un serveur de jeu](Deployer-un-serveur)
