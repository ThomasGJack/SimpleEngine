# À l'oreille (sons du monde) : constats

**Ce que la zone demande à la carte :** rien à changer pour la météo ni l'heure. L'entrée est à l'est (+X). La caméra du jeu regarde toujours vers le nord (−Z) : une rotation de la zone d'un quart de tour cacherait les façades des cachettes et les lettres.

**Personne n'a écouté cette zone.** La machine d'essai n'a pas de carte son : tout ce qui suit vient des outils qui calculent ou enregistrent le son dans un fichier.

## Le jeu

1. Levier rouge (E) : la manche dure 120 s. Un téléphone sonne dans une des 14 cachettes.
2. On ouvre une cachette avec E. La bonne : +10 points, et le téléphone sonne ailleurs, à plus de 9 m. Une vide : −2 points (jamais sous zéro).
3. Classement, record avec le nom du joueur, 10 s de pause, puis le levier relance une manche.
4. Leviers jaunes : quatre jeux de six barres (acier, chêne, verre, granite) tombent l'une après l'autre, puis remontent. Pendant une manche, ce vacarme gêne les autres.
5. Levier bleu : aide visuelle pour le joueur qui le tire. Une ligne dit d'où vient la sonnerie (« en haut à gauche, proche »).

## Ce qui marche, mesuré

- **Direction.** Sonnerie enregistrée à 3,6 m, regard vers −Z : à gauche −10,4 dB contre −21,7 dB à droite ; de l'autre côté −20,3 contre −11,1 ; de face, égal à 0,1 dB près.
- **Porte.** Source dans l'axe d'une porte : −39,5 dB fermée, −21,3 dB ouverte.
- **Distance et murs.** 14 cachettes écoutées depuis 11 endroits (`audio_probe`) : gain de 0 à −5 dB dans la même salle, −9 à −36 dB dans une salle voisine, jusqu'à −52 dB au plus loin.
- **Matières.** Chaque barre a sa note, sans aucun fichier son. Acier : 206 Hz pour la plus longue, 412 Hz pour la plus courte, soit une octave comme prévu par la longueur. Verre : 209 et 416 Hz. Chêne : 118 et 235 Hz. Après 0,1 s, le chêne est déjà 20 dB plus bas ; l'acier et le verre baissent de 3 à 6 dB.
- **En ligne.** Les deux joueurs reçoivent la même suite de cachettes, avec chacun sa propre oreille (message relevé chez deux clients sans fenêtre).
- La sonnerie est calculée par `blender/sonnerie.py` ; téléphone, portes, armoires, conteneurs et lettres viennent des autres scripts de `blender/`. Aucun son ni modèle tiers.

- **Au clavier, en ligne.** Une manche entière à deux fenêtres : 4 trouvailles, une cachette vide, score final 30 à 10, record affiché. Les images étant très rares sans carte graphique, 28 arrêts ont été recalés par MCP, de 68 cm au plus.
- **À sa place sur la carte.** Zone déplacée en (−310, 50) : manche, téléphone et barres marchent (sans fenêtre). Zone tournée : non essayé.
- **Serveur, zone seule, deux joueurs, 402 entités.** Sans fenêtre : 4,5 à 5,2 ms par tick selon la charge de la machine, 20 Hz, 2,4 Ko/s par joueur, dont 1,4 à 1,7 ms de scripts. Avec deux fenêtres dessinées par le processeur : 7,5 à 9,5 ms, 20 Hz tenus. Le serveur sans la ressource coûte déjà 3,2 à 3,8 ms. À 16 joueurs : non essayé.

Non essayé : les légendes de sons du moteur (`ui.caption` est appelé à chaque nouvelle sonnerie, mais le réglage d'accessibilité est resté éteint), l'écoute au casque ou sur enceintes.

## Défauts du moteur et contournements

| Système | Constat | Ce qui a été fait |
|---|---|---|
| Réplication, son (`crates/server/src/lib.rs`) | `AudioEmitter`, `AudioListener`, `AudioOccluder`, `ReverbZone` et `RealMaterial` ne sont pas envoyés aux clients. Une radio posée dans la scène du serveur reste muette en ligne, et tous les murs ont la même matière. | `client/hud.luau` pose la sonnerie et redonne leur matière aux murs d'après leur nom (`sons/acou_<matière>_n`). |
| Réplication, lumière | `PointLight` n'est pas envoyé : les lampes d'une scène n'éclairent pas en ligne. Les autres zones sont sans doute touchées. | Le script client les recrée. |
| Client en ligne, son | L'oreille est la caméra, 7 m au-dessus et 11 m derrière le joueur. | Le script client pose un `AudioListener` sur la tête du joueur et le retire à la sortie. |
| Client en ligne, scripts | Une erreur dans un script client n'apparaît pas dans le journal du client ni dans `get_logs` du serveur, et rien ne se voyait à l'écran. | Erreur renvoyée au serveur par `net.to_server` pendant la mise au point. |
| Luau | `Data = {}` est refusé : « composant « Data » invalide : invalid type: sequence, expected a map ». | Toujours mettre au moins un champ. |
| Propagation (`crates/audio/src/propagation.rs`, `MAX_STEPS = 40`) | La recherche du passage abandonne dans un bâtiment. Ici, 2 couples sur 154 sont muets sans raison (cachette 8 depuis la salle d'acier, cachette 13 depuis la salle de brique). | Pas de plafond : le son passe par-dessus les murs. L'écho des salles est donc un réglage du moteur, pas un calcul d'après les murs. |
| Propagation | Le trajet retenu est le plus court, pas le plus fort. Hors de l'axe, ouvrir une porte change peu (−37,7 puis −37,6 dB). | Rien. |
| MCP | `query_entities` rend 200 entités au plus : une boucle d'effacement en laisse sans le dire si on ne lit pas `total`. | `construire.py` recommence jusqu'à zéro. |

`Material3d.opacity` ne sert qu'avec `shading = "glass"` ; le modèle rond s'appelle `@cylindre`, pas `@cylinder`.

## Remesure sur machine calme
Deux joueurs automatiques sans fenêtre, qui marchent sans lancer de manche, 20 Hz tenus : tick moyen 5,35 ms, maximum 8,26 ms.

**Lot 8 :** les lampes, les sons et les particules d'une scène sont maintenant envoyés aux joueurs. Les scripts client ne posent les leurs que s'ils manquent.
