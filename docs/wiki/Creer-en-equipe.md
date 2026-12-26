# Créer en équipe

À la fin de cette page, ton équipe aura son propre serveur : un panneau web, un compte par personne, et des droits réglés projet par projet.

> [!NOTE]
> Prévu pour la version 0.3. Le serveur gère aujourd'hui les comptes, les rôles, les projets et les sauvegardes. Le partage des fichiers et la modification en direct arrivent dans les étapes suivantes. D'ici là, la fenêtre **Collaboration** permet déjà de modifier une scène à plusieurs.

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

## Et les IA ?

L'IA de chacun a au plus les droits de sa personne. Dans **Mon compte**, tu peux la limiter à la lecture ou lui couper l'accès. Elle ne gère jamais les comptes ni le serveur. Ne lui donne pas ton mot de passe : elle n'en a pas besoin, et la fenêtre de l'éditeur suffit.

« Quels projets partage mon équipe ? » marche dès que tu es connecté (outil `team_status`).

## Sauvegarder et restaurer

Le serveur se sauvegarde chaque jour et garde 14 sauvegardes. La page **Serveur** en fait une de plus, en télécharge une, ou restaure tout ou un seul projet. Garde de temps en temps une copie ailleurs que sur ce serveur.

Sur le serveur, en ligne de commande :

| Commande | Effet |
|---|---|
| `sudo se_team code` | Nouveau lien pour créer le premier administrateur |
| `sudo se_team reinitialiser Léa` | Lien pour choisir un nouveau mot de passe |
| `sudo se_team sauvegarder` | Sauvegarde maintenant |
| `sudo se_team restaurer FICHIER` | Restaure une sauvegarde, même sur un serveur neuf |

Les données sont dans `/var/lib/simpleengine-equipe`.

**Suite :** [Multijoueur](Multijoueur) · [Déployer un serveur de jeu](Deployer-un-serveur)
