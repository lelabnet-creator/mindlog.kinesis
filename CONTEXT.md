# Reprise de Kinesis

**Current Task** : **le lot 4 est en cours** (branche `lot-4`, dernier commit `def2b08` = FEN-3 ; le lot 3 est clos 12/12 sur `lot-3` ; la passe d'anglais du code est sur `lot-2`, `857766a`). L'état exact et les instructions de reprise sont en tête de `docs/BOUCLE.md` (section Reprise) — LÀ COMME PARTOUT : tout se décide et se note au journal, l'utilisateur n'est plus devant l'écran.
**En vol à la sauvegarde** : un agent travaille sur REN-1 (décor) — l'arbre porte son travail non committé, ne pas le committer au hasard ; un bac de démo tourne depuis le worktree `$TMPDIR/demo-lot3` avec hyprdesk dedans (pour l'utilisateur).

**Key Decisions**
- Compatibilité prouvée contre un vrai Hyprland 0.57.2 isolé (`kinesis_banc::Oracle`), pas contre sa documentation.
- Tout en Rust, code et docs en français, un ticket par commit, jamais de `push`. Dans le code, les commentaires (y compris les doc comments) et les noms de fonctions sont en anglais.
- Fichiers temporaires dans `/run/media/jacques/EXTERN16T/tmp`, jamais `/tmp` — `cargo install` compris.
- Portails sans Hyprland : backends wlr/gtk (PRO-2), les protocoles privés d'Hyprland en dernier recours seulement (`docs/DEPENDANCES-HYPRLAND.md`).

**Next Steps**
- Dérouler la file du lot 4 (BOUCLE.md) : FEN-3, REN-1, RAN-2, PRO-3, SEC-2, AFF-5, ENT-3, REN-2, AFF-6, A11Y-1, PAR-1. Ce qui exige l'utilisateur s'écrit en écart ouvert, sans arrêter la boucle.
- Les remontées amont à faire sont listées dans `docs/BOUCLE.md` (« Ce qui attend l'utilisateur »).
