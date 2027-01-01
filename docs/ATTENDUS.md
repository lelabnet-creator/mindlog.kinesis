# Kinesis : attendus

## 1. Objectif
Un compositeur Wayland écrit à neuf en Rust sur Smithay. Il ne fait pas moins bien qu'aquamarine + Hyprland 0.57.2, reprend les idées de driftwm (pas son code) et ajoute l'espace spatial du README. Il reste compatible avec Hyprland tant que hyprdesk en dépend. Tout est en Rust (section 4).

**« Pas moins bien », mesurable :** sur cette machine (RTX 3070, pilote nvidia-open 620), avec la même charge, Kinesis égale ou bat Hyprland sur :
- le temps d'image,
- les images perdues,
- la latence entre l'entrée et l'affichage,
- le processeur au repos,
- la mémoire,
- le démarrage.
Les deux tournent avec un hyprdesk isolé, jamais ton démon en service.

## 2. Méthode : Hyprland sert d'oracle
- **Différentiel :** Hyprland démarre imbriqué dans une fenêtre, avec `--config`. Un même scénario (clients ouverts, actions, requêtes) est joué sur Hyprland et sur Kinesis ; on compare réponses IPC, événements et géométries.
- **Corpus de compatibilité :** ta configuration réelle (`~/.config/hypr`, 933 lignes, 27 fonctions `hl.*`), les fichiers que génère hyprdesk, et le fichier `hl.meta.lua` livré avec Hyprland (248 fonctions).
- **Banc d'essai :** compositeur lancé dans les tests avec de vrais clients Wayland (idée de driftwm), plus un script qui le pilote en fenêtre.
- **Traçabilité :** un attendu, un ticket Plane `MLG` ; un lot, un module Plane ; chaque commit cite son ticket.

## 3. Principes de conception
- **Six crates :**
  - `kinesis-core` : plan, écrans, caméra, rangement, sans Wayland ;
  - `kinesis-motion` : ressorts, élan, ondes ;
  - `kinesis-config` : moteur Lua et base de réglages ;
  - `kinesis-ipc` : IPC natif ;
  - `kinesis-hypr` : compatibilité Hyprland, séparable ;
  - `kinesis` : protocoles, rendu, entrées, sessions.
- **Smithay** : notre fork en Rust pur (section 4), recalé sur l'amont volontairement et vérifié par toute la suite.
- **Rendu GLES** (`glow`). Le HDR est le seul point qui peut forcer Vulkan : il est tranché par la preuve P4. wgpu vient en second moteur, au choix ([WGPU.md](WGPU.md)).
- **Configuration :** tout est dans `kinesis.db` (Turso Database) : le Lua que tu écris, rangé par `kinesis lua`, et ce que les outils changent. Le dernier qui parle l'emporte (décision du 2026-12-27 ; avant, le Lua restait dans des fichiers et gagnait toujours).
- **Compatibilité Hyprland en deux niveaux.** Le niveau 1 est obligatoire : ta configuration et hyprdesk. Le niveau 2, le reste de `hl.*`, est traité à la demande. Aucun plugin C++.
- **Code d'autrui :** tout extrait repris garde son auteur et figure dans `CREDITS.md`.

## 4. Tout en Rust
- **Règle :** celle de frost. Aucune dépendance ne compile ni ne lie de C, de C++ ou d'assembleur. Vérifié par `cargo xtask purity` sur des preuves réelles : directives de lien et `DT_NEEDED` des binaires.
- **Exception proposée :** les pilotes graphiques (EGL, GL, GBM), chargés à l'exécution comme frost le fait pour Vulkan. Elle est datée et validée par toi.
- **Hors du graphe :** XWayland et les applications sont des programmes clients, pas des bibliothèques liées.
- **Ce que Smithay lie aujourd'hui en C, et son remplaçant :**
  - `libxkbcommon` (obligatoire) → clavier en Rust : `xkbcommon-rs` ou notre propre code ;
  - `libinput` → lecture `evdev` et notre propre traitement : accélération, tap, gestes, rejet de paume ;
  - `libseat` → logind par D-Bus (`zbus`) ;
  - `libudev` → netlink et `sysfs` ;
  - `pixman` → fonction désactivée.
- **Smithay** est donc forké, et nos correctifs sont proposés en amont sous forme d'options.
- **Lua :** une machine virtuelle en Rust pur, `piccolo` (inactive depuis juillet 2025), ou la nôtre. `mlua` est exclu car il compile le Lua C.
- **Base : Turso Database** (`turso_core`), écrite en Rust et compatible avec le format de fichier SQLite. Les outils SQLite existants peuvent donc lire la base.
- **Hors de ce dépôt :** hyprdesk utilise `mlua` et `rusqlite`. Il n'est pas concerné ici.

## 5. Lot 0 — Bac à sable, puis preuves
**Bac à sable, tout premier livrable :** voir le résultat de chaque modification dès les premiers jours, sans jamais toucher à ta session.
- **SBX-1 Fenêtre :** `cargo xtask sandbox` compile Kinesis, l'ouvre dans une fenêtre de ta session Hyprland sur son propre socket Wayland, puis lance des clients d'essai. *Fait quand* un terminal s'y ouvre moins de 2 secondes après la commande.
- **SBX-2 Isolation :** dossiers temporaires distincts (`XDG_RUNTIME_DIR`, configuration, données), un hyprdesk isolé, aucun accès à tes fichiers. *Fait quand* fermer la fenêtre ne laisse aucune trace.
- **SBX-3 Relance automatique :** à chaque enregistrement, recompilation puis relance, avec la caméra et les fenêtres d'essai restaurées. *Fait quand* une modification de code apparaît à l'écran sans geste de ta part.
- **SBX-4 Réglage à chaud :** ressorts, durées et couleurs modifiables pendant que ça tourne, sans recompiler. *Fait quand* un nouveau réglage prend effet à l'image suivante.
- **SBX-5 Captures et pilotage :** captures d'écran et commandes par IPC. Je peux ainsi vérifier moi-même ce que je code. *Fait quand* un test compare une capture à une image de référence.
- **SBX-6 Machine virtuelle :** QEMU avec `virtio-gpu` pour les sessions DRM, la veille et les changements de console. *Fait quand* Kinesis y démarre comme session complète, lancé par une seule commande.
- **SBX-7 Côte à côte :** Hyprland imbriqué dans une seconde fenêtre, avec le même scénario. *Fait quand* les deux s'affichent ensemble pour comparer à l'œil.

**Preuves, avant tout engagement :**
- **P1 NVIDIA :** session DRM minimale avec Smithay sur cette carte. Un terminal s'affiche, on change de console et on revient, la veille passe. *Échec :* on change de cible ou on attend un correctif avant d'aller plus loin.
- **P2 Lua :** `kinesis-config` charge ta configuration sans affichage. *Critère :* il liste chaque appel non géré, qui devient la liste exacte du niveau 1.
- **P3 Oracle :** Hyprland imbriqué, piloté et enregistré par le banc. *Critère :* un scénario rejoué deux fois donne la même trace.
- **P4 HDR :** état réel du support dans Smithay et chemin possible. *Critère :* une note datée qui décide GLES seul, GLES puis Vulkan, ou écart accepté.
- **P5 Mesures de référence :** les six chiffres de Hyprland (section 1). *Critère :* méthode écrite et rejouable par un script.
- **P6 Smithay en Rust pur :** fork compilé sans `libxkbcommon`, `libinput`, `libseat`, `libudev` ni `pixman`. *Critère :* `cargo xtask purity` passe et le bac à sable fonctionne encore.
- **P7 Lua en Rust :** ta configuration exécutée par `luna-core` (retenu contre `luars` et `piccolo`). *Critère :* même résultat qu'avec le Lua officiel ; sinon, chiffrage d'une machine virtuelle maison.
- **P8 Turso :** coupures pendant l'écriture, écritures simultanées de l'interface et de l'IPC, migration de schéma. *Critère :* aucune perte de donnée validée. Un défaut est contourné chez nous et signalé en amont.

## 6. Lot 1 — Socle et espace, en fenêtre
**Démonstration :** trois écrans virtuels, de vraies applications, la navigation au clavier.
- **BAS-1 Dépôt :** espace de crates, `LICENSE`, `CREDITS.md`. Contrôles en une commande : format, clippy, tests, `cargo deny`. *Fait quand* un échec bloque la fusion.
- **BAS-2 Compositeur en fenêtre :** `xdg-shell`, `shm`, `dmabuf`, `viewporter`, `fractional-scale`, `cursor-shape`, clavier et souris. *Fait quand* foot, une application GTK4, une Qt6 et Firefox s'affichent et reçoivent la frappe.
- **ECR-1 Cases :** un écran virtuel occupe une case (colonne, ligne), trous permis. *Fait quand* aucune action automatique ne déplace un écran (test de propriété).
- **ECR-2 Taille :** une case a la taille logique du moniteur principal ; un autre moniteur la centre sans l'étirer. *Fait quand* le texte est net au pixel près sur deux résolutions.
- **ECR-3 Caméra :** glisse libre, élan, aimantation. *Fait quand* un geste interrompt l'animation sans saut, avec la même trajectoire à 60 et 144 Hz (écart inférieur à 1 px).
- **ECR-4 Navigation :** `Super` + flèches passe à la fenêtre suivante, puis à l'écran voisin au bord. *Fait quand* tout le scénario se fait sans souris.
- **RAN-1 Tuiles :** `dwindle` et `master` dans chaque écran. *Fait quand* la géométrie égale celle de l'oracle à 1 px près, mêmes réglages.
- **FEN-1 États :** flottant, plein écran, maximisé, épinglé, centré. *Fait quand* quitter un état rend la géométrie d'avant.
- **FEN-2 Dialogues et menus :** *Fait quand* les sélecteurs de fichiers GTK et Qt s'ouvrent centrés sur leur parent et que les menus ne débordent pas.

## 7. Lot 2 — hyprdesk sans modification, en fenêtre
**Démonstration :** ton hyprdesk complet, non modifié, dans Kinesis.
- **LUA-1 Moteur :** `kinesis.lua`, API `kinesis.*`, fichier de types pour l'éditeur. *Fait quand* tout réglage est accessible en Lua.
- **LUA-2 Rechargement :** *Fait quand* il prend moins de 100 ms, et qu'un fichier fautif affiche fichier et ligne en gardant la dernière version valide.
- **LUA-3 Bac à sable :** temps et mémoire bornés par appel. *Fait quand* une boucle infinie est coupée en 50 ms, comme sous Hyprland.
- **LUA-4 Niveau 1 de `hl.*` :** les appels relevés par P2, et ceux de hyprdesk (`bind`, `config`, `monitor`, `env`, `on`, `window_rule`, `layer_rule`, `workspace_rule`, `define_submap`, `animation`, `curve`, `gesture`, `device`, `permission`, `dispatch`, `layout`, et les actions `hl.dsp.*`). *Fait quand* ta configuration se charge sans aucun appel non géré.
- **LUA-5 `kinesis check` :** équivalent de `Hyprland --verify-config`. *Fait quand* il donne les mêmes verdicts sur le corpus.
- **STO-1 Stockage :** Turso Database, schéma typé et versionné, migrations automatiques. *Fait quand* une coupure en pleine écriture ne perd rien de validé.
- **STO-2 Historique :** qui, quand, ancienne et nouvelle valeur. *Fait quand* tout changement s'annule.
- **STO-3 Texte :** export et import. *Fait quand* un aller-retour est identique octet pour octet.
- **IPC-1 Requêtes Hyprland :** `clients`, `monitors`, `workspaces`, `activewindow`, `activeworkspace`, `binds`, `devices`, `layers`, `cursorpos`, `workspacerules`, `version`, et `hyprctl`. *Fait quand* les réponses ont la même forme que celles de l'oracle sur le corpus.
- **IPC-2 Événements Hyprland,** en v1 et v2. *Fait quand* chaque scénario donne la même suite que l'oracle.
- **IPC-3 IPC natif :** écrans, caméra, zoom, par abonnement. *Fait quand* un client suit la caméra sans interroger en boucle.
- **PRO-1 Protocoles du bureau :** `layer-shell`, `session-lock`, `idle-notify`, `idle-inhibit`, `foreign-toplevel` (ext et wlr), `ext-workspace` (un écran virtuel égale un espace), `data-control`, `gamma-control`, `output-management`, `output-power`, `virtual-keyboard`, `virtual-pointer`, `xdg-activation`, `xdg-decoration`. *Fait quand* chacun a un test client.
- **HYP-1 hyprdesk :** barre, dock, lanceur, notifications, réglages, icônes, fonds, verrouillage, raccourcis et sous-modes. *Fait quand* sa liste d'essais passe entière.

## 8. Lot 3 — Session quotidienne
**Démonstration :** une journée de travail complète dans Kinesis.
- **AFF-1 Session DRM :** démarrage, veille, changement de console, entrée à l'écran de connexion de hyprdesk. *Fait quand* dix cycles de veille passent sans perte.
- **AFF-2 Moniteurs :** plusieurs écrans, échelle fractionnaire, rotation, miroir, branchement à chaud. *Fait quand* débrancher un écran ne perd aucune fenêtre.
- **AFF-3 Synchronisation explicite (`drm-syncobj`) :** *Fait quand* Firefox, un jeu Vulkan et mpv tournent sans scintillement sur NVIDIA.
- **AFF-4 Affichage direct** du plein écran. *Fait quand* le compteur de composition reste à zéro.
- **ENT-1 Entrées :** dispositions de clavier, pavé tactile, gestes, réglages par appareil. *Fait quand* un appareil branché reçoit ses réglages.
- **ENT-2 Saisie :** `text-input`, `input-method`, touches mortes. *Fait quand* fcitx5 fonctionne en GTK, Qt et Electron.
- **PRO-2 Capture :** écran, fenêtre, région (`image-copy-capture`, `screencopy`). *Fait quand* OBS et un appel vidéo partagent par le portail.
- **X11-1 XWayland :** *Fait quand* Steam et une application Java s'affichent nettes et partagent le presse-papiers.
- **SEC-1 Verrouillage :** *Fait quand* un plantage du verrou laisse l'écran masqué et la saisie bloquée.
- **SÛR-1 Secours :** surveillance du compositeur et retour vers Hyprland. *Fait quand* un plantage provoqué laisse une trace exploitable et rend une session utilisable.
- **OBS-1 Diagnostic :** `kinesis doctor`, journaux structurés, profilage Tracy en option. *Fait quand* un rapport de bug tient en une commande.

## 9. Lot 4 — Parité complète
- **AFF-5 VRR et affichage immédiat (`tearing-control`),** par moniteur et par règle. *Fait quand* un jeu plein écran les active seul.
- **AFF-6 HDR et couleurs,** selon la décision de P4. *Fait quand* une vidéo HDR s'affiche juste ; sinon, l'écart est inscrit dans `PARITE.md`.
- **REN-1 Décor :** arrondis, ombres, flou, opacité, bordures, courbes. *Fait quand* les réglages de ta configuration rendent comme l'oracle (comparaison d'images).
- **REN-2 Barres de titre intégrées,** à la place de `hyprbars`. *Fait quand* glisser, fermer et agrandir marchent.
- **FEN-3 Groupes en onglets et espace spécial.** *Fait quand* les scénarios de l'oracle passent.
- **RAN-2 Disposition défilante.**
- **ENT-3 Raccourcis globaux, capture d'entrées, tablette.** *Fait quand* les portails de hyprdesk les utilisent sans modification.
- **PRO-3 Protocoles restants :** `fifo`, `commit-timing`, `alpha-modifier`, `drm-lease`, `pointer-warp`, `pointer-constraints`, `relative-pointer`, `presentation-time`, `security-context`, et ceux de Hyprland employés par hyprdesk.
- **SEC-2 Permissions :** capture, clavier virtuel, capture d'entrées. *Fait quand* un client non autorisé est refusé et journalisé.
- **A11Y-1 Accessibilité :** zoom d'écran, mouvement réduit respecté, focus annoncé. *Fait quand* Orca suit le focus.
- **PAR-1 `PARITE.md` :** plus aucune ligne « à faire » sans décision.

## 10. Lot 5 — Idées de driftwm
- **DRI-1 Plan libre**, sans cases. *Fait quand* on passe d'un mode à l'autre sans perdre de position.
- **DRI-2 Zoom net :** *Fait quand* une capture à 50 % immobile se lit sans flou.
- **DRI-3 Aimantation des fenêtres en grappes.**
- **DRI-4 Favoris de lieu**, exportés comme espaces de travail.
- **DRI-5 Fenêtres en veille :** une vignette relance l'application au même endroit.
- **DRI-6 Restauration de session :** fenêtres et caméra au redémarrage.
- **DRI-7 Widgets :** fenêtres fixées au plan ou à l'écran.
- **DRI-8 Coins actifs et défilement au bord**, désactivables.

## 11. Lot 6 — Nos améliorations
- **VIV-1 Fond en parallaxe.** *Fait quand* aucune image n'est rendue à l'arrêt.
- **VIV-2 Repères :** crochets de focus, onde d'arrivée, lueur de notification, chacun désactivable.
- **VIV-3 Niveaux Calme, Vivant et Cinéma.** *Fait quand* Calme supprime tout mouvement non demandé.
- **ZOO-1 Zoom sémantique,** de 150 % à 10 %. *Fait quand* chaque palier est lisible et que le retour à 100 % est net.
- **ZOO-2 Atlas,** avec miniatures en direct. *Fait quand* on y déplace une fenêtre vers un autre écran.

## 12. Exigences permanentes, vérifiées à chaque lot
- **QUA-1 Performance :** les six chiffres égalent ou battent Hyprland (P5). Aucune image rendue au repos. Temps d'image au 99e centile sous 6,9 ms à 144 Hz, avec vingt fenêtres en mouvement. Un recul bloque le lot.
- **QUA-2 Frappe :** aucune animation ne retarde le clavier.
- **QUA-3 Robustesse :** un client fautif ne fait jamais tomber la session ; essais de résistance sur les messages Wayland et l'IPC.
- **QUA-4 Isolation :** jamais ton démon hyprdesk ni ta session pendant les essais.
- **QUA-5 Origine du code :** aucun extrait d'autrui sans mention dans `CREDITS.md`.
- **QUA-6 Rust pur :** `cargo xtask purity` passe à chaque fusion. Toute nouvelle exception est datée et validée par toi.
- **QUA-7 Bac à sable :** chaque attendu visible se montre dans le bac à sable avant d'être déclaré fait.

## 13. Bascule
Kinesis devient la session par défaut à la fin du lot 3, après deux semaines sans retour forcé. Hyprland reste installé en secours jusqu'à la fin du lot 4.

## 14. À trancher
- Pilotes graphiques chargés à l'exécution : acceptes-tu cette seule exception à la règle du Rust pur ?
- Lua : `piccolo` si P7 réussit, sinon une machine virtuelle maison, plus longue à écrire ?
- Seuils de la section 12 : les garder, ou les fixer après P5 ?
- Feu vert pour le lot 0, en commençant par le bac à sable, avec création des tickets dans Plane `MLG` ?
