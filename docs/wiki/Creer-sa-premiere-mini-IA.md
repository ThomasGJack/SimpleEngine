# Créer sa première mini IA

En une dizaine de minutes, tu fais tourner un village de 200 habitants, tu entraînes le cerveau qui les dirige et tu le remplaces pendant que le jeu tourne.

Une **mini IA** est un petit réseau de neurones : un calcul qui reçoit ce que le personnage perçoit et rend ce qu'il décide. Elle compte quelques centaines de nombres, apprend dans l'éditeur ou par une commande, puis tourne sur le PC du joueur ou sur le serveur, sans Internet ni carte graphique. Dans SimpleEngine, cette technologie s'appelle **Instinct** et ses fichiers finissent par `.sebrain`.

Il faut un moteur [compilé depuis les sources](Compiler-depuis-les-sources). La première compilation est la partie longue.

## 1. Lancer le village

```
cargo run -p se_build --bin sebuild -- examples/mini-vie/mini-vie.seproj
dist/MiniVie/game/MiniVie
```

<p align="center"><img src="https://raw.githubusercontent.com/wiki/ThomasGJack/SimpleEngine/images/mini-vie-village.jpg" alt="Le village vu de dessus : des points de couleur circulent entre trois carrés orange, bleu et jaune" width="760"></p>

*Chaque point est un habitant. Il va à la cantine (orange), à la maison (bleu) ou sur la place (jaune).*

## 2. Comprendre le cerveau

Chaque habitant a un composant `Living` : trois besoins de 0 à 100 (`faim`, `energie`, `social`) qui baissent avec le temps. Les lieux disent quel besoin ils comblent.

Le cerveau est un fichier texte, `assets/resources/mini-vie/data/villageois.sebrain`, accompagné de ses poids appris (`.sebrain.bin`). Il décrit :

- ce qu'il **perçoit** : `besoin_faim`, `besoin_energie`, `besoin_social` (0 pour comblé, 100 pour urgent) et `ici_Cantine`, `ici_Maisons`, `ici_Place` (1 s'il s'y trouve) ;
- ce qu'il **fait** : aller vers l'un des trois lieux (`move_to`).

Les besoins et les positions vivent dans le moteur, pas dans le script. On peut changer de cerveau sans que personne n'oublie sa faim.

## 3. L'entraîner

```
cargo run --release -p se_brain --example mini_vie_train
```

Le cerveau imite d'abord une règle simple, « va combler le besoin le plus urgent », puis cherche mieux par essais et récompenses. La satisfaction du village est passée de 0,79 à 0,87 (sur 1) lors de nos essais.

## 4. Le remplacer pendant la partie

Si le village tourne sur un serveur, écris dans sa console :

```
restart mini-vie
```

Le nouveau cerveau remplace l'ancien sans déconnecter personne. Une IA fait la même chose avec `restart_resource`.

## 5. Créer le tien

Décris le comportement voulu à ton IA :

> Crée une mini IA pour des piétons : ils voient les voitures et le passage piéton, et doivent traverser sans se faire renverser. Entraîne-la, montre-moi la courbe, puis donne-la aux passants.

Elle suit ces étapes, que tu retrouves dans l'onglet **Instinct** de l'éditeur :

| Étape | Outil de l'IA | Dans l'onglet Instinct |
|---|---|---|
| Choisir les sens et les actions | `brain_create` | |
| Dire ce qui est récompensé | `brain_set_reward` | |
| Entraîner | `brain_train` | **Entraîner** |
| Suivre la courbe | `brain_train_status` | affichée |
| Mesurer sur des cartes jamais vues | `brain_eval`, `brain_compare` | **Comparer avant / après**, **Voir un essai** |
| Garder le résultat | `brain_freeze` | **Geler** |
| Le donner aux PNJ | `brain_attach` | |

Tant que tu n'as pas gelé, le jeu garde l'ancien cerveau. Tu peux aussi apprendre par l'exemple : `brain_record_demo` enregistre un personnage que tu pilotes et le cerveau l'imite.

<p align="center"><img src="https://raw.githubusercontent.com/ThomasGJack/SimpleEngine/main/docs/images/ia_pietons.jpg" alt="Une rue vue de dessus : des piétons prudents attendent au passage, d'autres traversent entre les voitures" width="760"></p>

*Un seul cerveau entraîné dirige tous ces piétons, du plus prudent au plus casse-cou.*

Un script lit la décision d'un cerveau et choisit quoi en faire :

```lua
local decision = brain.decide(self)
for choix, valeur in decision.choices do
    log.info(choix, valeur)
end
```

## 6. Laisser apprendre pendant la partie

C'est facultatif et coupé par défaut. Dans le fichier `.seserver` :

```toml
[brain_learning]
enabled = true
brains = ["mini-vie/data/villageois.sebrain"]
cpu_budget_ms = 0.5   # au-delà, l'apprentissage se met en pause
max_change = 0.15     # jamais plus de 15 % d'écart avec le cerveau gelé
window_s = 30         # durée d'un essai, en secondes
```

Les habitants essaient de petites variantes et gardent ce qui les satisfait. Le fichier `.sebrain` n'est jamais modifié. Si la satisfaction baisse trois essais de suite, le moteur revient au cerveau gelé ; le bouton **Revenir au cerveau gelé** le fait à ta demande.

## Limites

- Une mini IA apprend un comportement étroit. Pour une histoire ou des règles précises, un script reste plus simple et plus prévisible.
- Changer les sens ou les actions d'un cerveau efface ce qu'il a appris.
- Pour savoir combien de PNJ tient une machine, lance `cargo run --release -p se_brain --example brain_bench`, ou clique sur **Banc d'essai**.

Suite : [PNJ et foules](PNJ-et-foules) · [Systèmes de jeu](Systemes-de-jeu) · [Connecter une IA](Connecter-une-IA)
