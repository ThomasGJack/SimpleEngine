# Suivre son jeu

À la fin de cette page, tu sauras où tes joueurs s'arrêtent, quelle ligne fait planter ton jeu, et comment leur permettre de continuer une partie sur un autre PC. Rien n'est envoyé sans l'accord du joueur.

> [!NOTE]
> Cette partie n'a été testée qu'en local. SimpleEngine n'héberge pas tes chiffres : pour un jeu publié, tu installes ton propre serveur, expliqué plus bas.

## Essayer sur ton PC

1. Dans l'éditeur, ouvre **Fichier > Joueurs et plantages…**, puis clique sur **Démarrer un serveur d'essai**. Avec une IA : « relie mon jeu au serveur d'essai » (outil `creator_setup` avec `local: true`).
2. Lance ton jeu après un build. Il demande l'accord au premier lancement.
3. Joue, quitte, puis relis les chiffres dans la même fenêtre.

Ce serveur d'essai n'est joignable que depuis ton PC.

## Ce que voit le joueur

Un écran propose deux cases décochées : **Envoyer les plantages** et **Envoyer les statistiques de jeu**. En cas de refus, rien n'est envoyé ni enregistré.

Un bouton dont l'action est `privacy` rouvre cet écran, pour changer d'avis ou effacer ce qui a été envoyé. Le menu de pause fourni avec le moteur en a un : garde-le dans tes propres menus. En ligne, la question est posée avant la partie, et `/vieprivee` dans la discussion rouvre l'écran.

| Envoyé, si le joueur accepte | Jamais envoyé |
|---|---|
| message de l'erreur, pile d'appels (la suite de fonctions qui y mène), version, système | nom du compte, chemins personnels, discussion |
| niveaux, durée, images par seconde, carte graphique | nom, adresse e-mail, position |
| un numéro tiré au hasard | |

Le serveur n'écrit pas les adresses IP et efface les statistiques de partie après 395 jours.

## Lire les chiffres

La fenêtre **Joueurs et plantages** montre :

- les niveaux, du plus abandonné au moins abandonné ;
- les images par seconde de chaque type de machine ;
- une fiche par plantage, avec le fichier et la ligne. Cent plantages identiques donnent une seule fiche.

Un niveau compte comme abandonné quand le joueur ne l'a pas fini et n'est pas revenu depuis 7 jours. Un script annonce les niveaux ; sans lui, le niveau est le nom de la scène :

```lua
stats.level("foret")
stats.level_done()
```

Avec une IA, demande « quel niveau mes joueurs abandonnent-ils le plus, et pourquoi ? ». Elle lit `creator_dashboard`, `creator_crashes` et `creator_crash`, puis marque un plantage corrigé avec `creator_crash_fixed`.

## Enregistrer la partie

```lua
save.write("partie-1", "Forêt, niveau 12", { pieces = 40 })

if not save.load("partie-1") then
    log.info("nouvelle partie")
end
```

`save.write` prend un nom, un titre à montrer au joueur et tes propres données. Il garde aussi toute la scène et l'état des scripts.
Le niveau en cours est gardé avec le reste.

`save.list`, `save.data` et `save.delete` complètent l'ensemble. Un bouton dont l'action est `saves` ouvre l'écran des parties enregistrées.

Si ton jeu est relié à un serveur, le joueur peut choisir **Garder mes parties en ligne**, sans compte ni adresse e-mail. Sur un autre PC, il entre un code de huit caractères pour les retrouver. Si les deux PC ont avancé chacun de leur côté, rien n'est écrasé : il garde l'une, l'autre ou les deux.

Ces fonctions servent aux jeux solo. Dans un jeu multijoueur, c'est le serveur du jeu qui garde les personnages.

## Installer ton propre serveur

Il te faut une machine en ligne avec un serveur web en HTTPS, qui transmet les demandes au programme ci-dessous. Depuis les sources du moteur :

```bash
cargo run --release -p se_creator --features server -- --root createur --add mon_jeu
cargo run --release -p se_creator --features server -- --root createur --bind 127.0.0.1:7950
```

La première commande affiche **une seule fois** le jeton qui ouvre ton tableau de bord. Donne-le à l'éditeur avec l'outil `creator_setup` (`url` et `token`) : il reste sur ton PC, hors du projet. Le `.seproj` garde seulement ceci :

```toml
[creator]
url = "https://stats.monjeu.example"
game = "mon_jeu"
cloud_saves = true
```

Si tu héberges un portail de [mods](Mods) avec `se_portal`, il rend le même service dès que son dossier contient `createurs/`, créé par la première commande avec `--root <portail>/createurs`.

Ouvre `/equipe` sur ton serveur pour lire les plantages dans un navigateur, avec le même jeton : tri par version, détail, et tâche GitHub préparée en un clic.

Les limites se règlent dans `createur/mon_jeu/regles.json`, puis en relançant le programme. Tout est facultatif :

```json
{
  "keep_days": 90,
  "forget_crashes": true,
  "per_minute": 30,
  "per_day": 60,
  "copies": 7,
  "repository": "compte/depot"
}
```

`keep_days` est la durée de conservation, `forget_crashes` l'applique aussi aux plantages, `per_minute` (par adresse) et `per_day` (par joueur) limitent les envois, `copies` est le nombre de sauvegardes quotidiennes gardées. Un joueur qui demande l'effacement disparaît aussi de ces copies.

Tu es responsable des données de tes joueurs. Indique sur la page de ton jeu ce que tu reçois et combien de temps tu le gardes.

**Suite :** [Publier et vendre son jeu](Publier-et-vendre-son-jeu) · [Mods](Mods) · [Administrer un serveur](Administrer-un-serveur)
