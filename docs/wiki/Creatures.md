# Créatures

Décris une créature, elle marche. Aucune animation n'est enregistrée : la physique porte son poids, ses muscles poussent, et un petit cerveau décide où poser chaque patte.

## En créer une

**Dans l'éditeur.** Ouvre le panneau **Créatures** (menu Fenêtre). Écris une phrase, puis **Créer**. Elle apparaît devant la caméra.

**Avec une IA.** Demande simplement : « crée une araignée à six pattes, lourde devant, et envoie-la vers la maison ».

Ce que la phrase peut dire :

| Tu veux | Tu écris |
|---|---|
| Un animal connu | un chien, un cheval, une autruche, un crabe, un dinosaure |
| Un nombre de pattes, de 2 à 12 | à cinq pattes, trois pattes à gauche et deux à droite |
| Une taille ou un poids | de 2 m de haut, de 300 kg, géant, minuscule |
| Une silhouette | longues pattes, pattes fines, trapu, grosse tête, longue queue, sans tête |
| Un défaut | lourd devant, à la patte avant gauche plus courte, boiteux |
| Une couleur | rouge, noir, vert |

## La dessiner

Coche **La dessiner** et trace-la de profil : un ovale fermé pour le corps, un trait par patte, puis une tête et une queue si tu veux. Chaque patte dessinée en vaut deux, une de chaque côté. Règle la hauteur du dos.

## Lui dire où aller

- **Tout droit** et **Venir ici** la font partir ; **Bousculer** lui donne une bourrade.
- Avec une IA : `creature_order` avec un but, une entité à suivre ou une vitesse.
- Dans un script :

```lua
creature.walk({ entity = id, goal = { 10, 0, -5 } })
creature.walk({ entity = id, follow = joueur })
if creature.state(id).stance == "tombée" then log.info("aïe") end
```

Elle va en ligne droite : elle ne contourne pas les murs.

## L'entraîner

Une créature neuve sait déjà marcher, et s'exerce quelques minutes en arrière-plan. **Entraîner** recommence, **Examiner** la note : 20 m de bosses, un choc de côté, une promenade avec arrêts et virages, un relevé, dix fois chacun. Le jeu utilise son nouveau cerveau dès qu'il est meilleur. Une seule créature apprend à la fois, les autres attendent leur tour.

## Limites

- Une créature à deux pattes qui tombe ne se relève pas encore.
- Les autres ne se relèvent pas à tous les coups : 9 fois sur 10 pour un chien, 8 pour une araignée, 5 pour un insecte à six pattes, sur les terrains de l'examen.
- Chaque créature est calculée os par os : compte une dizaine de créatures actives, pas une foule. Pour des passants ou des troupeaux, voir [PNJ et foules](PNJ-et-foules).
