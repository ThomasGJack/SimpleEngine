# Un jeu accessible à tous

Beaucoup de joueurs voient mal, entendent mal ou jouent d'une seule main. SimpleEngine s'occupe du plus gros : il te reste à vérifier ton jeu et à corriger ce qu'il signale.

## Donner les options au joueur

Demande à l'IA : « ajoute les options d'accessibilité ». Elle importe les écrans du moteur (`ui_import_template options`). Le joueur y trouve :

- **Accessibilité :** taille du texte, contraste élevé, filtre pour daltoniens, sous-titres, sons écrits à l'écran, moins de mouvement.
- **Commandes adaptées :** jouer d'une seule main, basculer au lieu de maintenir, répéter sans marteler, ignorer les appuis involontaires, aide à la visée, jeu ralenti en solo.

Ses choix sont gardés d'une partie à l'autre. Tes scripts ne changent pas : ils lisent les mêmes actions.

## Choisir les réglages de départ

Les valeurs de départ sont dans `assets/input.toml` :

```toml
[assist]
toggle = ["sprint"]      # un appui pour courir, un autre pour arrêter
auto_repeat = ["fire"]   # tirer en gardant le bouton enfoncé
aim_assist = 0.3         # de 0 (aucune aide) à 1
```

L'IA les règle avec `set_input_assist`. L'aide à la visée s'accroche aux entités qui portent le composant `AimTarget`.

## Lecteur d'écran

Les menus et les textes du HUD sont lus par le lecteur d'écran du système (Narrateur ou NVDA sous Windows) dès qu'il est allumé. L'éditeur aussi. Deux choses à faire de ton côté :

- donne une description aux images utiles : champ `alt` d'une image dans un écran `.seui` ;
- écris un vrai texte sur tes boutons, pas seulement une icône.

`read_screen_aloud` montre ce que le joueur entendra.

## Sons importants

Une alarme ou un pas derrière soi compte autant qu'une image. Écris une légende sur la source (`caption` de l'`AudioEmitter`) : elle s'affiche avec sa direction quand le joueur a activé l'option. Une légende vide (`""`) cache un son sans intérêt.

## Vérifier son jeu

- « Vérifie l'accessibilité de mon jeu » : `check_accessibility` liste les textes peu lisibles, les images sans description, les sons sans légende et les actions impossibles à la manette, avec la correction à faire.
- « Mon alarme est-elle dangereuse ? » : `check_flashes` regarde le jeu tourner et signale plus de trois flashs par seconde, qui peuvent déclencher une crise d'épilepsie.

Ces outils trouvent beaucoup de défauts, pas tous. Fais essayer ton jeu par des personnes concernées dès que tu le peux.
