# Reprise de Kinesis

**Current Task** : **les lots 0-2, 3, 4 sont clos et le lot 5 roule** (branche `lot-5`, le 2026-12-26, en autonomie complète). Lot 2 à 100 % (LUA-4 fermé), lot 3 à 100 %, lot 4 à 100 % (PARITE.md), P5 mesuré (`docs/mesures.md` : Kinesis égal ou bat Hyprland sur les six chiffres, en VM relative — le métal se juge au poste), P1 attend la console de l'utilisateur. Lot 5 : DRI-1 (plan libre) et DRI-2 (zoom net) faits ; file : DRI-3→8. Puis lot 6 (VIV/ZOO). L'état exact et les instructions de reprise : `docs/BOUCLE.md` (Reprise).

**Key Decisions**
- Compatibilité prouvée contre un vrai Hyprland 0.57.2 isolé (`kinesis_banc::Oracle`), pas contre sa documentation.
- Tout en Rust, code et docs en français, un ticket par commit, jamais de `push`. Dans le code, les commentaires (y compris les doc comments) et les noms de fonctions sont en anglais.
- Fichiers temporaires dans `/run/media/jacques/EXTERN16T/tmp`, jamais `/tmp` — `cargo install` compris.
- Portails sans Hyprland : backends wlr/gtk (PRO-2), les protocoles privés d'Hyprland en dernier recours seulement (`docs/DEPENDANCES-HYPRLAND.md`).

**Next Steps**
- Dérouler la file du lot 4 (BOUCLE.md) : FEN-3, REN-1, RAN-2, PRO-3, SEC-2, AFF-5, ENT-3, REN-2, AFF-6, A11Y-1, PAR-1. Ce qui exige l'utilisateur s'écrit en écart ouvert, sans arrêter la boucle.
- Les remontées amont à faire sont listées dans `docs/BOUCLE.md` (« Ce qui attend l'utilisateur »).
