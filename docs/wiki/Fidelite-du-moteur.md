# Fidélité du moteur

SimpleEngine se compare à la réalité : lois de la physique, essais publiés, vidéos mesurées, images calculées rayon par rayon. Le tableau de fidélité refait toutes ces comparaisons d'un coup et dit, sujet par sujet, si le moteur est **fidèle**, **proche** ou **à revoir**.

## Dans l'éditeur

Ouvre le panneau **Fidélité** et clique sur **Vérifier le moteur**. Il n'y a rien à régler, et ton jeu n'est pas touché. Chaque sujet reçoit un mot, une phrase, et une courbe ou une image.

**Vérifier le moteur** juge la lumière en qualité ultra, celle qui promet une image juste. **Tout vérifier** ajoute les essais longs et suit aussi les qualités plus rapides, qui n'alertent que si elles se dégradent. C'est à faire avant de publier une version.

| Mot | Ce qu'il veut dire |
|---|---|
| fidèle | chaque mesure est dans l'écart permis |
| proche | une mesure en sort, de peu |
| à revoir | une mesure est à plus de deux fois l'écart permis, ou un essai a échoué |
| pas mesuré | rien n'est encore branché, ou ta machine ne peut pas le mesurer |

La toute première vérification est plus longue : elle calcule les images de référence de la lumière, puis les garde.

## Avec une IA

Demande-lui : « est-ce que mon moteur est toujours fidèle ? ». Elle lance `fidelity_check`, lit `fidelity_board`, et te donne les lignes rouges avec leur cause probable.

## Quand une ligne devient rouge

Une ligne est rouge si son écart sort de la tolérance, ou s'il a nettement grandi depuis la meilleure mesure gardée sur ta machine. Si tu travailles sur les sources du moteur, le tableau cite les commits qui ont touché ce code depuis.

L'alerte reste jusqu'à la correction. Pour garder exprès un écart qui a grandi, l'IA dispose de `fidelity_accept`, qui demande une raison.

## Ajouter ta propre référence

Crée un dossier `fidelity` dans ton projet et poses-y un fichier `.seref` :

```toml
version = 1
id = "mon-jeu"
title = "Mon jeu"

[[line]]
id = "saut"
title = "Hauteur du saut du héros"
expected = 1.2
unit = "m"
tolerance = "5 %"
source = "réglage voulu"

[line.scene]
file = "scenes/essai_saut.sescene"
entity = "Héros"
field = "Transform3d.translation.1"
seconds = 2.0
take = "max"
```

La scène est jouée telle quelle pendant deux secondes, sans fenêtre, et le tableau garde la plus grande hauteur. `take` accepte aussi `last`, `min`, `mean`, `time_below` et `time_above` (avec `level`). Seule la physique y tourne : les scripts ne sont pas lancés.

## Images clés de ton jeu

Demande à l'IA de garder une image d'une scène (`golden_capture`). L'image est rangée dans le dossier `golden` avec une copie de la scène, et le tableau la redessine à chaque vérification : si le rendu du moteur change, la ligne passe au rouge et montre les pixels en cause. Modifier ta scène ensuite ne déclenche rien.

## En ligne de commande

Depuis les sources du moteur :

```
./scripts/fidelite.sh
./scripts/fidelite.sh --full --page docs/fidelite.md
```

Sous Windows : `.\scripts\fidelite.ps1`, avec les mêmes options. Le programme finit en erreur si une ligne est rouge. Les mesures de ta machine sont dans `perf/`, hors du dépôt : un temps de calcul ne se compare que sur la même machine.

Sur une RTX 5070 Ti, le mode court dure 85 secondes et le mode complet 19 minutes. Le tout premier lancement est plus long (15 minutes) : il calcule les images de référence de la lumière, gardées ensuite. Les derniers résultats sont dans [docs/fidelite.md](https://github.com/ThomasGJack/SimpleEngine/blob/main/docs/fidelite.md).

**Suite :** [Performances](Performances) · [Physique et matières](Physique-et-matieres) · [Lumière](Lumiere)
