# Sons à enregistrer

Ces dix sons servent à juger le calcul du moteur (phase 195). Aucun n'a servi à le régler. Prévoyez environ vingt minutes, puis cinq minutes d'écoute.

## Installation

- Un téléphone et une application qui enregistre en WAV, sans réduction de bruit ni volume automatique.
- Un carreau de carrelage ou un sol carrelé.
- Un endroit calme et peu sonore : dehors sans vent, ou une chambre avec lit et rideaux. Une cuisine vide résonne, et l'écho trahirait le vrai son.
- Le micro à 1 m du point de chute, à 30 cm du sol.
- Un mètre et une balance de cuisine.

## Les dix objets

Lâchez chaque objet de 50 cm, une seule fois par fichier, avec une seconde de silence avant. Attrapez-le après le premier choc si vous le pouvez.

| Fichier | Objet | À mesurer |
|---|---|---|
| `verre.wav` | Verre de cuisine droit | rayon, hauteur, paroi, poids |
| `bocal.wav` | Bocal en verre sans couvercle | rayon, hauteur, paroi, poids |
| `mug.wav` | Mug | rayon, hauteur, paroi, poids |
| `carreau.wav` | Carreau de carrelage | longueur, largeur, épaisseur, poids |
| `cle.wav` | Clé plate en acier | longueur, largeur, épaisseur, poids |
| `canette.wav` | Canette vide | poids |
| `planche.wav` | Planche à découper en bois plein | longueur, largeur, épaisseur, poids |
| `tasseau.wav` | Tasseau de pin | longueur, largeur, épaisseur, poids |
| `plastique.wav` | Règle ou plaque de plexiglas | longueur, largeur, épaisseur, poids |
| `balle.wav` | Balle de caoutchouc pleine | rayon, poids |

Le verre et les céramiques peuvent casser : gants, lunettes, et un objet sans valeur.

## Ensuite

1. Copiez les fiches `.toml` de ce dossier dans `assets/references/sons` de votre projet, avec les sons à côté.
2. Corrigez dans chaque fiche les dimensions et le poids. `keep` est la durée gardée après le choc : elle s'arrête avant le premier rebond.
3. Ouvrez le panneau **Fidélité**, puis **Lequel est le vrai ?** et **Commencer l'essai**. Écoutez A et B, choisissez, dix fois.

Un son en `.m4a` se convertit ainsi : `ffmpeg -i verre.m4a -ac 1 -ar 48000 verre.wav`.

## En plus, si possible

- **Moteur :** voiture à l'arrêt, dehors, micro à 1 m de l'échappement, dix secondes tenues à 1 000, 2 000 et 3 000 tr/min, compteur filmé. Noter le modèle et le nombre de cylindres.
- **Pas :** dix pas en marchant normalement sur carrelage, bois et béton. Noter la semelle et le poids du marcheur.
