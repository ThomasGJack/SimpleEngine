# Interface en jeu

Tu sauras afficher un score, ouvrir un menu, réagir à ses boutons et traduire tes textes.

L'interface se compose de deux briques : le composant `UiLabel` pour un simple texte, et les **écrans**, des fichiers `.seui` pour les menus et tout ce qui se clique. Les écrans se parcourent à la souris, au clavier et à la manette sans travail de ta part.

## Un texte à l'écran

```json
{
  "Name": "score",
  "UiLabel": { "text": "Score : 0", "position": [24, 24], "size": 30, "role": "score" }
}
```

L'écran fait toujours 720 unités de haut : la position reste juste quelle que soit la fenêtre. Un script change le texte :

```lua
entity.patch(self, "UiLabel", { text = "Score : 12" })
```

Ajoute `"anchor": "center"` pour partir du centre de l'écran, et `"background": false` pour retirer le fond sombre.

## Un menu

Demande-le à l'IA :

> Fais un menu de pause avec Reprendre, Options et Quitter.

Elle écrit `assets/ui/pause.seui` (`ui_write_screen`), l'ouvre et le parcourt comme un joueur à la manette pour vérifier qu'il fonctionne. Un écran est un fichier JSON lisible :

```json
{
  "version": 1,
  "name": "pause",
  "focus": "pause.resume",
  "overlay": true,
  "root": {
    "type": "panel", "align": "center", "justify": "center", "gap": 10,
    "background": "scrim@0.6",
    "children": [
      { "type": "text", "text": "Pause", "size": 30 },
      { "type": "button", "id": "pause.resume", "text": "Reprendre", "action": "back", "variant": "primary", "width": 320 },
      { "type": "button", "id": "pause.quit", "text": "Quitter", "action": "quit", "variant": "danger", "width": 320 }
    ]
  }
}
```

`overlay` dessine l'écran par-dessus le jeu. Les éléments se rangent en colonne, ou en ligne avec `"direction": "row"`.

Dans l'éditeur, l'onglet **Éditeur d'UI** montre l'écran : clique sur un élément dans l'aperçu, change ses réglages, puis **Enregistrer l'écran**.

### Les éléments

| Type | Rôle |
|---|---|
| `panel` | Cadre qui range ses enfants |
| `text`, `image` | Texte, image PNG |
| `button` | Bouton, avec une `action` |
| `toggle`, `slider`, `choice` | Interrupteur, curseur, choix dans une liste |
| `setting` | Ligne d'options : un libellé et un contrôle |
| `bar` | Barre de vie ou de progression ; plus haute que large, elle se remplit vers le haut |
| `slot`, `slots` | Case ou grille d'inventaire |
| `radial`, `hints` | Menu en cercle, rappel des touches |
| `input` | Champ de texte, y compris au clavier japonais ou chinois |
| `minimap`, `map` | Petite carte qui suit le joueur, grande carte |

### Les actions d'un bouton

| Action | Effet |
|---|---|
| `back` | Ferme l'écran |
| `open:options.audio` | Ouvre un autre écran par-dessus |
| `replace:nom`, `reset:nom` | Remplace l'écran, ou vide toute la pile puis ouvre |
| `saves`, `quit` | Parties enregistrées, quitter le jeu |
| `scene:niveau2`, `scene_restart` | Change de niveau, recommence |
| un mot de ton choix | Envoyé à tes scripts |

## Relier l'écran au jeu

```lua
function on_tick(self: EntityId, dt: number)
    if input.just_pressed("pause") then ui.open("pause") end
end

function on_ui_action(self: EntityId, action: string, screen: string)
    if action == "play" then ui.close() end
end

function on_ui_change(self: EntityId, key: string, value: UiValue)
    log.info(key, value) -- un curseur ou un interrupteur a changé
end
```

Une barre ou un texte peut suivre une valeur du jeu sans script : `"bind": "Joueur.Data.vie"` lit le champ `vie` du composant `Data` de l'entité nommée « Joueur ».

### Mettre en pause, garder un affichage

Deux réglages changent le rôle d'un écran :

- `"pause": true` : tant qu'il est ouvert, les scripts, les minuteries et la physique s'arrêtent. En ligne, un menu n'arrête jamais la partie.
- `"hud": true` : l'écran reste affiché et le joueur garde ses commandes. C'est ce qu'il faut pour un score ou des jauges.

```json
{
  "version": 1, "name": "hud", "hud": true, "overlay": true,
  "root": { "type": "panel", "padding": 24, "gap": 8, "children": [
    { "type": "text", "text": "Vies : {}", "bind": "Joueur.Data.vies" },
    { "type": "bar", "bind": "Joueur.Data.vie", "max": 100, "width": 220, "height": 12 }
  ] }
}
```

Un script l'affiche au départ avec `ui.open("hud")`.

### Dans un jeu en ligne

Le composant `Data` reste sur le serveur : `"bind": "@joueur.Data.vie"` reste vide chez le joueur. Un script du serveur lui envoie ce que son écran doit montrer, par l'identifiant (`id`) du widget :

```lua
-- server/main.luau
function on_player_join(player: EntityId, name: string)
    ui.set("hud.vie", 100, player)
end
```

La valeur arrive même si l'écran est sous un menu, ou pas encore ouvert. N'envoie que ce qui change : c'est moins de réseau.

## Des écrans d'options tout faits

« Ajoute un menu d'options » importe des écrans prêts à l'emploi pour les graphismes, le son, les commandes et l'accessibilité (`ui_import_template options`). L'écran des commandes reçoit une ligne par action de ton jeu, neuf au plus.

Ces écrans agissent sans script, et les choix du joueur reviennent à la partie suivante :

- **Audio** : les curseurs sont les volumes du jeu. La valeur écrite dans l'écran (`"value": 55`) s'applique tant que le joueur n'y a pas touché. L'ambiance suit les effets, la radio suit la voix.
- **Graphismes** : plein écran, taille de la fenêtre, synchronisation verticale, images par seconde, qualité, ombres, échelle de rendu, filtrage 2D. « Distance d'affichage » garde les détails plus loin ; elle ne coupe pas le paysage. Un réglage auquel le joueur ne touche pas reste celui du jeu.
- **Commandes** : sensibilité et inversion de la souris, touches.

Garde les identifiants des widgets (`options.audio.music`…) si tu refais ces écrans : c'est par eux que le moteur les reconnaît.

## L'écran de chargement

Ton jeu en a déjà un. Il se montre au lancement, au changement de scène et à l'entrée sur un serveur, quand l'attente dépasse un quart de seconde. La barre suit le vrai travail : à la première ouverture elle estime, ensuite elle se règle sur la fois précédente.

Pour le changer, demande à ton IA : « ajoute un écran de chargement avec mon logo, une barre orange et des astuces ». Sans IA, ouvre **Affichage > Chargement** : chaque réglage se voit tout de suite dans l'aperçu, qui peut aussi jouer une attente lente ou une panne.

Les réglages vont dans `loading.toml`, dans les assets :

```toml
version = 1
style = "bar"            # bar, ring, steps ou image
accent = "#ff8c1a"
logo = "ui/logo.png"
tips = ["Cours avec Maj.", "Les tonneaux cachent des pièces."]
press_to_play = false    # true : attend un appui avant de jouer
min_seconds = 0.0        # durée minimale, pour lire une astuce
```

Pour aller plus loin, « Dessiner mon écran » écrit `ui/loading.seui`, que tu modifies dans l'Éditeur d'UI. Garde au moins un champ relié à `@loading` : un écran sans lien est ignoré.

Un script client ajoute ses propres étapes. La barre les attend, et se souvient de leur durée :

```lua
local chunks = 0

function on_update(dt)
    if chunks < 40 then
        chunks += 1
        loading.step("monde", chunks, 40, "Création du monde")
    elseif loading.active() then
        loading.finish("monde")
    end
end
```

Si une étape n'avance plus pendant une minute, l'écran le dit et propose de continuer. Un fichier absent, un serveur muet ou un téléchargement coupé ont chacun leur message, avec « Réessayer ».

Dans un navigateur, l'écran suit les mêmes réglages, sans la musique ni ton `ui/loading.seui`.

## Changer l'allure

> Je veux un style parchemin, avec des boutons bleus.

`ui_set_theme` change tous les écrans d'un coup et prévient quand un texte devient peu lisible. Cinq thèmes sont livrés : `forge`, `light`, `midnight`, `parchment` et `arcade`. Le choix est gardé dans `assets/ui/theme.toml` :

```toml
version = 1
base = "parchment"
[colors]
accent = "#3a7bd5"
```

`ui_set_transition` choisit comment un écran apparaît : fondu, glissement depuis un bord, agrandissement ou rien.

## Texte enrichi

Avec `"rich": true`, sur un texte d'écran ou un `UiLabel`, une phrase mélange styles et icônes :

```
Appuie sur [icon=ui/e.png] pour [b]ouvrir[/b] [color=#f2782a]la porte[/color]
```

`[u]` souligne. Pour écrire un vrai crochet ouvrant, double-le : `[[`.

## Carte et panneaux dans le monde

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/minimap.jpg" alt="Un personnage dans une rue, une minimap ronde en haut à droite" width="760"></p>

- « Ajoute une minimap » : `ui_add_minimap` la pose et elle suit le joueur. Avec `full_map`, le jeu reçoit aussi une grande carte, ouverte par `ui.open("carte")`.
- « Montre la boulangerie sur la carte » : `add_map_marker`. Avec `edge`, le repère reste au bord quand le lieu est loin, comme un objectif de quête.
- « Pose un panneau Ouvert devant la porte » ou « affiche son nom au-dessus du marchand » : `add_world_panel`. Un écran `.seui` avec des boutons devient un écran cliquable dans la scène.
- « Ajoute une caméra de recul » ou « un écran de surveillance » : `add_world_panel` avec `camera`, le nom d'un objet. Le panneau montre en direct ce que cet objet voit devant lui (vers son −Z), derrière le contenu de l'écran. `mirror` retourne l'image comme un rétroviseur, `camera_fov` règle l'angle. L'image fait 480 lignes et se redessine vingt fois par seconde, seulement quand le panneau est assez près.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/carte.jpg" alt="La grande carte de la ville avec les commerces nommés, une légende et un réglage de zoom" width="760"></p>

## Traduire son jeu

Range un fichier par langue dans `assets/i18n/`, par exemple `fr.json` :

```json
{
  "version": 1,
  "language": "fr",
  "name": "Français",
  "strings": { "menu.play": "Jouer", "score": "{points} points" }
}
```

```lua
entity.patch(self, "UiLabel", { text = i18n.t("score", { points = 3 }) })
i18n.set_language("en")
```

« Traduis mon jeu en allemand et en japonais » : l'IA cherche les textes manquants (`list_missing_translations`), les écrit (`set_translations`), change la langue (`set_language`) et regarde le résultat sur une capture.

Dans un écran, un texte écrit `@menu.play` prend la traduction de cette clé.

En arabe et en hébreu, l'écran se met en miroir.

## Limites

- Un écran affiche et transmet des choix. En ligne, c'est le serveur qui doit vérifier qu'un achat est possible.
- Les menus ne s'affichent pas encore dans un casque de réalité virtuelle.
- Quand les traductions sont faites par une IA, fais-les relire avant de vendre ton jeu.

Suite : [Commandes et manettes](Commandes-et-manettes) · [Systèmes de jeu](Systemes-de-jeu) · [API Luau](API-Luau#ui)

Pour les joueurs qui voient ou entendent mal, voir [Un jeu accessible à tous](Accessibilite).
