# Reprise de Kinesis

**Current Task** : le lot 5 est codé (branche `lot-5`, le 2026-12-26) : DRI-1 (plan libre), DRI-2 (zoom net), DRI-3 (aimantation en grappes), DRI-4 (favoris de lieu), DRI-5 (fenêtres en veille), DRI-6 (retour de session), DRI-7 (widgets) et DRI-8 (bords et coins) faits. Le lot 6 roule sur `lot-6` : VIV-1, QUO-19, QUO-3, QUO-4, QUO-6, QUO-21, QUO-13, QUO-16, QUO-20, QUO-22, QUO-7, QUO-5, QUO-8 à QUO-12, QUO-23, VIV-2, VIV-3, ZOO-1, ZOO-2, QUO-17, QUO-18, QUO-24, QUO-25, QUO-26, QUO-27 à QUO-31, ESSAI-5, ESSAI-6 et ESSAI-8 faits (QUO-16 : l'essai final attend l'utilisateur, cahier G4). Côté code, reste QUO-32 (les événements des fenêtres appellent le Lua) ; QUO-1, QUO-14 et QUO-15 attendent le poste de l'utilisateur. kinesis_desktop se branche sur `kinesis.db` depuis son dépôt (REGLAGES-PROG.6) ; les messages sont dans `docs/KINESIS-DB.md`. Les lots 0-4 sont clos, P5 mesuré ; P1 attend la console de l'utilisateur. État exact : `docs/BOUCLE.md` (Reprise).

**Key Decisions**
- Compatibilité prouvée contre un vrai Hyprland 0.57.2 isolé (`kinesis_banc::Oracle`), pas contre sa documentation.
- Tout en Rust, code et docs en français, un ticket par commit, jamais de `push`. Dans le code, les commentaires (y compris les doc comments) et les noms de fonctions sont en anglais ; de même tout nom public (commandes, options, réglages, champs du socket, variables), par `serde(rename)`.
- Fichiers temporaires dans `/run/media/jacques/Jacques_Files/tmp/kinesis` (NVMe ; `EXTERN16T` en secours), jamais `/tmp` — `cargo install` compris.
- Portails sans Hyprland : backends wlr/gtk (PRO-2), les protocoles privés d'Hyprland en dernier recours seulement (`docs/DEPENDANCES-HYPRLAND.md`).

**Next Steps**
- Dérouler la file du quotidien puis le lot 6 (BOUCLE.md) ; chaque ticket ajoute sa scène à `docs/CAHIER-DE-TESTS.md` (`cargo xtask demo`). Ce qui exige l'utilisateur s'écrit en écart ouvert, sans arrêter la boucle.
- Les remontées amont à faire sont listées dans `docs/BOUCLE.md` (« Ce qui attend l'utilisateur »).
