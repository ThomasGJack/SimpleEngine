# Coupe Cévenne

Six breaks Cévenne, deux tours, 2,5 km de route de montagne. La voiture vient de [`piste-essais`](../piste-essais/LISEZMOI.md) : même moteur diesel, même poids, même suspension.

```
cargo run --release -p client -- --project demos/circuit-cevenne
```

| Touche | Effet |
|---|---|
| Flèches ou ZQSD | Conduire |
| Espace | Frein à main |
| C | Changer de vue |
| R | Se replacer sur la route |
| L | Phares |
| G | Couper ou remettre les aides |
| Échap | Pause |

Une manette marche aussi. Le menu règle le nombre de tours et la force des adversaires.

En ligne, les places sans joueur sont tenues par l'ordinateur :

```
cargo run --release -p server -- --config demos/circuit-cevenne/assets/course.seserver
```

puis « Jouer entre amis » dans le menu, l'adresse du serveur (`127.0.0.1` sur le même PC) à la place du code. Sans serveur à lancer : « Inviter des amis » dans ce même écran.

## Refaire le circuit

La route tient dans `circuit/course.json` : vingt points, avec leur largeur et leur hauteur, et les réglages de la course. Après un changement (Python avec `numpy`, `scipy` et `pillow`) :

```
python demos/circuit-cevenne/circuit/voitures.py
cargo run --release -p client --example circuit_dessine -- demos/circuit-cevenne/circuit/course.json demos/circuit-cevenne/assets
python demos/circuit-cevenne/circuit/habiller.py
```

`circuit_dessine` construit la route et fait rouler trois pilotes, du plus prudent au plus rapide : le temps au tour s'affiche. `habiller.py` pose l'enrobé, la roche, les arbres et l'herbe. `voitures.py` ne sert que si le break a changé.

Au premier lancement, le jeu peint les cinq rivales : les fichiers `peinte_*.glb` se refont tout seuls et ne vont pas dans le dépôt.

## Sur un téléphone

```
python demos/circuit-cevenne/circuit/telephone.py
cargo run --release -p se_build --bin sebuild -- demos/circuit-cevenne/telephone/circuit-cevenne-telephone.seproj --platform android
```

Le script (il demande aussi `fast-simplification`) tire du jeu une version légère : voitures à 20 000 triangles au lieu de 190 000 et plus, terrain allégé loin de la route, la moitié des arbres, une seule petite image par matière, herbe courte autour de la voiture. Direction sous le pouce gauche, gaz et frein sous le pouce droit.

## Refaire le film

`python demos/circuit-cevenne/circuit/film.py target/release/client film` calcule le film image par image, l'ordinateur au volant.
