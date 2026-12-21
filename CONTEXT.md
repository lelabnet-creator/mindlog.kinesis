# Reprise de Kinesis

**Current Task** : lot 2, branche `lot-2` ; IPC-1 (MLG-776) est fait, rien n'est en cours. La suite est confiée à zcode.

**Key Decisions**
- Compatibilité prouvée contre un vrai Hyprland 0.57.2 isolé (`kinesis_banc::Oracle`), pas contre sa documentation.
- Tout en Rust, code et docs en français, un ticket par commit, jamais de `push`.
- Fichiers temporaires dans `/run/media/jacques/EXTERN16T/tmp`, jamais `/tmp`.

**Next Steps**
- Lire `docs/BOUCLE.md` (section « Reprise », file du lot 2, écarts notés au journal).
- MLG-777 (IPC-2, événements), puis PRO-1, STO-1 à 3, IPC-3 et HYP-1.
- S'arrêter à la fin du lot 2 : le lot 3 attend l'utilisateur.
