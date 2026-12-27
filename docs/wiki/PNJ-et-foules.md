# PNJ et foules

Tu sauras envoyer un personnage quelque part, créer un garde qui voit et entend, peupler une rue et faire parler les habitants. Un **PNJ** est un personnage que le jeu contrôle à la place d'un joueur.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/foule-1000.jpg" alt="Mille personnages aux tenues et aux carrures différentes marchent dans une plaine" width="760"></p>

*Mille personnages, chacun avec sa tenue, sa taille et sa démarche.*

## Se déplacer

Le moteur calcule où l'on peut marcher à partir du sol, des murs et des obstacles. Un personnage envoyé vers un point contourne ce qui le gêne, prend les escaliers et ouvre les portes.

```lua
function on_start(self: EntityId)
    nav.go_to(self, { 3, 0, 3 }, 1.4) -- destination, vitesse en m/s
end

function on_arrive(self: EntityId, reached: boolean)
    log.info("arrivé :", reached)
end
```

Dans un petit monde, `nav.go_to` prépare tout. Pour une grande zone, appelle d'abord `nav.build(60)`, où 60 est la demi-largeur en mètres.

Demande à l'IA ce qui dépasse la marche simple : `nav_door_add` pose une porte, coulissante ou battante, `nav_link_add` une échelle ou un saut, `nav_elevator_add` un ascenseur. `nav_tower_create` construit un immeuble dont tous les étages sont praticables.

## Voir et entendre

Le composant `Senses` donne à un personnage une vue, une ouïe et une mémoire. Un mur cache et étouffe, une porte ouverte laisse passer le son. Quand le garde perd sa cible, il va au dernier endroit connu, fouille autour, puis abandonne.

> Ajoute un garde qui fait sa ronde devant l'entrepôt et cherche le joueur.

L'IA le crée en un appel (`senses_guard_create`), avec un cerveau fourni nommé `sentinelle`. Pour écrire tes propres réactions :

```lua
--!strict
function on_start(self: EntityId)
    senses.give(self, 20, 110, { "Player" }) -- portée en m, angle en degrés, qui guetter
end

function on_hear(self: EntityId, kind: string, position: Vec3, source: EntityId?)
    nav.go_to(self, position)
end

function on_see(self: EntityId, other: EntityId?)
    message.broadcast("alarme", { level = 1 })
end
```

Les pas, les chocs, les tirs et les sons joués par `audio.play` sur le bus des effets s'entendent sans rien ajouter. `NoiseMaker` règle le bruit que fait un personnage, `SeeThrough` laisse voir à travers une vitre et `senses.noise` signale un bruit sans jouer de son. `senses.mood` répond `calm`, `curious`, `alert` ou `searching`.

Ton garde ne réagit pas ? `senses_probe` explique pourquoi : distance, angle, obstacle, niveau du son reçu. Vérifie deux choses : le joueur porte le composant `Player` (en solo, ajoute-le toi-même : `"Player": { "name": "Moi" }`) et les murs ont un `Collider3d`.

## Donner un comportement

| Besoin | Outil |
|---|---|
| Quelques règles simples | un script Luau |
| Des villageois, gardes ou marchands avec une routine | `npc.spawn` et la ressource `pnj` ([Systèmes de jeu](Systemes-de-jeu)) |
| Une ville avec des familles et des souvenirs | `lives.town` |
| Un comportement appris au lieu d'être écrit | une [mini IA](Creer-sa-premiere-mini-IA) |

Avec la ressource `pnj`, un personnage hésite entre manger, travailler, discuter et flâner selon ses besoins :

```lua
npc.place({ tag = "taverne", x = 12, y = -4 })
npc.spawn({ entity = self, brain = "villageois" }) -- ou "garde", "marchand"
```

## Une ville qui se souvient

`lives.town` crée des maisons, des commerces et des familles. Chaque habitant a un logement, un travail, des proches et des besoins. Il retient ce qu'il voit et le raconte aux autres.

```lua
function on_start()
    lives.town({ residents = 60, name = "Valbrume" })
end

-- Le joueur vole un marchand : ceux qui le voient s'en souviendront.
function voler(joueur: EntityId, marchand: EntityId)
    lives.report({ kind = "theft", who = joueur, victim = marchand, what = "un collier" })
end
```

Plus tard, `lives.who_knows` dit qui est au courant et `lives.reputation` ce que la ville pense du joueur. `lives.alert({ kind = "fire", place = maison, hours = 2 })` met le feu : les habitants fuient, et ceux qui ont perdu leur maison se relogent. Un coup porté à un habitant est signalé sans rien écrire. Une ville accepte 5000 habitants au plus.

Pour confier un habitant à ton propre cerveau, donne son nom : `lives.settle({ entity = pnj, brain = "mon_cerveau" })`. Il reçoit des variables comme `night`, `rain`, `danger`, `work_time`, `hunger` ou `energy`, et des lieux comme `@house`, `@work`, `@friend` ou `@shelter`.

## Files d'attente, groupes et abris

Les PNJ s'évitent déjà. Le module `crowd` leur donne une conduite commune :

```lua
-- Une boutique qui sert un client toutes les 4 secondes
function on_start(self: EntityId)
    crowd.queue({ entity = self, serve_s = 4 })
end

function on_served(self: EntityId, client: EntityId)
    log.info("au suivant !", client)
end
```

`crowd.join` envoie des PNJ dans la file. `crowd.group` fait marcher une famille derrière son premier membre. `crowd.take_cover` met des combattants à l'abri d'un adversaire, d'où ils se montrent par moments. `crowd.leave` les libère.

## De grandes foules

« Mets 300 passants dans les rues » suffit à l'IA : `nav_build`, puis `crowd_spawn`. `crowd_spawn_unique` crée une foule de démonstration où chacun a son apparence. `crowd_status` signale ceux qui restent bloqués.

De loin, un personnage est remplacé par une version plus légère, puis par une image. Les distances se règlent dans `assets/crowd.toml` ou avec `crowd_settings_set`. Marque les compagnons du joueur avec `crowd_set_friends` pour qu'ils restent toujours détaillés.

## Une foule serrée, une évacuation

« Remplis le stade puis déclenche l'alarme » suffit à l'IA : `crowd_evacuate` construit le lieu s'il n'existe pas, le remplit, sonne l'alarme et rend le temps de sortie, le plan des densités et une courte vidéo. Il n'y a aucune force à régler. Dans l'éditeur, le lieu et les gens restent posés et reviennent à leur place après l'essai ; appuie sur Lecture puis demande `crowd_alarm` pour voir la sortie en direct.

En Luau, le module `crowd` fait la même chose pas à pas :

```lua
local salle = crowd.venue({ kind = "room", width = 20, depth = 20, exits = 3 })
crowd.fill({ count = 300, guides = 2 })
crowd.exit({ exit = salle.exits[1], state = "blocked" }) -- on le découvre en arrivant devant
crowd.alarm({ hurry = 0.3 })                             -- 0 calme, 1 panique
```

Ici les gens ont des épaules. Ils ralentissent quand la place manque, se touchent, transmettent une poussée, tombent parfois, se relèvent et s'entraident. Chacun connaît une sortie, le plus souvent la plus proche. Devant une porte bloquée, il fait demi-tour et prévient ses voisins. La fumée d'un feu (`SmokeFire`) cache les panneaux et ralentit la marche. Un guide montre la bonne sortie.

`crowd_plan` dessine la salle vue de dessus : jaune, c'est serré ; orange, dangereux (5 personnes par mètre carré ou plus) ; rouge, la pression blesse. `crowd.evacuation()` et `crowd.map()` donnent les mêmes chiffres à un script. Pour comparer deux plans de salle, change une sortie et recommence avec `refill`.

> C'est un outil de jeu. Ses temps servent à régler un niveau, jamais à juger la sécurité d'un vrai bâtiment.

## Dialoguer

**Dialogues écrits.** Tu écris les phrases et les choix, avec leurs conditions et leurs effets. C'est le bon choix pour une histoire : voir [Systèmes de jeu](Systemes-de-jeu).

**Dialogues générés.** Un petit modèle de langage, fourni avec le moteur (`talk/base.setalk`), répond à ce que tape le joueur. Il tourne sur la machine, sans Internet. Tu décris le personnage dans le composant `TalkNpc` :

```lua
entity.set(self, "TalkNpc", {
    model = "talk/base.setalk",
    persona = { name = "Rose", role = "boulangère", home = "Valbrume", traits = { "joviale" } },
    written = { "Bonjour ! Le pain sort du four." }, -- si la machine est trop lente
})
local r = talk.ask({ npc = self, player = joueur, text = "Bonjour, tu fais quoi ?" })
log.info(r.text)
```

Pour qu'il connaisse ton univers, demande à l'IA d'ajouter des faits (`talk_add_lore`), d'affiner le modèle (`talk_train`), de le noter sur des questions nouvelles (`talk_eval`), puis de le garder (`talk_save`). Le PNJ peut proposer une action, comme donner une quête ; le serveur l'accepte ou la refuse.

## Limites

- Le modèle de dialogue est minuscule. Il tient une conversation courte sur son métier et les faits que tu lui donnes, pas une discussion libre. Prévois toujours des répliques dans `written`.
- Des milliers de PNJ simulés ne veulent pas dire des milliers de cerveaux complexes : loin des joueurs, ils réfléchissent moins souvent.
- Sans `Collider3d` ni `NavObstacle`, un mur n'existe ni pour la marche ni pour la vue.

Suite : [Créer sa première mini IA](Creer-sa-premiere-mini-IA) · [Systèmes de jeu](Systemes-de-jeu) · [Personnages et animation](Personnages-et-animation)
