# Atelier de véhicules

Un véhicule de SimpleEngine est un assemblage de pièces : châssis, moteur, roues, ailes, rotors, coque ou propulseurs. Tu dis ce que tu veux, tu changes une pièce, et sa façon de rouler, de flotter ou de voler suit. Pas besoin de code.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/atelier-panneau.jpg" alt="Panneau Atelier : la phrase de départ, les exemples et les pièces d'une berline bleue" width="760"></p>

## Ton premier véhicule

Dans l'éditeur, ouvre le panneau **Atelier**, à côté de l'inspecteur.

1. Écris une phrase, par exemple « une berline de 1 500 kg à traction », et clique sur **Construire**. Ou clique sur un exemple.
2. Clique sur **Essayer au banc** : accélération, freinage et virage s'affichent avec leurs courbes, comparés aux lois du mouvement.
3. Clique sur **Conduire**.

| Touche | Voiture, moto, bateau | Avion | Hélicoptère, sous-marin, vaisseau |
|---|---|---|---|
| Flèches haut et bas | accélérer ; freiner puis reculer | lever ou baisser le nez | avancer, reculer |
| Flèches gauche et droite | tourner | s'incliner pour virer | tourner |
| Espace | frein à main (voiture, moto) | | |
| Page haut, Page bas | | gaz | monter, descendre |
| A et E | | palonnier | pivoter (sauf sous-marin) |
| C | | volets et train, ou parachute | |
| X | | couper ou relancer le moteur | couper ou relancer le moteur (hélicoptère) |

Une couleur et des places se disent aussi : « une voiture rouge 7 places ». Pour en changer ensuite : « mets-la en bleu ».

**Rendre le volant** arrête la conduite ; **Arrêter** remet la scène comme avant.

## Exemples

| Exemple | Ce que c'est |
|---|---|
| `berline`, `citadine`, `sportive`, `tout-terrain` | voitures |
| `camionnette`, `camion`, `kart` | utilitaires et loisir |
| `moto`, `moto-sport`, `moto-cross`, `scooter` | deux-roues à moteur ; le motard tient l'équilibre |
| `velo`, `vtt` | la force des jambes, en marche avant seulement |
| `quad` | quatre roues, un guidon |
| `voiture-caravane`, `camion-remorque` | un véhicule et sa remorque |
| `train`, `train-marchandises` | une locomotive et ses wagons, avec leur voie |
| `pelleteuse`, `chargeuse`, `bulldozer` | engins de chantier |
| `bateau`, `voilier` | vedette de 6 m ; voilier poussé par le vent |
| `cargo`, `petrolier` | grands navires : longs à lancer, longs à arrêter |
| `avion-ecole` | le plus facile pour débuter : il décolle, vire et se pose au clavier |
| `avion`, `avion-de-ligne`, `planeur` | avion léger à hélice, biréacteur à train rentrant, voilier de 15 m |
| `chasseur` | avion de combat à réaction |
| `montgolfiere`, `parachute` | portés par l'air chaud, ou freinés par lui |
| `helicoptere`, `drone` | rotor principal et anticouple, ou quatre rotors |
| `sous-marin` | plonge avec ses ballasts, avec un sonar |
| `vaisseau` | propulseurs dans toutes les directions |

## Motos et vélos

Une moto penche pour tourner : à 54 km/h dans un virage de 30 m de rayon, environ 37°. Le motard s'en occupe ; toi, tu tournes. Tu verras aussi :

- la fourche qui plonge au freinage ;
- la roue avant qui se lève si tu accélères fort en tenant **Page haut** (le poids passe en arrière) ;
- la chute, si le pneu glisse trop ou si la moto touche un mur. Une fois arrêtée, accélère pour la relever.

L'aide (`assist`) empêche la moto de se retourner. À 0, c'est à toi de doser.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/course-motos.jpg" alt="Motos en course sur une route de montagne" width="760"></p>

## Remorques

Dans le panneau **Atelier**, choisis une remorque pour l'accrocher, ou **Dételer**. On peut en atteler jusqu'à quatre.

Mets toujours la charge un peu devant l'essieu. Trop à l'arrière, elle allège le crochet et la remorque se met à osciller : l'atelier affiche la vitesse à ne pas dépasser. Si ça arrive, lâche l'accélérateur.

## Trains

Un train a besoin d'une voie. S'il n'y en a pas à moins de 30 m, l'atelier en pose une en ovale. Pour dessiner la tienne, donne ses points avec `vehicle_rails` (IA) ou `vehicle.rails` (script). Un long train met des centaines de mètres à s'arrêter : freine tôt.

### Aiguillages

Dans l'atelier, **Poser une voie d'évitement** trace une seconde voie le long de la première, avec un aiguillage à chaque bout. Tu peux aussi dessiner un embranchement : une voie dont le premier ou le dernier point est à moins de 6 m d'une autre s'y raccorde seule. En conduite, braque à gauche ou à droite avant l'aiguille pour choisir ta voie. Sans rien faire, le train va où l'aiguille est posée : **Changer l'aiguillage** la bascule.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/train.jpg" alt="Locomotive rouge et long train de marchandises sur sa voie" width="760"></p>

## Engins de chantier

Tiens le **frein à main** (Espace) pour commander le bras :

| Touche | Action |
|---|---|
| Flèches haut et bas | flèche (pelleteuse) ou bras (chargeuse) |
| Page haut, Page bas | balancier |
| A et E | godet |
| Flèches gauche et droite | tourelle |

Les curseurs **Bras hydraulique** de l'atelier font la même chose, et règlent la charge portée. Bras tendu et trop chargé, l'engin bascule.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/pelleteuse.jpg" alt="Pelleteuse jaune à chenilles, bras levé" width="760"></p>

### Creuser

La pelle et la chargeuse prennent la terre du terrain, la portent et la vident où tu veux ; le bouteur la pousse et comble les creux. Avec la pelle : frein à main, bras tendu, dents en terre, ramène le balancier vers la cabine, referme le godet, lève, tourne, ouvre. Avec le bouteur : lame juste sous l'herbe, puis avance. Le sable se creuse mieux que l'argile, et un trou aux bords trop raides s'éboule. Pour ton propre engin, mets `tool` à 1 (godet) ou 2 (lame) sur le dernier bras.

## Bateaux et voiliers

Un bateau flotte sur la forme de sa coque : plus il est lourd, plus il s'enfonce. Garde le poids en bas. Une grosse charge sur le pont, et il se couche au premier virage. La section **Flottaison** de l'atelier affiche le tirant d'eau et l'angle à partir duquel il chavire.

Un bateau à moteur se soulève en prenant de la vitesse : « un hors-bord 120 km/h » suffit pour en créer un rapide. Dans les vagues, ralentis avant de tourner.

Le voilier avance avec le vent de la scène. Il ne remonte pas droit face au vent : pars en biais, d'un côté puis de l'autre.

**Percer** ouvre un trou dans la coque. L'eau entre d'autant plus vite que le trou est profond, et le bateau penche avant de couler. Trois réglages de la coque aident à le sauver : `compartments` (des cloisons), `pump` (une pompe) et `foam` (de la mousse qui flotte toujours).

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/bateau.jpg" alt="Bateau à moteur vu de derrière, avec son sillage et ses vagues" width="760"></p>

## Sous-marins

**Page bas** remplit les ballasts, **Page haut** les vide. Sans rien toucher, le sous-marin garde sa profondeur. Regarde « cède à » dans la section **Flottaison** : plus bas, la coque s'écrase. Une coque plus épaisse (`thickness`) descend plus profond, mais pèse plus.

Le sonar actif donne la distance de chaque coque, et trahit ta position. Le sonar passif écoute les moteurs sans se faire entendre, et n'indique qu'une direction.

## Voler

Demande « un planeur de 18 m », « une montgolfière » ou « un hélicoptère de 2 tonnes », et pose-le en altitude. Son tableau de bord s'affiche quand tu le pilotes : vitesse, hauteur, montée, cap, gaz, horizon et alertes.

- **Décrochage.** Une aile trop lente ou trop cabrée ne porte plus. L'aide t'en empêche ; à `assist` 0, le manche tiré à fond fait décrocher, et le palonnier en plus met en vrille. Pour en sortir : nez en bas, palonnier contraire, puis tout au neutre.
- **Moteur coupé.** Un avion plane : le banc donne sa finesse, le nombre de mètres parcourus par mètre perdu. Un hélicoptère descend en autorotation, son rotor entraîné par l'air, et l'aide l'arrondit au sol.
- **Vent.** L'avion dérive avec la masse d'air. Un ballon va où va le vent ; en ligne, tout le monde voit la même chose.
- **Givre.** Dans l'air froid et humide, les ailes se couvrent de glace et décrochent plus tôt. Descends vers l'air doux.
- **Volets et train.** Avec l'aide, ils sortent et rentrent seuls.
- **Souffle.** Un rotor près du sol agite drapeaux et fumée et chasse les objets légers.

Pour ton propre tableau de bord, mets `instruments` à `false` dans le plan et lis `vehicle.instruments` dans un script.

## À bord

Le conducteur et ses passagers s'assoient selon le siège et la hauteur du toit, mains sur le volant ou le guidon. Ils montent et descendent par la portière. Un gros choc les éjecte. Tout se règle seul ; pour un modèle dont l'intérieur est particulier, l'IA utilise `vehicle_cabin`, ou tu écris un bloc `cabin` dans le `.sevehicle` :

```json
"cabin": {
  "cushions": [[-0.4, -0.02, 0.27], [0.4, -0.02, 0.27]],
  "floor": -0.25,
  "roof": 0.9,
  "wheel": [-0.4, 0.28, -0.33],
  "eject_speed": 13.0
}
```

Les positions sont en mètres depuis le centre du véhicule, l'avant vers −Z. `cushions` donne le dessus de chaque siège, le conducteur d'abord. `eject_speed` est la perte de vitesse brutale (m/s) qui éjecte ; 0 pour jamais. Chaque ligne est facultative.

## Changer une pièce

Clique sur une pièce de la liste : sa place, sa taille et ses réglages apparaissent. La masse, le centre de gravité et l'inertie sont recalculés depuis les pièces et leurs matériaux. Un lourd chargement à l'arrière lève l'avant ; un moteur plus fort demande des freins plus gros. L'atelier prévient quand quelque chose ne va pas : ailes trop petites, rotor trop faible, coque qui coule, ballasts insuffisants.

**Enregistrer le véhicule** en fait un modèle du projet (`vehicles/<nom>.sevehicle`), un fichier texte que l'on peut relire et partager.

## Usure, casse et réparation

Chaque pièce a un état, de 100 % à 0. Elle s'use en servant, et un choc abîme ce qui est près du point d'impact. Un moteur usé pousse moins, une roue morte ne tient plus, un rotor cassé fait tomber l'hélicoptère. **Réparer tout** remet à neuf et fait le plein. Le réglage `wear` accélère l'usure, ou la supprime à 0.

## Avec l'IA

« Fais une berline de 1 500 kg à traction », « mets-lui un moteur de 300 ch », « ajoute un coffre de 80 kg à l'arrière », « répare le moteur ».

| Outil | Rôle |
|---|---|
| `vehicle_design` | crée un véhicule d'une phrase, d'un exemple ou de pièces, et l'essaie ; `model` : votre propre `.glb` |
| `vehicle_catalog` | liste pièces, réglages et bornes |
| `vehicle_part` | change, ajoute ou retire une pièce |
| `vehicle_trailers` | accroche, charge ou détache des remorques et des wagons |
| `vehicle_arm` | place le bras d'un engin et sa charge |
| `vehicle_rails` | pose une voie ferrée, ou une voie d'évitement le long d'une autre |
| `vehicle_switch` | manœuvre un aiguillage |
| `vehicle_cabin` | lit ou règle les places à bord : sièges, volant, toit, éjection |
| `vehicle_bench` | banc d'essai, avec courbes |
| `vehicle_compare` | avion ou bateau face aux essais réels : écarts et trajectoires superposées |
| `vehicle_leak` | perce, bouche ou remplit une coque |
| `vehicle_sonar` | écoute sous l'eau |
| `vehicle_repair` | répare une pièce, la carrosserie ou tout le véhicule |
| `vehicle_convert` | traduit un ancien véhicule en pièces |

Tout s'annule avec `undo`.

## Dans un script

```lua
function on_start(self: EntityId)
    local auto = vehicle.create({ text = "une sportive de 1200 kg", position = { 10, 0, 0 } })
    vehicle.set_part(auto, "moteur", { power_kw = 300 })
end
```

`vehicle.set_trailers`, `vehicle.set_arm`, `vehicle.rails` et `vehicle.switch_rails` font la même chose que les outils du même nom. `vehicle.drive` pilote un véhicule sans joueur, `vehicle.instruments` lit les instruments d'un aéronef, `vehicle.state` donne l'état des pièces, `vehicle.repair` les répare : de quoi faire un garage dans ton jeu. Pour un bateau, `vehicle.naval`, `vehicle.leak` et `vehicle.sonar`. La liste complète est dans l'[API Luau](API-Luau).

## Anciens véhicules

Les `.sevehicle` d'avant s'ouvrent et se conduisent comme avant. **Traduire en pièces** les passe dans l'atelier avec les mêmes dimensions, la même masse et la même allure.

## À savoir

- Un véhicule compte 32 pièces au plus, exemplaires symétriques compris.
- Au serveur et chez celui qui conduit, le calcul est le même : le véhicule répond tout de suite, sans à-coup.
- Un godet ne creuse que dans un terrain, pas dans un simple sol plat ni dans la roche. La terre vidée ailleurs que sur le terrain disparaît.
- Pour régler les pneus et les freins d'une voiture dans le détail, voir [Voitures réalistes](Voitures-realistes).
- Pour aller en orbite et t'amarrer à une station, voir [Vaisseaux spatiaux](Vaisseaux-spatiaux).

Suite : [Jeu de voiture](Tutoriel-jeu-de-voiture), [Vaisseaux spatiaux](Vaisseaux-spatiaux) ou l'[API Luau](API-Luau).

## Remplacer la forme par un modèle Blender, avec des pales qui tournent

Donne un nom à l'objet des pales, mets son origine sur le moyeu, puis exporte en `.glb` sans animation :

| Objet | Axe de rotation |
|---|---|
| `rotor` ou `pales` | vertical |
| `rotor_queue` | de gauche à droite |
| `helice` | de l'arrière vers l'avant |

Plusieurs objets portent un numéro : `helice_1`, `helice_2`. Pour un autre axe, ajoute à l'objet une propriété personnalisée `axis`, dans le repère du moteur (X à droite, Y en haut, Z vers l'arrière). Les pales sont arrêtées sans pilote, puis suivent le régime du moteur.
