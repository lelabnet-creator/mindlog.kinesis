# Reprise de Kinesis

**Current Task** : **pause — DRI-3 en vol, non committé dans l'arbre** (branche `lot-5`, le 2026-12-26 ; l'utilisateur reprend avec un autre agent). Les lots 0-4 sont clos (P1 attend la console de l'utilisateur), P5 mesuré (`docs/mesures.md` : Kinesis égal ou bat Hyprland sur les six chiffres), DRI-1 (plan libre) et DRI-2 (zoom net) faits et committés. DRI-3 (aimantation en grappes) : noyau écrit et vert au core (10/10), câblage config fait, l'arbre compile ; l'essai banc échoue à sa première attente (« a et b flottantes à leur boîte ») — à finir : essai vert, porte entière, carnets, commit (voir `docs/BOUCLE.md`, Reprise). Puis DRI-4→8, puis lot 6 (VIV/ZOO).

**Key Decisions**
- Compatibilité prouvée contre un vrai Hyprland 0.57.2 isolé (`kinesis_banc::Oracle`), pas contre sa documentation.
- Tout en Rust, code et docs en français, un ticket par commit, jamais de `push`. Dans le code, les commentaires (y compris les doc comments) et les noms de fonctions sont en anglais.
- Fichiers temporaires dans `/run/media/jacques/EXTERN16T/tmp`, jamais `/tmp` — `cargo install` compris.
- Portails sans Hyprland : backends wlr/gtk (PRO-2), les protocoles privés d'Hyprland en dernier recours seulement (`docs/DEPENDANCES-HYPRLAND.md`).

**Next Steps**
- Dérouler la file du lot 4 (BOUCLE.md) : FEN-3, REN-1, RAN-2, PRO-3, SEC-2, AFF-5, ENT-3, REN-2, AFF-6, A11Y-1, PAR-1. Ce qui exige l'utilisateur s'écrit en écart ouvert, sans arrêter la boucle.
- Les remontées amont à faire sont listées dans `docs/BOUCLE.md` (« Ce qui attend l'utilisateur »).
