# Mods (Greffe)

Un jeu fait avec SimpleEngine peut accueillir des **mods** si son créateur le veut. Les mods sont **désactivés par défaut** : le créateur choisit ce qui est moddable, le joueur choisit ce qu'il installe, le serveur impose les siens en multijoueur. *English version : [Mods (English)](Mods-en).*

## Pour le créateur du jeu

1. Ouvrir ce qui est moddable dans la section `[mods]` du `.seproj` (panneau « Mods » de l'éditeur ou outil MCP `mod_set_moddable`) :

```toml
[mods]
enabled = true
components = ["Name", "Sprite", "Transform"]   # composants qu'un mod peut ajouter ou modifier
data = ["donnees/*.json"]                      # données patchables
replaceable = ["voitures/*.png"]               # assets remplaçables
hooks = ["on_vehicle_spawn"]                   # hooks Luau ouverts
permissions = ["entities", "ui"]               # tables de l'API accordées aux scripts
total_conversion = false                       # conversions totales refusées par défaut
```

2. Le build exporte un **kit de mod** (`game/modkit/` : données et assets ouverts, schémas des composants, liste des hooks, doc générée) que l'éditeur ouvre avec `--modkit`.

## Pour le moddeur

Un mod est un dossier ou une archive `.semod` :

```
auteur.mon_mod/
  mod.toml            # id, nom, version (semver), licence, compatibilité, dépendances, permissions
  assets/             # ajoute ou remplace des fichiers (remplaçables seulement)
  patches/            # donnees/vehicules.json.patch (JSON Merge Patch) ou .jsonpatch (JSON Patch)
  server/ client/ shared/   # scripts Luau
  i18n/fr.json, i18n/en.json
```

- **Patchs** : JSON Merge Patch, les tableaux d'objets sont fusionnés par `id` (`"_remove": true` retire un élément).
- **Scripts** : sandbox Luau ; `export(nom, fn)` / `exports["auteur.mod"].nom()` entre mods, `events.on/emit` (espace de noms = id du mod), `hooks.on("on_vehicle_spawn", fn)`, `mod.set/get` pour les données (dans l'ECS, sous `<id>:Nom`). Une table de l'API non accordée coupe le mod ; 3 plantages le désactivent.
- **Ordre de chargement** : par les dépendances uniquement. Deux mods sans lien qui modifient la même clé bloquent le lancement avec un message qui les nomme.

### Avec l'IA (MCP)

| Outil | Rôle |
|---|---|
| `mod_create` | Crée le squelette (`donnees`, `script` ou `asset`) |
| `mod_check` | Manifeste, compatibilité, permissions, graphe des dépendances, pose sur le jeu |
| `mod_test` | Lance les scripts serveur sans fenêtre : erreurs, plantages, entités créées, ms par pas |
| `mod_translate` | Clés à traduire, puis écriture des textes traduits par l'IA |
| `mod_publish` | Signe (clé de l'auteur gardée hors du mod), publie dans le dépôt, crée un modpack et son code court |

## Pour le joueur

- `client --mods DOSSIER` ou le dossier `mods/` à côté du jeu ; `--no-mods` pour jouer sans.
- **Profils** : `--profile NOM` garde un jeu de mods à part (`profils/<nom>/mods/` dans les données du joueur).
- **Modpacks** : `--depot DOSSIER --modpack CODE` installe tous les mods d'un modpack depuis son code court (8 caractères, tirets et minuscules acceptés).
- **Mises à jour** : `--mods-update` met à jour les mods du profil et affiche le journal des changements.
- **Mode sans échec** : si un lancement avec des mods plante, le suivant démarre sans mods.

## En multijoueur

Le serveur impose ses mods (section `[mods]` du `.seserver`) : le joueur voit « moddé » ou « vanilla » et la taille à télécharger, le client télécharge les mods par hash (`--mods-url`), et le serveur refuse un mod manquant, modifié ou coupé avec un message qui le nomme. Par défaut, seuls les mods signés sont acceptés ; les mods client optionnels passent par une liste blanche, et aucun n'est accepté en partie classée.

## Le portail se.simplegames.fr

Le portail publie les mods après une analyse automatique et une **revue humaine**. On y trouve les profils des moddeurs, les commentaires, les notes, le suivi des bugs, les badges et les game jams. Un mod signalé trois fois repart en revue ; le contenu adulte est caché par défaut. SimpleEngine ne prend **aucune commission** ; un mod n'est payant que si le créateur du jeu l'autorise. Dans le jeu : `client --portal URL --install auteur.mod`.

## Mods natifs (DLL)

Un mod peut contenir une bibliothèque native (section `[native]` de `mod.toml`). Ce code n'est **pas dans la sandbox** : il s'installe à la main uniquement, le jeu demande la confirmation du joueur avant de le charger (et redemande si le mod change), et les serveurs avec anti-triche le refusent.

## Le navigateur en jeu et le Steam Workshop

Le menu principal a un bouton **Mods** : on y parcourt le dépôt (`--depot`) ou le portail (`--portal`), on filtre par tag, on trie et on installe ou désinstalle en un clic (effet au prochain lancement). Les mods auxquels on s'abonne sur le **Steam Workshop** sont installés au démarrage dans le profil actif, s'ils sont signés. Pour publier : `client --project jeu.seproj --workshop-publish mon_mod.semod`.
