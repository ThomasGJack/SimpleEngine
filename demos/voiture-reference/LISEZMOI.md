# Voiture de référence

Une berline à propulsion de 1 250 kg refait les cinq essais de la [vidéo de référence](../../docs/reference-corps-voiture/README.md), filmée du même endroit. L'écran donne la charge de chaque roue en direct. Trois chocs la comparent ensuite à de vrais essais.

```
cargo run --release -p client -- --project demos/voiture-reference
```

## Les essais

| Touche | Essai | À regarder |
|---|---|---|
| 1 | Accélération | l'arrière s'écrase, trois rapports, 0 à 100 km/h en 8,2 s (8 s dans la vidéo) |
| 2 | Freinage depuis 100 km/h | l'avant plonge de 2,7°, un seul rebond à l'arrêt |
| 3 | Braquage | 34,4° à l'intérieur, 26,2° à l'extérieur, un seul centre pour les quatre roues |
| 4 | Virages à 54 km/h | 4° de roulis, les roues extérieures portent plus du double |
| 5 | Dos-d'âne, puis bosse sous la roue droite | ralenti ×2, les roues arrière décollent |

| 6 | Mur de face à 50 km/h | ralenti ×20, 35 g, avant plié de 39 cm, habitacle droit |
| 7 | Poteau de face à 40 km/h | la tôle ne cède que devant le poteau |
| 8 | Poteau de côté à 32 km/h | la portière plie de 27 cm |

Pendant un choc, l'écran trace la décélération mesurée par la boîte noire de la voiture.

## Touches

| Touche | Action |
|---|---|
| Z Q S D ou flèches, Espace | Prendre le volant, frein à main |
| R | Recommencer l'essai |
| V | Ralenti : normal, ×2, ×10 |
| X | Carrosserie transparente |
| F4 | Flèches de charge et axes de braquage |
| Tab | Cacher l'aide |

`crates/server/tests/voiture_reference.rs` joue les huit scènes et vérifie les valeurs de la vidéo et des essais de choc.

## Refaire les fichiers

| Commande | Ce qu'elle écrit |
|---|---|
| `python3 scenes.py` | les scènes et leurs écrans, d'après `assets/berline.json` (le modèle `propulsion` du catalogue) |
| `python3 blender/construire.py assets/models` | la berline ; demande Blender ou son module Python `bpy`, et réutilise l'atelier de `dernier-virage` |
| `python3 blender/decor.py assets/models` | sol, horizon, cônes et bosses |

La voiture est inventée.
