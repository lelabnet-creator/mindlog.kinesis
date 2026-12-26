# PARITE.md

L'état exact de la parité avec Hyprland 0.57.2, ticket par ticket : ce qui
est servi, ce qui attend autre chose, et la décision prise. Chaque écart
porte sa raison et ce qui le referait. Le critère d'un attendu qui exige ce
que seule la vraie machine (une carte, un écran, une session) peut juger
n'est pas contourné : il est dit écart, tel quel.

Les décisions attendues ici le sont avec une date et leur auteur — plus
aucune ligne « à faire » sans décision (PAR-1, la fin du lot 4).

## Affichage : HDR et couleurs (AFF-6)

Ticket : « HDR et couleurs, selon la décision de P4. *Fait quand* une vidéo
HDR s'affiche juste ; sinon, l'écart est inscrit dans `PARITE.md`. »

**La décision de P4** (`docs/HDR.md`, 21 décembre 2026, MLG-754) : « GLES
seul. Vulkan n'est pas nécessaire au HDR. » — composer dans une image
flottante 16 bits en lumière linéaire, convertir vers l'écran en une passe ;
offrir `color-management-v1` et `color-representation-v1`, dont les
interfaces Rust existent déjà dans `wayland-protocols` ; transmettre à
l'écran `HDR_OUTPUT_METADATA`, `Colorspace` et `max bpc`. Le HDR lui-même ne
peut être déclaré fait que sur un écran HDR — aucun des trois écrans de ce
poste ne l'annonce dans son EDID, et Hyprland le dit de même.

### Ce qui est servi

- **La chaîne GLES garde ce qu'on lui donne** (`surface.rs`, essais GLES sur
  la RTX 3070) : dix bits par canal se rendent et se relisent intacts,
  deux niveaux adjacents sur 1023 restent distincts
  (`dix_bits_garde_ses_niveaux`) ; le flottant 16 bits garde ses lumières
  au-delà du blanc (l'essai de P4) et se convertit vers le 8 bits d'un écran
  SDR en une passe, ses sur-blancs bornés et non repliés
  (`le_flottant_se_convertit_en_une_passe`).
- **Les formats élargis servis aux clients** (`etat.rs`, `surface.rs`) : le
  global `wl_shm` annonce les huit formats que le rendu GLES porte — les
  quatre ordres 8 bits, `Abgr2101010`/`Xbgr2101010` (RGB10_A2) et
  `Abgr16161616f`/`Xbgr16161616f` (RGBA16F). Une fenêtre cliente écrite en
  dix bits ou en flottant est acceptée et rendue telle quelle : les essais
  banc lisent au pixel les couleurs d'une fenêtre `Abgr2101010` et d'une
  fenêtre `Abgr16161616f` sur la capture 8 bits (`couleurs.rs`), ce qui
  prouve l'acceptation et la chaîne sans conversion — la valeur qu'un écran
  large lirait de ces pixels attend l'écran qui le peut (écart plus bas).
- **Le refus propre d'un format non porté** (`Argb2101010`, l'ordre que le
  GLES de smithay n'upload pas) : le client est averti à son premier tampon
  et s'arrête là, le journal le dit, Kinesis continue de composer, les
  autres fenêtres sont intactes (`an_impossible_format_is_refused_without_a_fall`,
  QUA-3).
- **La sortie DRM sonde les formats larges** (`ecran.rs`) : à la première
  image, un tampon de la taille de l'écran en `Abgr2101010` puis en
  `Abgr16161616f` est offert au moteur d'affichage en commit d'essai, et
  lâché aussitôt ; ce que la carte accepte est journalisé
  (« formats de l'écran sondés »), ce qu'elle refuse aussi, sans rien
  supposer. La règle écran `bitdepth = 10` (Hyprland `bitdepth = 10`,
  sortie en `DRM_FORMAT_XRGB2101010` chez eux) demande les dix bits : les
  tampons de l'écran sont alors créés d'abord en `Abgr2101010`, et la carte
  qui refuse retombe en 8 bits sans mentir (`profondeur` dans l'état dit ce
  qui court, `dix_bits_voulu` ce qui est demandé).
- **Les métadonnées HDR vers l'écran** (`ecran.rs`) : les propriétés
  `HDR_OUTPUT_METADATA` (connecteur), `COLORSPACE` (CRTC) et `max bpc`
  (connecteur) sont lues à l'ouverture (« écran pris », `hdr_metadonnees`,
  `hdr_colorspace`, `hdr_max_bpc`). Quand la décision demande l'HDR — la
  règle écran `cm = hdr` ou `hdredid`, Hyprland `configuredHDR` — le blob
  `hdr_output_metadata` UAPI est écrit à la main sur le descripteur du
  périphérique (blob créé par drm-rs, commit atomique du connecteur, la
  même voie que le flip asynchrone d'AFF-5, à l'abri des commits en vol) :
  eotf 2 (ST 2084 PQ), primaires BT2020 et blanc D65, luminances d'aménagement
  aux défauts de Hyprland (80 nits max, 0,2 nits min). Décision prise au
  ticket : **le contournement à la main rend la modification de smithay
  inutile pour cette partie** — la note de P4 disait qu'elle demanderait à
  modifier smithay ; le flip asynchrone d'AFF-5 a ouvert la voie qu'elle
  emprunte.
- **Le vœu et l'arme sont dits** (`rendus` de l'état IPC) : `hdr_voulu`/
  `hdr_arme` et `dix_bits_voulu`/`profondeur` — le même couple honnête que
  le `vrr_voulu`/`vrr_arme` d'AFF-5. Au banc, sans écran, le vœu seul est
  dit ; l'essai le montre (`the_cm_rule_of_the_screen_asks_for_hdr`,
  `the_bitdepth_rule_asks_for_ten_bits`).
- **Les réglages du corpus** : `render.cm_auto_hdr` (Hyprland
  `render:cm_auto_hdr`) est pris et porté par `affichage.auto_hdr`
  (`kinesis.lua`, `types/kinesis.meta.lua`) ; les règles écran `cm` et
  `bitdepth` sont servies (`hl.workspace_rule`, formes dans
  `champs.txt`), avec leurs neuf modes de Hyprland (`NCMType`) ; les
  champs voisins sans effet (`sdr_eotf`, `sdrbrightness`, `sdrsaturation`,
  `icc`, `supports_wide_color`, `supports_hdr`) sont acceptés où ils se
  présentent et restent visibles dans la règle qui les dite. Les clés de
  `hl.config` restées sans objet (`render.use_fp16`, `render.cm_enabled`,
  `render.fp16_sdr_tf`, `render.non_shader_cm*`, `render.ctm_animation`,
  `render.icc_vcgt_enabled`, `experimental.*`, `quirks.*`) sont acceptées
  par `kinesis check` et attendent en attente PAR-1 — chaque décision le
  dit ci-dessous.
- **Le corpus réel ne porte rien de tout cela** : la configuration de
  l'utilisateur (`~/.config/hypr`, 933 lignes) ne contient aucune clé de
  couleur — pas de `cm`, de `bitdepth`, d'`experimental` ni de `render.cm*`.
  Rien à accepter d'elle pour ce ticket ; l'acceptation est prouvée par les
  essais au-dessus, sur la surface de réglages réelle de Hyprland 0.57.2
  (le `hl.meta.lua` livré, d'où viennent `cles.txt` et `champs.txt`).

### Ce qui reste en écart, et pourquoi

1. **Le critère littéral du ticket — une vidéo HDR s'affiche juste —
   attend un écran HDR.** Aucun écran branché ici ne l'annonce (ROG PG279Q,
   PX7 Prime, XENEON EDGE ; la décision P4 le notait déjà). Ce qui attend
   l'écran : la lecture réelle des pixels larges par le moteur d'affichage,
   la bascule du mode (le driver qui prend le metadata peut changer le mode
   du connecteur), et le jugement à l'œil. La chaîne complète est branchée :
   règle → décision → blob → commit, refus honnête partout.
2. **Le protocole color-management n'est pas servi.** Smithay à la révision
   épinglée (0316804) ne porte ni `xx-color-management-v4` ni
   `color-management-v1` : pas de module `src/wayland/color_management`, pas
   de métadonnées HDR dans son API de surface. La proposition amont
   ([PR #1143](https://github.com/Smithay/smithay/pull/1143), ouverte en
   2023) est toujours un brouillon ; Hyprland 0.57.2 sert
   `wp_color_manager_v1` en entier (il annonce ses primaires, fonctions de
   transfert et descriptions d'image dans `src/protocols/ColorManagement.cpp`).
   Les interfaces Rust du protocole existent dans `wayland-protocols` 0.32
   (`wp::color_management::v1`, `wp::color_representation::v1`, feature
   `staging`) — le service à la main à la manière de `tearing-control`
   (AFF-5) est possible mais ne montre rien sans le côté rendu : smithay ne
   sait pas convertir un espace de couleurs à l'autre, et c'est le côté
   rendu qui décide de la valeur. Décision : **servir le protocole quand
   smithay saura convertir** — un service à moitié mentirait aux clients
   (ils croiseraient l'annonce d'une gestion des couleurs qui n'existe pas).
   Le point d'accroche est posé dans le code : `rendu.rs::image_hdr` lit
   aujourd'hui rien (aucun client ne peut décrire son image) et dira la
   description d'image d'une surface quand un smithay la portera ;
   `render.cm_auto_hdr` (`affichage.auto_hdr`) attend cette déclaration pour
   armer l'HDR d'un plein écran seul (`cm_auto_hdr_is_taken_and_arms_nothing`
   montre l'état honnête).
3. **`Colorspace` et `max bpc` sont lus, non écrits.** La propriété
   `COLORSPACE` du CRTC prend une valeur propre au driver (énumérée dans la
   propriété elle-même) : la bonne valeur se lit sur un écran qui accepte le
   metadata, pas avant. `max bpc` idem — écrire sa borne sans l'écran qui
   la juge est un pari, pas une décision.
4. **Les luminances du blob sont celles des défauts de Hyprland** (80/0,2
   nits, `max_cll`/`max_fall` à 0) : celles du vrai écran viennent de son
   EDID (Kinesis n'en lit pas encore) ou de la description d'image du
   client (protocole en écart 2). Sur l'écran HDR réel, l'une ou l'autre
   porte remplira le blob.
5. **`render.use_fp16` sans objet.** Chez Hyprland le réglage demande un
   tampon interne flottant pour la composition ; Kinesis compose
   directement dans le tampon de sortie et garde le flottant quand l'écran
   en prend un (sondage `Abgr16161616f`). Le réglage est accepté (attente
   PAR-1) et sans effet : il n'y a pas de second tampon à demander flottant.
6. **La chaîne nichée (`hote.rs`) suit la même décision** (`demander_profondeur`
   : dix bits quand une règle le demande, les dmabuf exportés portent le
   format), mais elle ne se joue pas au banc : l'hôte qui refuse le format
   large ne montre rien de la fenêtre. Écart joué sur la vraie session,
   avec l'utilisateur.

### Ce qui ferait changer quelque chose

- Un écran HDR branché : le critère littéral se joue, les luminances se
  remplissent, `Colorspace`/`max bpc` s'écrivent, la valeur des pixels
  larges se lit.
- Smithay qui porte `color-management-v1` (PR #1143 fusionnée ou notre
  service à la main accompagné d'un chemin de conversion) : `image_hdr`
  prend sa source, `cm_auto_hdr` arme, `render.cm_enabled` et
  `experimental.wp_cm_1_2` trouvent leur objet.
- Un moteur Vulkan chez smithay (PR #2165) : la décision P4 le prévoit —
  ce serait aux mesures de P5 de le vouloir.
