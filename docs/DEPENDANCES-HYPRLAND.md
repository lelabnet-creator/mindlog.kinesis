# Dépendances restantes à Hyprland, et comment s'en passer

**Le but : hyprdesk tourne sur Kinesis sans aucune pièce d'Hyprland.** Chaque
dépendance ci-dessous est à éliminer, pas à porter. Inventaire fait le
2026-12-22 dans les sources de hyprdesk (`mindlog.hyprland_desktop`) : grep
des sous-processus (`Command::new`), des variables d'environnement, des
portails, et de la liste que hyprdesk vérifie lui-même (`doctor.rs`).

## Déjà réglé — rien à faire

- **Le processus Hyprland lui-même.** hyprdesk ne l'exige jamais ; HYP-1
  l'a démontré (hyprdesk non modifié, vivant et dessiné dans Kinesis, sans
  aucun Hyprland lancé).
- **Le dialecte IPC** : sockets de requêtes, événements socket2, `hl.config`/
  `hl.bind`/`hl.dsp.*` (IPC-1, IPC-2, LUA-4). Les sous-commandes appelées par
  hyprdesk existent toutes côté Kinesis : `reload`, `monitors -j`,
  `cursorpos`, `setcursor`, `layers -j`, `keyword`, `version -j`,
  `configerrors`, `plugin list`.
- **`HYPRLAND_INSTANCE_SIGNATURE`** : fourni par Kinesis (le bac le fait).
- **Les protocoles standards** que hyprdesk consomme : layer-shell,
  xdg-shell, seat, idle-notify/inhibit, session-lock, foreign-toplevel,
  ext-workspace, data-control, gamma, output-management, output-power,
  virtual-keyboard/pointer, xdg-activation, xdg-decoration (PRO-1).
- **Les outils de l'écosystème Hyprland, compositor-agnostiques** : `hypridle`
  (ext-idle-notify ; déjà lancé dans le bac), `hyprlock` (ext-session-lock,
  thémé par hyprdesk), `hyprpaper` (optionnel, layer-shell), `hyprlang`
  (bibliothèque de parsing embarquée). Ils parlent au compositeur par
  protocoles, jamais par Hyprland.
- **Les outils de session courants** (`wpctl`, `nmcli`, `bluetoothctl`,
  `brightnessctl`, `ddcutil`, `checkupdates`, `pkexec`, `polkit-agent-helper`,
  `xdg-mime`, `curl`, `secret-tool`, `systemctl`/`loginctl`, `greetd`) :
  standard, aucune dépendance au compositeur.

## À éliminer — les vraies restes

### 1. Le binaire `hyprctl` (la seule dépendance stricte)
hyprdesk l'appelle comme sous-processus à une vingtaine d'endroits
(`hyprwrite`, `history`, `binds_file`, `scaling`, `capture`, `textrender`,
`portal_eis`, `portal_capture_entrees`, `switcher`, `chat`, `hyprset`,
`hyprpm`). Le dialecte est déjà servi ; **il manque le programme lui-même**,
qui appartient à Hyprland.

**Élimination** : Kinesis fournit son propre `hyprctl` compatible (minuscule :
il lit et écrit les mêmes sockets). hyprdesk reste non modifié. À découper
en ticket du lot 3.

### 2. `xdg-desktop-portal-hyprland` (la plus lourde)
Nommé explicitement 27 fois (doctor, gestion d'installation). Son screencast,
sa capture d'entrées et ses raccourcis globaux reposent sur les protocoles
privés d'Hyprland : toplevel-export, global-shortcuts, input-capture (hyprdesk
parle du gestionnaire d'input-capture et d'EIS, et appelle
`dispatch hl.dsp.release_input_capture()`).

**Élimination** — deux voies, dans cet ordre de préférence :
1. **Basculer la configuration des portails sur des backends sans Hyprland**
   (`xdg-desktop-portal-wlr`/`gtk`) : Kinesis sert `screencopy` et
   `image-copy-capture` — c'est **PRO-2, lot 3**. C'est la voie « s'en
   passer » : aucun protocole privé à imiter.
2. Si un usage de hyprdesk l'exige encore : implémenter les protocoles privés
   qu'il emploie — **PRO-3, lot 4** (« ceux de Hyprland employés par
   hyprdesk »), avec l'action `hl.dsp.release_input_capture` à définir dans
   notre namespace (ENT-3, SEC-2).

### 3. Les greffons Hyprland (`hyprctl plugin list`, hyprpm)
hyprdesk vérifie leur existence ; ils n'existent pas chez nous et la réponse
« aucun » est propre. À vérifier qu'aucun chemin d'installation de hyprdesk ne
propose un greffon Hyprland (`install_plan.rs`) sinon l'écarter quand le
compositeur n'est pas Hyprland.

### 4. L'entrée de session
hyprdesk gère des entrées `wayland-sessions` et son greeter greetd
(`hyprdesk-greeter`, indépendant du compositeur). **Kinesis devra avoir sa
propre entrée de session** pour la bascule — **lot 3** (AFF-1, bascule).

### 5. `hyprshot` (capture CLI, optionnel)
hyprdesk le propose comme outil de capture externe. Sans Hyprland, il reste
utilisable tel quel (wlr-screencopy) dès que PRO-2 sert le protocole ; sinon
hyprdesk garde sa capture interne.

## Méthode de vérification

Après le lot 3 : lancer hyprdesk complet sur Kinesis dans un bac **sans
aucun binaire Hyprland dans le `PATH`** (faux `hyprctl` de Kinesis seul
autorisé), portails sans `xdg-desktop-portal-hyprland`, et rejouer la liste
d'essais de hyprdesk. Le jour où elle passe entière dans cet environnement,
la dépendance est éteinte.
