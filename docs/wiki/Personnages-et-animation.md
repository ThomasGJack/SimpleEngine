# Personnages et animation

Tu sauras mettre un personnage dans une scène, le faire marcher, créer ses gestes, lui donner un objet à tenir et le faire tomber de façon crédible.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/personnage-porte.jpg" alt="Un personnage pousse une porte battante, la main sur la poignée, une épée dans l'autre main" width="760"></p>

*Le personnage ouvre la porte par la poignée sans animation écrite pour cela.*

## Choisir son point de départ

| Tu veux | Utilise | Fichier |
|---|---|---|
| Un modèle fait dans Blender ou téléchargé | le composant `Model3d` | `.glb` |
| Un personnage assemblé à partir de pièces | `character_create` | `.secharacter` |
| Un personnage décrit par une phrase | `figure_create` | `.sefigure` |

### Un modèle `.glb`

Le `.glb` est un format de fichier 3D que Blender exporte directement. Il contient la forme, les couleurs, le **squelette** (les os qui déforment le modèle) et les **clips**, c'est-à-dire les animations enregistrées. Dépose le fichier dans le dossier `assets` du projet, puis donne deux composants à une entité :

```json
{
  "Name": "Héros",
  "Transform3d": { "translation": [0, 0, 0] },
  "Model3d": { "model": "models/personnage.glb" },
  "Animator": { "clip": "marche" }
}
```

`Animator` joue un clip en boucle ; ajoute `"looping": false` pour ne le jouer qu'une fois et `speed` pour l'accélérer. Le personnage du moteur contient `repos`, `marche`, `course`, `recul`, `salut` et `poignee_de_main`. Pour connaître ceux de ton modèle, demande à l'IA de le décrire : `inspect_model` donne sa taille, ses os et ses clips.

Un personnage vient avec un squelette nommé autrement (Mixamo, par exemple) ? `anim_retarget` met les os en correspondance. Ses clips s'utilisent ensuite sous le nom `source.glb#clip`.

### Le créateur de personnage

Des corps, têtes, yeux, coiffures, vêtements, chapeaux et capes s'assemblent sur le même squelette. Demande à l'IA :

> Crée une forgeronne costaude, tablier brun, cheveux courts, qui sourit.

Elle choisit les pièces avec `character_create`, corrige avec `character_set` et enregistre avec `character_save`. `character_randomize` en tire un au hasard, en gardant ce que tu lui indiques. `character_list_parts` donne la liste des pièces.

<p align="center"><img src="https://raw.githubusercontent.com/ThomasGJack/SimpleEngine/main/docs/images/perso_createur.jpg" alt="Le créateur de personnage : à gauche la liste des pièces, couleurs et proportions, à droite l'aperçu" width="760"></p>

Un écran de création jouable existe en exemple dans le dépôt :

```
cargo run -p client --example character_creator
```

### Figure, à partir d'une description

`figure_create` lit une phrase en français : « vieille femme rousse aux yeux verts, petite et mince, en pull ». Ce que tu précises est respecté, le reste est tiré au sort, et l'outil dit quels mots il a compris. `figure_set` ajuste ensuite la morphologie, le visage, la peau, les cheveux ou la tenue.

La peau, les yeux et les cheveux suivent des mesures faites sur de vraies personnes. La lumière entre dans la peau et ressort un peu plus loin, la pupille se ferme au soleil, les cheveux sont faits de mèches. Il n'y a rien à régler, et les personnages déjà créés en profitent aussi. Dans la phrase, « peau grasse », « en sueur », « taches de rousseur » ou « sans chapeau » sont compris.

Pour juger un visage, demande à l'IA :

> Fais son portrait à contre-jour et compare-le à la référence.

`character_portrait` rend l'image du jeu à côté d'une image calculée sans raccourci, et l'écart pour le front, les joues, le nez, les lèvres, le menton et les oreilles. Quatre lumières au choix : contre-jour, soleil, ombre, lampe.

> [!NOTE]
> Le visage est réaliste de près. Le corps et les vêtements viennent encore des pièces du créateur, plus simples.

## Marcher, courir, s'arrêter

Trois méthodes, selon ce que tu veux contrôler.

**Marche réaliste** (`Stride`) est le plus simple. Ajoute ce composant, déplace l'entité comme tu veux : les pieds se posent où il faut, sans glisser, sur le plat, en virage, en pente et dans un escalier. La foulée s'adapte à la vitesse et à la taille. Le modèle n'a besoin d'aucune animation, seulement d'un squelette humain (celui de Mixamo convient, même s'il regarde de l'autre côté : il est retourné tout seul).

```lua
function on_start(self)
    anim.stride(self)
end
```

Pour savoir si un personnage marche bien, demande-le : « ce personnage marche-t-il bien ? ». L'IA appelle `gait_check`, te donne les mesures à côté de celles d'une vraie personne, ce qui cloche et une image. En jeu, `anim.gait(self)` mesure ce qu'il fait vraiment.

Pour que le déplacement ait lui aussi du poids, règle `motion` sur `realistic` dans **Déplacement du personnage** (`CharacterController`) : élan, arrêt en plusieurs pas, ralentissement avant un virage serré.

**Un graphe d'animation** (`.seanimgraph`) mélange les clips d'après un nombre que donne ton script. Le graphe fourni, `anim/locomotion.seanimgraph`, passe du repos à la marche puis à la course quand `vitesse` augmente :

```lua
function on_start(self: EntityId)
    entity.set(self, "AnimGraph", { graph = "anim/locomotion.seanimgraph" })
    anim.set_param(self, "vitesse", 1.1) -- 0 : repos, 1.1 : marche, 2.3 : course
end

function on_click(self: EntityId)
    anim.trigger(self, "saluer")
end
```

L'IA crée et modifie ces graphes avec `anim_graph_create` et `anim_graph_set`.

**Allure** cherche à chaque instant, dans les clips du modèle, la pose qui convient le mieux à la vitesse demandée. Les départs, les virages et les arrêts s'enchaînent sans que tu décrives les transitions. Demande « fais marcher ce personnage avec Allure à 1,2 m/s » (`allure_move`). La qualité dépend des clips présents dans le modèle : s'il n'y a ni marche ni course, Allure n'a rien à choisir.

Avec un graphe ou Allure, `anim_foot_ik` pose les pieds sur le sol réel, marche par marche.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/personnage-escalier.jpg" alt="Un personnage monte un escalier, chaque pied posé sur sa marche" width="760"></p>

## Créer ses gestes avec Pantin

L'onglet **Pantin** de l'éditeur sert à animer un personnage sans quitter SimpleEngine. Il écrit des fichiers `.seclip`.

1. Dans **Nouveau clip**, choisis le modèle et la durée.
2. Choisis un os, place la tête de lecture sur la timeline, règle la rotation, puis clique sur **Poser la clé**. Le moteur calcule le mouvement entre deux clés.
3. Pour qu'une main ou un pied atteigne un point précis, passe par **IK / FK** : tu donnes la cible, le coude ou le genou suit.
4. Clique sur **Jouer en jeu** pour voir le résultat sur le personnage.

**Miroir** échange la gauche et la droite, **Retarget en un clic** adapte le clip à un autre modèle, **Exporter en .glb** le rend lisible dans Blender. **Depuis un texte** part d'une phrase, comme le fait aussi l'IA avec `pantin_from_text` :

> Il salue de la main, fait une révérence puis applaudit.

Les gestes reconnus sont le salut, la révérence, oui, non, le saut, les applaudissements, montrer du doigt, regarder autour, la victoire, la danse, l'étirement, le coup d'épée et le fait de se relever. Les autres mots sont ignorés : pose alors les clés toi-même.

### Un coup d'épée qui blesse

Un clip peut porter des **événements**, posés à un instant de la timeline, et faire avancer le personnage. L'événement `hit` blesse les personnages placés devant. Le script ajoute le reste :

```lua
function on_click(self: EntityId)
    anim.play_emote(self, "anim/coup.seclip")
end

function on_anim_event(self: EntityId, name: string, data: any, clip: string)
    if name == "hit" then
        audio.play("effects", "audio/lame.ogg")
    end
end

function on_hurt(self: EntityId, damage: number, by: EntityId?)
    if entity.get(self, "Health").current <= 0 then
        entity.delete(self)
    end
end
```

`anim.play_emote` joue un geste par-dessus l'animation en cours. Son troisième argument limite le geste à une partie du corps : `{ "torse" }` laisse les jambes marcher.

## Tenir, toucher, regarder

```lua
function on_click(self: EntityId)
    local epee = entity.create({
        Name = "Épée",
        Transform3d = { translation = { 0, 0, 0 } },
        Model3d = { model = "models/epee.glb" },
    })
    anim.hold(self, epee)                                    -- suit la main dans tous les gestes
    anim.look_at(self, { x = 0, y = 1.5, z = -4 })           -- un point, ou une entité qui bouge
    anim.reach(self, { x = 0.2, y = 1.1, z = -0.4 }, "left") -- lâche quand c'est hors de portée
    timer.after(3, "lacher")
end

function lacher(self: EntityId)
    anim.release(self, "hands") -- "gaze", "items", ou rien pour tout
end
```

Par l'IA : `anim_hold_item`, `anim_look_at` et `anim_reach`. Quand la cible dépasse ce qu'un cou ou un bras peut faire, le personnage renonce au lieu de se tordre. Pour réunir deux personnages, `anim.start_interaction(a, b)` leur fait se serrer la main.

## Prendre, donner, lancer

Dis à l'IA « prends la tasse par l'anse et donne-la à l'autre personnage » : la main choisit sa prise, les doigts se ferment sur l'objet, et l'autre le prend par un endroit libre. N'importe quel modèle se prend ainsi, sans point d'attache à placer. Donne-lui une matière (`RealMaterial`) et une collision : son poids et son frottement en découlent.

```lua
function on_click(self: EntityId)
    local tasse = world.find("Tasse")
    if tasse then
        hands.take(self, tasse)
        hands.throw(self, { 0, 0, -8 }) -- part quand la tasse est en main
    end
end
```

| Geste | Script | Outil MCP |
|---|---|---|
| Prendre | `hands.take` | `hand_take` |
| Donner, changer de main | `hands.give`, `hands.pass` | `hand_give` |
| Poser, lâcher | `hands.put`, `hands.drop` | `hand_put` |
| Lancer | `hands.throw` | `hand_throw` |
| Pousser à deux mains | `hands.push` | `hand_push` |
| Tourner une clé, un levier | `hands.turn` | `hand_turn` |
| Savoir ce qu'il tient | `hands.held`, `hands.busy`, `hands.last_event` | `hand_state` |

`hand_objects` crée trente objets de tous les jours pour essayer. Un objet trop lourd ou trop glissant échappe à la main ; un verre plein demande une main tranquille. Le modèle du personnage doit avoir des doigts : `models/corps_reference.glb` en a.

## Grimper, nager, sauter, porter lourd

Un personnage qui a **Déplacement du personnage** (`CharacterController`) fait tout cela sans passage ni animation à préparer. Il s'agrippe aux rebords à sa portée ; ajoute **On peut y grimper** (`Climbable`) à une échelle, un grillage, une corde ou un tronc pour qu'il y monte. Dans une eau assez profonde pour le porter, il nage.

Pour l'essayer tout de suite, crée un projet **Aventure 3D** :

| Touche | Ce que fait le héros |
|---|---|
| Espace, une fois | Il saute |
| Espace, tenue contre un mur ou un rocher | Il s'agrippe et grimpe |
| C ou Ctrl dans l'eau | Il plonge |
| E devant une caisse | Il la soulève, puis la repose |

Une charge se voit : le corps se penche, ralentit et se fatigue. Au-delà de 25 kg, les mains sont prises et il ne grimpe plus. Au-delà de 50 kg, il tire l'objet au lieu de le soulever. Un objet flotte ou coule selon son poids et sa taille, le personnage aussi.

Dis à l'IA « fais-lui traverser la rivière avec la caisse puis grimper sur le toit » : `hand_lift` prend la caisse, `gesture_travel` mène le personnage, `gesture_state` dit où il en est. En script :

```lua
function on_start(self: EntityId)
    body.travel(self, { 20, 3, 0 }) -- il nage, puis grimpe s'il le faut
end
```

Les personnages autonomes passent par les mêmes clôtures et les mêmes rivières ; `abilities` dit lesquels savent grimper et nager.

## Tomber et se relever

Un **ragdoll** est un corps dont les os obéissent à la physique. Ici il reste actif : une poussée légère fait tituber, une poussée forte fait tomber, le personnage se protège avec les mains puis se relève.

```lua
anim.push(self, { x = 0, z = -3 }) -- vitesse donnée au corps, en m/s
if anim.ragdoll_state(self) == "down" then
    log.info("à terre")
end
```

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/personnage-chute.jpg" alt="Un personnage tombe dans un escalier et heurte les marches" width="760"></p>

L'IA dispose de `ragdoll_push`, `ragdoll_trip` (un croc-en-jambe) et `ragdoll_settings` : tonus du corps, temps au sol, masse en kilogrammes.

## Chair et muscles

La peau d'un personnage ne suit plus ses os comme une coque : elle s'écrase au contact, ballotte et reprend sa forme en moins d'une seconde. Il n'y a rien à activer. La chair d'un modèle importé est estimée d'après sa peau et son squelette.

Demande à l'IA : « fais tomber ce personnage dans l'escalier et montre ses muscles ». Elle monte la scène, la joue et te donne les mesures avec une image.

| Outil | Ce qu'il fait |
|---|---|
| `body_fall` | Lance une des sept chutes : `trip`, `push`, `faint`, `stairs`, `flat`, `jump_roll`, `slope` |
| `body_flesh` | Règle la corpulence, la fermeté, le tonus et la masse |
| `body_study` | Montre la peau, les muscles, les os, la carte de déformation ou l'intérieur |
| `body_measure` | Donne la force au sol, la vitesse du bassin, l'écrasement et la tension des muscles |
| `body_views` | Prend plusieurs vues du même instant, côte à côte |
| `body_film` | Filme au ralenti |

En Luau :

```lua
body.set(self, { corpulence = 1.5, firmness = 0.8 })
body.fall(self, "stairs")
```

Dans l'éditeur, la section **Corps** de l'inspecteur a les mêmes réglages et un bouton par chute.

La chute est décidée par le serveur ; la chair est calculée par chaque joueur, sans rien de plus sur le réseau. Elle s'allège avec la distance.

## Habiller un personnage

« Mets-lui un t-shirt ample et une veste, et fais-le courir » suffit. Le moteur taille les vêtements sur le corps, puis calcule leur tissu : il tombe, se plisse, flotte avec la course et le vent, et ne traverse pas la peau.

- **Vêtements :** short, pantalon, jupe, t-shirt, chemise, robe, pull, veste, blouson, cape. Ils se portent en couches, le t-shirt sous la veste.
- **Étoffes :** jersey, toile, polyester, laine, cuir, soie, avec leur vraie masse et leur vraie souplesse. Ampleur, longueur, couleur, raideur et poids se règlent pièce par pièce.
- **Outils :** `clothes_dress`, `clothes_remove`, `clothes_state`, `clothes_catalog`.
- **Dans l'éditeur :** sélectionne le personnage, puis **Mettre un vêtement** dans l'inspecteur. Les boutons **Immobile**, **Marcher** et **Courir** lancent un essayage ; **Arrêter** rend la scène comme avant.

En Luau :

```lua
clothes.wear({ id = self, pieces = { "short", { garment = "tshirt", ease = 1.5 } } })
clothes.remove({ id = self, garments = { "short" } })
```

Il faut un corps humain avec un squelette. Chaque joueur calcule le tissu chez lui, plus grossièrement au loin et plus du tout quand rien ne bouge. Une main peut traverser une cape, et la veste n'a pas d'ouverture devant.

## Vêtements, bouche et visage

- **Tissu des pièces du catalogue.** « Fais bouger sa cape » simule une pièce déjà modelée (`cloth_attach`, puis `cloth_set_params` pour le poids ou la raideur). C'est un effet visuel : chaque joueur le calcule chez lui.
- **Vent.** Une cape et des cheveux longs se soulèvent avec le vent de la scène.
- **Parole.** Donne une phrase à un personnage, il la dit : la bouche articule, l'émotion se lit dans les mots. Cela vaut pour un dialogue, `npc.say` et la voix maison, sans rien régler. Par MCP, `lipsync_say` accepte aussi une émotion (« avec colère puis regrette »), une langue parmi treize, et un fichier son sur lequel les lèvres se calent.
- **Émotions.** `face_feel` dose joie, tristesse, peur, colère, surprise, dégoût, gêne et fatigue. Elles se mélangent et retombent toutes seules. `face_muscles` règle un muscle à la fois. Dans l'éditeur, c'est la section **Visage** de l'inspecteur.
- **Regard.** Le personnage cligne, regarde qui parle et ce qui bouge. Il cligne moins s'il lit (`activity`).
- **Film.** `face_film` filme la réplique en gros plan, avec le son, et mesure l'écart entre la voix et les lèvres.
- **Visage.** Miroir transforme une vidéo de visage en animation, sur ta machine et sans rien envoyer : `mirror_from_video` attend un dossier d'images PNG numérotées, `mirror_from_voice` se contente d'un enregistrement. `mirror_apply` joue le résultat (`.seface`) sur un personnage.

Dans un script :

```lua
face.say(self, "Tu es revenu ! J'ai eu si peur...")
face.feel(self, "surprise puis joie", 5)
```

## Limites

- Les pièces fournies sont simples et peu nombreuses. Pour un style précis, importe tes propres modèles.
- Un `.glb` exporté depuis Pantin garde les poses, pas les événements ni le déplacement du personnage : en jeu, joue plutôt le `.seclip`.
- À partir de dix, un nombre écrit en chiffres est lu chiffre par chiffre : écris-le en lettres.
- En japonais, un kanji peut être lu de travers : les kana donnent la bonne bouche.
- Une barbe longue ne suit pas la mâchoire.

Suite : [PNJ et foules](PNJ-et-foules) · [Systèmes de jeu](Systemes-de-jeu) · [Cinématiques et replays](Cinematiques-et-replays)
