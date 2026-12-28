# Créer des matières (Patine)

Patine fabrique des matières réalistes, sans photo ni logiciel à part : couleur, relief, rugosité, métal, ombres des creux et lumière émise. Une matière est un petit fichier `.sepatine`, qu'on règle avec des curseurs.

## En une phrase

Dans l'éditeur, passe en mode **Complet** (en haut à droite), ouvre le panneau **Patine**, sélectionne un objet 3D, écris « un mur de briques mouillé » et clique sur **Créer la matière**. Avec une IA, demande la même chose : « mets un mur de briques mouillé sur la façade ».

- **Matières connues :** briques, pierres, pavés, galets, carrelage, planches, parquet, béton, crépi, goudron, marbre, roche, métal, panneaux, or, cuivre, tuiles, ardoise, écailles, herbe, paille, terre, sable, neige, glace, lave, tissu, jean, cuir.
- **États :** mouillé, sale, usé, rouillé, moussu, enneigé, avec « un peu » ou « très ».
- **Le reste :** couleurs, clair ou foncé, grand ou petit, brillant ou mat.

La matière est posée à sa taille réelle : une brique garde la même taille sur un muret et sur un immeuble.

## Régler

Les curseurs du panneau (humidité, saleté, usure, mousse, neige…) changent la matière partout où elle est posée. Tout s'annule avec Ctrl+Z.

Pour un seul objet, ou pendant la partie, change `values` dans son composant `Material3d` :

```json
{ "patine": { "file": "matieres/mur.sepatine", "values": { "wet": 1.0 } } }
```

Un script peut le faire quand il pleut. Les nouvelles images sont calculées à côté du jeu, sans l'arrêter ; les réglages avancent par dixièmes.

`placement: "model"` suit les coordonnées de texture du modèle, pour un objet arrondi. `part` ne remplace qu'un des matériaux du modèle. Les images PNG de la matière sont dans le dossier `.patine` à côté du fichier.

## Du vrai creux

![Les mêmes pavés, texture plate puis vrai creux](images/relief-paves.jpg)

Vus de près, les joints s'enfoncent et les pierres se font de l'ombre, sans polygone de plus. Les briques, pierres, pavés, galets, tuiles, roches, terres, herbes et tissus l'ont dès leur création. Le curseur **Creux** règle la profondeur en centimètres ; à 0, la surface redevient plate.

- Le creux part toujours vers l'intérieur : un objet posé sur des pavés touche leur dessus.
- Le bord d'un objet reste droit. Pour un rebord de fenêtre, un cadre ou une moulure, garde de vrais polygones.
- Il est coupé en qualité basse, et ne coûte rien au loin.

Pour une matière faite nœud par nœud, relie à l'entrée `depth` du nœud Material l'inverse de la hauteur (nœud `math`, A-B avec A = 1), puis règle **Creux**.

**Sur un modèle Blender**, demande à l'IA : « creuse les joints de ce mur de 2 centimètres ». L'outil `model_relief` prend ton image de hauteur (blanc en haut, noir au fond), ou la retrouve à partir de la normal map du modèle.

## Aller plus loin : les nœuds

Le bas du panneau montre le graphe de la matière. Fais glisser une sortie vers une entrée pour relier, clic droit sur une entrée pour débrancher, molette pour zoomer. **Voir ce nœud** montre ce qu'il produit. « Nouveau nœud » cherche parmi plus de 380 nœuds, en français ou en anglais.

## Ouvrir une matière de Material Maker

Les nœuds et le format viennent de [Material Maker](https://github.com/RodZill4/material-maker), un logiciel libre (licence MIT). Copie un fichier `.ptex` dans les assets, puis **Importer un .ptex** ; **Exporter en .ptex** fait le chemin inverse. Ce que SimpleEngine ne sait pas calculer (nœuds de maillage, pinceaux de peinture, quelques effets) est annoncé à l'ouverture. Vérifie la licence d'une matière trouvée en ligne avant de la mettre dans ton jeu.

## Limites

- La version navigateur ne montre pas encore ces matières : l'objet y garde une couleur unie.
- Les éclats d'un objet brisé et les foules gardent la couleur d'origine du modèle.
- Un ordinateur sans carte graphique utilisable montre les images déjà calculées, sans pouvoir en faire d'autres.

## Avec une IA (MCP)

| Outil | Rôle |
|---|---|
| `patine_from_text` | Créer une matière d'une phrase et la poser |
| `patine_apply` | Poser, régler ou retirer une matière sur des objets |
| `patine_preview` | Voir la matière, une de ses cartes ou un nœud |
| `patine_nodes`, `patine_read`, `patine_edit` | Chercher, lire et modifier les nœuds |
| `model_relief` | Creuser une matière d'un modèle `.glb` |
| `patine_import`, `patine_export` | Fichiers `.ptex` de Material Maker |
