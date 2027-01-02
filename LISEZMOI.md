# Essais de vitesse sur le PC fixe

GitHub compile les bancs sous Windows, le PC fixe ne fait que mesurer. Cette branche ne se fusionne pas : elle
ne contient que les demandes et l'outil.

## Demander un essai

1. Pousser sa branche, puis dans un dossier à part :
   `git fetch origin chore/essais-pc && git worktree add /tmp/essais FETCH_HEAD`
2. Écrire `essais/<piste>.json` sur le modèle de `essais/affichage-leger.json`.
3. `python3 outils/essais_pc.py verifier`, commit, `git push origin HEAD:chore/essais-pc`
   (refusé parce qu'un autre fil a poussé : `git pull --rebase origin chore/essais-pc`, puis repousser).

La compilation part toute seule. **Ne pas toucher à `essais/file.json`** : ce fichier lance les mesures sur le PC,
seul le fil « Accélérer les essais sur le PC fixe » le pousse.

| Champ | Contenu |
|---|---|
| `versions` | nom et commit complet (40 caractères), déjà poussé. Le même « avant » que les autres évite une compilation |
| `cibles` | `paquet/exemple` ou `paquet:programme` |
| `profil`, `features` | `release` par défaut ou `dist` ; features séparées par des virgules |
| `pgo` | facultatif : `versions` à compiler d'après des parties jouées, et `jouer`, les bancs sans carte graphique à lancer sur la machine de GitHub (`["banc", "argument", …]`). Deux compilations, sans cache |
| `passages` | au plus 3 par défaut, plus un passage 0 qui prépare les shaders et ne compte pas. Une mesure s'arrête dès que deux lancements donnent le même premier chiffre à 1 % près |
| `eclair` | facultatif : noms des mesures les plus parlantes pour l'essai éclair |
| `complet` | facultatif : `true` pour ni essai éclair ni arrêt avancé (chiffres qui varient beaucoup, pire image, long parcours) |
| `chiffres` | nom et motif avec un groupe, lu dans la sortie du banc ; aussi possible dans une mesure |
| `mesures` | `nom`, `version`, `banc`, `args`, et au choix `env`, `contre` (mesure de référence), `delai` (s), `carte: false` pour un banc du processeur |
| `images` | comme `mesures`, une fois chacune ; `{images}` dans `args` = dossier où écrire les PNG |

Les modèles du lac de montagne ne sont pas dans le dépôt : GitHub les fabrique (`modeles-lac.yml`), le PC les met dans
chaque version avant une mesure du lac, et la mesure échoue s'il en manque un.

Les bancs sont compilés dans `C:\se-bancs\version` ; le PC fait mener ce nom à la version mesurée.

Plusieurs pistes peuvent partager une compilation : les fusionner dans une branche d'essai, un réglage par piste,
et une mesure par réglage. Les bancs partent de la racine de leur version : `demos/…` marche.

## Essai éclair, puis essai complet

Chaque piste passe d'abord un essai éclair d'environ trois minutes, publié sous `<piste>-eclair` : un ou deux passages comptés,
une scène par version nouvelle (la première mesure qui a un `contre`, ou celles de `eclair`) et les deux premières séries
d'images. Les essais éclair de toute la file passent avant les essais complets.

- Échec ou carte graphique perdue : l'essai complet n'est pas fait.
- Plus de 5 % plus lent : il n'est pas fait si la demande nomme ses scènes dans `eclair`, sinon il passe après les autres.
  Une scène prise au hasard peut ralentir alors que les autres gagnent.
- Sinon il suit tout seul, sans refaire les passages de l'essai éclair.

Le **premier chiffre** de la demande décide : y mettre celui qui compte, en ms. Un essai déjà court n'a pas d'essai
éclair. Corriger la demande ou les commits relance les deux.

## Contrôle sur un autre PC

`SE_BANCS=C:/se-bancs GH_TOKEN=… python outils/essais_pc.py controle <piste>` lance une fois chaque série d'images avec
les programmes déjà compilés, en priorité basse : tient-il, l'image est-elle bonne ? Images et journaux restent sur
ce PC, dans `sorties/portable/<piste>/` : rien n'est publié.
Aucun chiffre de vitesse n'en sort, et une demande `prudent` y est refusée.

## Ce que fait la file

Versions alternées, ordre renversé un passage sur deux, mémoire de la carte notée deux fois par seconde. Un passage est
refait une fois au plus si cette mémoire reste sous sa fréquence normale plus de 40 % du temps, ou si une compilation
tourne. Se servir du PC n'arrête pas la file : une mesure part après 15 secondes sans geste, et un passage pendant lequel
quelqu'un a touché au clavier compte si un autre lancement donne le même chiffre à 1 % près. Les images se font à tout
moment, en priorité basse. Seuls un jeu, un calcul ou une compilation la font attendre.

`"qualite": true` à la racine : la demande ne mesure aucune vitesse (écart à l'image exacte, mémoire, plantage) et part
sans attendre les 15 secondes.

La file relit `file.json` avant chaque piste : on change l'ordre sans la relancer. Une piste déjà mesurée ne repasse que
si sa demande change.

Un fichier `essais/PAUSE` poussé ici arrête la file avant le passage suivant.

Résultats : branche `chore/resultats-pc`, dossier `<lot>/<piste>/` (`resultats.md`, `chiffres.json`, sorties, trois
images par série). Toutes les images restent sur le PC dans `E:\se-bancs\sorties`.

## Essai qui peut bloquer la carte graphique

Mettre `"prudent": true` à la racine de la demande. L'outil attend alors un quart d'heure sans clavier ni souris avant chaque passage, et toute la piste s'arrête au premier échec, images comprises. Ranger les mesures de la plus sûre à la plus risquée.

Sans cette option, une version qui fait perdre la carte (« Device is lost ») n'est plus lancée pour le reste de la piste.

## Essai qui n'est pas un banc

`"scripts": ["nom"]` dans `essais/file.json` lance une fois `outils/nom.py` avant les pistes, avec le dossier de résultats pour seul argument (exemple : `editeur_dx12.py`). Il n'installe rien, ne règle rien dans Windows et ne ferme que ce qu'il a lancé.

`"garder": true` : aucune image publiée, elles restent dans `E:/se-bancs/sorties/<lot>/<piste>/images` (films entiers). Une série déjà finie n'est pas refaite quand la file reprend.
