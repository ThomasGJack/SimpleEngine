# Mods

À la fin de cette page, tu sauras ouvrir ton jeu aux mods, en écrire un et en installer. Un **mod** est un ajout fait par un joueur : une voiture, une traduction, une règle. *English version: [Mods (English)](Mods-en).*

Les mods sont désactivés par défaut. Le créateur choisit ce qui peut changer, le joueur choisit ce qu'il installe et, en ligne, le serveur impose les siens.

<p align="center"><img src="https://raw.githubusercontent.com/ThomasGJack/SimpleEngine/main/docs/images/navigateur_mods.jpg" alt="Écran Mods en jeu : liste, tri et boutons Installer et Désinstaller" width="760"></p>

## Ouvrir ton jeu aux mods

Dans l'éditeur, l'onglet **Mods** coche ce qui est modifiable. Une IA fait la même chose avec `mod_set_moddable`. Le résultat est dans le `.seproj` :

```toml
[mods]
enabled = true
components = ["Name", "Sprite", "Transform"]   # composants qu'un mod peut ajouter ou changer
data = ["donnees/*.json"]                      # données modifiables
replaceable = ["voitures/*.png"]               # images, sons ou modèles remplaçables
hooks = ["on_vehicle_spawn"]                   # moments où un script de mod peut agir
permissions = ["entities", "ui", "hooks"]      # parties de l'API accordées aux scripts
total_conversion = false                       # un mod ne peut pas remplacer tout le jeu
```

Permissions possibles : `entities`, `ui`, `audio`, `input`, `render`, `net_events`, `db`, `hooks`, `exports`. Pour des mods de décoration, aucune n'est nécessaire.

Le build ajoute un **kit de mod** au jeu, dans `game/modkit/`. Il contient seulement ce que tu as ouvert, avec sa documentation. Le moddeur l'ouvre ainsi :

```bash
cargo run --release -p editor -- --modkit chemin/vers/game/modkit
```

## Écrire un mod

Un mod est un dossier, ou une archive `.semod` :

```
alex.taxi-jaune/
  mod.toml                    fiche du mod
  assets/                     fichiers ajoutés ou remplacés
  patches/                    changements de données
    donnees/vehicules.json.patch
  server/  client/  shared/   scripts Luau
  i18n/fr.json                textes traduisibles
```

L'identifiant s'écrit `auteur.nom`, avec des minuscules, des chiffres et des tirets. Une fiche minimale :

```toml
version = 1
id = "alex.taxi-jaune"
name = "Taxi jaune"
mod_version = "1.0.0"
license = "CC-BY-4.0"

[compat]
game = "ma-ville"          # identifiant du jeu, donné par le kit de mod
game_version = ">=0.1"

[dependencies]
"lib.ui-commune" = "^2.0"  # facultatif

[permissions]
requests = ["entities"]
```

**Changer des données.** Un fichier `.patch` suit le format JSON Merge Patch : il contient seulement ce qui change. Les objets d'une liste sont reconnus par leur `id`, et `"_remove": true` en retire un. Le format JSON Patch est aussi accepté, avec l'extension `.jsonpatch`.

**Ajouter un script.** Il tourne dans un espace fermé, sans accès aux fichiers ni à Internet. Il peut :

- agir à un moment ouvert par le jeu : `hooks.on("on_vehicle_spawn", fn)` ;
- garder une valeur sur un objet : `mod.set(e, "Turbo", v)` et `mod.get(e, "Turbo")` ;
- proposer une fonction aux autres mods : `export("nom", fn)`, appelée par `exports["alex.taxi-jaune"].nom()`.

Un script qui utilise une permission refusée est arrêté tout de suite. Au troisième plantage, le mod est désactivé.

**Ordre de chargement.** Il vient des dépendances. Si deux mods sans lien changent la même donnée, le jeu ne se lance pas et nomme les deux.

### Avec une IA

« Crée un mod qui ajoute un taxi jaune, puis vérifie-le » suffit.

| Outil | Rôle |
|---|---|
| `mod_create` | crée le dossier et la fiche |
| `mod_check` | vérifie la fiche, la compatibilité, les permissions et les conflits |
| `mod_test` | lance les scripts du serveur sans fenêtre et mesure leur durée |
| `mod_translate` | liste les textes à traduire, puis écrit la traduction |
| `mod_publish` | signe le mod et l'ajoute au dépôt du projet ; peut créer un modpack |

La signature utilise une clé créée au premier appel et gardée hors du mod. Sauvegarde-la : elle prouve que les versions suivantes viennent de toi.

## Installer des mods

Place les mods dans un dossier `mods/` à côté du jeu, ou passe par le bouton **Mods** du menu principal. Un changement s'applique au lancement suivant. Si le jeu plante avec des mods, le lancement d'après se fait sans eux.

| Option du jeu | Effet |
|---|---|
| `--mods DOSSIER` | utilise un autre dossier |
| `--no-mods` | joue sans mods |
| `--profile NOM` | garde un ensemble de mods à part |
| `--depot DOSSIER --modpack CODE` | installe un ensemble à partir de son code de 8 caractères |
| `--depot DOSSIER --mods-update` | met à jour les mods du profil et montre les changements |
| `--portal URL --install auteur.mod` | installe depuis un portail en ligne |

Un **dépôt** est un simple dossier de mods à partager. Un **modpack** est une liste de mods avec leurs versions exactes.

## En multijoueur

Le serveur choisit ses mods dans son `.seserver` :

```toml
[mods]
dir = "mods"            # dossier des mods, à côté du .seserver
verified_only = true    # seulement des mods signés (par défaut)
ranked = false          # true : aucun mod personnel accepté
```

Le jeu les télécharge derrière l'écran de chargement avant d'entrer, avec `--mods-url`, et contrôle leur empreinte. Ils passent par le port TCP de même numéro que le port UDP du jeu : ouvre les deux. Un joueur dont un mod manque ou a été modifié est refusé, avec un message qui le nomme. `client_whitelist` autorise des mods personnels précis.

## Partager en ligne

**Portail.** Le programme `se_portal` héberge des mods avec profils, notes, commentaires et suivi des bugs. Chaque envoi est analysé, puis relu par une personne avant publication. SimpleEngine ne prend pas de commission, et un mod n'est payant que si le créateur du jeu l'accepte. Le portail est prévu sur se.simplegames.fr ; en attendant, un dossier partagé ou ton propre portail font l'affaire.

**Steam Workshop.** Un jeu compilé avec Steam installe au démarrage les mods signés auxquels le joueur est abonné. Pour publier :

```bash
client --project jeu.seproj --workshop-publish mon-mod.semod
```

## Mods natifs

Un mod peut contenir une bibliothèque compilée (section `[native]`). Elle échappe à l'espace fermé des scripts et a les mêmes droits que le jeu sur ton ordinateur.

> [!WARNING]
> N'installe un mod natif que si tu connais son auteur. Il se copie à la main, et le jeu demande ton accord, y compris après chaque modification. Un serveur avec anti-triche le refuse.

**Suite :** [Scripts Luau](Scripts-Luau) · [Multijoueur](Multijoueur) · [Publier et vendre son jeu](Publier-et-vendre-son-jeu)
