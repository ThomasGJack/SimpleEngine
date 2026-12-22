# Voitures réalistes

Une voiture de SimpleEngine peut être simulée pièce par pièce : pneus, suspension, freins, moteur, boîte, aérodynamique. Tu choisis un modèle, tu règles ce que tu veux, et l'IA vérifie le résultat au banc d'essai.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/course-pluie.jpg" alt="Voiture de course sous la pluie, compteur à 122 km/h" width="760"></p>

*La pluie de la scène mouille la route, et les pneus réalistes accrochent moins.*

## Choisir une voiture

« Mets une sportive ici », « ajoute un camion », « fais-moi un jeu de course réaliste en montagne ».

| Modèle | Caractère |
|---|---|
| `berline` | traction de 1 400 kg, 110 kW |
| `citadine` | petite traction de 1 000 kg, tambours arrière |
| `sportive` | propulsion de 1 350 kg, 300 kW, pneus tendres et appui |
| `muscle` | propulsion lourde de 1 750 kg, gros couple |
| `rallye` | quatre roues motrices, longs débattements |
| `tout_terrain` | 4x4 haut de 2 100 kg, pneus mixtes |
| `electrique` | quatre roues motrices, couple immédiat |
| `piste` | voiture de course légère, pneus lisses, sans aides |
| `camion` | porteur de 12 tonnes, huit rapports |

L'IA utilise l'outil `vehicle_spawn` avec le réglage `preset`. Dans un [jeu de voiture](Tutoriel-jeu-de-voiture), le mot « réaliste » suffit.

## Facile ou réaliste

Le réglage `arcade` va de 0 (réaliste) à 1 (très facile). 0,5 garde le poids de la voiture tout en pardonnant les erreurs. Les aides se règlent aussi une par une, de 0 à 1 : `abs`, `traction_control` (antipatinage), `stability_control` (trajectoire), `steer_help` (braquage au clavier).

## Régler

Demande-le avec tes mots, ou donne le nom du réglage à l'IA.

| Tu veux | Réglages |
|---|---|
| Plus d'adhérence | `tyre_grip`, `tyre_softness` (tendre : accroche, s'use vite) |
| Des pneus neige | `tyre_winter` à 1 |
| Freiner plus court, plus longtemps | `brake_force`, `disc_front`, `brake_fade_temp` |
| Une voiture qui glisse de l'arrière | `front_drive` à 0, `stability_control` à 0, `antiroll_rear` plus grand |
| Plus de puissance | `power_kw`, `torque_nm` |
| Tenir à grande vitesse | `downforce_front`, `downforce_rear` |
| Pas de dégâts | `damage_rate` à 0 |

L'outil `vehicle_set_params` change ces réglages, et `vehicle_status` montre la liste complète avec les valeurs de la voiture. Tout s'annule.

## Essayer un réglage

« Combien de mètres pour s'arrêter sur la neige ? » L'outil `vehicle_bench` accélère, freine, tourne et enchaîne les freinages sur une piste virtuelle, sans toucher à la scène. Il compare chaque mesure à la loi du mouvement. Pour la berline, à 100 km/h :

| Sol | Distance d'arrêt |
|---|---|
| Asphalte sec | 40 m |
| Asphalte mouillé | 49 m |
| Neige | 152 m |

Après dix freinages de suite, les disques dépassent 500 °C et la même voiture a besoin de 51 m.

## Sol, météo et chocs

- L'adhérence change avec le sol : asphalte, terre, herbe, sable, neige, glace. La pluie et la neige de la scène comptent aussi.
- Deux véhicules qui se percutent réagissent selon leur masse, leur vitesse et l'endroit du choc. Tous les joueurs voient le même choc.
- Un choc à l'avant affaiblit le moteur et freine la voiture dans l'air ; un choc sur le côté la fait tirer d'un côté, et un choc violent près d'une roue crève son pneu. `vehicle_status` montre les dégâts, `vehicle_set_params` avec `repair: true` répare.
- Un pneu trop chaud ou trop usé éclate.
- Un pneu percé se vide peu à peu, puis la voiture roule sur la jante. L'outil `vehicle_tyre` crève, gonfle ou remplace un pneu.<!--lot-->

## À savoir

- Les camions ont deux essieux.
- Pour les remorques, les motos, les engins, les bateaux et les avions, voir l'[atelier de véhicules](Atelier-de-vehicules).<!--lot-->

Suite : [Jeu de voiture](Tutoriel-jeu-de-voiture) ou [Physique et matières](Physique-et-matieres).
