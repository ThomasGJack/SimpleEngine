# Exception « Jeux libres » 1.0 de SimpleEngine

Required Notice: Copyright (c) 2026 Thomas G. (SimpleGames) et les contributeurs de SimpleEngine — https://github.com/ThomasGJack/SimpleEngine

SimpleEngine est un logiciel libre distribué sous la **GNU General Public License version 3** ou (à votre choix) toute version ultérieure (fichier [`LICENSE`](LICENSE)), **avec l'exception ci-dessous**. Cette exception est une permission supplémentaire au sens de la section 7 de la GPL v3. Son but : que tout le monde puisse créer des jeux avec SimpleEngine et les vendre librement, sans redevance, pendant que le moteur, lui, reste libre pour toujours.

## Définitions

- **Le Moteur** : le logiciel SimpleEngine (code source, binaires, éditeur, serveur, client, outils, intégration IA/MCP, scripts et assets fournis avec), ainsi que toute version modifiée ou tout travail dérivé de ce logiciel.
- **Un Jeu** : un jeu vidéo, un mini-jeu ou une expérience interactive réalisé avec le Moteur, dont l'intérêt pour ses joueurs vient de son propre contenu (gameplay, règles, histoire, univers, graphismes, sons, niveaux…), et non du fait de fournir à d'autres des fonctions de moteur ou d'outil de création de jeux.
- **Le Code du Jeu** : le code, les scripts et les données écrits pour un Jeu, qui utilisent le Moteur uniquement par ses interfaces (API Rust publiques, API Luau, outils MCP, formats de fichiers `.se*`), sans copier ni modifier les fichiers sources du Moteur.
- **Vos Contenus** : tout ce que vous créez pour vos Jeux (scènes, prefabs, scripts, ressources, assets, textes, données), y compris avec l'aide des outils d'IA du Moteur.
- **Une Bibliothèque de Plateforme** : un kit de développement ou une bibliothèque fourni par un tiers pour publier sur une plateforme (par exemple Steamworks, ou le SDK d'une console), que le Moteur sait utiliser.

## Permissions supplémentaires

1. **Vos Contenus vous appartiennent.** La GPL ne s'applique pas à Vos Contenus du seul fait qu'ils ont été créés, édités ou générés avec le Moteur. Vous les utilisez et les licenciez comme vous le voulez.
2. **Vos jeux sont à vous.** Vous pouvez combiner le Moteur (modifié ou non) avec le Code du Jeu et Vos Contenus, et distribuer, vendre et monétiser le Jeu obtenu de toutes les façons (achat, abonnement, achats dans le jeu, publicité, dons…), sur toutes les plateformes, **sous les conditions de votre choix, y compris propriétaires et commerciales**. Le Code du Jeu et Vos Contenus n'ont pas à être publiés ni placés sous la GPL.
3. **Aucune redevance.** Vous ne devez aucune redevance, royalty, part de revenus ni aucuns frais aux auteurs du Moteur, quels que soient les revenus de vos Jeux. Vous pouvez aussi héberger des serveurs pour vos Jeux, gratuits ou payants.
4. **Plateformes.** Vous pouvez combiner le Moteur avec une Bibliothèque de Plateforme et distribuer le résultat dans un Jeu, même si les conditions de cette bibliothèque sont incompatibles avec la GPL. Cette permission ne couvre pas la Bibliothèque de Plateforme elle-même, qui garde sa propre licence.

## Conditions de ces permissions

1. **Le moteur reste libre.** Les parties du Moteur incluses dans un Jeu restent sous la GPL v3 avec cette exception. Si le Jeu contient une version **modifiée** du Moteur (fichiers sources du Moteur changés, ou code du Moteur copié ailleurs), vous devez publier le code source de ces modifications du Moteur sous la GPL v3 avec cette exception, par exemple dans un dépôt public. Cela ne concerne que les modifications du Moteur, jamais le Code du Jeu ni Vos Contenus. Le code fourni sous accord de confidentialité par une plateforme (point 4 ci-dessus) n'a pas à être publié.
2. **Mention.** Chaque Jeu qui inclut une partie du Moteur indique, par exemple dans ses crédits ou dans un fichier de licences fourni avec le Jeu : qu'il utilise SimpleEngine, la ligne `Required Notice:` ci-dessus, et l'adresse où obtenir le code source du Moteur (https://github.com/ThomasGJack/SimpleEngine, ou celle de votre version modifiée).
3. **Noms.** Vous ne pouvez pas utiliser les noms « SimpleEngine » ou « SimpleGames » pour laisser croire que leurs auteurs soutiennent ou approuvent votre Jeu. Une mention factuelle comme « Fait avec SimpleEngine » est autorisée et encouragée (voir [`TRADEMARK.md`](TRADEMARK.md)).

## Conditions supplémentaires pour toutes les versions du Moteur (forks compris)

Ces conditions sont ajoutées au titre de la section 7 (b), (c) et (e) de la GPL v3. Elles s'appliquent à toute copie ou version modifiée du Moteur, dans un Jeu ou non :

1. **Attribution conservée (7 b).** Vous devez conserver la ligne `Required Notice:` ci-dessus et les mentions d'auteur du Moteur. Une version modifiée ou un fork du Moteur doit indiquer, de façon visible pour ses utilisateurs (par exemple dans son README, sa fenêtre « À propos » et ses crédits) : « Basé sur SimpleEngine — https://github.com/ThomasGJack/SimpleEngine ».
2. **Versions modifiées signalées (7 c).** Une version modifiée du Moteur doit être clairement présentée comme différente de la version officielle et ne doit pas laisser croire qu'elle est SimpleEngine.
3. **Marques réservées (7 e).** La GPL et cette exception ne donnent aucun droit d'utiliser les noms « SimpleEngine », « SimpleGames » ni leurs logos, sauf pour la mention d'attribution ci-dessus et les usages décrits dans [`TRADEMARK.md`](TRADEMARK.md). Un fork doit porter un autre nom.

## Ce que cette exception ne couvre pas

Distribuer le Moteur ou une version modifiée du Moteur **en tant que moteur, éditeur, outil de création, SDK, bibliothèque ou service pour créer des jeux** (autrement que dans un Jeu) reste régi par la seule GPL v3 : le code source complet doit être fourni à chacun, sous la même licence, et chacun peut ensuite le redistribuer gratuitement. Autrement dit, un fork du moteur reste toujours libre, et il doit garder la mention « Basé sur SimpleEngine » (voir ci-dessus).

Si vous modifiez le Moteur, vous pouvez étendre cette exception à votre version ; vous n'y êtes pas obligé (section 7 de la GPL v3).
