# Reprise de Kinesis

**Current Task** : **le lot 2 est fini** (branche `lot-2`, le 2026-12-21, par zcode) — IPC-2, PRO-1, STO-1 à 3, IPC-3 et HYP-1 y sont faits, chacun committé avec sa porte verte. HYP-1 au complet : hyprdesk non modifié se dessine dans Kinesis (fond, coin, barre, assistant) et reçoit la souris et le clavier. Le lot 3 attend l'utilisateur.

**Key Decisions**
- Compatibilité prouvée contre un vrai Hyprland 0.57.2 isolé (`kinesis_banc::Oracle`), pas contre sa documentation.
- Tout en Rust, code et docs en français, un ticket par commit, jamais de `push`. Dans le code, les commentaires (y compris les doc comments) et les noms de fonctions sont en anglais.
- Fichiers temporaires dans `/run/media/jacques/EXTERN16T/tmp`, jamais `/tmp`.

**Next Steps**
- Feu vert de l'utilisateur pour le lot 3 (session DRM, plusieurs écrans, XWayland, capture) : ouvrir les tickets de son module. Le plein usage de hyprdesk (notifications, lanceur, réglages) y attendra le bus de session et les portails.
- **S'en passer des dernières dépendances à Hyprland** — inventaire et chemin d'élimination dans `docs/DEPENDANCES-HYPRLAND.md` : le binaire `hyprctl` à fournir (ticket lot 3), les portails sans `xdg-desktop-portal-hyprland` (PRO-2, lot 3), l'entrée de session de Kinesis.
- Les remontées amont à faire sont listées dans `docs/BOUCLE.md` (« Ce qui attend l'utilisateur »).
