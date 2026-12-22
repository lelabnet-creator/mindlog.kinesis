# Reprise de Kinesis

**Current Task** : **le lot 3 est clos (12/12, branche `lot-3`), le lot 4 est ouvert** (branche `lot-4`, le 2026-12-22, par zcode, en autonomie complète — l'utilisateur n'est plus devant l'écran : tout se décide et se note au journal). La passe d'anglais du code est sur `lot-2` (`857766a`). La file du lot 4 est dans `docs/BOUCLE.md`, les tickets dans Plane. Ce qui attend l'utilisateur est listé dans BOUCLE (« Ce qui attend l'utilisateur ») : verdicts NVIDIA réels, Steam/Java, exception purity de Xwayland, notes amont P6, bascule.

**Key Decisions**
- Compatibilité prouvée contre un vrai Hyprland 0.57.2 isolé (`kinesis_banc::Oracle`), pas contre sa documentation.
- Tout en Rust, code et docs en français, un ticket par commit, jamais de `push`. Dans le code, les commentaires (y compris les doc comments) et les noms de fonctions sont en anglais.
- Fichiers temporaires dans `/run/media/jacques/EXTERN16T/tmp`, jamais `/tmp` — `cargo install` compris.
- Portails sans Hyprland : backends wlr/gtk (PRO-2), les protocoles privés d'Hyprland en dernier recours seulement (`docs/DEPENDANCES-HYPRLAND.md`).

**Next Steps**
- Dérouler la file du lot 4 (BOUCLE.md) : FEN-3, REN-1, RAN-2, PRO-3, SEC-2, AFF-5, ENT-3, REN-2, AFF-6, A11Y-1, PAR-1. Ce qui exige l'utilisateur s'écrit en écart ouvert, sans arrêter la boucle.
- Les remontées amont à faire sont listées dans `docs/BOUCLE.md` (« Ce qui attend l'utilisateur »).
