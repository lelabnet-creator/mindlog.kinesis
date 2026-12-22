# La boucle de réalisation

Un tour réalise **un ticket**, du code au commit. Les attendus et leurs critères sont dans [ATTENDUS.md](ATTENDUS.md) ; ce fichier dit comment avancer et où on en est.

## Un tour

1. Prendre le premier ticket ouvert de la file ci-dessous dont les dépendances sont faites.
2. Le réaliser avec le moins de code possible. Un critère « Fait quand » devient un test ou une vérification rejouable.
3. Passer `scripts/verifier.sh`, puis vérifier dans le bac à sable (`cargo xtask sandbox`, `msg`, `capture`) et regarder la capture.
4. Commiter sur la branche du lot, en citant le ticket.
5. Noter l'avancement ici : résultat, mesures, ce qui manque. Avancer l'état du ticket dans Plane.
6. Enchaîner. Deux échecs de suite sur le même point : écrire le blocage ici et passer au ticket suivant.

## Reprise

**Le lot 3 est ouvert** (le 2026-12-22, par zcode, sur feu vert de l'utilisateur) : branche `lot-3` partie de `lot-2`, les douze tickets sont créés dans Plane, la boucle tourne — un ticket par commit, en autonomie complète, l'utilisateur n'étant plus devant l'écran. Avant d'ouvrir : la passe d'anglais du code est terminée et committée sur `lot-2` (`857766a`, ~940 fonctions, porte verte), et `cargo deny` est installé — l'écart de BAS-1 est fermé, la porte vérifie désormais licences, failles, doublons et sources.

- **Fichiers temporaires :** `export TMPDIR=/run/media/jacques/EXTERN16T/tmp/kinesis`, jamais `/tmp` — `cargo install` aussi (il prend un dossier dans `TMPDIR`).
- **Porte :** `scripts/verifier.sh` — fmt, clippy `-D warnings`, tous les essais, purity, et `cargo deny` (advisories, bans, licenses, sources). Un seul groupe d'essais : `cargo test -p kinesis --test essais hyprctl`.
- **Sources d'Hyprland 0.57.2 :** tout le dépôt est cloné en shallow dans `$TMPDIR/hyprland-git` (commit de la 0.57.2) ; les extraits lus par Claude sont dans `$TMPDIR/ipc-src/`.

## Limites

- Aucun `push`, aucune publication, aucune installation de paquet système.
- Jamais le démon hyprdesk, la configuration Hyprland ni la session de l'utilisateur : lecture seule. Le bac s'ouvre peu de temps et se referme après chaque essai.
- Dans `LeLab-infra`, seul `backlogs/mlg-kinesis.json` change, sans commit : une autre session y travaille.
- Rien de déclaré fait sans l'avoir vu marcher. Un écart au critère s'écrit tel quel.
- Dans le code, les commentaires (y compris les doc comments) et les noms de fonctions sont en anglais ; le reste des identifiants, les docs et les commits restent en français.

## Ce qui attend l'utilisateur

- **AFF-1, verdict final :** `Ctrl + Alt + F3`, se connecter, `cargo xtask session` sur la vraie carte NVIDIA. Tout le reste d'AFF-1 se vérifie dans la machine virtuelle sans toi.
- **HYP-1, au-delà de la démonstration :** hyprdesk démarre et dessine sa barre dans Kinesis, mais son plein usage (lanceur, notifications, réglages) suppose les portails et le bus de session du lot 3 (PRO-2, SEC-1) ; dans le banc, ce qui lui manque se dégrade dans son journal.
- **P1 (MLG-751) :** Ctrl + Alt + F3, se connecter, `cargo xtask session`. L'essai s'arrête seul après 30 secondes ; le journal est dans `target/session.log`.
- **P5 (MLG-755) :** des mesures sur la vraie session, dont la mise en veille.
- **hyprdesk, règles du voile :** `src/voile.rs:192` écrit `no_border = true`, un champ que Hyprland 0.57.2 refuse. La règle entière est donc rejetée, avec une simple trace de débogage. `border_size = 0` est accepté. Rien n'a été changé dans hyprdesk.
- **Turso (MLG-758) :** signaler en amont les trois défauts contournés, décrits dans le journal.
- **`luna-core` (MLG-757) :** signaler en amont le crochet perdu par une coroutine qui en lance une autre (`resume_coro` ne sauve pas `hook`).
- **`luna-core`, quatre expressions mal traduites (MLG-772) :** à signaler en amont, corrigées dans `crates/luna-core`. Voir le journal.
- **`Hyprland --verify-config` (MLG-772) :** la version 0.57.2 s'arrête sur une erreur de segmentation pour toute configuration Lua, même vide. À signaler en amont.
- **Sensation du déplacement :** elle ne se juge qu'à la main.

## File du lot 3

Branche `lot-3`, partie de `lot-2`. Démonstration : une journée de travail complète dans Kinesis. Les dépendances à Hyprland restantes s'éteignent ce lot (`docs/DEPENDANCES-HYPRLAND.md`) : le binaire `hyprctl` fourni par Kinesis, les portails sans `xdg-desktop-portal-hyprland`. L'ordre de la boucle suit la file, du moins dépendant au plus.

| Ticket | Attendu | État |
|---|---|---|
| OBS-1 | diagnostic en une commande (`kinesis doctor`) | à faire |
| AFF-2 | moniteurs multiples, échelle fractionnaire, rotation, hot-plug | à faire |
| IPC-4 | binaire `hyprctl` compatible — hyprdesk tourne sans celui d'Hyprland | à faire |
| ENT-1 | entrées : evdev, dispositions, pavé tactile, gestes (dépend d'AFF-1) | à faire |
| SEC-1 | verrouillage sûr : plantage = écran masqué | à faire |
| PRO-2 | capture (`screencopy`, `image-copy-capture`) et portails wlr/gtk | à faire |
| ENT-2 | saisie de texte (`text-input`, `input-method`, fcitx5) | à faire |
| SÛR-1 | secours : surveillance, trace, retour Hyprland (dépend d'AFF-1) | à faire |
| AFF-1 | session DRM : veille, consoles, écran de connexion ; verdict NVIDIA réel à l'utilisateur | à faire |
| AFF-3 | `drm-syncobj`, sans scintillement (dépend d'AFF-1) | à faire |
| AFF-4 | affichage direct du plein écran (dépend d'AFF-1) | à faire |
| X11-1 | XWayland : Steam, Java, presse-papiers (dépend d'AFF-1) | à faire |

## File du lot 2

Branche `lot-2`, partie de `lot-1`. Démonstration : hyprdesk complet, non modifié, dans Kinesis.

| Ticket | Attendu | État |
|---|---|---|
| MLG-768 | LUA-1 moteur | fait : `kinesis.lua`, `types/kinesis.meta.lua`, `crates/kinesis-config/src/moteur.rs` |
| MLG-771 | LUA-4 niveau 1 de `hl.*` | sa part est faite, critère pas encore atteint : 21 appels de ta configuration attendent AFF-2, ENT-1, FEN-3, REN-1 et SEC-1 ; `layer_rule` est servi (PRO-1) |
| MLG-769 | LUA-2 rechargement | fait : 10 à 17 ms, faute affichée dans la vue, `tests/essais/configuration.rs` |
| MLG-770 | LUA-3 bac à sable | fait : un rappel est coupé à 5 ms, une relecture ne retient aucune image ; `kinesis-config/tests/moteur.rs`, `tests/essais/configuration.rs` |
| MLG-772 | LUA-5 `kinesis check` | fait : même verdict qu'Hyprland sur 17 226 appels, `tests/essais/verification.rs` |
| MLG-776 | IPC-1 requêtes Hyprland | fait : mêmes réponses qu'Hyprland, `crates/kinesis/src/hyprctl.rs`, `tests/essais/hyprctl.rs` |
| MLG-777 | IPC-2 événements Hyprland | fait : mêmes suites qu'Hyprland sur `evenements` et `tuiles`, `tests/essais/evenements.rs` |
| MLG-779 | PRO-1 protocoles du bureau | fait : chacun des 15 a un client, `tests/essais/protocoles.rs` |
| MLG-773 | STO-1 stockage | fait : la base vit dans le compositeur, coupures essayées, `tests/essais/stockage.rs` |
| MLG-774 | STO-2 historique | fait : qui, quand, ancienne et nouvelle ; l'annulation passe par l'IPC, `tests/essais/stockage.rs` |
| MLG-775 | STO-3 texte | fait : export et import par l'IPC, aller-retour à l'octet, `tests/essais/stockage.rs` |
| MLG-778 | IPC-3 IPC natif | fait : la vue s'abonne et suit la caméra, `tests/essais/abonnement.rs` |
| MLG-780 | HYP-1 hyprdesk | fait : hyprdesk non modifié, ses 4 couches se dessinent (barre comprise), la souris et le clavier passent aux couches comme aux fenêtres, sa liste d'essais passe ; `tests/essais/hyprdesk.rs` |

## File du lot 1

Terminé le 2026-12-21. Branche `lot-1`. Démonstration : trois écrans virtuels, de vraies applications, la navigation au clavier.

| Ticket | Attendu | État |
|---|---|---|
| MLG-759 | BAS-2 compositeur en fenêtre | fait : kitty, GTK 4, Qt 6 et Firefox, dans `tests/essais/applications.rs` |
| MLG-760 | ECR-1 cases | fait : propriété essayée sur 100 suites de 300 gestes au hasard, `kinesis-core/tests/monde.rs` |
| MLG-764 | RAN-1 tuiles | fait : `dwindle` et `master` égaux à Hyprland au pixel, `tests/essais/rangement.rs` |
| MLG-765 | FEN-1 états | fait : `rangement.rs` contre Hyprland, `navigation.rs` dans le compositeur |
| MLG-763 | ECR-4 navigation | fait : trois écrans sans souris, `tests/essais/navigation.rs` |
| MLG-762 | ECR-3 caméra | fait à la souris ; les gestes du pavé tactile viendront avec la session réelle |
| MLG-761 | ECR-2 taille | fait : `tests/essais/nettete.rs`, échelles 1, 1,25 et 1,5. Deux moniteurs à la fois : AFF-2 |
| MLG-766 | FEN-2 dialogues et menus | fait : sélecteurs et listes GTK 4 et Qt 6, `tests/essais/dialogues.rs` |

## File du lot 0

| Ticket | Attendu | État |
|---|---|---|
| MLG-743 | BAS-1 dépôt et contrôles | fait, sauf `cargo deny` (non installé) |
| MLG-744 | SBX-1 bac en fenêtre | fait : terminal en 0,7 s |
| MLG-745 | SBX-2 isolation | fait, par l'environnement seulement |
| MLG-746 | SBX-3 relance automatique | fait : 3,5 s |
| MLG-747 | SBX-4 réglage à chaud | fait : `reglages.toml`, relu en 0,2 s au plus |
| MLG-748 | SBX-5 captures et pilotage | fait : `tests/essais/espace.rs` compare à `tests/references/` |
| MLG-757 | P7 Lua en Rust pur | fait : `luna-core`, même résultat que le Lua officiel |
| MLG-752 | P2 configuration Hyprland chargée | fait : `kinesis check` |
| MLG-756 | P6 Smithay sans C | fait pour la fenêtre : `cargo xtask purity` passe et bloque. `libinput`, `libseat` et `libudev` seront remplacées avec la session réelle (P1) |
| MLG-758 | P8 Turso Database | fait : `crates/kinesis-base`. Reste à signaler les défauts à Turso (publication : à toi) |
| MLG-753 | P3 Hyprland comme oracle | fait : `crates/kinesis-banc`, scénarios et traces dans `essais/` |
| MLG-750 | SBX-7 côte à côte | fait : `cargo xtask comparer [SCENARIO]` |
| MLG-754 | P4 état du HDR | fait : GLES seul, voir `docs/HDR.md` |
| MLG-749 | SBX-6 machine virtuelle | fait : `cargo xtask vm`, 1,4 s |
| MLG-751 | P1 session DRM sur NVIDIA | prêt à essayer : `cargo xtask session` depuis une console (Ctrl + Alt + F3) ; attend l'utilisateur |
| MLG-755 | P5 mesures de référence | attend l'utilisateur |

## Journal

- **2026-12-21 — socle.** Bac à sable, cases, caméra, pilotage. Il reste deux liens C : `libxkbcommon` et `libdl` (par `winit`).
- **2026-12-21 — réglage à chaud et banc d'essai.** Kinesis tourne aussi sans fenêtre (`--sans-fenetre 1280x800`) : sept essais avec un vrai client Wayland en 2,2 s, sans rien ouvrir à l'écran. Une image de référence garde le rendu. Au repos, aucune image n'est rendue en une seconde.
- **2026-12-21 — Lua, repérage.** Hyprland 0.57.2 embarque Lua 5.5 : `piccolo` ne vise pas cette version. Candidats en Rust pur : `luna-core` 4.0.3 (aucune dépendance) et `luars` 0.26.3. La configuration de l'utilisateur, relevée sous le Lua officiel, fait appel à 19 fonctions `hl.*` ; aucun moteur n'y a encore été comparé.
- **2026-12-21 — clavier en Rust pur.** `crates/xkbcommon` remplace la bibliothèque C sans modifier Smithay (`[patch.crates-io]`) : `kbvm` compile les dispositions, notre code suit les touches. L'essai `oracle` compare au vrai `libxkbcommon` 1.13.3 : 12 dispositions, tous les symboles, 1 080 séquences de frappe au hasard, loquets compris, sans écart. Écart accepté : les modificateurs virtuels non liés (`Hyper`, `ScrollLock`) reçoivent un autre bit que dans l'original, sans effet pour les clients. Vérifié dans kitty en `fr(oss)` : `é à A @ €`.
- **2026-12-21 — espace temporaire.** `/tmp` a un quota : les gros fichiers d'essai vont dans `/run/media/jacques/EXTERN16T/tmp/kinesis` (`TMPDIR`).
- **2026-12-21 — fenêtre sans `winit`.** `hote.rs` est notre propre client Wayland : images partagées par dmabuf, trois tampons, disposition de clavier reprise de la session hôte. 122 paquets au lieu de 175, plus aucun lien C hors du système. La pureté est devenue bloquante dans `scripts/verifier.sh`.
- **2026-12-21 — souris.** Glisse, élan, aimantation et clic sont essayés pour la première fois, par IPC. Défaut trouvé et corrigé : après une pause, un frémissement relançait la vue. Kinesis s'essaie aussi dans Kinesis, sans rien ouvrir à l'écran.
- **2026-12-21 — base Turso.** `crates/kinesis-base`, sur `turso_core` 0.8.4 en Rust pur. 40 arrêts brutaux par essai, 60 journaux coupés ou abîmés, 4 fils qui écrivent ensemble, migrations dont une qui échoue : rien de validé n'est perdu, et `sqlite3` relit chaque fichier. Au relevé `strace`, les 185 validations annoncées suivaient toutes une synchronisation du journal. Une vraie coupure de courant n'a pas été essayée.
- **Défauts de Turso contournés, à signaler en amont :** la version 0.8.4 ne compile pas sans `json` ni `uuid` ; un fil qui écrit peut rester bloqué par les autres jusqu'à `Busy` malgré 5 s d'attente (file d'attente ajoutée chez nous) ; un arrêt brutal laisse un fichier temporaire (gardé en mémoire).
- **Pureté : contrôle élargi.** Il ne regardait que les paquets de `crates/kinesis`. Il couvre maintenant tout l'espace de travail : 242 paquets, aucune exception. Les 122 annoncés plus haut ne comptaient que Kinesis.
- **2026-12-21 — Hyprland pour oracle.** Hyprland 0.57.2 tourne dans un Kinesis sans fenêtre, enfermé par `bwrap` : ni carte d'affichage, ni bus D-Bus, ni réseau, ni dossier personnel. Deux scénarios (`tuiles`, `espaces`) sont joués deux fois à chaque essai et comparés à la trace gardée. Pour accepter une nouvelle trace, après une mise à jour d'Hyprland par exemple : `KINESIS_ACCEPTER=1 cargo test -p kinesis --test essais oracle`.
- **Trouvé par l'oracle :** Kinesis n'offrait que `wl_compositor` 5, aquamarine exige la 6. Corrigé.
- **2026-12-21 — côte à côte.** `cargo xtask comparer tuiles` ouvre Kinesis et Hyprland, joue le même scénario dans les deux et écrit la place des fenêtres. Kinesis n'en comprend encore que l'ouverture et la fermeture : les commandes `hl.*` arrivent avec Lua. Essayé dans un hôte sans fenêtre, pas encore dans la session réelle.
- **2026-12-21 — HDR : GLES suffit.** Un essai garde des lumières au-delà du blanc sur la RTX 3070. Aucun des trois écrans d'ici n'est HDR : AFF-6 ne pourra pas être vérifié sans en brancher un. Détail dans `docs/HDR.md`.
- **2026-12-21 — session complète, dans une machine virtuelle.** `cargo xtask vm` démarre en 1,4 s sur le noyau de l'hôte, sans rien installer ni télécharger. Kinesis (`--session`) y est seul maître de l'écran (DRM), du clavier et de la souris (evdev), et dessine son curseur. À chaque vérification, l'écran de la machine est photographié et comparé au pixel, un mot est frappé au clavier du matériel, la vue est glissée à la souris.
- **Sans `libgbm`, `libinput` ni `libudev`.** Les textures GL vont droit à l'écran ; une carte qui ne le permet pas reçoit une copie. Les deux chemins sont essayés.
- **2026-12-21 — `logind` et changement de console.** Kinesis tourne en simple utilisateur : `logind` lui prête l'écran et les claviers. Dans la machine virtuelle, sous un vrai systemd, il part deux fois sur une autre console et revient, image exacte et clavier vivant. Défaut trouvé et corrigé : au retour, plus aucune image ne partait.
- **Reste pour la session réelle :** la carte NVIDIA (P1), le branchement à chaud, plusieurs écrans, la veille.
- **2026-12-21 — Lua en Rust : `luna-core` 4.0.3.** Il passe les 31 fichiers joués de la suite officielle de Lua 5.5.1 (mode portable) ; `luars` 0.26.3 en rate 11. Sur la vraie configuration, il donne exactement le résultat du Lua officiel, et un essai le revérifie. `piccolo` n'a pas été essayé : la suite le rendait inutile.
- **2026-12-21 — configuration Hyprland lue.** `kinesis check` la joue en 8 ms, sans rien exécuter, et liste ce qui manque : 157 appels, 20 noms, tous à faire ; c'est le niveau 1 de LUA-4. Les 100 noms acceptés sont comparés à ceux du vrai Hyprland.
- **Limite de temps (2 s) et de mémoire :** elle tient contre `pcall` et les coroutines imbriquées. Trois écarts de `luna` contournés dans `prelude.lua`. Une seule instruction très longue (un énorme `string.rep`, un motif coûteux) n'est pas coupée : à reprendre pour LUA-3, qui demande 5 ms.
- **2026-12-21 — vraies applications (lot 1).** kitty, GTK 4, Qt 6 et Firefox s'affichent et reçoivent la frappe, en 2,4 s pour les quatre. Elles tournent enfermées (`kinesis_banc::enfermer`) : lancées telles quelles, elles parleraient par D-Bus à la session de l'utilisateur. `KINESIS_CAPTURES=dossier` garde une image de chacune.
- **2026-12-21 — rangement égal à Hyprland.** `kinesis-core` place les fenêtres sans rien savoir de Wayland. Des duels jouent les mêmes gestes au hasard dans Hyprland et dans le modèle, et comparent après chacun : 24 tirages de 30 gestes pour chaque rangement, tous les réglages tirés au sort, aucun écart. `KINESIS_TIRAGES=24` rejoue cette mesure ; la porte en joue 3.
- **Écarts voulus avec Hyprland :** sous un plein écran, Kinesis garde les tuiles cachées à jour (Hyprland les laisse périmées) ; un écran trop petit donne une taille nulle et non négative. Le redimensionnement par un coin, à la souris, n'est pas encore comparé à Hyprland.
- **2026-12-21 — le plan dans le compositeur.** Une nouvelle fenêtre se range, un dialogue ou une fenêtre à taille unique flotte. Avec `Alt`, dans `kinesis.lua` depuis LUA-4 : flèches (aller), `Maj` + flèches (déplacer), `Ctrl` + flèches (agrandir), chiffres (écran), `V` flotter, `F` plein écran, `M` maximiser, `P` épingler, `C` centrer, `J` changer le sens.
- **À juger à la main :** les flèches sautent les écrans vides ; on va dans un écran vide par son numéro.
- **Défauts trouvés et corrigés :** la souris Wayland partait du coin alors que le curseur s'affichait au milieu ; elle ne suivait pas la vue ; `new_toplevel` activait une fenêtre avant qu'elle ne montre quoi que ce soit.
- **2026-12-21 — net au pixel.** Un Kinesis imbriqué apparaît dans son hôte exactement tel qu'il s'est dessiné, sans tolérance, à trois échelles. La vue se cale sur les pixels de l'écran, pas sur les pixels logiques. `case = [1920, 1080]` dans `reglages.toml` fixe la taille des écrans virtuels.
- **2026-12-21 — dialogues et menus.** Le sélecteur de fichiers de GTK 4 et celui de Qt 6 s'ouvrent centrés sur leur parent, dans l'écran de celui-ci, sans que la vue bouge ; trop larges, ils sont ramenés dans l'écran, bordure comprise. Un menu ouvert au ras du bord se replie, prend le clavier, et un clic ailleurs le ferme. Un dialogue ouvert sur un plein écran se voit : avant, il restait caché en tenant le clavier.
- **2026-12-21 — configuration en Lua.** `kinesis.lua` remplace `reglages.toml`. Le moteur reste en vie : il garde les fonctions de la configuration et les rejoue (0,14 ms par rappel). Chaque appel est remis aussitôt au compositeur, donc `hl.get_active_window()` voit l'effet du `dispatch` d'avant. `kinesis.config` change tout réglage, `kinesis.get_config` le relit, et une faute nomme le réglage, le fichier et la ligne. `kinesis --types` donne le fichier de types pour l'éditeur ; un essai vérifie qu'il décrit chaque réglage. Il n'a pas été essayé dans `lua-language-server`, absent d'ici.
- **Kinesis ne lit pas `~/.config/hypr` de lui-même :** il faut la nommer par `KINESIS_CONFIG`. Lancée dans le bac, elle ouvrirait un second hyprdesk.
- **2026-12-21 — rechargement.** `inotify` surveille les dossiers de tous les fichiers lus, modules et cibles des liens compris ; un éditeur qui remplace le fichier est vu aussi. De l'enregistrement à l'image, 10 à 17 ms. Une faute s'affiche en haut de la vue avec le fichier et la ligne, et l'ancienne configuration reste. Le texte vient de `noto-sans-mono-bitmap` (Rust pur, MIT).
- **Limites :** si `~/.config/kinesis` n'existe pas au démarrage, sa création n'est pas vue.
- **2026-12-21 — `hl.*` prend effet (LUA-4, première étape).** Les raccourcis ne sont plus dans le Rust : `kinesis.lua` les déclare. Ta configuration Hyprland : 157 appels, aucune faute, 61 raccourcis posés, 22 appels sans effet pour l'instant, chacun avec son ticket (`kinesis check`).
- **Raccourcis comparés à Hyprland 0.57.2 :** 160 duels sur 160, 20 raccourcis et 120 frappes au hasard chacun, en disposition française. Le duel a trouvé des règles non documentées : une touche tenue fait taire ses raccourcis quand une autre s'enfonce, un relâchement se juge sur les modificateurs et le sous-mode de l'appui, `SUPER + SUPER_L` et `SUPER_L` sont la même chose. Elles sont dans `crates/kinesis/src/raccourcis.rs`.
- **Limites des duels :** ils comparent les raccourcis joués, pas ce que le client reçoit. Souris, molette, répétition et `catchall` n'ont que des essais à nous. Raccourcis à plusieurs touches, `long_press`, `click`, `drag`, `transparent`, `device` : reconnus, sans effet (ENT-1).
- **2026-12-21 — règles de fenêtres et d'écrans (LUA-4, seconde étape).** `hl.window_rule`, `hl.workspace_rule`, les règles d'un `exec_cmd`, les étiquettes, `set_prop`, `pseudo` et `fullscreen_state` prennent effet : `crates/kinesis/src/regles.rs`. Une règle se juge à nouveau quand le titre, l'étiquette, l'écran ou l'état changent.
- **Règles comparées à Hyprland 0.57.2 :** 72 duels sur 72, douze gestes chacun, règles, fenêtres et réglages tirés au sort. Place, écran, état et fenêtre active sont comparés après chaque geste. Il a fallu corriger Kinesis, mais aussi écarter du tirage les cas ci-dessous : l'égalité ne vaut que hors d'eux.
- **Écartés des duels :** `float` et `tile` dans une même règle ou sous un même nom (Hyprland ne choisit pas toujours pareil) ; une étiquette ou un `set_prop` posés sous une maximisée (Hyprland ne refait la place qu'au geste suivant) ; une étiquette dont la règle n'est pas la dernière (chez Hyprland, elle passe devant) ; l'échange avec une flottante ; le choix de l'active parmi des fenêtres ouvertes en silence ou plusieurs épinglées ; l'écran d'une épinglée, qui suit la vue dans Kinesis ; la place d'une tuile cachée ; `pseudo` sans taille.
- **Sans duel, avec un essai à nous :** opacité, couleur de bordure, `suppress_event`, `no_close_for`, règles d'un lancement, `persistent`, `on_created_empty`, extinction d'une règle.
- **2026-12-21 — Lua borné (LUA-3).** Une fonction rejouée est coupée après 5 ms de processeur, même sous `pcall` ou dans une coroutine, et la faute dit la ligne où elle tournait. Huit boucles essayées : 5,0 à 5,6 ms, jusqu'à 9 ms pour celles qui remplissent la mémoire. Hyprland 0.57.2 laisse 250 ms à un `eval` et environ 50 ms à un rappel.
- **La relecture se fait sur un autre fil.** Pendant une boucle sans fin de 2 s, 144 à 169 images ont été dessinées et capturées, la plus lente en 30 ms, capture comprise. La configuration enregistrée la dernière l'emporte.
- **Limites :** au démarrage, on attend encore la configuration, 2 s au plus. Une instruction seule ne se coupe pas : un motif de `string.find` très coûteux ou une commande attendue (`os.execute`, `io.popen`) retient l'affichage ; le journal le signale au-delà de 8 ms. `string.rep` refuse plus de 1 Mio.
- **2026-12-21 — `kinesis check` (LUA-5).** Il donne les fautes d'une configuration avec le fichier et la ligne, et sort avec le code 1 s'il y en a. Le corpus : 17 226 appels, justes ou non, joués par un vrai Hyprland et par Kinesis ; chacun est refusé par les deux ou par aucun. La configuration livrée avec Hyprland et celle de l'utilisateur donnent aussi les mêmes fautes. Les cas sont dans `essais/verdicts.txt`, l'essai prend 2 s.
- **L'arbitre est un Hyprland qui tourne**, relu avec `reload config-only` : `Hyprland --verify-config` 0.57.2 s'arrête sur une erreur de segmentation pour toute configuration Lua.
- **Le compositeur a les mêmes verdicts :** `crates/kinesis-config/src/controle.rs` sert aux deux. Une faute n'arrête plus la lecture. Au démarrage, le reste s'applique ; ensuite, la dernière version sans faute est gardée.
- **« À voir »** : ce qu'Hyprland accepte sans que cela veuille rien dire (un signal 99), et les fonctions qui échouent hors de toute session. Ce ne sont pas des fautes.
- **Les textes des messages sont les nôtres :** seul le verdict est comparé, pas les mots.
- **2026-12-21 — quatre défauts de `luna-core` 4.0.3, corrigés chez nous.** `{ ["a" .. s] = v }`, `{ [a ~= b] = v }`, `{ [a < b and c] = v }` et `{ f(), x = 1 }` donnaient une table fausse, sans aucun message. La suite officielle de Lua ne les voyait pas. Trouvés et corrigés en comparant luna au Lua officiel sur des programmes tirés au hasard : ensuite, 1,2 million d'expressions sans écart. `crates/luna-core` est la version publiée plus ces corrections, marquées « Kinesis: » ; `kinesis-config/tests/luna.rs` dira quand l'amont suffira.
- **LUA-3, précision :** les boucles qui remplissent la mémoire prennent de 4 à 12 ms selon la charge de la machine, à cause du noyau. Leur borne d'essai est une image à 60 Hz, celle des autres reste 7 ms.
- **Vérification :** les mesures de durée et la comparaison des verdicts se jouent après les autres suites, pas en même temps : 26 s en tout. Le relais de la machine virtuelle réessaie quand Kinesis n'écoute pas encore ; il abandonnait, une fois sur quelques passages.
- **2026-12-21 — `hyprctl` parle à Kinesis (IPC-1).** Kinesis ouvre le socket de requêtes d'Hyprland ; les programmes qu'il lance reçoivent `HYPRLAND_INSTANCE_SIGNATURE`. Un vrai Hyprland et Kinesis, dans la même situation, reçoivent les mêmes demandes : 20 états en texte et en JSON, à trois moments ; 48 demandes à la réponse identique au caractère près ; les 407 réglages de `getoption`, sauf une dizaine que le banc fixe lui-même ou qu'Hyprland ne sait pas dire. Aucun écart hors de ceux ci-dessous. Le vrai programme `hyprctl` est essayé aussi.
- **`eval`, `repl`, `dispatch` et `reload` agissent.** `reload` ne répond qu'une fois la configuration en place. `notify` et `seterror` s'affichent en haut de la vue, `kill` arrête le programme cliqué. Un demandeur lent ou muet ne retient ni l'image ni les autres.
- **Avec LUA-4 :** les sélecteurs de fenêtres (`class:`, `title:`, `tag:`…), les écrans nommés, `workspace.rename`, `workspace.change_id`, `focus({ last = true })` et le reste de `hl.get_*`, sauf `hl.get_layers` (PRO-1).
- **Écrans vides :** un écran quitté vide n'est plus compté par `workspaces` ni `hl.get_workspaces`, comme chez Hyprland. Sa case reste dans Kinesis.
- **Écarts d'IPC-1 avec Hyprland :** les mots des fautes sont les nôtres ; la version annonce 0.57.2, sans les bibliothèques d'Hyprland ; `decorations` ne donne que la bordure et `animations` est vide (REN-1) ; `layers` est vide (PRO-1) ; `output`, `rollinglog` et les greffons répondent qu'ils manquent. `default = true` d'une règle d'écran est rendu, mais ne choisit pas l'écran de départ (AFF-2). Les réglages que Kinesis n'applique pas encore sont gardés et relus, sans effet. `descriptions` ne donne pas les phrases d'explication.
- **Hors session, Kinesis n'apparaît pas dans `hyprctl instances` :** ouvert dans une fenêtre, il ne doit pas recevoir les ordres destinés à Hyprland.
- **Pas encore essayé :** hyprdesk lui-même contre ce socket (HYP-1) ; ses formes de demandes ont seulement été relues.
- **2026-12-21 — les événements d'Hyprland (IPC-2).** Kinesis ouvre `.socket2.sock` à côté du socket de requêtes, et parle la même langue : `nom>>données`, 1024 octets au plus, retour à la ligne devenu espace, un client qui ne lit pas est largué après 64 événements en attente. Le même scénario joué par un Hyprland 0.57.2 qui tourne et par Kinesis donne la même suite après chaque geste : `tests/essais/evenements.rs`, sur `essais/scenarios/evenements.txt` (ouvrir, déplacer, changer d'écran, flotter, épingler, couvrir, sous-modes, recharger, fermer) et sur `tuiles.txt` du lot 1.
- **Ce que dit Kinesis :** `openwindow`, `closewindow`, `windowtitle` et `windowtitlev2` (à l'ouverture, puis quand elle renomme), `activewindow` et `activewindowv2`, `workspace` et `workspacev2`, `createworkspace` et `destroyworkspace` (+v2), `movewindow` et `movewindowv2`, `changefloatingmode`, `pin`, `fullscreen`, `submap`, `configreloaded`. Les suites se suivent d'un diff sur l'état posé à chaque arranger, et un drapeau `refocus` dit le focus qui suit un déplacement, à la place d'Hyprland entre le déplacement et le changement d'écran.
- **Hors des scénarios, à leurs tickets :** `espaces.txt` n'est pas joué : sa partie `special:magic` attend FEN-3. `openlayer` et `closelayer` attendent PRO-1, `monitoradded` et `monitorremoved` AFF-2, `minimized` et `screencast` les protocoles qui vont avec, `togglegroup` et ses frères FEN-3, `urgent` un client capable de le dire. `focusedmon`, `activelayout`, `changeworkspaceid`, `renameworkspace`, `custom`, `kill` ne sont pas émis : rien ne les change dans un bac à un écran, et aucun scénario ne les demande encore.
- **Écarts acceptés :** `openwindow` se dit avant `createworkspace` quand une fenêtre s'ouvre sur un écran qui n'existait pas (aucun scénario ne le fait) ; un titre changé avant la première image ne dit rien (l'ouverture dit le sien, comme chez Hyprland). Les mots des adresses sont les nôtres (`1800000`…), l'essai les rend comparables en les nommant dans l'ordre où ils paraissent.
- **2026-12-21 — les protocoles du bureau (PRO-1).** Les quinze familles d'ATTENDUS ont chacune leur client dans `tests/essais/protocoles.rs`. Chez Smithay : idle-notify et idle-inhibit (l'inactivité repart de chaque entrée, un inhibiteur la retient), session-lock (la surface du verrou reçoit la taille de la vue et garde le clavier), foreign-toplevel ext (les fenêtres se listent et disent leur fin), data-control wlr (un gestionnaire offre, l'autre reçoit), virtual-keyboard et virtual-pointer (ils jouent raccourcis et clics comme de vrais appareils), xdg-activation (un jeton donne le clavier), xdg-decoration (déjà là). Layer-shell : la couche entre à son premier commit, reçoit sa place, se dessine au pixel devant la vue, sans que la caméra la suive ; son clavier passe avant celui des fenêtres ; l'essai montre la barre rouge à l'image.
- **À la main, dans `etrangers.rs`** (Smithay ne les sert pas) : output-power (la mise en veille se lit et se répond ; son vrai effet attend AFF-1), gamma-control (la rampe se lit entière, trois canaux), foreign-toplevel wlr (titres vus, activer et fermer à la demande), ext-workspace (un écran virtuel égale un espace, le nom suit le numéro, l'activation passe par un aller), output-management (la tête est annoncée avec son mode, une configuration testée passe).
- **2026-12-21 — la base des réglages d'outils (STO-1).** Kinesis ouvre `reglages.db` à côté de sa configuration (Turso, `kinesis-base` : schéma versionné, migrations automatiques). Ce qu'un client change à l'exécution par `hl.config` y est écrit avant que la réponse ne parte, en littéraux Lua sous les clés de Kinesis (`fenetres.bordure` = `11`) ; au démarrage suivant, chaque ligne rejouée par `kinesis.config` reprend sa place. La configuration en Lua reste la source de ce qu'elle écrit : un rechargement reprend la main, et la base retrouve les siens au démarrage d'après. Les essais tuent le compositeur au `kill -9` : trente écritures validées survivent, une écriture envoyée sans réponse n'engage rien (mais peut avoir été traitée — la garantie va dans un seul sens), l'intégrité est relue et `getoption` rend le type exact.
- **2026-12-21 — l'historique des réglages (STO-2).** Chaque écriture d'outil raconte dans une table `historique` qui a écrit (le pid du client, dit par SO_PEERCRED sur le socket de requêtes ; le compositeur lui-même sinon), quand, la clé, et l'ancienne et la nouvelle valeur en littéraux Lua. Les écritures d'un même `hl.config` forment un lot. L'annulation (`kinesis msg` ou une demande IPC `annuler`) rejoue les anciennes valeurs du dernier lot, dans l'ordre inverse, sans se raconter elle-même, et rend les clés annulées ; rien à annuler, elle le dit. L'essai annule deux écritures jusqu'au réglage du fichier de configuration, puis voit « rien à annuler ».
- **2026-12-21 — le texte des réglages (STO-3).** La base s'écrit en texte (`fenetres.bordure = 12`, une ligne par clé) et reprend un tel texte : chaque ligne remplace sa clé, tout en une transaction. L'export et l'import passent par l'IPC (`Demande::Exporter`, `Demande::Importer`) ; l'import rejoue chaque ligne dans la session en plus de l'écrire. L'essai exporte deux réglages d'outils, les reprend dans une base neuve, et compare : mêmes octets. Chez lui, le texte est idempotent.
- **2026-12-21 — la vue par abonnement (IPC-3).** Le socket de pilotage garde les connexions d'abonnés : `Demande::Abonner` reçoit « fait » puis l'état du moment, et chaque frame où la caméra bouge y pousse l'état, jusqu'à la pose (l'état du mouvement fait partie de l'instantané poussé : l'abonné voit la fin de la glisse). Un abonné qui ne lit pas est ôté sans gêner les autres. L'essai lit la glisse entière sans jamais interroger, voit l'écran visité dans l'état, et vérifie le silence après la pose.
- **2026-12-21 — hyprdesk, non modifié, dans Kinesis (HYP-1).** Le binaire voisin (`mindlog.hyprland_desktop`, sans une ligne changée) est lancé `daemon` dans le banc : son socket Wayland, son instance de requêtes et des dossiers de session isolés le lui prêtent (QUA-4). Il se connecte, charge sa configuration d'exemple, installe ses raccourcis, lance hypridle et son agent polkit, et **ses quatre couches se mappent sur l'écran de Kinesis au bon endroit et se dessinent** : fond plein écran, coin 2×2, barre de 36 en haut avec ses menus, son plateau et son horloge, assistant par-dessus — lu par `hyprctl layers`, qui n'était qu'un talon vide et est maintenant branché sur les vraies couches. La souris et le clavier passent : dans le bac, l'assistant s'est avancé au clic jusqu'à son étape de clavier et les frappes sont arrivées dans kitty. Sa liste d'essais passe entière. `tests/essais/hyprdesk.rs`.
- **Deux défauts trouvés et corrigés à cette occasion.** Le premier : chez Smithay, la liste d'éléments d'une image va **du premier plan vers le fond** — les deux groupes de couches étaient en ordre inverse, la barre se peignait sous les fenêtres et le fond d'écran par-dessus tout ; la vue ne montrait que le fond de Kinesis. Le second : la souris ne regardait que les fenêtres, jamais les couches — un clic sur l'assistant plein écran partait à kitty dessous, qui ne pouvait ni se fermer ni rendre le clavier, et tout paraissait mort. Maintenant : la souris touche d'abord les couches du haut, puis les fenêtres, puis celles du bas (`pick_at`) ; une couche **exclusive** prend le clavier d'elle-même, une couche **à la demande** ne l'a qu'après un clic, et toute couche qui arrive ou part le rend (`arrange_layers`). L'essai de la barre ne déclare plus un écart : il la voit arriver sur le fond nu, riche d'au moins huit teintes, et la voit tenir trois secondes plus près.
- **La place des couches est réservée (HYP-1, la suite).** « La fenêtre passe sous la barre » : les zones exclusives ne réserveraient rien. La règle est celle d'Hyprland 0.57.2 (`IHyprRenderer::applyExclusive`, relue dans les sources) : une couche à zone exclusive ne réserve qu'un bord — celui de son bord exclusif, de son ancre seule (`TOP`), ou de son ancre avec ses deux bords opposés (`LEFT|RIGHT|TOP`, la barre pleine largeur) — la valeur `exclusive + marge du bord` si positive, et les couches se cumulent bord par bord. La réserve alimente le `reserve` du monde que le modèle connaissait déjà (`Zone::new(ecran, reserve)`) : les tuiles, les flottantes et le milieu d'ouverture s'arrêtent où elles commencent. Vu dans le bac : kitty démarre sous la barre, à sa place d'avant quand hyprdesk est absent. Les duels de tuiles ne voient aucun changement : sans couches, la réserve reste nulle.
- **Le clavier d'une couche cliquée lui reste (HYP-1, la suite).** Les panneaux de hyprdesk sont des couches à clavier à la demande (`mymfa`) ou exclusive (`wizard`, `force-quit`) : le clavier donné au clic leur était repris au moindre réarrangement, car l'octroi revenait à la fenêtre active à chaque appel. Une couche interactive cliquée tient maintenant son clavier ; seuls une activation délibérée — un clic sur une fenêtre, même déjà active, ou la navigation clavier — ou sa fin le lui reprennent. L'essai `an_on_demand_layer_keeps_the_keyboard` : clic sur la couche → clavier reçu ; une barre exclusive qui refoule les fenêtres → clavier gardé ; clic sur la fenêtre → clavier rendu. Le client d'essai lie maintenant le clavier du siège et entend ses entrées et sorties.
- **Limites de HYP-1 :** deux barres exclusives sur le même bord s'ajoutent dans la place des fenêtres mais se chevauchent à l'écran (Smithay ne les empile pas, contrairement au refoulement d'Hyprland) ; les menus de la barre se dessinent mais n'ont pas été cliqués à l'essai ; le lanceur, les notifications, les réglages et le verrouillage démarrent mais leur plein usage attend le bus de session et les portails du lot 3 (PRO-2, SEC-1) — dans le banc, ce qui manque se dégrade dans le journal de hyprdesk. L'essai ne joue la liste d'essais de hyprdesk que si son binaire est construit au préalable (la construction du projet voisin reste à toi).
- **2026-12-22 — les dernières dépendances à Hyprland, inventoriées pour s'en passer.** Passage des sources de hyprdesk au peigne (sous-processus, env, portails, doctor) : le processus Hyprland n'est jamais exigé, le dialecte IPC est servi, les outils de son écosystème (`hypridle`, `hyprlock`, `hyprpaper`, `hyprlang`) sont compositor-agnostiques. Restent vraiment : le **binaire `hyprctl`** appelé en sous-processus (~20 appels ; le programme, pas le dialecte — Kinesis devra fournir le sien), **`xdg-desktop-portal-hyprland`** (protocoles privés d'Hyprland ; préférer la bascule des portails sur des backends sans Hyprland, PRO-2 lot 3, que d'imiter ses protocoles — PRO-3 lot 4 en dernier recours), l'entrée de session de Kinesis (bascule, lot 3), et les greffons à écarter proprement. Le tout, avec le chemin d'élimination et le critère final (liste d'essais de hyprdesk entière sans aucun binaire Hyprland dans le `PATH`), est écrit dans `docs/DEPENDANCES-HYPRLAND.md`.
- **Limites d'IPC-3 :** le zoom n'est pas encore poussé (ZOO-1, lot 6) ; un abonné plus lent que les images est ôté plutôt que rattrapé (l'état complet se demande par ailleurs) ; la lecture d'un abonné se fait dans le fil du compositeur, un client vraiment malhonnête pourrait y mettre un temps — à reprendre avec HYP-1.
- **Limites de STO-3 :** une ligne sans `=` refuse tout l'import (le fichier vient en principe de l'export lui-même) ; les lignes de clés inconnues sont créées en base et refusées à la session, dit au journal.
- **Limites de STO-2 :** l'historique ne raconte que les changements d'outils à l'exécution ; le rechargement d'un fichier (où la Lua reprend la main) n'y figure pas — il se voit au journal. Le pid est celui du client direct : un outil qui passe par un intermédiaire signe de son nom à lui.
- **Limites de STO-1 :** la base vit à côté du fichier de configuration nommé par `KINESIS_CONFIG` ; sans lui, pas de base (le journal le dit). Turso n'a qu'un processus ouvert : les outils passent par le compositeur, un lecteur direct ne peut le faire qu'une fois mort.
- **Limites de PRO-1 :** le contenu du presse-papiers de data-control reste chez le client donneur (`send_selection` ne renvoie encore rien : un gestionnaire qui lit recevra un échec) ; la configuration reçue par output-management passe sans appliquer ses modes (AFF-2) ; la vraie mise en veille et le vrai gamma attendent la session DRM (AFF-1).
