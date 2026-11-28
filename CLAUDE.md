# Quorum : consignes pour Claude Code

Projet de Wiliams Lopes pour le hackathon « Build AI on Kaspa » (samedi 28/11/2026, Finance x IA). Réponds en français, de façon directe et honnête, sans ton motivant. Écris le code sans commentaires inline. Ne propose jamais d'écarter une idée parce que le temps manquerait : juge-la sur le fond.

## Règles du hack (elles priment sur tout le reste)
- **Le projet doit être construit pendant le hackathon.** Ne copie aucun fichier de code, de test ou de données de la référence v70 dans le repo : réécris tout. La référence sert de notes de conception.
- **Livrables avant 16 h 00 sur Devpost** : le lien du repo GitHub public et les slides en PDF. Pitch de 3 minutes **en anglais**, puis 2 minutes de questions.
- **Notation** : compréhension technique 30, pertinence Kaspa 20, utilité 20, pas de « AI slop » 10, déploiement 10, pitch 10. Pas de code ni de document de remplissage.
- **Notre enveloppe d'oracle s'appelle `QRM1`.** « KCC-1 » est le nom d'un standard officiel Kaspa (Covenant Concepts, Byte Layouts, and ABI) : ne l'utilise jamais pour notre format.

## En premier
Lis `PLAN_HACK.md` (ordre de travail et livrables), `DECISIONS_CONCEPTION_28NOV.md` (décisions du matin, qui priment), `RESUME_JURY_28NOV.md` (le produit tel qu'on le présente), puis `PLAN_28NOV.md` (ce qu'on fait et dans quel ordre), `RECHERCHE_TOCCATA.md`, puis `interfaces/` une fois qu'il existe. Note chaque décision dans une ligne datée de `docs/DECISIONS.md`.

## Commits
Les commits et les pushs se font depuis la machine de Wiliams, avec sa config git et son compte GitHub. Vérifie `git config user.name` et `user.email` avant le premier commit. Le repo est **public**. La référence v70 reste à côté (`../quorum-reference-v70/`), jamais dedans.

## Références
- `SPEC_REECRITURE.md` : invariants (section 3) et tests (section 5). Les sections 1, 2 et 7 sont remplacées par le plan.
- `RECHERCHE_TOCCATA.md` : les faits vérifiés, dont les formules exactes de la sequencing commitment.
- Le dossier de référence v70, à côté du repo : `RECAP_COMPLET_28NOV.md`, `etat/ETAT.md`, `docs/MODELE_RISQUE.md`, `contrats/`, `agents/`, `tests/quorum_v30_tests.rs`. Relis-le pour un détail, ne le copie pas tel quel.
- La doc Kaspa pour agents : https://docs.kaspa.org/llms-full.txt
- Les KIPs et les KCCs clonés : `docs/kaspa-specs/kips/` (KIP-17 introspection et covenants, KIP-20 covenant IDs, KIP-21 sequencing commitment, KIP-6 et KIP-15 sur l'élagage) et `docs/kaspa-specs/kccs/` (KCC-1 ABI, KCC-2 schémas d'autorité, KCC-20 jetons fongibles).
- Les documents du hack : `docs/hackathon/` (slides d'ouverture, introduction de Romain Billot).

## Le produit
- Collar mensuel sur le revenu du mineur : plancher 80 %, plafond environ 113 % d'une base qui suit l'émission. Collatéral 0,6 × H. Plancher à 60 % en vague d'ASIC.
- Réglé en KAS sur la moyenne de 30 jours.
- Contrepartie : un coffre plafonné à 25 % d'exposition, en tranches junior et senior.
- Le hashrate et H sont lus dans le consensus par un covenant accumulateur. Le prix KAS/USD vient d'une seule source signée derrière l'interface PriceFeed (ORACLE_KEY_1), décision du 28/11 à 14 h ; le quorum 5 sur 7 est hors périmètre.

## Règles
- **Aucun chiffre sans test ou source.**
- **Publie le plus défavorable** de l'historique et du modèle.
- **Les pertes se comptent en KAS versés**, au prix moyen de règlement.
- **Le collatéral s'exprime en multiple de H.**
- **Chaque contrat est testé en TestConsensus** (validation mempool, puis bloc) : usage honnête accepté, attaques refusées, mutants hostiles, et balayage de 31 jours pour tout ce qui dépend du temps.
- **Une seule compilation cargo à la fois** sur une même machine.
- **Clés** : lues dans `.env` (non suivi), jamais dans un fichier suivi, jamais affichées, jamais sur GitHub.
- **Envoi sur TN10** : accord permanent de Wiliams (28/11), sans demande à chaque envoi, aux conditions suivantes :
  - uniquement sur testnet-10 : vérifier l'identifiant du réseau avant chaque envoi et refuser toute adresse `kaspa:` du mainnet (`quorum-tx::network`) ;
  - noter chaque transaction (txid, but, montant, lien d'explorateur) dans `out/testnet_txids.json` (`quorum-tx::ledger`) ;
  - jamais de clé affichée ni commitée.
- **L'IA ne tient aucune clé et ne dépense jamais.** Le superviseur peut seulement bloquer. Le MCP renvoie des devis et des transactions non signées.
- **Ne touche pas au deck.**
- **Vocabulaire interdit** : « assureurs », « primes encaissées », « plancher à 90 % », « APY d'assureur », « collatéral de 300 KAS ».

## Modèles d'IA
- **Plateforme Anthropic uniquement** (décision du 28/11, validée avec l'organisation du hack). Clé dans `.env` : `ANTHROPIC_API_KEY`. Jamais dans le code, jamais affichée.
- **Budget : 100 $ de crédits.** Choisis le modèle selon la tâche :
  - `claude-opus-5-5` quand la qualité du raisonnement compte : agent conseiller face au mineur, équipe rouge qui invente des attaques, réponses du superviseur avant la démo ;
  - `claude-sonnet-5-5` pour le travail courant ;
  - `claude-haiku-5-5` pour les appels fréquents et simples (alertes, résumés, tests en boucle).
  Plafonne `max_tokens`, mets en cache les réponses pendant les tests, et note le coût de chaque appel dans le journal. Préviens Wiliams si la dépense passe 50 $.
- **Sortie structurée** par appel d'outil avec un schéma JSON, puis validation déterministe. Sans clé ou en cas d'erreur, la règle déterministe s'applique.

## Environnement
- Silverscript `v1.0.2` (commit 7eb04634). Crates kaspa 2.1.0, dont `kaspa-wrpc-client`, et `kaspa-txscript` 2.2.0.
- Mac arm64 : la première compilation est longue, lance-la tout de suite.
- TN10 :
  - wRPC : le resolver par défaut (l'URL photon-10 en dur boucle sur une redirection 308) ;
  - API REST https://api-tn10.kaspa.org ;
  - explorateur https://tn10.kaspa.stream (explorer-tn10.kaspa.org est désactivé depuis le 28/11, 402 Vercel).
- Le prix vient du mainnet. Le hashrate lu par l'accumulateur est celui du réseau où il tourne.

## Pièges déjà rencontrés
- Une sortie de valeur 0 est interdite. Un UTXO de covenant recréé à chaque tour garde une vraie valeur (10 KAS), et ne paie jamais les frais : le keeper les paie depuis sa propre entrée.
- Les transactions v1 engagent leur masse de stockage (`set_mass`) : la calculer avec `MassCalculator`, sinon `WrongMass`.
- Le blue_work de TN10 est minuscule (environ 2e15) : constantes de l'accumulateur différentes du mainnet.
- Lock time : 4 ou plus. Budget par entrée : budget × 10 000 + 9 999 unités. Frais : 100 sompi par gramme.
- Les sorties de genèse passent par `populate_genesis_covenants` et ne comptent pas dans `OpAuthOutputCount`.
- Pour lire l'état d'une entrée, son script de rachat doit être dans la sigscript.
- Dans `validateOutputStateWithTemplate`, le préfixe et le suffixe sont des octets passés en témoin.
- Aucune RPC ne liste les UTXO par covenant ID : on suit nos propres txids.
- Le blue_work dépasse 64 bits : on le complète à 24 octets et on en retire les 8 octets de poids faible.
