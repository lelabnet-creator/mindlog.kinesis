# Reprise de Kinesis

**Current Task** : **le lot 2 est fini** (branche `lot-2`, le 2026-12-21, par zcode) — IPC-2, PRO-1, STO-1 à 3, IPC-3 et HYP-1 y sont faits, chacun committé avec sa porte verte. Le lot 3 attend l'utilisateur.

**Key Decisions**
- Compatibilité prouvée contre un vrai Hyprland 0.57.2 isolé (`kinesis_banc::Oracle`), pas contre sa documentation.
- Tout en Rust, code et docs en français, un ticket par commit, jamais de `push`.
- Fichiers temporaires dans `/run/media/jacques/EXTERN16T/tmp`, jamais `/tmp`.

**Next Steps**
- Feu vert de l'utilisateur pour le lot 3 (session DRM, plusieurs écrans, XWayland, capture) : ouvrir les tickets de son module.
- HYP-1 au-delà de la démonstration : le plein usage de hyprdesk attend les portails et le bus de session du lot 3.
- Les remontées amont à faire sont listées dans `docs/BOUCLE.md` (« Ce qui attend l'utilisateur »).
