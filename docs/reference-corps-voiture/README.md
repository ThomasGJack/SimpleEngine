# Corps et voiture de référence

Valeurs lues sur les vidéos fournies par le mainteneur le 23 décembre 2026, pour les phases 181, 182 et 183 de la [feuille de route](../../ROADMAP.md). Les sept chutes sont dans le moteur (phase 181, `se_anim::falls`) ; la voiture reste à faire.

| Fichier | Contenu |
|---|---|
| `videos/corps.mp4` | Sept chutes d'un personnage, 44 s : vitesse réelle, puis ralenti ×5 |
| `videos/voiture.mp4` | Douze séquences sur une berline, 141 s |

Ce sont des copies allégées (1280 × 720, sans son). Les originaux, 1920 × 1080, pèsent plus de 100 Mo et restent hors du dépôt.

## Ce que valent ces chiffres

- Aucun tableau de mesures n'accompagne les vidéos. Les valeurs sont **lues sur les panneaux affichés**, sur des images espacées : un maximum réel peut être plus haut que celui noté ici.
- Une valeur marquée « déduite » vient d'un calcul sur les valeurs affichées.
- Le son de la vidéo de la voiture n'a pas été écouté. Il ne sert pas de référence.
- Les charges de la voiture ne sont pas toutes cohérentes entre elles : le centre de gravité déduit est à 0,44 m du sol au freinage et à 0,36 m en virage. D'où une tolérance de 15 % sur les charges.

## Corps

Trois vues à vitesse réelle : peau et chair, muscles (relâché à tendu), os et articulations (libre à en butée). Au ralenti : carte de déformation de la chair, de 0 à 35 mm, et os et muscles sous une peau transparente. Au repos, la force au sol est de 0,8 kN, soit environ 80 kg.

| Scène | Ce qu'on voit | Vitesse du bassin, max. lu | Force au sol, max. lu |
|---|---|---|---|
| Marche puis trébuchement | marche à 1,1 m/s, bute sur une poutre vers 3 s, tombe bras en avant | 2,1 m/s | 3,4 kN |
| Poussée dans le dos | part en avant, se reçoit sur les mains | 4,1 m/s | 7,4 kN |
| Perte totale de tonus | s'affaisse assis, puis sur le côté | 2,3 m/s | 4,8 kN |
| Chute dans l'escalier | bascule en avant, passe par-dessus la tête, immobile vers 3,4 s | 5,0 m/s | 8,6 kN |
| Chute à plat, 1,9 m | tombe sur le dos | 5,4 m/s | 12,2 kN |
| Saut et réception roulée | plie les jambes, roule vers l'avant, finit assis | 4,8 m/s | 8,6 kN |
| Roulade sur pente | roule sur le côté, s'arrête vers 3,7 s | 2,9 m/s | 2,7 kN |

Le panneau « Force au sol » affiche une moyenne sur une image de la vidéo (1/30 s), et non la pointe de l'instant : le moteur mesure la même chose. Au ralenti, la chute à plat monte à 12,9 kN ; c'est cette valeur, relevée sur des images plus rapprochées, que les essais reprennent.

La chair s'écrase surtout aux cuisses, aux fesses, au ventre et au dos, là où le corps touche, puis reprend sa forme. Le personnage ne se relève dans aucune scène.

## Voiture

Berline à propulsion, moteur avant 4 cylindres 2,0 L à double arbre à cames, boîte 5 rapports. Masse déduite : environ 1 250 kg, 54 % à l'avant. Empattement déduit : 2,58 m ; voie : 1,47 m.

### Comportement

| Séquence | Mesure | Valeur affichée |
|---|---|---|
| Arrêt | charge par roue, avant / arrière | 3 300 / 2 850 N |
| Accélération en 1re | accélération ; tangage ; charge avant / arrière | 0,51 à 0,54 g ; 1,4 à 1,5° (pointe 1,9°) ; 2 750 / 3 400 N |
| Accélération en 2e | accélération ; tangage | 0,29 à 0,33 g ; 0,9° |
| Accélération en 3e | accélération | 0,20 g |
| Régime | 1re à 32 km/h ; 2e à 51 km/h ; 3e à 59 km/h | 3 550 ; 3 250 ; 2 600 tr/min |
| Changement de rapport | accélération pendant le débrayage | −0,02 g, la caisse retombe |
| Freinage | décélération ; plongée établie (pointe) ; charge avant / arrière | 1,00 g ; 2,7° (3,4°) ; 4 300 / 1 800 N |
| Arrêt complet | rebond de la caisse | un seul, ±0,2° |
| Braquage | roue intérieure / extérieure ; volant ; rayon | 34,4° / 26,2° ; 417° ; 4,5 m |
| Virage à gauche, 54 km/h | accélération ; roulis ; dérive ; lacet | 0,81 g ; 4,3° ; 5,4° ; 30 à 31 °/s |
| | charge intérieure / extérieure, avant puis arrière | 2 000 / 4 600 N ; 1 700 / 3 950 N |
| Virage à droite, 54 km/h | accélération ; roulis ; dérive ; lacet | 0,86 g ; 4,6° ; 6,2° ; 32 à 33 °/s |
| Dos-d'âne | charge par roue avant ; roues arrière ensuite | 7 300 N ; 0 N (elles décollent) |
| | débattement avant ; arrière | −31 à +12 mm ; −24 à +36 mm |
| Obstacle sous la roue droite | roue avant droite ; charge | +66 mm ; 5 650 N |

La vitesse de passage des obstacles n'est pas affichée. Cherchée une fois en phase 182 : **14,5 km/h** sur une bosse de 80 cm de long et 11 cm de haut (`BUMP` et `BUMP_KMH` dans `crates/vehicle/src/real/reference.rs`).

### Mécanique

| Séquence | Valeur ou règle affichée |
|---|---|
| Vue complète | carrosserie qui devient transparente ; moteur, boîte, arbre de transmission, différentiel, échappement, amortisseur et ressort nommés |
| Sous le capot | démarreur 150 à 250 tr/min, à-coup de −1,2 à +1,8° ; ralenti 850 tr/min, tremblement de ±0,1 à 0,2° ; plein gaz, le bloc bascule de 2,6 à 2,9° sur ses silentblocs ; retour au ralenti en 1,5 à 2 s |
| Moteur complet | vue éclatée où chaque pièce est un objet : couvre-culasse, arbres à cames, culasse, bloc, volant moteur, carter d'huile, courroie et pompe |
| Cycle à 4 temps | allumage 1-3-4-2, une combustion tous les 180° ; 2 tours de vilebrequin par cycle ; cames à demi-vitesse |
| Boîte de vitesses | rapports 3,50 / 2,00 / 1,37 / 1,00 / 0,82 ; dents 18→46, 26→38, 32→32, prise directe, 40→24 ; couple d'entrée ≈ 1,37 (déduit) ; débrayage, puis la fourchette déplace le crabot ; chemin du couple en orange |
| Différentiel | 100 % / 100 % en ligne droite, satellites immobiles sur leur axe ; 58 % / 142 % en virage (écart amplifié) ; moyenne toujours 100 % |
| Roue et roulement | rayon 0,32 m, 2,01 m par tour ; moyeu 1,00, cage 0,41, bille 2,75 ; billes du haut chargées |
| Échappement | une bouffée par combustion ; environ 800 °C au collecteur, 200 °C à la sortie ; collecteur, catalyseur, résonateur, silencieux ; le silencieux lisse les pulsations |

La marche arrière n'est pas montrée enclenchée.
