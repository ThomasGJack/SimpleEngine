# Une photo devient un objet du jeu

Prends un objet en photo : SimpleEngine en fait un objet solide, à la bonne taille, avec sa matière, son poids, ses collisions et ses niveaux de détail. Il tombe, il sonne, il se prend en main.

Tout est calculé sur ta machine. Tes photos ne partent nulle part et aucun service payant n'est appelé.

## Dans l'éditeur

1. Ouvre l'onglet **Photo en objet** et dépose ta photo dans le cadre.
2. La première fois, clique sur **Télécharger** : trois modèles d'IA facultatifs, 2,2 Go en tout. Le téléchargement reprend s'il est coupé.
3. Dis la taille si tu la connais : « 80 cm de haut ».
4. Clique sur **Faire l'objet**. Il arrive dans la scène, et un fichier prêt à poser arrive dans `prefabs/`.

Une seule annulation retire tout.

## Une photo, ou vingt

| | Une photo | Huit photos ou plus |
|---|---|---|
| Forme | Devinée : ce que la photo ne montre pas est inventé, et la part inventée est dite | Mesurée sur les photos |
| Précision | Quelques % pour un carton ou un objet simple ; jusqu'à la moitié d'erreur sur un côté peu visible, et plus sur un objet plat | 3 % sur les dimensions |
| Quand | Un décor, un essai rapide | Un objet important, vu de près |
| Taille | Phrase, feuille A4, ou taille courante d'un tel objet | Phrase, feuille A4 ou pièce de monnaie |

Pour une seule photo, prends l'objet de trois quarts et d'un peu haut, avec une feuille A4 à plat à côté : elle donne la taille et la pente de la table. L'objet peut en cacher un coin.

Pour vingt photos réussies :

- pose l'objet sur un support qui a du motif, comme un journal ou une nappe à dessins. Sur une table unie, les photos ne se relient pas entre elles ;
- pose une feuille A4 à plat à côté, entière dans plusieurs photos ;
- fais deux tours, un à hauteur de l'objet et un plus haut, par petits pas, puis quatre photos prises de haut ;
- ne bouge pas l'objet, et garde la même lumière.

Les photos d'un iPhone au format HEIC ne se lisent pas : choisis **Réglages > Appareil photo > Formats > Le plus compatible**. D'une vidéo, exporte une vingtaine d'images.

## Demander à l'IA

« Voici ma chaise en photo, fais-en un objet, elle mesure 80 cm. »

| Outil | Ce qu'il fait |
|---|---|
| `photo_object` | Lance le travail : `photos`, `name`, et si besoin `size`, `material`, `hollow`, `at` |
| `photo_object_status` | Dit où en est le travail, puis rend l'objet posé, ses mesures et une capture |
| `photo_models` | Liste, télécharge ou retire les modèles facultatifs |

## Corriger

- **La matière n'est pas la bonne ?** L'IA la propose avec d'autres possibilités. Donne la bonne avec `material` : le poids, le son et la casse suivent.
- **Le détourage a mangé un morceau ?** Pose à côté de `vase.jpg` une image `vase.masque.png`, blanche sur l'objet et noire autour. Elle remplace le détourage automatique.

## Ce que ça ne fait pas encore

- Les portes et les tiroirs restent soudés à l'objet.
- Le dessous et le creux d'un objet que rien ne montre sont devinés : son volume peut alors être bien trop grand. Pour un chapeau posé à plat, donne le poids toi-même.
- Un objet transparent, un miroir ou un objet tout blanc sur fond blanc donne un mauvais résultat.
- Une personne, une marque ou une œuvre d'art sont signalées : tu dois avoir le droit de t'en servir.
