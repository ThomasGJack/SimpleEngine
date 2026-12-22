# Scripts Luau

Un script dit à un objet quoi faire : tourner, s'ouvrir, compter des points. Cette page part de zéro et va jusqu'aux recettes les plus demandées. La liste de toutes les fonctions, avec un exemple pour chacune, est dans l'[API Luau](API-Luau).

Les scripts s'écrivent en **Luau**, une version du langage Lua créée par Roblox. Ils n'ont accès ni aux fichiers, ni à Internet, ni au système : ils ne peuvent agir que sur le jeu.

## Ton premier script

1. Dans l'éditeur, sélectionne un objet 3D.
2. Dans l'**Inspecteur**, clique sur **Ajouter un script**. L'onglet **Code** s'ouvre.
3. Remplace le contenu par ceci, puis clique sur **Enregistrer le script** :

```lua
--!strict
-- Fait tourner l'objet sur lui-même.

local SPEED: number = 90 -- en degrés par seconde

function on_tick(self: EntityId, dt: number)
    local t = entity.get(self, "Transform3d")
    t.rotation[2] += SPEED * dt
    entity.set(self, "Transform3d", t)
end
```

4. Clique sur **Jouer**. L'objet tourne. Change `90` en `360`, enregistre : il accélère sans que la partie s'arrête.

Le moteur appelle `on_tick` 20 fois par seconde. `self` est le numéro de l'objet qui porte le script. `dt` est le temps écoulé depuis l'appel précédent, en secondes. En 2D, le composant s'appelle `Transform` et `rotation` est un seul nombre.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/editeur-code.jpg" alt="Onglet Code de l'éditeur : un script, la liste des fonctions proposées et une erreur soulignée" width="760"></p>

*L'onglet Code propose les fonctions pendant la frappe et souligne les erreurs d'écriture.*

## La règle d'or

L'état du jeu vit dans les composants, jamais dans des variables du script. Une constante comme `SPEED` peut rester dans le script. Un score, des points de vie ou une porte ouverte vont dans le composant `Data`, qui accepte les champs que tu veux :

```lua
local data = entity.get(self, "Data") or { points = 0 }
data.points += 1
entity.set(self, "Data", data)
```

Le script peut alors être rechargé à tout moment sans rien perdre, et ces données sont enregistrées avec la scène. `entity.set` remplace tout le composant ; `entity.patch` ne change que les champs donnés.

## Réagir à un événement

Vérifier quelque chose 20 fois par seconde est rarement utile. Écris plutôt une fonction qui porte l'un de ces noms, le moteur l'appelle au bon moment :

| Fonction | Appelée quand |
|---|---|
| `on_start(self)` | l'objet reçoit ce script, une seule fois |
| `on_enter(self, other)`, `on_exit(self, other)` | `other` entre dans la `Zone` de l'objet, ou en sort |
| `on_contact(self, other)`, `on_contact_end(self, other)` | deux objets solides se touchent, ou se séparent |
| `on_click(self, button, by)` | on clique dessus (`"left"`, `"right"`, `"middle"`) ; en 3D, il lui faut un `Collider3d` |
| `on_arrive(self, reached)` | un trajet lancé par `nav.go_to` se termine |
| `on_hurt(self, damage, by)` | l'objet, qui porte `Health`, est blessé par le coup d'une animation |
| `on_break(self, by, pieces, position, energy)` | l'objet, qui porte `Breakable`, se brise ; reçu une seule fois, sauf s'il est réparé. Brisé, il porte `Rubble` |
| `on_ui_action(self, action, screen)` | le joueur active un bouton de l'interface |
| `on_player_join(self, player, name)`, `on_player_leave(…)` | un joueur arrive sur le serveur, ou part |
| `on_fire(self, burning, position)` | l'objet prend feu, ou son feu s'éteint |

Les autres (vue et ouïe des personnages, animations, files d'attente…) sont dans l'[API](API-Luau#événements). Dans un script global, celui d'une [ressource](Ressources-et-mises-a-jour-a-chaud), il n'y a pas de `self` : `on_player_join(player, name)`.

### La zone invisible

Le composant `Zone` entoure un objet d'un volume qui détecte les passages. Il ne demande aucune physique.

```json
"Zone": { "size": [4, 3, 4], "detects": ["Player"] }
```

`radius` remplace la boîte par une sphère, `offset` décale la zone et `center` la fixe à un endroit du monde. Sans `detects`, elle voit les joueurs et les objets à script. Le serveur pose lui-même le composant `Player` sur chaque joueur ; dans un jeu solo, ajoute-le à ton personnage.

## Attendre

`timer.after(2, "close")` appelle la fonction `close` dans deux secondes de jeu. `timer.every(1, "tic")` l'appelle toutes les secondes. Un troisième argument est transmis à la fonction.

On donne le **nom** de la fonction entre guillemets, et cette fonction ne doit pas être `local`. L'attente est ainsi rangée dans un composant : elle continue après un rechargement et s'enregistre avec la scène. Il n'existe pas de `wait()`.

## Parler aux autres scripts

Un script s'abonne à un message par son nom, un autre l'envoie :

```lua
-- Sur chaque lampe
function on_start(self: EntityId)
    message.on("alarme", "blink")
end

function blink(self: EntityId, data: { level: number }, from: EntityId?)
    log.info("alarme de niveau", data.level)
end
```

```lua
-- Sur le bouton
function on_click(self: EntityId)
    message.broadcast("alarme", { level = 3 })
end
```

`message.send(id, "alarme", …)` ne prévient qu'un seul objet. Un message arrive au tick suivant.

## Les modules de l'API

| Module | Pour |
|---|---|
| `entity`, `world` | Lire, modifier, créer, supprimer, attacher et chercher des objets |
| `timer`, `message`, `zone` | Attendre, prévenir les autres scripts, savoir qui est là |
| `physics`, `material` | Lancer un rayon, pousser, relier deux objets, donner une vraie matière |
| `input` | Clavier, souris et manettes : voir [Commandes et manettes](Commandes-et-manettes) |
| `camera` | Placer la caméra, lui faire suivre un personnage |
| `scene` | Changer de niveau, recommencer |
| `save` | Enregistrer et reprendre une partie |
| `ui`, `i18n` | [Interface](Interface-en-jeu) et traductions |
| `audio` | [Son et musique](Son-et-musique) |
| `anim` | [Personnages et animation](Personnages-et-animation) |
| `nav`, `senses`, `crowd`, `lives`, `npc` | [PNJ et foules](PNJ-et-foules) |
| `net` | Messages entre le serveur et les joueurs : [Multijoueur](Multijoueur) |
| `inventory`, `quest`, `craft`, `shop`… | [Systèmes de jeu](Systemes-de-jeu) |
| `log` | Écrire dans la console |

## Recettes

### Une porte automatique

Ajoute à la porte une `Zone` au `center` fixe et, dans `Data`, ses deux positions : `{ "open": [0, 4.5, 0], "closed": [0, 1.5, 0] }`.

```lua
function on_enter(self: EntityId)
    entity.patch(self, "Transform3d", { translation = entity.get(self, "Data").open })
end

function on_exit(self: EntityId)
    timer.after(2, "close")
end

function close(self: EntityId)
    if zone.count(self) == 0 then
        entity.patch(self, "Transform3d", { translation = entity.get(self, "Data").closed })
    end
end
```

Pour qu'elle coulisse au lieu de sauter d'une position à l'autre, avance un peu à chaque tick :

```lua
function on_tick(self: EntityId, dt: number)
    local t = entity.get(self, "Transform3d")
    local goal = if zone.count(self) > 0 then 4.5 else 1.5
    t.translation[2] += math.clamp(goal - t.translation[2], -3 * dt, 3 * dt)
    entity.set(self, "Transform3d", t)
end
```

### Une pièce à ramasser

La pièce porte une `Zone` avec `"detects": ["Player"]`.

```lua
function on_enter(self: EntityId, other: EntityId)
    local data = entity.get(other, "Data") or {}
    data.coins = (data.coins or 0) + 1
    entity.set(other, "Data", data)
    audio.play("effects", "audio/score.ogg")
    entity.delete(self)
end
```

### Suivre le joueur avec la caméra

```lua
function on_start(self: EntityId)
    camera.follow(self, { offset = { 0, 4, 8 }, smooth = 0.2 })
end
```

### Envoyer un gardien vers l'intrus

```lua
function on_enter(self: EntityId, other: EntityId)
    nav.go_to(self, entity.get(other, "Transform3d").translation)
end

function on_arrive(self: EntityId, reached: boolean)
    log.info(if reached then "Je l'ai trouvé" else "Pas de chemin")
end
```

### Enregistrer la partie

```lua
function on_enter(self: EntityId, other: EntityId)
    save.write("partie-1", "Entrée du château")
end
```

`save.load("partie-1")` la reprend, avec toute la scène et l'état des scripts.

### Passer au niveau suivant

```lua
function on_enter(self: EntityId, other: EntityId)
    scene.load("niveau2", { other }) -- le héros continue, le reste change
end
```

`scene.restart()` recommence le niveau. Un bouton de menu fait la même chose sans script, avec l'action `scene:niveau2` ou `scene_restart`. Dans une partie en ligne, c'est le serveur qui choisit la scène : ces deux fonctions répondent par une erreur.

### Mettre en pause

Ajoute `"pause": true` à ton écran `.seui` de pause. Tant qu'il est ouvert, les minuteries, `on_tick` et la physique s'arrêtent :

```lua
function on_tick(self: EntityId, dt: number)
    if input.just_pressed("pause") then ui.open("pause") end
end
```

Un bouton dont l'action est `back` reprend la partie. En ligne, un menu n'arrête jamais le jeu.

### Demander quelque chose au serveur

```lua
-- Côté serveur
function on_start(self: EntityId)
    net.on("ouvrir_coffre", "ouvrir")
end

function ouvrir(self: EntityId, data: any, player: EntityId?)
    -- Le serveur vérifie la distance et la clé avant de répondre.
    if player then net.send(player, "coffre_ouvert", { pieces = 20 }) end
end
```

Le client envoie `net.to_server("ouvrir_coffre")`. Ne crois jamais ce qu'il affirme : `player` est fourni par la connexion, tout le reste se vérifie.

## Quand ça ne marche pas

- Une erreur s'affiche dans le panneau **Messages** avec le fichier et la ligne. Les autres scripts continuent. Une IA lit la même chose avec `get_logs`.
- `log.info("ici", valeur)` écrit dans la console : c'est la façon la plus simple de voir ce qui se passe.
- Un clic à gauche d'un numéro de ligne, dans l'onglet **Code**, pose un point d'arrêt : le script s'y arrête et tu peux lire ses variables.
- Un appel qui dure plus de 250 millisecondes est coupé. C'est presque toujours une boucle qui ne finit pas.
- « script lent » signale un fichier qui dépasse 2 millisecondes par tick. `script_budget` donne le détail.
- `on_start` n'est pas rappelé quand tu modifies le script d'un objet : clique sur **Arrêter** puis **Jouer**. Celui d'un script global l'est à chaque rechargement.

## Types et tests

Écris `--!strict` en première ligne et donne le type de chaque paramètre, comme dans les exemples. L'éditeur vérifie l'écriture, pas les types. Pour être averti d'un mauvais type pendant la frappe, ouvre le projet dans VS Code avec l'extension *Luau Language Server* et donne-lui le fichier [`assets/types/simpleengine.d.luau`](https://github.com/ThomasGJack/SimpleEngine/blob/main/assets/types/simpleengine.d.luau) (réglage `luau-lsp.types.definitionFiles`).

Un fichier `balle.test.luau`, rangé avec les scripts, vérifie leur comportement :

```lua
local ball = use_script("ball.luau")

test("la balle avance selon sa vitesse", function()
    local id = entity.create({ Transform = { translation = { 0, 0 } }, Data = { vx = 6, vy = 0 } })
    ball.on_tick(id, 0.5)
    expect(entity.get(id, "Transform").translation[1]).to_be_near(3, 1e-6)
end)
```

Le bouton **Lancer les tests** de l'onglet Code les exécute dans un monde vide, sans toucher à ton jeu.

Suite : [toute l'API](API-Luau), [un tutoriel complet](Creer-son-jeu-de-zero) ou [regrouper ses scripts en ressources](Ressources-et-mises-a-jour-a-chaud).
