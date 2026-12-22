# Reprise de Kinesis

**Current Task** : **le lot 3 est ouvert et la boucle tourne** (branche `lot-3` depuis `lot-2`, le 2026-12-22, par zcode, sur feu vert de l'utilisateur — qui n'est plus devant l'écran : aucune question, tout se décide et se note au journal). Le lot 2 est clos (`857766a` et avant, sur `lot-2`), la passe d'anglais du code (~940 fonctions, porte verte + cargo-deny) est committée. La file du lot 3 est dans `docs/BOUCLE.md`, les tickets sont dans Plane.

**Key Decisions**
- Compatibilité prouvée contre un vrai Hyprland 0.57.2 isolé (`kinesis_banc::Oracle`), pas contre sa documentation.
- Tout en Rust, code et docs en français, un ticket par commit, jamais de `push`. Dans le code, les commentaires (y compris les doc comments) et les noms de fonctions sont en anglais.
- Fichiers temporaires dans `/run/media/jacques/EXTERN16T/tmp`, jamais `/tmp` — `cargo install` compris.
- Portails sans Hyprland : backends wlr/gtk (PRO-2), les protocoles privés d'Hyprland en dernier recours seulement (`docs/DEPENDANCES-HYPRLAND.md`).

**Next Steps**
- Dérouler la file du lot 3 (BOUCLE.md) ticket par ticket : OBS-1, AFF-2, IPC-4 (binaire `hyprctl`), ENT-1, SEC-1, PRO-2, ENT-2, SÛR-1, AFF-1, AFF-3/4, X11-1. Ce qui exige l'utilisateur (verdict NVIDIA réel d'AFF-1) s'écrit en écart ouvert, sans arrêter la boucle.
- Les remontées amont à faire sont listées dans `docs/BOUCLE.md` (« Ce qui attend l'utilisateur »).
