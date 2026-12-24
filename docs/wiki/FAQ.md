# FAQ

Les réponses courtes aux questions qu'on se pose avant de commencer. Pour une panne, va plutôt sur [Ça ne marche pas](Ca-ne-marche-pas).

## Commencer

**Dois-je savoir programmer ?**
Non pour commencer. Le tutoriel intégré te fait modifier un premier script en une quinzaine de minutes ([Premiers pas](Premiers-pas)), et une IA peut écrire les scripts à ta place ([Ton premier jeu avec l'IA](Premier-jeu-avec-l-IA)). Savoir lire un script aide dès que le jeu grandit.

**Pourquoi l'éditeur que j'ai installé ne ressemble-t-il pas à celui du wiki ?**
Tu as sans doute la 0.1.0, bien plus ancienne. Ouvre la [gestion des versions](Installer-SimpleEngine#mettre-à-jour-réparer-désinstaller) et clique sur **Mettre à jour**.

**Le moteur est-il prêt pour un vrai projet ?**
Il est jeune : la première version publique date du 20 décembre 2026. Il convient pour apprendre, faire des prototypes et des petits jeux. Pour un projet long, attends-toi à des bugs et à des changements d'une version à l'autre, et garde des copies.

**Faut-il une grosse carte graphique ?**
Non. Une puce intégrée récente, compatible DirectX 12 ou Vulkan, suffit pour la 2D et les petites scènes 3D. Le moteur baisse alors la qualité du rendu de lui-même. Une carte dédiée est conseillée pour les grands mondes et les effets de lumière avancés.

## Prix et licence

**SimpleEngine est-il gratuit ?**
Oui, sans abonnement ni redevance. Le code est libre, sous licence GPL v3 avec une exception pour les jeux.

**Puis-je vendre mon jeu sans publier son code ?**
Oui. Tes scripts, tes images et ton jeu t'appartiennent. Il y a deux conditions : ton jeu doit mentionner SimpleEngine, avec la ligne de droits d'auteur et l'adresse de son code source, et si tu modifies le moteur lui-même, tu dois publier ces modifications. Le texte exact est dans [EXCEPTION-JEUX.md](https://github.com/ThomasGJack/SimpleEngine/blob/main/EXCEPTION-JEUX.md), et la marche à suivre dans [Publier et vendre son jeu](Publier-et-vendre-son-jeu).

## Intelligence artificielle

**Suis-je obligé d'utiliser une IA ?**
Non. Tout se fait aussi à la main, dans l'éditeur.

**Quelle IA utiliser ?**
Un assistant compatible MCP, comme Claude Code ou Codex. Il n'est pas fourni avec le moteur et peut être payant. LM Studio permet d'utiliser un modèle qui tourne sur ton ordinateur. Voir [Connecter une IA](Connecter-une-IA).

**Mon projet est-il envoyé sur Internet ?**
Pas par la connexion MCP de l'éditeur, qui n'écoute que sur ton ordinateur. L'assistant que tu connectes, lui, transmet en général ce qu'il lit à l'entreprise qui le fournit : regarde ses conditions.

## Plateformes et multijoueur

**Sur quoi puis-je publier mon jeu ?**
Sur Windows, Linux et le navigateur web, ainsi que sur Android avec le bouton **Exporter → Jeu pour Android**. Le moteur sait aussi préparer un jeu pour macOS et le Steam Deck. L'iPhone n'est pas pris en charge. Les conditions de chaque plateforme sont dans [Plateformes](Plateformes).

**Y a-t-il un installeur pour macOS ?**
Non, seulement pour Windows et Linux.

**Mon jeu peut-il accueillir 1000 joueurs ?**
C'est l'objectif du moteur, essayé avec 1000 joueurs simulés. Quand ils sont répartis sur la carte, le serveur calcule une étape du jeu en 4 millisecondes environ, pour une limite de 50. S'ils sont tous au même endroit et se voient tous, il lui en faut environ dix fois plus. Le résultat dépend donc de ton jeu et de ta machine : voir [Performances](Performances).

## Mes fichiers

**Où sont mes projets ?**
Dans le dossier choisi à leur création, `Documents/SimpleEngine` par défaut. Chaque projet est un dossier ordinaire : copie-le pour le sauvegarder.

**La désinstallation les supprime-t-elle ?**
Non, sauf s'ils sont rangés dans le dossier d'installation de SimpleEngine, qui est effacé en entier. C'est là que travaille l'éditeur de la 0.1.0 par défaut : range tes projets ailleurs.

## Participer

**Comment signaler un bug ou proposer une idée ?**
Avec un [formulaire sur GitHub](https://github.com/ThomasGJack/SimpleEngine/issues/new/choose) ou sur le [Discord](https://discord.gg/WWAdCtxHwz). Pour une faille de sécurité, utilise le [signalement privé](https://github.com/ThomasGJack/SimpleEngine/security/advisories/new).

**Puis-je aider sans coder ?**
Oui : essayer le moteur, traduire, dessiner ou écrire de la documentation. Voir [Contribuer](Contribuer).

**Suite** : [Installer SimpleEngine](Installer-SimpleEngine), [Premiers pas](Premiers-pas), [Glossaire](Glossaire).
