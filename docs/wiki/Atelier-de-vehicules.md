# Atelier de véhicules

Un véhicule de SimpleEngine est un assemblage de pièces : châssis, moteur, roues, ailes, rotors, coque, propulseurs… Tu dis ce que tu veux, tu changes une pièce, et sa façon de rouler, de flotter ou de voler suit. Pas besoin de code.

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

**Rendre le volant** arrête la conduite ; **Stop** remet la scène comme avant.

## Exemples

| Exemple | Ce que c'est |
|---|---|
| `berline`, `citadine`, `sportive`, `tout-terrain` | voitures |
| `camionnette`, `camion`, `kart` | utilitaires et loisir |
| `moto` | routière de 75 ch ; le motard tient l'équilibre |
| `bateau` | vedette de 6 m |
| `avion`, `avion-de-ligne`, `planeur` | avion léger à hélice, biréacteur à train rentrant, voilier de 15 m |
| `montgolfiere`, `parachute` | portés par l'air chaud, ou freinés par lui |
| `helicoptere`, `drone` | rotor principal et anticouple, ou quatre rotors |
| `sous-marin` | plonge avec ses ballasts |
| `vaisseau` | propulseurs dans toutes les directions |

## Voler

Demande « un planeur de 18 m », « une montgolfière » ou « un hélicoptère de 2 tonnes », et pose-le en altitude. Son tableau de bord s'affiche quand tu le pilotes : vitesse, hauteur, montée, cap, gaz, horizon et alertes.

- **Décrochage.** Une aile trop lente ou trop cabrée ne porte plus. L'aide t'en empêche ; à `assist` 0, le manche tiré à fond fait décrocher, et le palonnier en plus met en vrille. Pour en sortir : nez en bas, palonnier contraire, puis tout au neutre.
- **Moteur coupé.** Un avion plane : le banc donne sa finesse, le nombre de mètres parcourus par mètre perdu. Un hélicoptère descend en autorotation, son rotor entraîné par l'air, et l'aide l'arrondit au sol.
- **Vent.** L'avion dérive avec la masse d'air. Un ballon va où va le vent ; en ligne, tout le monde voit la même chose.
- **Givre.** Dans l'air froid et humide, les ailes se couvrent de glace et décrochent plus tôt. Descends vers l'air doux.
- **Volets et train.** Avec l'aide, ils sortent et rentrent seuls.
- **Souffle.** Un rotor près du sol agite drapeaux et fumée et chasse les objets légers.

Pour ton propre tableau de bord, mets `instruments` à `false` dans le plan et lis `vehicle.instruments` dans un script.

## Changer une pièce

Clique sur une pièce de la liste : sa place, sa taille et ses réglages apparaissent. La masse, le centre de gravité et l'inertie sont recalculés depuis les pièces et leurs matériaux. Un lourd chargement à l'arrière lève l'avant ; un moteur plus fort demande des freins plus gros. L'atelier prévient quand quelque chose ne va pas : ailes trop petites, rotor trop faible, coque qui coule, ballasts insuffisants.

**Enregistrer le véhicule** en fait un modèle du projet (`vehicles/<nom>.sevehicle`), un fichier texte que l'on peut relire et partager.

## Usure, casse et réparation

Chaque pièce a un état, de 100 % à 0. Elle s'use en servant, et un choc abîme ce qui est près du point d'impact. Un moteur usé pousse moins, une roue morte ne tient plus, un rotor cassé fait tomber l'hélicoptère. **Réparer tout** remet à neuf et fait le plein. Le réglage `wear` accélère l'usure, ou la supprime à 0.

## Avec l'IA

« Fais une berline de 1 500 kg à traction », « mets-lui un moteur de 300 ch », « ajoute un coffre de 80 kg à l'arrière », « répare le moteur ».

| Outil | Rôle |
|---|---|
| `vehicle_design` | crée un véhicule d'une phrase, d'un exemple ou de pièces, et l'essaie |
| `vehicle_catalog` | liste pièces, réglages et bornes |
| `vehicle_part` | change, ajoute ou retire une pièce |
| `vehicle_bench` | banc d'essai, avec courbes |
| `vehicle_repair` | répare une pièce ou tout le véhicule |
| `vehicle_convert` | traduit un ancien véhicule en pièces |

Tout s'annule avec `undo`.

## Dans un script

```lua
function on_start(self: EntityId)
    local auto = vehicle.create({ text = "une sportive de 1200 kg", position = { 10, 0, 0 } })
    vehicle.set_part(auto, "moteur", { power_kw = 300 })
end
```

`vehicle.drive` pilote un véhicule sans joueur, `vehicle.instruments` lit les instruments d'un aéronef, `vehicle.state` donne l'état des pièces, `vehicle.repair` les répare : de quoi faire un garage dans ton jeu. La liste complète est dans l'[API Luau](API-Luau).

## Anciens véhicules

Les `.sevehicle` d'avant s'ouvrent et se conduisent comme avant. **Traduire en pièces** les passe dans l'atelier avec les mêmes dimensions, la même masse et la même allure.

## À savoir

- Un véhicule compte 32 pièces au plus, exemplaires symétriques compris.
- Au serveur et chez celui qui conduit, le calcul est le même : le véhicule répond tout de suite, sans à-coup.
- Remorques, chenilles et trains, voiles et hydroptères, et vol spatial complet arrivent avec les phases 167, 168 et 170.
- Pour régler les pneus et les freins d'une voiture dans le détail, voir [Voitures réalistes](Voitures-realistes).
