# Systèmes de jeu

Tu sauras ajouter un inventaire, des quêtes, une boutique, la survie ou des donjons sans les programmer, puis enregistrer la partie.

Les règles de ces systèmes sont écrites dans le moteur. Les objets, recettes, quêtes et monstres sont dans des fichiers JSON que tu peux lire et modifier. Ils sont livrés sous forme de **ressources**, des dossiers indépendants que l'on ajoute à un jeu.

## Les ressources officielles

| Ressource | Ce qu'elle apporte | Modules Luau | A besoin de |
|---|---|---|---|
| `inventaire` | Objets, sacs, argent, échanges, fabrication, boutiques | `inventory`, `wallet`, `trade`, `craft`, `shop`, `economy` | |
| `quetes` | Quêtes à embranchements, dialogues à choix, compétences, métiers | `quest`, `dialogue`, `skill`, `job` | `inventaire` |
| `survie` | Faim, soif, santé, endurance, jour et nuit, récolte, cultures, chasse | `survival` | `inventaire`, `quetes` |
| `rp` | Logements et clés, téléphone, appels d'urgence, police, médecins | `estate`, `phone`, `dispatch`, `police`, `medic` | `inventaire`, `quetes`, `survie` |
| `vie` | Besoins, humeurs, amitiés, activités sur des objets | `life` | |
| `mmo` | Classes, groupes, donjons, hôtel des ventes | `mmo`, `party`, `dungeon`, `auction` | `inventaire` |
| `pnj` | Cerveaux de villageois, gardes, marchands ; directeur d'ambiance | `npc`, `director` | |
| `mini-vie` | Habitants qui apprennent leur routine | `living`, `brain`, `talk` | |

Elles se trouvent dans [assets/resources](https://github.com/ThomasGJack/SimpleEngine/tree/main/assets/resources).

## Les activer

### Dans un jeu solo

1. Copie dans `assets/resources/` de ton projet les dossiers voulus, avec ceux dont ils ont besoin.
2. Rouvre le projet : les définitions sont chargées à l'ouverture.
3. Appelle les fonctions depuis tes scripts habituels.

### Sur un serveur

Un serveur lancé avec `--resources DOSSIER` démarre toutes les ressources de ce dossier. Leurs scripts préparent alors la scène d'après le composant `Data` des entités :

| `Data` de l'entité | Au démarrage, elle devient |
|---|---|
| `{ "shop_template": "bazar" }` | une boutique |
| `{ "survival_node": "arbre" }` | une ressource à récolter |
| `{ "survival_spawner": "lapin" }` | un terrier |
| `{ "life_character": true }` | un personnage autonome |
| `{ "npc_brain": "garde" }` | un garde |
| `{ "mmo_class": "tank" }` | un joueur avec sa classe |

`restart survie`, dans la console du serveur, recharge une ressource sans déconnecter personne. Voir [Ressources et mises à jour à chaud](Ressources-et-mises-a-jour-a-chaud).

> [!WARNING]
> La ligne `resources = ["inventaire", "survie"]` d'un `.seproj` démarre aussi ces scripts dans un jeu solo, mais le jeu n'accepte alors que des scripts rangés dans une ressource : ceux de `assets/scripts/` ne se chargent plus. Garde-la pour un jeu entièrement fait de ressources, et cite aussi leurs dépendances.

## Demander à l'IA

Chaque fonction existe aussi comme outil pour l'IA : `inventory.give` devient `inventory_give`. Tu peux donc écrire :

> Ajoute un marchand qui vend du pain et des haches, et une quête où il demande cinq bûches contre quinze pièces.

## Inventaire, argent et boutique

Toutes ces fonctions prennent une table avec des noms :

```lua
function on_start(self: EntityId)
    inventory.open({ entity = self, capacity = 20 })
    wallet.grant({ entity = self, coins = 200 })

    local marchand = entity.create({ Name = "Marchand" })
    shop.open({ entity = marchand, template = "bazar" })
    local achat = shop.buy({ buyer = self, shop = marchand, item = "pain", count = 2 })
    log.info("payé", achat.cost)
end
```

Les prix montent quand le stock baisse. Un échange réussit en entier ou ne change rien : personne ne perd un objet en route. `economy.audit({})` compare ce qui existe à ce qui a été créé et signale une pièce perdue ou dupliquée.

## Fabriquer

```lua
inventory.give({ entity = self, item = "bois", count = 2 })
craft.start({ entity = self, recipe = "planches", times = 2 })
```

Une recette peut demander du temps, un niveau de compétence ou un poste de travail à moins de 3 m. Pour ajouter les tiennes, écris un fichier `data/*.json` dans ta ressource, ou laisse le script le créer :

```lua
data.define_item({ file = "mon-jeu/data/objets.json",
    item = { id = "torche", name = "Torche", value = 4 } })
data.define_recipe({ file = "mon-jeu/data/objets.json", recipe = {
    id = "torche", inputs = { { item = "bois", count = 1 } },
    outputs = { { item = "torche", count = 2 } }, duration = 3,
} })
```

## Quêtes et dialogues

Une quête a des objectifs : ramasser, fabriquer, vaincre, parler, attendre un événement ou un drapeau. Le moteur suit la progression.

```lua
quest.accept({ entity = self, quest = "premiers_pas" })

-- Un événement du jeu fait avancer les quêtes qui l'attendent.
events.emit({ kind = "killed", data = { killer = self, kind = "loup" } })

-- Un dialogue à choix : ses conditions et ses effets sont dans le fichier.
local vue = dialogue.start({ entity = self, dialogue = "ancien" })
for _, choix in vue.choices do
    log.info(choix.choice, choix.text)
end
```

`dialogue.choose({ entity = self, choice = 1 })` prend un choix, qui peut lancer une quête, donner un objet ou poser un drapeau. Le moteur renvoie le texte ; à toi de l'afficher dans un [écran du jeu](Interface-en-jeu).

## Survie

`survival.spawn_player` donne santé, faim, soif et endurance. Une récolte se fait à moins de 3 m, puis la ressource repousse :

```lua
survival.spawn_player({ entity = self })
local arbre = survival.place({ what = "node", kind = "arbre" }).entity
local recolte = survival.gather({ entity = self, node = arbre })
log.info(recolte.item, recolte.count)
```

On peut aussi planter, arroser, moissonner et chasser. `survival.set_time({ hour = 21, day_length = 600 })` règle l'heure et la durée d'un jour en secondes.

## Combat

Trois niveaux, à choisir selon le jeu :

- **Mêlée.** Un clip d'animation avec un événement `hit` blesse ce qui est devant le personnage. Voir [Personnages et animation](Personnages-et-animation#un-coup-dépée-qui-blesse).
- **Tir en ligne.** Les composants `Weapon` (dégâts, portée, cadence, munitions) et `Health` suffisent au serveur pour juger les tirs. Il tient compte de la latence et de la partie du corps touchée. Voir [Multijoueur](Multijoueur).
- **Donjon.** La ressource `mmo` gère les classes, la menace, les rencontres et le butin :

```lua
inventory.open({ entity = self })
mmo.set_class({ entity = self, class = "guerrier" })
local groupe = party.create({ leader = self }).party
local donjon = dungeon.enter({ party = groupe, dungeon = "caverne" })
mmo.attack({ entity = self, target = donjon.monsters[1] })
```

## Rythmer la partie

`director` surveille une tension de 0 à 100 et lance des événements quand le jeu devient trop calme. La ressource `pnj` en contient trois : brigands, fête de village, orage. `director.trigger({ event = "brigands" })` en force un.

## Enregistrer la partie

```lua
save.write("partie-1", "Forêt, niveau 12", { pieces = 40 })
```

La scène, l'état des scripts et tes données sont gardés ensemble. `save.load("partie-1")` reprend la partie, et un script abonné par `message.on("save_loaded", "reprise")` reçoit les données. Un bouton dont l'action est `saves` ouvre l'écran des parties enregistrées.

## Limites

- Les fonctions gèrent les règles, pas l'affichage : l'écran d'inventaire ou de boutique reste à faire. Des modèles existent dans [assets/ui](https://github.com/ThomasGJack/SimpleEngine/tree/main/assets/ui).
- Le bouton Play de l'éditeur n'exécute pas les scripts des ressources. Pour les voir agir, lance une partie en ligne depuis l'éditeur ou le jeu compilé.
- En ligne, appelle ces fonctions côté serveur. Un client qui se donne des pièces doit être ignoré.

Suite : [API Luau](API-Luau) · [Interface en jeu](Interface-en-jeu) · [PNJ et foules](PNJ-et-foules)
