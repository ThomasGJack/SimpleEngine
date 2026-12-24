# La soufflerie : constats

**Ce que la zone demande à la carte** : un sol plat et dégagé dans un disque de 40 m, l'entrée face au parking (côté +X), les scripts serveur et client de la ressource `vetements`, les modèles de `assets/models/vetements/`, la touche E pour les leviers. Aucun réglage de vent, de météo, d'heure ou de date n'est touché : la zone ne pose que des sources locales. Le centre de la zone est pris sur `vetements/origine`.

## Le jeu

Deux équipes, 90 secondes, cinq ballons. E sur un levier allume un ventilateur, qui balaie le terrain et pousse les ballons vers le but d'en face. Un ventilateur chauffe et s'arrête après 9 s, puis refroidit en 5 s. Le ballon doré vaut 3 points. Entre 55 s et 38 s de la fin, une tornade traverse le terrain. Une équipe vide est tenue par la machine. Score, record, classement, puis remise à zéro après 10 s. À côté, un podium de cinq mannequins habillés devant deux grands ventilateurs réglés par un levier (0, 6, 12, 20 m/s).

## Ce qui a été essayé

- **En ligne, deux fenêtres, au clavier** : marche (A, W), E sur les leviers 1 et 4 (les deux ventilateurs s'allument, la manche part), tornade, levier du podium deux fois, fin de manche, pause, retour à l'attente. Les captures prises au même moment montrent les mêmes ballons au même endroit et le linge qui bouge dans les deux fenêtres. Réserves : version allégée (2 tissus sur 34, sans lampes ni cartons, scène de 157 entités), joueurs posés près des leviers par MCP, durée raccourcie par MCP, score final 0 à 0.
- **En ligne, scène complète, deux clients sans fenêtre** : les deux captures montrent le même défilé, capes, cheveux, jupe et écharpes soulevés, et la cape de chaque joueur.
- **En ligne, scène complète, manche entière de 90 s** : 11 à 6, record gardé, passage en pause. Les leviers étaient actionnés par MCP, pas au clavier.
- **Serveur seul, machine contre machine** : manche complète, 8 à 7, remise à zéro.
- **Vent général de force 9** : des buts sont marqués (2 à 0 en 32 s), les ballons restent sur le terrain.
- **Jour et nuit** : captures de la scène, lampes comprises. La nuit n'a pas été regardée depuis un client en ligne.

## Mesures du serveur (machine à 4 cœurs partagée et chargée, 20 Hz)

| Situation | Tick moyen | Pointe | Débit par joueur |
|---|---|---|---|
| Scène complète, 2 clients, fin d'une manche de 90 s (`server_metrics`) | 5,93 ms | 13,53 ms | 3,67 Ko/s |
| Même moment, 100 derniers ticks (`get_tick_profile`) | 4,04 ms | 9,04 ms | |
| Scène complète, sans joueur, machine contre machine | 4,11 ms | 6,21 ms | |
| Version allégée, 2 fenêtres | 6,13 à 6,59 ms | 17,77 ms | 3,14 à 3,31 Ko/s |

La cible de 5 ms est donc tenue sur certaines fenêtres et dépassée sur d'autres. La cadence est restée à 20 Hz. Lors d'essais plus tôt, machine très chargée, le tick moyen est monté jusqu'à 23 ms. Le script de la zone prend environ 0,33 ms par tick.

## Ce qui manque ou casse dans le moteur

1. **Un objet créé par un script en cours de partie n'est pas envoyé aux joueurs s'il n'a pas de `Model3d`.** Un `WindCloth` seul, attaché ou non, existe sur le serveur mais le client ne le reçoit jamais, sans message. Cause : `mark_replicated` (`crates/server/src/building.rs`, `actions.rs`) ne connaît pas `WindCloth`. Contournement : une agrafe (`agrafe.glb`) attachée au joueur porte la cape.
2. **Le serveur refuse les personnages habillés** : « composant « Character » inconnu ». `Figure` et `Cloth` manquent aussi. Contournement : modèles animés ordinaires, vêtus de `WindCloth` accrochés aux os (`BoneSocket`).
3. **Les pièces de personnage du catalogue sont mal attachées** : dans `corps_*`, `haut_*` et `bas_*`, des sommets de la taille suivent `bras.D` et `bras.G`. Le pantalon s'étire en pointe à chaque pas. Contournement : `steady()` dans `modeles.py`.
4. **`PointLight` et `AudioEmitter` ne sont pas envoyés aux joueurs.** Contournement : le script client allume lui-même les lampes ; les sons partent par message.
5. **Un client figé plus de 3 s est déconnecté** : « connexion perdue avec 127.0.0.1:5060 : aucune nouvelle du serveur depuis 3 s ». Avec un rendu logiciel, la compilation des shaders fige bien plus longtemps, puis chaque reconnexion recrée tout et peut figer encore. Avec la scène complète, les deux fenêtres ne sont pas restées connectées. Contournement d'essai : version allégée. Sur une vraie carte graphique : non essayé.
6. **La création des tissus se fait en une seule image** : 15,6 s pour la première image avec 35 tissus, contre 0,26 s sans (rendu logiciel, machine chargée). Voir `SETTLE_STEPS` dans `crates/client/src/flag_view.rs`.
7. **`screenshot` avec `eye`** : les vêtements des `Character` ne bougent que près de la caméra de la scène, pas près de `eye`. Contournement : déplacer `essai/camera`.
8. **`screenshot`** : « dure plus de 30 s et peut encore aboutir » à la première image. Contournement : recommencer.
9. **`save_scene`** écrit par rapport au dossier des assets, pas à côté de la scène ouverte.
10. **Le vent général emporte très loin les objets légers** (cartons à 100 m par force 9). Contournement : le script les ramène au-delà de 12 m et abrite les ballons.
11. Le catalogue n'a ni manteau, ni cape, ni jupe longue. Les pièces de personnage regardent vers +Z alors que le moteur avance vers −Z.

## Limites de la zone

- Les plis sont calculés par chaque joueur : deux joueurs voient le même vent et le même tissu, pas exactement les mêmes plis.
- Par vent fort, manteau et jupe, faits de panneaux séparés, s'ouvrent et se relèvent beaucoup.

## Non essayé

But marqué par un joueur au clavier, points personnels au classement, plus de deux joueurs, manette, vraie carte graphique, zone posée dans la carte finale.

## Refaire la zone

`python3 modeles.py DOSSIER_ASSETS_DU_MOTEUR DOSSIER_DE_SORTIE`, puis `python3 construire.py PORT DOSSIER_DE_SE_PY` avec un client sans fenêtre lancé avec `--mcp`.

## Remesure sur machine calme
Deux joueurs automatiques sans fenêtre, qui marchent sans lancer de manche, 20 Hz tenus : tick moyen 4,82 ms, maximum 6,72 ms.

**Lot 8 :** les lampes, les sons et les particules d'une scène sont maintenant envoyés aux joueurs. Les scripts client ne posent les leurs que s'ils manquent.
