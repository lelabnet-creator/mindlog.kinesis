# Reprise de Kinesis

**Current Task** : **les lots 0 à 4 sont clos** (branches `lot-2`, `lot-3`, `lot-4` — le 2026-12-26, en autonomie complète). Lot 4 : 11/11 tickets faits, chacun committé avec sa porte verte, `docs/PARITE.md` clos (PAR-1 : plus aucune ligne « à faire » sans décision). Restent lots 5 (DRI-*) et 6 (VIV/ZOO) — ouverts ensuite. Ce qui attend l'utilisateur est listé dans BOUCLE (« Ce qui attend l'utilisateur ») : verdicts NVIDIA, écran HDR, Orca au poste, Steam/Java, purity Xwayland, notes amont P6, bascule.

**Key Decisions**
- Compatibilité prouvée contre un vrai Hyprland 0.57.2 isolé (`kinesis_banc::Oracle`), pas contre sa documentation.
- Tout en Rust, code et docs en français, un ticket par commit, jamais de `push`. Dans le code, les commentaires (y compris les doc comments) et les noms de fonctions sont en anglais.
- Fichiers temporaires dans `/run/media/jacques/EXTERN16T/tmp`, jamais `/tmp` — `cargo install` compris.
- Portails sans Hyprland : backends wlr/gtk (PRO-2), les protocoles privés d'Hyprland en dernier recours seulement (`docs/DEPENDANCES-HYPRLAND.md`).

**Next Steps**
- Dérouler la file du lot 4 (BOUCLE.md) : FEN-3, REN-1, RAN-2, PRO-3, SEC-2, AFF-5, ENT-3, REN-2, AFF-6, A11Y-1, PAR-1. Ce qui exige l'utilisateur s'écrit en écart ouvert, sans arrêter la boucle.
- Les remontées amont à faire sont listées dans `docs/BOUCLE.md` (« Ce qui attend l'utilisateur »).
