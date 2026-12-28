# Sable, neige et boue

Tu vas apprendre à poser un sol où l'on s'enfonce : une dune, un champ de neige, un chemin boueux.
Les roues y creusent des ornières, les pas marquent, et une voiture peut s'y enliser.

## Poser un sol meuble

Dis à ton IA « mets 30 cm de neige ici », ou donne le composant `LooseGround` à un objet. Il se pose tout seul sur le terrain ou la dalle qui est dessous.

| Réglage | Rôle | Par défaut |
|---|---|---|
| `soil` | `sand`, `snow` ou `mud` | sable |
| `size` | largeur et longueur, en mètres | 20 × 20 |
| `depth` | épaisseur, en mètres | 0,4 pour le sable, 0,3 pour la neige, 0,15 pour la boue |
| `cell` | finesse du relief ; 0,1 montre une roue et un pied | selon la taille |

## Mettre une dune, creuser un trou

- « **Mets une dune** » : l'outil `loose_shape` la pose, avec son vrai profil.
- « **Une pelle creuse un trou** » : la matière sortie retombe à côté.
- « **Verse 500 litres de sable** » : le tas s'arrête à 34°, comme du vrai sable sec.

Chaque action s'annule. Une pelleteuse ou une chargeuse creuse aussi, avec son godet.

## Ce qui se passe tout seul

- **Une roue s'enfonce** selon le poids, la largeur et la pression du pneu. Dans la neige profonde ou le sable sec, une voiture à pneus route reste prise.
- **Un personnage ralentit** dans la neige fraîche, et marche mieux dans une trace déjà tassée.
- **Un objet qui tombe** s'enfonce selon son poids et sa vitesse.
- **Des grains apparaissent** là où quelque chose remue le sol, puis redeviennent du sol. Il n'y a rien à régler. Sur une carte graphique trop ancienne, le relief suffit.
- **En ligne**, tous les joueurs voient le même sol. C'est le serveur qui décide.

La matière ne disparaît jamais : l'outil `loose_state` donne la masse, la hauteur et la profondeur des traces.

## Si ça ne marche pas

| Tu vois | Essaie |
|---|---|
| Aucune trace sous les roues | un `cell` plus petit (0,1) ; une grande étendue prend sinon un relief grossier |
| Pas de grains | `cell` à 0,2 ou moins, et reste à moins de 30 m |
| La voiture reste coincée | moins de profondeur, ou un véhicule tout-terrain |

**Suite :** [Eau et liquides](Eau-et-liquides) · [Voitures réalistes](Voitures-realistes) · [Physique et matières](Physique-et-matieres)
