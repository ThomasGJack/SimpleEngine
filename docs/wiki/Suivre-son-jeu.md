# Suivre son jeu : plantages, statistiques, parties en ligne

Une fois ton jeu publié, tu peux savoir où les joueurs s'arrêtent, quelle ligne le fait planter, et leur permettre de continuer une partie sur un autre PC. Rien n'est envoyé sans l'accord du joueur.

## Essayer sur son PC

Dans l'éditeur : **Fichier > Joueurs et plantages… > Démarrer un serveur d'essai**. Avec une IA : « relie mon jeu au serveur d'essai » (outil `creator_setup` avec `local: true`).

Lance ensuite ton jeu buildé ou le client. Il demande l'accord au premier lancement. Joue, quitte, puis relis les chiffres dans la fenêtre. Le serveur d'essai n'est joignable que depuis ton PC.

## Ce que voit le joueur

Au premier lancement, un écran propose deux cases, décochées : **Envoyer les plantages** et **Envoyer les statistiques de jeu**. « Ne rien envoyer » a la même taille que l'autre bouton. Un refus n'ouvre aucune connexion et n'enregistre rien.

Un bouton dont l'action est `privacy` rouvre cet écran : le joueur change d'avis, ou efface ce qui a déjà été envoyé. Le menu de pause fourni avec le moteur a ce bouton. **Garde-le dans tes propres menus.** En ligne, la même question est posée avant la partie, et `/vieprivee` dans le chat rouvre l'écran.

| Envoyé | Jamais envoyé |
|---|---|
| Message de l'erreur, pile d'appels, version, système | Nom du compte, chemins personnels, discussion |
| Niveaux, durée, images par seconde, carte graphique | Nom, adresse e-mail, position |
| Un numéro tiré au hasard | Ce que le joueur n'a pas accepté |

## Lire les chiffres

La fenêtre **Joueurs et plantages** montre les niveaux du plus abandonné au moins abandonné, les images par seconde de chaque machine, et une fiche par plantage : cent plantages identiques donnent une fiche, avec le fichier et la ligne.

Un script annonce les niveaux. Sans lui, le niveau est le nom de la scène :

```lua
stats.level("foret")
stats.level_done()
```

Une IA lit la même chose par MCP : « quel niveau mes joueurs abandonnent-ils le plus, et pourquoi ? » (`creator_dashboard`, `creator_crashes`, `creator_crash`).

## Enregistrer la partie

```lua
save.write("partie-1", "Forêt, niveau 12", { pieces = 40 })

if not save.load("partie-1") then
    log.info("nouvelle partie")
end
```

`save.write` garde toute la scène, le niveau en cours et l'état des scripts. Un bouton dont l'action est `saves` ouvre l'écran des parties. Si ton jeu est relié à un serveur, le joueur peut y choisir **Garder mes parties en ligne**, sans compte ni adresse e-mail. Pour continuer sur un autre PC, il y entre un code de huit lettres. Si les deux PC ont avancé chacun de leur côté, rien n'est écrasé : il garde l'une, l'autre ou les deux.

Dans un jeu multijoueur, c'est le serveur du jeu qui garde les personnages : ces fonctions servent aux jeux solo.

## Héberger pour de vrai

Sur ta machine en ligne, derrière un serveur web en HTTPS :

```bash
cargo run --release -p se_creator --features server -- --root createur --add mon_jeu
cargo run --release -p se_creator --features server -- --root createur --bind 127.0.0.1:7950
```

La première commande donne le jeton qui ouvre ton tableau de bord. Donne-le à l'éditeur avec `creator_setup` (`url`, `token`) : il reste sur ton PC, hors du projet.

Un portail de mods (`se_portal`) rend le même service si son dossier contient `createurs/`, créé par `--root <portail>/createurs --add mon_jeu`.

Tu es responsable des données de tes joueurs : indique dans ta page de jeu ce que tu reçois et combien de temps tu le gardes.
