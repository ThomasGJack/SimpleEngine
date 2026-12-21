# Premiers pas

Ce tutoriel te fait ouvrir l'éditeur, lancer un jeu d'exemple et modifier une scène. Durée : 10 minutes.

## 1. Ouvrir l'éditeur

Lance **SimpleEngine** depuis le menu Démarrer (ou `cargo run -p editor` depuis le code source).

L'éditeur utilise le thème **Forge** : panneaux sombres arrondis, accent orange.

| Zone | Rôle |
|---|---|
| **Hiérarchie** (gauche) | La liste des entités de la scène |
| **Viewport** (centre) | La scène, avec Play / Pause / Step en haut |
| **Inspecteur** (droite) | Les composants de l'entité sélectionnée |
| **Console / Journal IA / Assets** (bas) | Les logs, ce que l'IA a fait, les fichiers du projet |

## 2. Ouvrir l'exemple Pong

Depuis le code source, ou avec `bin\editor.exe` de ton installation :

```bash
editor --project examples/pong --scene examples/pong/assets/scenes/pong.sescene
```

Clique sur **Play**. Joueur gauche : `W` / `S`. Joueur droit : flèches.

> Fait amusant : ce Pong a été entièrement construit **par une IA via MCP**, sans toucher à l'éditeur.

## 3. Modifier la scène

1. **Pause**.
2. Sélectionne la balle dans la hiérarchie.
3. Dans l'inspecteur, change la couleur de son composant `Sprite`.
4. **Ctrl+Z** annule, **Ctrl+Y** refait. Tout est annulable, même ce que fait l'IA.
5. **Ctrl+S** enregistre la scène : le fichier `.sescene` est un JSON lisible.

## 4. Modifier un script

Ouvre `examples/pong/assets/scripts/paddle.luau` dans ton éditeur de texte préféré (VS Code, Notepad++…). La vitesse vient du composant `Data` de la raquette (`speed = 9`) : change-la dans l'inspecteur, ou modifie le calcul dans le script. Enregistre : le script est **rechargé à chaud**, sans redémarrer. La position des raquettes et le score ne bougent pas, parce que l'état vit dans l'ECS et pas dans le script (voir [Concepts du moteur](Concepts-du-moteur)).

## Et maintenant ?

- Fais construire un jeu par l'IA : [Ton premier jeu avec l'IA](Premier-jeu-avec-l-IA).
- Apprends à écrire des scripts : [Scripts Luau](Scripts-Luau).
