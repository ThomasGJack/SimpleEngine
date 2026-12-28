# Commandes et manettes

Tu sauras faire répondre ton jeu au clavier, à la souris, à la manette et au doigt, laisser le joueur changer ses touches et partager l'écran entre amis.

## Des actions, pas des touches

Un script demande si l'action « sauter » est pressée, jamais si la touche Espace l'est. Le lien entre les deux est écrit dans `assets/input.toml`. Le même script marche donc avec tous les appareils.

> Ajoute les commandes d'un jeu de tir, au clavier et à la manette.

L'IA emploie `apply_input_preset`, qui connaît quatre jeux de commandes : `shooter`, `platformer`, `driving` et `menu`. Pour une seule action : `set_input_action`. Le fichier ressemble à ceci :

```toml
version = 2
start = "jeu"

[settings]
mouse_sensitivity = 0.1
players = 1

[actions]                       # valables partout
pause = ["Key:Escape", "Pad:Start"]

[contexts.jeu]
capture_mouse = true            # souris cachée, pour viser

[contexts.jeu.actions]
move_left = ["Key:KeyA", "PadAxis:LeftStickX-"]
move_right = ["Key:KeyD", "PadAxis:LeftStickX+"]
look_left = ["MouseAxis:X-", "PadAxis:RightStickX-"]
look_right = ["MouseAxis:X+", "PadAxis:RightStickX+"]
jump = ["Key:Space", "Pad:South"]
fire = ["Mouse:Left", "Pad:RightTrigger2"]

[contexts.menu.actions]
faster = ["Key:ArrowUp", "Pad:DPadUp"]
```

> [!NOTE]
> Une touche est désignée par sa place, avec les noms d'un clavier américain. `Key:KeyW` est donc la touche Z d'un clavier français, et `Key:KeyA` la touche Q. ZQSD fonctionne sans rien changer.

`Pad:South` est le bouton du bas : A sur une manette Xbox, croix sur une PlayStation.

## Lire les actions

```lua
function on_tick(self: EntityId, dt: number)
    if input.just_pressed("jump") then          -- vient d'être pressée
        physics.push(self, { 0, 5, 0 })
    end
    local x = input.axis("move_left", "move_right")        -- de -1 à 1, progressif au stick
    local yaw = input.motion("look_left", "look_right")    -- degrés tournés depuis le tick précédent
    if input.pressed("fire") then input.rumble(0.8, 0.3, 0.2) end
end
```

### Viser à la souris en 2D

`input.mouse_position()` donne le point du monde sous la souris, ou sous le doigt. La fonction rend `nil` tant que la souris n'a pas bougé, et toujours en 3D.

```lua
function on_tick(self: EntityId, dt: number)
    local cible = input.mouse_position()
    if cible and input.just_pressed("fire") then
        local moi = entity.get(self, "Transform").translation
        local angle = math.atan2(cible[2] - moi[2], cible[1] - moi[1])
        log.info("tir vers", math.deg(angle))
    end
end
```

En ligne, ce script tourne chez le joueur : il envoie l'angle avec `net.to_server("tir", { angle = angle })`, et le serveur crée le tir.

## À pied, en voiture, dans un menu

Un **contexte** est un groupe d'actions qui ne répondent que quand il est actif. La même touche peut accélérer en voiture et avancer à pied.

```lua
input.set_context("menu")
```

Les actions de `[actions]` restent valables dans tous les contextes.

## Laisser le joueur choisir ses touches

```lua
input.rebind("fire")                                   -- attend la prochaine touche
if input.rebinding() then log.info("Appuie sur une touche") end
log.info(table.concat(input.bindings("fire"), ", "))   -- à afficher dans le menu
input.reset_bindings()
```

Échap annule le choix. Si la touche servait déjà ailleurs, les deux actions échangent. Les réglages du joueur sont gardés sur sa machine, sans toucher à ton fichier. Le modèle d'écran `options` contient déjà cette page : voir [Interface en jeu](Interface-en-jeu).

## Plusieurs joueurs sur un écran

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/ecran-partage.jpg" alt="Un écran partagé en quatre, chaque joueur voit l'arène depuis sa place" width="760"></p>

> Prépare le jeu pour quatre joueurs sur le même écran.

`setup_local_players` règle le nombre de joueurs, de 1 à 8, et donne à chacun sa caméra (composant `PlayerView`). L'écran se partage en parts égales. Chaque joueur prend une manette ; s'il en manque une, le premier joue au clavier et à la souris.

Dans les scripts, le numéro du joueur s'ajoute à la fin :

```lua
for joueur = 1, input.players() do
    if input.just_pressed("jump", joueur) then log.info("saut du joueur", joueur) end
end
```

`input.set_players(2)` accueille un ami en cours de partie. L'exemple [Arène](https://github.com/ThomasGJack/SimpleEngine/tree/main/examples/arene) montre l'ensemble : quatre joueurs, visée, pause et touches modifiables.

## Au doigt, sur téléphone

Si ton jeu se joue à la manette, des commandes tactiles sont déduites de tes liaisons : un manche et des boutons. Chaque bouton porte un nom court (« Sauter », « Vue ») ; pour le changer, ajoute la traduction `action.<nom de l'action>`. Un bouton qui tomberait sur le score ou un compteur se décale tout seul, dans tous les jeux. Pour choisir leur place, écris `assets/touch.toml`. Les positions vont de 0 à 1 depuis le coin en haut à gauche :

```toml
version = 1

[[control]]
kind = "stick"
zone = [0.0, 0.3, 0.45, 1.0]   # gauche, haut, droite, bas
left = "PadAxis:LeftStickX-"
right = "PadAxis:LeftStickX+"

[[control]]
kind = "button"
at = [0.9, 0.78]
label = "Sauter"
binding = "Pad:South"
```

Trois compléments sont possibles :

- **Une zone de visée** (`kind = "look"`) fait tourner la vue en glissant le doigt ; `tap = "Mouse:Left"` tire d'un toucher bref.
- **Le gyroscope** affine la visée quand on tourne le téléphone : `gyro = "touching"` dans la section `[settings]`. Le joueur peut le couper.
- **Les gestes** se lient à une action dans `input.toml` : `Touch:Tap`, `Touch:DoubleTap`, `Touch:Hold`, `Touch:SwipeLeft`, `Touch:PinchIn`…

`input.edit_touch(true)` laisse le joueur déplacer ses boutons. En ligne, le moteur montre les boutons utiles sur le moment, comme **Agir** près d'une porte ; `assets/touch_online.toml` permet de les choisir. L'IA essaie l'ensemble avec `touch_play`, sans téléphone.

## Vérifier

« Joue dix secondes avec les commandes de la manette » : `press_action` tient une action pendant le temps voulu, comme un joueur, et `mouse: [x, y]` vise un point en 2D. `list_input_actions` liste tes actions, leurs liaisons et tous les noms de touches acceptés.

## Limites

- `input` lit les appareils branchés à la machine. En ligne, le serveur doit vérifier ce que le client demande.
- Teste avec une vraie manette et un vrai téléphone avant de publier : la taille d'un bouton sous le pouce ne se juge pas à la souris.

Suite : [Interface en jeu](Interface-en-jeu) · [Multijoueur](Multijoueur) · [API Luau](API-Luau#input)

Commandes pour une seule main, bascule et aide à la visée : [Un jeu accessible à tous](Accessibilite).
