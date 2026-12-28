# Casse en laboratoire

Dans SimpleEngine, une matière casse comme la vraie. Cette page montre comment l'essayer sur une machine de laboratoire, et ce que chaque matière fait quand elle cède.

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/banc-essai.jpg" alt="Une latte de pin pliée sur la machine d'essai, avec sa courbe" width="760"></p>

## Essayer une matière

Demande à ton IA : « casse cette planche au banc et montre la courbe ». Elle appelle `test_bench` et te rend la courbe, l'écart avec la valeur publiée et une image. Dans l'éditeur, le menu **Autres** a une entrée **Machine d'essai** ; l'inspecteur change la matière et l'essai, et relance.

| Essai | `trial` | Ce qu'il fait |
|---|---|---|
| Traction | `tension` | tire l'éprouvette par ses deux bouts |
| Compression | `compression` | l'écrase entre deux plateaux |
| Flexion | `bending` | la pose sur deux appuis et pousse au milieu |
| Choc | `impact` | lâche une masse dessus |

En script :

```lua
local machine = destruction.bench({ material = "pin", trial = "bending", position = { 0, 0, -3 } })
local essai = destruction.test({ material = "chêne", trial = "bending" })
log.info(essai.stress, "MPa", essai.verdict)
```

`destruction.test` et l'outil `material_test` ne font que le calcul, sans rien poser dans la scène. `of` essaie la matière et la taille d'un objet que tu as déjà ; il reste intact.

Sur le tableau, le trait plein est l'essai du moteur. Le trait interrompu est la résistance publiée pour cette matière.

## Ce que fait chaque matière

| Matière | Ce que tu vois |
|---|---|
| Verre ordinaire (`glass`) | de longs éclats pointus ; une partie reste dans le cadre |
| Verre trempé (`glass_tempered`) | toute la vitre tombe d'un coup en petits dés |
| Verre feuilleté (`glass_laminated`) | une étoile de fissures ; la vitre reste en place, sauf si un objet la traverse |
| Bois | solide le long du fil, faible en travers ; il se déchire en échardes |
| Béton, pierre, brique | une fissure, puis des blocs ; des armatures retiennent la poutre fissurée |
| Métal | plie, s'amincit, puis se déchire |

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/trois-verres.jpg" alt="Trois vitres après le même choc : ordinaire, trempée et feuilletée" width="760"></p>

Tu n'as aucun morceau à dessiner : choisis la matière, le reste suit. Pour un bois, `grain` (`x`, `y` ou `z`) donne le sens des fibres. Sans lui, elles suivent le plus grand côté.

## Fissures et usure

Une charge trop lourde ouvre une fissure du côté tendu, là où la matière travaille le plus. Elle avance avec la charge, s'arrête si tu l'enlèves, et ne se referme pas. Le bois et le verre, eux, préviennent peu : ils cèdent presque d'un coup.

Des coups trop faibles pour casser usent quand même l'objet. À force, il cède. `destruction_state` donne son usure et ses fissures ; `repair` le remet à neuf.

Une fissure est dessinée plus large qu'une vraie, qui serait invisible à deux mètres.

## À quel point c'est juste

Le [tableau de fidélité](Fidelite-du-moteur) refait à chaque version des essais publiés : trente-neuf poutres de béton entaillées, le travail de six bois avant rupture, le nombre de morceaux d'un verre trempé, et les résistances de matières courantes.

- Le béton entaillé casse à moins de 15 % de la charge publiée. Vingt-quatre de ces poutres viennent de [ConcreteTBF](https://data.mendeley.com/datasets/d3f74x9yry) (A. El-Tohfa et H. Aljamaan, 2024, CC BY 4.0), un tableau qui mêle des essais et des valeurs calculées.
- Le bois varie beaucoup d'un arbre à l'autre : la tolérance suit cette variation.
- Le verre trempé en flexion sort 17 % sous la droite publiée, dans la dispersion des mesures.
- L'énergie prise par la casse est celle que perd l'objet qui frappe, à 10 % près.

Ces calculs servent à faire un jeu crédible. Ils ne remplacent pas un essai pour un vrai bâtiment.

**Suite :** [Physique et matières](Physique-et-matieres) · [Fidélité du moteur](Fidelite-du-moteur)
