# Un jeu accessible à tous

Tu sauras donner aux joueurs des options pour mieux voir, entendre et jouer, puis trouver ce qui gêne encore dans ton jeu.

Certains joueurs voient mal, entendent mal ou jouent d'une seule main. SimpleEngine fournit les réglages et les vérifications ; il te reste à corriger ce qu'elles signalent.

## Donner les options au joueur

Demande à l'IA : « ajoute les options d'accessibilité ». Elle importe les écrans du moteur (`ui_import_template options`).

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/commandes-adaptees.jpg" alt="L'écran Commandes adaptées : jouer d'une main, basculer, répéter, aide à la visée, vitesse du jeu" width="760"></p>

| Écran | Réglages |
|---|---|
| **Accessibilité** | Taille du texte, sous-titres et leur fond, sons montrés à l'écran, mode daltonien, contraste élevé, réduire les animations, image nette (sans flou d'objectif) |
| **Commandes adaptées** | Jouer d'une seule main, un appui au lieu de maintenir, répéter tant que le bouton est tenu, durée d'appui, ignorer les appuis en double, aide à la visée, vitesse du jeu en solo |

Ses choix sont gardés d'une partie à l'autre. Tes scripts ne changent pas : ils lisent les mêmes [actions](Commandes-et-manettes).

Pour jouer d'une main, les actions hors de portée sont rapprochées. Quand la place manque, une touche fait passer à un second jeu de commandes, affiché en bas de l'écran.

## Choisir les réglages de départ

L'affichage se règle dans `assets/accessibility.toml`, par exemple avec « agrandis le texte de moitié par défaut » (`set_accessibility`) :

```toml
version = 1
text_scale = 1.5
subtitles = true
sound_captions = true
color_filter = "deuteranopia"   # none, protanopia, deuteranopia, tritanopia, grayscale
```

Les commandes sont dans `assets/input.toml` (`set_input_assist`) :

```toml
[assist]
toggle = ["sprint"]      # un appui pour courir, un autre pour arrêter
auto_repeat = ["fire"]   # tirer en gardant le bouton enfoncé
aim_assist = 0.3         # de 0 (aucune aide) à 1
```

L'aide à la visée s'accroche aux entités qui portent le composant `AimTarget`.

## Sous-titres et sons importants

```lua
ui.subtitle("Le port est fermé.", "Ana")
ui.caption("Une porte grince à gauche")
```

Pour un son placé dans le monde, écris sa légende dans la source : `caption` de l'`AudioEmitter`. Elle s'affiche avec sa direction si le joueur a activé l'option. Une légende vide (`""`) cache un son sans intérêt.

## Lecteur d'écran

Un lecteur d'écran est un logiciel qui lit l'écran à voix haute, comme le Narrateur ou NVDA sous Windows. Dès qu'il est allumé, il lit les menus et l'affichage du jeu, ainsi que l'éditeur. Deux choses à faire de ton côté :

- donne une description aux images utiles, dans le champ `alt` d'un écran `.seui` ;
- écris un vrai texte sur tes boutons, pas seulement une icône.

`read_screen_aloud` montre ce que le joueur entendra.

## Vérifier son jeu

- « Vérifie l'accessibilité de mon jeu » : `check_accessibility` liste les textes peu lisibles, les images sans description, les sons sans légende et les actions impossibles à la manette, avec la correction à faire.
- « Mon alarme est-elle dangereuse ? » : `check_flashes` fait tourner le jeu et signale plus de trois flashs par seconde sur une grande zone, qui peuvent déclencher une crise d'épilepsie. Place d'abord le jeu juste avant l'effet.

## Limites

- Ces outils trouvent beaucoup de défauts, pas tous. Fais essayer ton jeu par des personnes concernées dès que tu le peux.
- La vitesse du jeu ne se ralentit qu'en solo : en ligne, tout le monde partage le même temps.
- « Réduire les animations » coupe les effets du moteur. Une secousse de caméra écrite dans tes scripts reste à ta charge.

Suite : [Interface en jeu](Interface-en-jeu) · [Commandes et manettes](Commandes-et-manettes) · [Son et musique](Son-et-musique)
