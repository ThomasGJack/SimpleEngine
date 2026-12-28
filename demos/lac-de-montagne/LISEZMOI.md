# Lac de montagne

Le monde de référence du rendu. Un village au bord d'un lac, au coucher du soleil : 16 maisons, une église, un quai pavé, un ponton, 119 lampes, 10 000 arbres, un pré fleuri, des montagnes creusées par l'érosion et un ciel vivant. Une caméra y fait toujours le même trajet de 30 secondes : la même vidéo, tournée avant et après un changement du moteur, montre ce qu'il a fait à l'image et aux images par seconde.

Les modèles (240 Mo) ne sont pas dans le dépôt. Les fabriquer d'abord, une fois (3 à 5 minutes) :

```
pip install numpy scipy pillow numba fastscapelib
python3 demos/lac-de-montagne/blender/tout.py
cargo run --release -p client -- --project demos/lac-de-montagne
```

## Mesurer

```
cargo run --release -p client --example banc_jeu -- --project demos/lac-de-montagne --cine cine/travelling.secine --size 1920x1080 --frames 480 --png avant
```

Le banc suit la caméra du travelling, donne le temps de chaque passe et enregistre huit images. Deux versions du moteur se comparent image par image.

## Ce qu'il y a dedans

| Script de `blender/` | Fabrique |
|---|---|
| `relief.py` | La hauteur du sol, la rive, le sentier, les montagnes (loi d'incision des rivières) |
| `sol.py` | Le sol près de la caméra (7 mm par point), le tour du lac, les montagnes peintes selon la pente et l'altitude |
| `maisons.py`, `village.py` | Maisons percées de vraies fenêtres, église, quai, terrasse, guirlandes, barques, ponton, et la place des lampes |
| `vegetation.py` | Arbres, fleurs, touffes, roseaux, rochers |
| `scene.py` | La scène et le trajet de la caméra |
| `textures.py`, `batir.py`, `outils.py` | Matières, pièces de base, écriture des `.glb` |

Les images de `blender/images/` ont été générées avec Higgsfield pour ce projet ; tout le reste sort des scripts.
