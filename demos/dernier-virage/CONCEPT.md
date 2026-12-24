# Dernier Virage (prototype)

Un rassemblement de voitures sur un parking de montagne, au coucher du soleil. Les joueurs arrivent **à pied**, montent dans une voiture (seuls ou à plusieurs) et se défient au chrono sur la route du col.

Le prototype répond à une question : que peut faire quelqu'un qui n'a que Blender et SimpleEngine ? Il reste local et n'est pas publié.

## Une partie

1. Chaque joueur apparaît sur le parking, avec son personnage.
2. Touche **F** près d'une voiture : il monte. Le premier conduit, les suivants sont passagers.
3. Passer la ligne lance le chrono. Des portes balisent la route : en manquer une annule le tour.
4. À l'arrivée, le temps s'affiche chez tout le monde et entre au tableau des meilleurs tours.
5. On descend, on change de voiture, on recommence.

Le serveur décide de tout : montée à bord, conduite, portes, temps.

## Les voitures

Trois modèles originaux, sans marque ni voiture réelle. Chacun suit les dimensions d'un modèle de conduite réaliste du moteur, pour que l'image et la physique coïncident.

| Voiture | Allure | Conduite du moteur |
|---|---|---|
| Orvane | coupé sport bas et large | `sportive` |
| Molosse | grosse deux-portes à long capot | `muscle` |
| Lisière | berline quatre portes | `berline` |

La carrosserie et les roues sont des fichiers séparés, pour que les roues puissent tourner et braquer.

## Étapes

1. **Jouable** : une route, trois voitures, deux joueurs connectés qui roulent ensemble.
2. **Un jeu** : portes, chrono, tableau des temps, affichage à l'écran.
3. **Une ambiance** : relief, parking, lumières, sons, passants.

## Règles de fabrication

- Modèles : scripts Blender du dossier `blender/`. Aucun modèle tiers.
- Jeu : outils MCP de SimpleEngine. Un outil qui manque ou qui casse est noté dans `CONSTATS.md`, avec ce qui a été fait à la place.

## Constats à vérifier dès que le moteur tourne

Relevés en lisant le code, pas encore essayés :

- `blender_model` refait les UV de chaque modèle : une texture posée dans Blender serait décalée. Les voitures passent donc par l'export `.glb` décrit dans `docs/blender.md`.
- Le chargeur de modèles lit couleur, texture de couleur, métal, rugosité et émission. Le vernis (clearcoat) et les cartes de normales de Blender ne semblent pas repris : les détails sont donc modelés.
- Rien ne semble faire tourner les roues d'un modèle importé. Piste : roues attachées à la voiture et animées par un script.
- `assets/scripts/porte.luau` est écrit d'après la documentation, jamais exécuté. À vérifier : le composant `Seated` est-il lisible par un script, et la `Zone` suit-elle un joueur assis ?
