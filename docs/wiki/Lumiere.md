# Lumière

La lumière décide de l'ambiance d'une scène plus que tout le reste. Après cette page, tu sauras régler le soleil, poser des lampes, laisser la lumière rebondir sur les murs et vérifier que le résultat est juste.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/foret-lueur.jpg" alt="La même forêt sans puis avec la lumière qui rebondit sous les arbres" width="760"></p>

*À gauche, la lumière directe seule. À droite, la lumière rebondit aussi sur le sol et les feuilles (« Lueur »).*

## Le soleil

Une scène 3D a en général un soleil, le composant `DirectionalLight`. Dis à l'IA « un soleil bas de fin d'après-midi », ou change sa direction dans l'inspecteur.

```json
"DirectionalLight": { "direction": [-0.4, -1, -0.35], "intensity": 3 }
```

`direction` est le sens dans lequel la lumière voyage : ici vers le bas, un peu de côté. L'outil `light_set` modifie un soleil existant.
Sa force peut aussi s'écrire en **lux**, l'unité des appareils de mesure : `"lux": 100000` en plein midi, 400 au lever du jour.

Si tu préfères une vraie course du soleil avec un ciel, pose un composant `Environment` et règle l'heure avec `set_time_of_day` : la lumière suit. Vois [Rendu 2D et 3D](Rendu-2D-et-3D).

## Les lampes

Dans l'éditeur, **Autre > Lumière** pose une lampe. À l'IA, dis « mets une ampoule au-dessus de la table » ; elle utilise `light_add`, puis `light_set` pour ajuster.

```json
{
  "components": {
    "Name": "ampoule",
    "Transform3d": { "translation": [0, 2.2, 0] },
    "PointLight": { "color": [1.0, 0.8, 0.6], "intensity": 8, "range": 8, "shadows": true }
  }
}
```

`range` est la distance, en mètres, au-delà de laquelle la lampe n'éclaire plus. Garde-la courte : une lampe qui porte loin coûte plus cher.

### Quatre sortes de lampes

| `kind` | Pour | Réglages |
|---|---|---|
| `point` | Ampoule, torche, bougie | `ies` pour un vrai luminaire |
| `spot` | Projecteur, phare, lampe torche | `angle`, ouverture du cône en degrés ; `blend`, douceur du bord |
| `panel` | Dalle de bureau, écran, enseigne | `size` : largeur et hauteur en mètres |
| `tube` | Néon | `size` : longueur et diamètre en mètres |

La puissance s'écrit en **lumens**, comme sur l'emballage d'une ampoule. La portée est alors calculée pour toi.

| Lampe | Lumens |
|---|---|
| Ampoule de salon | 800 |
| Phare de voiture | 1500 |
| Dalle de bureau | 3600 |
| Lampadaire | 10 000 |

« Un néon rose de 2 mètres au-dessus de la porte » donne cet appel :

```json
{
  "kind": "tube",
  "position": [0, 2.6, 0],
  "size": [2, 0.03],
  "lumens": 2500,
  "color": [1, 0.2, 0.6]
}
```

Les fabricants de luminaires publient la forme de leur lumière dans un fichier **IES**. Dépose-le dans les assets et nomme-le dans `ies` ; `lights/applique.ies` est fourni comme exemple.

Un objet dont le matériau est lumineux (`emissive`) éclaire aussi ce qui l'entoure, à partir de la qualité moyenne. La scène `scenes/lumiere/salle_lampes.sescene` montre une lampe de chaque sorte.

### Des centaines de lampes

Une rue de nuit ou un concert demandent beaucoup de lampes. `lights_add` en pose jusqu'à 4096 d'un coup. La technologie **Myriade** réserve les ombres les plus précises aux lampes proches et calcule les autres en lançant des rayons. Mesuré sur une carte RTX 5070 Ti, en qualité moyenne et en 1080p : une ville de nuit avec 1000 lampes qui font de l'ombre tourne à 230 images par seconde. Sur une puce intégrée Radeon 780M, la même ville reste entre 10 et 18.

`get_myriade` dit combien de lampes sont affichées et comment elles sont ombrées.

## La lumière qui rebondit : Lueur

Dans une vraie pièce, le soleil entre par la fenêtre, tape sur le sol et éclaire le plafond. **Lueur** calcule ces rebonds pendant le jeu. Rien n'est préparé à l'avance : ouvre un volet et la pièce s'éclaire en moins d'une seconde.

| Sans rebond | Avec Lueur |
|---|---|
| <img src="https://raw.githubusercontent.com/ThomasGJack/SimpleEngine/main/docs/images/lueur_avant.jpg" alt="Pièce noire, sauf une tache de soleil au sol" width="380"> | <img src="https://raw.githubusercontent.com/ThomasGJack/SimpleEngine/main/docs/images/lueur_materiel.jpg" alt="La même pièce, dont les murs reçoivent la lumière renvoyée par le sol" width="380"> |

Lueur est active à partir de la qualité moyenne. En qualité basse, l'ombre reçoit une lumière uniforme, moins juste mais très rapide, sauf si la lumière du décor est précalculée (plus bas). Pour la régler :

```json
{ "effect": "lueur", "settings": { "enabled": true, "intensity": 1.0 } }
```

En qualité haute, avec une carte à ray tracing, chaque pixel suit lui-même la lumière jusqu'au premier rebond : les murs ont un dégradé lisse et les petits objets comptent.

C'est l'argument de `set_render_effect`. `get_lueur` donne son état après une capture. Le calcul utilise le ray tracing de la carte quand il existe, et se débrouille sans.

## Un décor qui ne bouge pas : lumière précalculée

Sur un petit PC, un téléphone ou dans le navigateur, calculer les rebonds pendant le jeu coûte trop cher. Si ton décor ne bouge pas, fais-le une seule fois : **Affichage > Précalculer la lumière du décor**, ou demande à ton IA : « précalcule la lumière de ma scène » (`light_bake`). Le calcul demande une carte graphique avec ray tracing ; le résultat se lit sur toutes les machines.

- Les véhicules, portes, personnages, objets qui tombent et objets avec un script sont laissés de côté tout seuls. Ils reçoivent quand même la lumière du décor.
- Un mur, une lampe ou le soleil a changé ? Relance le calcul.
- Ton jeu a un cycle jour et nuit ? Dès que le soleil tourne, la scène s'éclaire de nouveau en direct. La lumière précalculée sert surtout aux intérieurs et aux scènes à heure fixe.
- Elle sert aux qualités basse et moyenne. Les qualités haute et ultra calculent leur lumière elles-mêmes, objets mobiles compris.

## Ombres douces et reflets : Rayons

Certaines cartes graphiques savent suivre des rayons de lumière : NVIDIA RTX, AMD Radeon RX 6000 et suivantes, Intel Arc. Le moteur s'en sert pour les ombres du soleil au bord flou, pour les reflets de ce qui est hors de l'écran et pour l'assombrissement des coins.

Les qualités `high` et `ultra` l'activent seules. Tu peux choisir avec `set_raytracing` :

| Mode | Effet |
|---|---|
| `auto` | Le préréglage de qualité décide |
| `off` | Rendu classique |
| `shadows` | Ombres seulement |
| `full` | Ombres, reflets et coins |
| `path_tracing` | Toute l'image est calculée rayon par rayon. Très lourd ; elle s'affine tant que la caméra ne bouge pas |

Sans carte compatible, le jeu garde ses ombres et ses reflets classiques. `get_ray_tracing` explique alors ce qui manque.

## Mesurer la lumière

Combien de lumière tombe sur ta table ? Ouvre **Affichage > Luxmètre** et clique dans la vue 3D, ou demande à ton IA : « donne-moi les lux sur la table ». Tu obtiens la lumière reçue, ce qui vient tout droit d'une lampe ou du ciel, et ce qui a rebondi sur les murs.

| Endroit | Lumière habituelle |
|---|---|
| Salon le soir | 50 à 200 lux |
| Bureau | 300 à 500 lux |
| Près d'une fenêtre, le jour | 1 000 à 5 000 lux |
| Dehors au soleil | 100 000 lux |

Dans un projet neuf, le soleil et les lampes sont à la même échelle, comme en vrai : une ampoule de 10 W se voit à peine en plein soleil, et suffit le soir. L'image s'adapte toute seule. Un projet plus ancien garde son allure ; pour changer, dis « mets la vraie échelle de lumière » ou écris `light_scale = "real"` dans `assets/render.toml`.

Cette mesure demande une carte avec ray tracing.

## Vérifier que la lumière est juste

Le moteur sait calculer une image de **référence**, en suivant des milliers de chemins de lumière par pixel, sans raccourci. Dis « vérifie que la lumière de ma scène est juste » : `compare_with_reference` rend la même vue des deux façons et montre où elles diffèrent.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/comparaison-reference.jpg" alt="Une maison en temps réel, la même en référence, et la carte des écarts" width="760"></p>

*De gauche à droite : l'image du jeu, la référence, la carte des écarts. Plus c'est clair, plus c'est faux.*

Le chiffre `difference` résume l'écart. Sous 0,05, les deux images se ressemblent beaucoup ; au-dessus de 0,15, la différence saute aux yeux. `regions` nomme les zones trop claires ou trop sombres. Cette mesure demande une carte avec ray tracing.

Des scènes d'essai t'attendent dans `scenes/lumiere/` : pièce fermée, miroir, métal, verre, rue mouillée de nuit, extérieur au soleil.

Voici les écarts mesurés sur ces scènes :

| Scène | `high` | `ultra` |
|---|---|---|
| Miroir | 0,117 | 0,042 |
| Verre | 0,142 | 0,032 |
| Pièce fermée | 0,191 | 0,048 |
| Extérieur au soleil | 0,107 | 0,053 |
| Rue mouillée de nuit | 0,375 | 0,117 |

## Si quelque chose cloche

| Tu vois | Essaie |
|---|---|
| Une scène toute noire | Il manque un soleil, un `Environment` ou une lampe. `light_list` les énumère |
| Une lampe qui n'éclaire pas assez loin | Augmente `range` |
| Une pièce trop sombre à l'ombre | Passe en qualité `medium` ou plus, pour activer Lueur |
| Une image qui se fige | Baisse la qualité, ou coupe un effet avec `set_render_effect` |

## Limites

- Une boule de verre ne concentre pas la lumière sur la table.
- Les personnages animés n'apparaissent pas dans les reflets calculés par rayons, ni dans l'image de référence. L'eau, l'herbe et les particules sont absentes de la référence.
- La rue de nuit reste la scène la moins juste, même en `ultra`.

Les formules, les mesures et la méthode complète sont dans [Lumière de référence](https://github.com/ThomasGJack/SimpleEngine/blob/main/docs/lumiere.md).

**Suite :** [Rendu 2D et 3D](Rendu-2D-et-3D) · [Monde et génération](Monde-et-generation) · [Performances](Performances)
