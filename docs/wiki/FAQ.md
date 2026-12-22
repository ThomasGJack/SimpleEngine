# FAQ

**SimpleEngine est-il gratuit ?**
Oui, totalement, et libre (GPL v3). Pas d'abonnement, pas de redevance, même si ton jeu rapporte beaucoup.

**Puis-je vendre un jeu fait avec SimpleEngine ?**
Oui, sur toutes les plateformes. Voir [Publier et vendre son jeu](Publier-et-vendre-son-jeu).

**Dois-je savoir programmer ?**
Non. Le tutoriel intégré ([Premiers pas](Premiers-pas)) t'apprend le nécessaire en 15 minutes. Tu peux aussi décrire ton jeu à une IA qui utilise le moteur pour toi ([Ton premier jeu avec l'IA](Premier-jeu-avec-l-IA)).

**Quelle IA utiliser ?**
N'importe quel assistant compatible MCP (par exemple Claude Code ou Claude Desktop). Le moteur lui-même n'envoie rien sur Internet : le serveur MCP n'écoute que sur ta machine.

**Quelque chose ne marche pas.**
Les causes courantes et leurs solutions sont sur la page [Ça ne marche pas](Ca-ne-marche-pas).

**Faut-il une grosse carte graphique ?**
Non. Un GPU intégré récent compatible Vulkan ou DirectX 12 suffit pour la 2D et une bonne partie de la 3D.

**Windows dit que l'installeur n'est pas reconnu.**
L'installeur n'est pas encore signé. **Informations complémentaires → Exécuter quand même**. Les empreintes `SHA256SUMS.txt` de chaque release permettent de vérifier le fichier.

**Où sont mes projets ? La désinstallation les supprime-t-elle ?**
Tes projets sont où tu les as créés, jamais dans le dossier d'installation. La désinstallation ne les touche pas.

**macOS ?**
Oui, depuis la phase 61 : Windows, Linux, macOS et Steam Deck, ainsi que le navigateur web. Android est pris en charge (bouton **Build Android**) ; iOS est prévu.

**Mon jeu peut-il accueillir 1000 joueurs ?**
C'est l'objectif du moteur, mesuré avec 1000 bots (tick moyen sous 4 ms). Le résultat réel dépend de ta logique de jeu ; `server_metrics` te le dit.

**Comment signaler un bug ou proposer une idée ?**
Ouvre une [issue](https://github.com/ThomasGJack/SimpleEngine/issues/new/choose). Pour une faille de sécurité, utilise le [signalement privé](https://github.com/ThomasGJack/SimpleEngine/security/advisories/new).
