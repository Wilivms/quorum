2026-11-28 Repo public `quorum` créé au démarrage du hack ; la conception reste dans `../quorum-reference-v70/`, aucun code de la référence n'est copié.
2026-11-28 Silverscript v1.0.2 (commit 7eb04634) cloné à côté du repo, hors dépôt, et compilé une seule fois à la fois.
2026-11-28 Notre enveloppe d'oracle s'appelle `QRM1` ; KCC-1 désigne le standard officiel Kaspa.
2026-11-28 Envois sur TN10 : accord permanent de Wiliams, à condition de vérifier le réseau testnet-10, de refuser le mainnet, de noter chaque transaction dans out/testnet_txids.json, et de ne jamais afficher ni commiter une clé.
2026-11-28 Moteur TestConsensus vérifié sur ce Mac avec le test consensus_time_tests de Silverscript (1 réussi).
2026-11-28 Treize clés générées dans .env (DEPLOYER, MINER, KEEPER, ANCHOR, ORACLE_KEY_1 à 7, SENIOR, JUNIOR) par crates/quorum-tx (bin keygen), sans affichage.
2026-11-28 wRPC : l'URL photon-10 en dur boucle sur une redirection 308, on passe par le resolver par défaut (TN10_WRPC dans l'environnement pour forcer un nœud).
2026-11-28 Transactions en version 1 (compute budget par entrée, 10), frais fixes de 0,01 KAS pour une entrée et deux sorties avec payload ; acceptées par TN10.
2026-11-28 G1 validé : première ancre TN10 acceptée, 7a9bab2a4c3e8be907da715c8019aaa7c9cbc0714aa9b5e3f211dd4f623f3255 (100 KAS vers ANCHOR, payload « QRM1 G1 anchor »).
2026-11-28 wRPC : l'URL photon-10 en dur boucle sur une redirection 308, on passe par le resolver par défaut (TN10_WRPC dans l'environnement pour forcer un nœud).
2026-11-28 Transactions en version 1 (compute budget par entrée, 10), frais fixes de 0,01 KAS pour une entrée et deux sorties avec payload ; acceptées par TN10.
2026-11-28 G1 validé : première ancre TN10 acceptée, 7a9bab2a4c3e8be907da715c8019aaa7c9cbc0714aa9b5e3f211dd4f623f3255 (100 KAS vers ANCHOR, payload « QRM1 G1 anchor »).
2026-11-28 Données retéléchargées le jour même : 1 348 jours de prix Gate.io (2023-03-21 à 2026-11-27) et 1 804 jours de hashrate api.kaspa.org. Trois jours de hashrate manquent à la source (2023-05-21, 2025-04-12, 2025-11-18) : interpolés en log, dit dans le code.
2026-11-28 H calculé depuis l'émission (440 KAS/s à partir du 07/05/2022, divisée par 2 chaque année) divisée par le hashrate : 1,9445 KAS par bloc, comme le nœud le 28/11 (test à 0,5 %).
2026-11-28 Agent de prix réécrit : plafond solveur du gain de 1 %/mois du coffre, calculé sur l'historique (fenêtres de même régime) et sur un modèle à sauts ; on publie le plus bas. Aujourd'hui plancher 80 %, plafond 115,6 % (historique), 126,6 % (modèle). Le put n'a jamais dépassé 0,29 × H de collatéral sur l'historique.
