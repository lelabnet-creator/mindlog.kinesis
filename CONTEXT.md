# Reprise de Kinesis

**Current Task** : lot 2, branche `lot-2` ; IPC-2 (MLG-777) et PRO-1 (MLG-779) sont faits, rien n'est en cours. La suite : STO-1 à 3 (MLG-773 à 775), IPC-3 (MLG-778), HYP-1 (MLG-780).

**Key Decisions**
- Compatibilité prouvée contre un vrai Hyprland 0.57.2 isolé (`kinesis_banc::Oracle`), pas contre sa documentation.
- Tout en Rust, code et docs en français, un ticket par commit, jamais de `push`.
- Fichiers temporaires dans `/run/media/jacques/EXTERN16T/tmp`, jamais `/tmp`.

**Next Steps**
- Lire `docs/BOUCLE.md` (section « Reprise », file du lot 2, écarts au journal).
- STO-1 : stockage Turso dans `kinesis-base`, schéma typé, migrations ; STO-2 et STO-3 derrière.
- S'arrêter à la fin du lot 2 : le lot 3 attend l'utilisateur.
