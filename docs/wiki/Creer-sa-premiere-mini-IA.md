# Créer sa première mini IA en 10 minutes

**Instinct** est le nom de la technologie de mini IA de SimpleEngine (crate `se_brain`, outils MCP `brain_*` et `talk_*`).

Une **mini IA** est un tout petit cerveau (quelques centaines de paramètres) qui décide
à la place d'un PNJ. Elle tourne sur le PC du joueur ou sur le serveur, sans Internet ni
carte graphique, et apprend ce que tu veux améliorer : un comportement, une routine, une
façon de se déplacer, une façon de parler.

Dans ce guide, tu fais un village de 200 habitants qui vivent seuls : ils ont faim, sommeil,
envie de voir du monde, et ils ont **appris** où aller pour aller bien.

## 1. Lancer le village de démo (1 minute)

```
cargo run -p se_build --bin sebuild -- examples/mini-vie/mini-vie.seproj
dist/MiniVie/game/MiniVie
```

Le build embarque la ressource officielle `mini-vie`, son cerveau et les modèles de dialogue
dans `data.sepak` (ligne `resources = ["mini-vie"]` du `.seproj`). Tu vois 200 points de
couleur faire la navette entre la cantine (orange), les maisons (bleu) et la place (jaune).

## 2. Comprendre ce qui se passe (2 minutes)

Chaque habitant a un composant `Living` : trois besoins de 0 à 100 qui baissent avec le temps,
chacun à son rythme. Les lieux ont un composant `LivingPlace` qui dit quel besoin ils comblent.

Le cerveau `assets/resources/mini-vie/data/villageois.sebrain` (un fichier texte lisible) dit :

- ce qu'il **perçoit** : `besoin_faim`, `besoin_energie`, `besoin_social` (0 = comblé,
  100 = urgent) et `ici_Cantine`, `ici_Maisons`, `ici_Place` (1 s'il y est) ;
- ce qu'il **fait** : `move_to` vers l'un des trois lieux.

Tout l'état vit dans le moteur (ECS) : le script `server/main.luau` ne garde rien. On peut le
recharger, changer de cerveau ou redémarrer la ressource sans que personne n'oublie sa faim.

## 3. Lui faire apprendre sa routine (2 minutes)

```
cargo run --release -p se_brain --example mini_vie_train
```

En une trentaine de secondes, le cerveau imite d'abord une règle simple (« va combler le
besoin le plus urgent et reste jusqu'à être comblé »), puis la dépasse par essais et
récompenses : la satisfaction du village passe d'environ 0,79 à 0,87. Tu peux aussi le faire
depuis ton IA, par les outils MCP `brain_*`, ou dans l'éditeur (onglet **Instinct**).

## 4. Le pousser dans une partie en cours (1 minute)

Dans la console du serveur (ou par l'outil MCP `restart_resource`) :

```
restart mini-vie
```

Le `on_start()` de la ressource appelle `brain.reload({ prefix = "mini-vie/" })` : le nouveau
cerveau remplace l'ancien **sans déconnecter personne**, et les habitants gardent leur place
et leurs besoins. Les fichiers changés partent vers les joueurs par le manifeste d'assets.

## 5. Les faire parler (2 minutes)

Chaque habitant porte un composant `TalkNpc` (nom, métier, caractère). Un script lui parle :

```lua
local r = talk.ask({ npc = pnj, player = joueur, text = "Bonjour, tu fais quoi ?" })
log.info(r.text)
```

Le moteur choisit seul le bon modèle pour la machine : **petit** (le plus riche), **micro**
(petites machines) ou les **répliques écrites** de `TalkNpc.written` si le PC est trop lent.
`r.tier` dit lequel a servi. Pour savoir ce que tient un PC :

```
cargo run --release -p se_brain --example brain_bench
```

(ou l'outil MCP `brain_bench`, ou le bouton **Banc d'essai** de l'éditeur).

## 6. Laisser apprendre pendant la partie (facultatif, 2 minutes)

Dans le `.seserver` :

```toml
[brain_learning]
enabled = true
brains = ["mini-vie/data/villageois.sebrain"]
cpu_budget_ms = 0.5   # au-delà, l'apprentissage se met en pause tout seul
max_change = 0.15     # jamais plus de 15 % d'écart avec le cerveau gelé
window_s = 30         # durée d'un essai
```

Les habitants essaient de petites variantes et gardent ce qui les rend plus heureux. Le
fichier `.sebrain` n'est jamais modifié. Si quelque chose te déplaît : bouton **Revenir au
cerveau gelé** (outil MCP `brain_learning_reset`). Si la satisfaction baisse trois essais de
suite, le moteur revient tout seul au cerveau gelé.

## Et ensuite ?

- Ajoute un besoin (`living.spawn({ ..., needs = { fun = 50 } })`) et un lieu qui le comble.
- Crée ton propre cerveau avec `brain_create` (MCP) et entraîne-le (`brain_train`).
- Affine un modèle de dialogue sur ton lore (`talk_train`).
