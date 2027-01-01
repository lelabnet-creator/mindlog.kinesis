-- La configuration de Kinesis dans le bac à sable, avec les réglages d'origine.
-- Enregistrer suffit : ils prennent effet aussitôt, sans rien relancer.
--
-- Ailleurs, Kinesis lit ~/.config/kinesis/kinesis.db : « kinesis lua edit » y
-- ouvre cette configuration, « kinesis lua inject FICHIER » y range la tienne.

kinesis.config({
  motion = {
    stiffness = 13.0, -- vivacité du glissement d'un écran à l'autre (rad/s)
    momentum = 0.18, -- part de la vitesse qui porte la vue après un lancer (s)
  },
  space = {
    gap = 120.0, -- vide entre deux écrans virtuels (pixels logiques)
    -- cell = { 1920, 1080 }, -- taille d'un écran virtuel ; sans elle, celle de la vue
  },
  windows = {
    layout = "dwindle", -- ou "master", "scrolling", "monocle", "free"
    border = 2,
    gaps_in = 5, -- vide autour de chaque tuile, là où elle a une voisine
    gaps_out = 20, -- vide entre les tuiles et le bord de l'écran
    -- L'aimantation du plan libre (DRI-3) : distance, en pixels, sous
    -- laquelle le bord d'une fenêtre glissée s'aimante au bord d'une
    -- voisine. 0 l'éteint ; les autres plans n'y sont pas soumis.
    snap = 12,
    -- Une fenêtre qui demande le clavier le reçoit ; faux, elle devient
    -- seulement urgente, comme avec `misc.focus_on_activate` d'Hyprland.
    focus_on_request = false,
    sync_timeout = 150, -- les tuiles changent de taille ensemble ; ms au plus, 0 pour ne pas attendre
    respect_min_size = true, -- aucune tuile sous la taille minimale de sa fenêtre
    resize_on_border = false, -- tirer le bord d'une fenêtre la redimensionne
    border_grab_area = 15, -- jusqu'où autour du bord on le prend (pixels logiques)
    border_cursor = true, -- le curseur dit de quel côté le bord se tire
    active = "#73edc2",
    inactive = "#2a3134",
  },
  dwindle = {
    side = "mouse", -- où va la nouvelle fenêtre ; ou "before", "after"
    preserve_split = true, -- garde le sens d'un partage quand sa tuile change de forme
    smart_split = false, -- coupe selon le quart de la tuile où est la souris
    smart_resizing = true, -- tirer un bord ne bouge que ce bord
    permanent_direction = false,
    split_width_multiplier = 1.0, -- coupe côte à côte si la largeur dépasse la hauteur fois ce nombre
    ratio = 1.0, -- part de la première moitié, de 0.1 à 1.9
    ratio_to_new = false,
    split_preview = true, -- après preselect, montre où s'ouvrira la prochaine fenêtre
  },
  master = {
    ratio = 0.55, -- part de la zone maîtresse
    new_status = "slave", -- ou "master", "inherit"
    new_near_active = "none", -- ou "before", "after"
    new_on_top = false,
    orientation = "left", -- ou "top", "right", "bottom", "center"
    center_min_stack = 2,
    center_fallback = "left",
    center_on_screen = false,
    smart_resizing = true,
    allow_small_split = false,
    keep_position = false,
    focus_master_on_close = false,
  },
  scrolling = {
    direction = "right", -- où la bande court ; ou "left", "down", "up"
    column_width = 0.5, -- largeur d'une nouvelle colonne, en part de l'écran ; ou "800px"
    column_widths = "0.333, 0.5, 0.667, 1.0", -- celles que colresize +conf et -conf parcourent
    fit_method = 1, -- 1 : la colonne active tient dans la vue ; 0 : elle se centre ; "smart" : elle ne se centre que si aucune voisine ne tient à côté
    follow_focus = 1, -- 0 : la vue ne suit jamais le focus ; 2 : elle suit toujours
    follow_min_visible = 0.4, -- part d'une fenêtre qui doit être visible pour que le focus la suive
    fullscreen_on_one_column = true, -- une colonne seule occupe tout l'écran
    wrap_focus = true, -- le focus entre colonnes fait le tour de la bande
    wrap_swap = true, -- swapcol fait le tour de la bande
    adjacent_preview = 0, -- pixels des colonnes voisines qui restent visibles au bord
  },
  monocle = {
    wrap = true, -- après la dernière fenêtre, la première
    transition = "fade", -- ou "slide", "scale", "none" ; la durée est celle de l'animation "monocle"
    indicator = true, -- dit « 03 / 07 — titre » quand la fenêtre change
    indicator_timeout = 1200, -- ms avant qu'il s'efface
  },
  free = { -- le plan libre
    detach_distance = 20, -- une fenêtre aimantée ne lâche que quand la souris est à cette distance
    snap_to_centers = true, -- le milieu d'une fenêtre attire celui d'une autre
    snap_to_view = true, -- les bords et le milieu de la vue attirent
    grid = 0, -- pas d'une grille qui attire, en pixels ; 0, aucune
    guides = true, -- des traits montrent sur quoi la fenêtre s'aligne
    bypass = "CTRL", -- tenue, cette touche fait taire l'aimant
    placement = "center", -- où s'ouvre une fenêtre ; ou "near", "free", "pointer", "last", "island"
    island_frame = "touched", -- quand le cadre d'un îlot se voit ; ou "never", "active", "always"
    minimap = { -- la carte du plan ; un clic y mène la vue
      show = "never", -- ou "moving", pendant que la vue se déplace, ou "always"
      corner = "bottom_right", -- ou "bottom_left", "top_left", "top_right"
      size = 220, -- sa largeur
    },
  },
  groups = { -- les onglets
    auto_group = true, -- une nouvelle fenêtre s'ouvre dans le groupe de l'active
    insert_after_current = true, -- elle se met après l'onglet montré ; sinon, à la fin
    focus_removed_window = true, -- le clavier suit la fenêtre qui sort d'un groupe
    group_on_move = false, -- une fenêtre envoyée sur un écran entre dans le groupe qui y est seul
    drag_into = 1, -- une fenêtre lâchée sur un groupe y entre : 0 jamais, 1 partout, 2 sur sa bande
    merge = true, -- un groupe entier peut être lâché dans un autre
    merge_on_bar = true, -- de même, sur sa bande d'onglets
    floating_into_bar = false, -- une flottante lâchée sur la bande d'un groupe rangé y entre
    active = "#ffff0066", -- la bordure d'une fenêtre groupée ; l'alpha parle (`#rrggbbaa`)
    inactive = "#77770066",
    active_locked = "#77550066", -- dans un groupe verrouillé
    inactive_locked = "#ff550066",
    bar = {
      enabled = true,
      hide_single = false, -- pas de bande pour un groupe d'une seule fenêtre
      height = 14, -- hauteur d'un titre, sans le trait ni les écarts
      indicator = 3, -- hauteur du trait qui dit l'onglet actif
      indicator_gap = 0,
      gaps_out = 2, -- sous la bande, et au-dessus si `gap_above`
      gap_above = true,
      gaps_in = 2, -- entre deux onglets
      stacked = false, -- les onglets l'un au-dessus de l'autre
      titles = true,
      text_size = 8,
      text_padding = 0,
      text_offset = 0, -- vers le haut s'il est positif
      text_color = "#ffffffff",
      fill = false, -- un fond derrière les titres, de la couleur du trait
      rounding = 1, -- arrondi du trait
      round_ends_only = true, -- seulement aux deux bouts de la bande
      fill_rounding = 2,
      fill_round_ends_only = true,
      active = "#ffff0066", -- le trait de l'onglet qui a le clavier
      inactive = "#77770066",
      active_locked = "#ff550066",
      inactive_locked = "#77550066",
      scroll = true, -- la molette sur la bande change d'onglet
      middle_click_close = true, -- un clic du milieu ferme la fenêtre de l'onglet
    },
  },
  background = {
    top = "#101214",
    bottom = "#0a0c0e",
    far_dots = "#0e1214", -- ajoutés au fond
    near_dots = "#181c1f", -- ajoutés au fond
    outline = "#73edc2", -- contour des écrans virtuels
    outline_strength = 0.30,
    parallax = 0.45, -- vitesse de la couche lointaine (1 = comme la proche)
  },
  session = {
    -- Après un redémarrage ou un plantage, les fenêtres reviennent à leur
    -- place : leurs programmes sont relancés, à neuf (DRI-6).
    restore = true,
  },
  edges = {
    -- La souris posée contre un bord mène la vue à l'écran voisin ; dans un
    -- coin, à l'espace qu'on lui donne : "1", "previous", "name:web" (DRI-8).
    -- Une fenêtre tenue à la souris passe le bord avec elle (QUO-12).
    scroll = false,
    delay = 400, -- millisecondes avant de partir, et entre deux écrans
    corners = { top_left = "", top_right = "", bottom_left = "", bottom_right = "" },
  },
  decoration = {
    rounding = 0, -- rayon des coins arrondis des fenêtres (pixels logiques)
    rounding_power = 2.0, -- courbure des coins (2 : un cercle)
    active_opacity = 1.0, -- fenêtre active ; une règle passe devant
    inactive_opacity = 1.0, -- les autres
    fullscreen_opacity = 1.0, -- une fenêtre en plein écran
    shadow = {
      enabled = true, -- ombre portée derrière chaque fenêtre, tuilée ou flottante
      range = 4, -- jusqu'où l'ombre dépasse (pixels logiques)
      power = 3.0, -- vitesse du fondu avec la distance
      offset = { 0, 0 }, -- où elle se tient, `x y`
      scale = 1.0, -- sa taille, comparée à celle de la fenêtre
      color = "#1a1a1aee", -- de la fenêtre active ; l'alpha parle
      color_inactive = nil, -- des autres ; nil : la même
      sharp = false, -- vrai : un bord net, sans fondu
    },
    blur = {
      enabled = true, -- flou derrière les fenêtres translucides (REN-1)
      size = 8,
      passes = 1,
      brightness = 1.0,
      contrast = 0.8916,
      noise = 0.0117,
      vibrancy = 0.1696,
      vibrancy_darkness = 0.0,
      special = false,
      new_optimizations = true,
      ignore_opacity = true,
      xray = false,
      popups = false,
      popups_ignorealpha = 0.2,
      input_methods = false,
      input_methods_ignorealpha = 0.2,
    },
    title_bar = {
      enabled = false, -- barres de titre au-dessus des fenêtres, comme hyprbars (REN-2)
      height = 15, -- en pixels logiques
      buttons = { "close", "maximize" }, -- ou "fullscreen", "minimize", alignés depuis leur bord
      buttons_side = "right", -- leur bord ; ou "left"
      button_style = "disc", -- pastille et signe ; "symbol" : le signe seul ; "lights" : feux de macOS
      minimize_command = "", -- ce que lance "minimize" ; vide, le bouton n'est pas montré
      background_color = "#33333388", -- de la bande ; l'alpha parle
      text_color = "#ffffff",
      text_size = 10, -- du titre, en pixels logiques
      title = true, -- la bande porte le titre de la fenêtre
      title_align = "center", -- ou "left"
      button_size = 10, -- côté d'un bouton, en pixels logiques
      padding = 7, -- aux deux bouts de la bande
      button_padding = 5, -- entre deux boutons
    },
    -- Ce qui attire l'œil sur une fenêtre (VIV-2). Les crochets et l'onde
    -- vont avec les animations ; la lueur reste, immobile, sans elles.
    highlights = {
      brackets = true, -- se referment sur la fenêtre qui prend le clavier
      ripple = true, -- part d'une fenêtre qui s'ouvre
      glow = true, -- autour d'une fenêtre urgente, jusqu'à ce qu'on y aille
      color = "#73edc2",
      glow_color = "#ffb020",
    },
  },
  animations = {
    -- Tout le mouvement d'un coup (VIV-3) : "calm", rien ne bouge que ce que
    -- la main mène ; "lively", ce que disent ces réglages ; "cinema", la même
    -- chose, en prenant son temps.
    level = "lively",
    enabled = true,
    -- Le mouvement réduit de l'accessibilité (A11Y-1) : vrai, rien ne
    -- glisse — une fenêtre qui s'ouvre se pose aussitôt à sa place, et la
    -- caméra se pose sur son écran sans élan.
    reduced_motion = false,
    -- Les courbes de hl.curve, et les feuilles de hl.animation, avec les
    -- noms et les styles d'Hyprland (QUO-10) : windowsIn, windowsOut et
    -- windowsMove ; fadeIn, fadeOut, fadeSwitch et fadeShadow ; border et
    -- borderangle ; layersIn, layersOut, fadeLayersIn, fadeLayersOut,
    -- fadePopupsIn et fadePopupsOut. Styles : popin, slide, gnome.
    curves = {},
    leaves = {},
  },
  -- La loupe d'écran de l'accessibilité (A11Y-1) : la vue redessinée,
  -- agrandie autour du pointeur, aux étapes que `zoom_in` parcourt et que
  -- `zoom_out` déroule en sens inverse. `factor` dit le niveau d'ouverture
  -- (1 : fermée) — Hyprland le dit par `cursor.zoom_factor`.
  zoom = {
    factor = 1.0,
    steps = { 150, 200, 300 }, -- grossissements, en %
    -- Le zoom du plan (ZOO-1) : reculer pour voir plusieurs écrans, chacun
    -- avec son nom ; de loin, le titre remplace le texte des fenêtres.
    plane = { 10, 25, 50, 75, 150 }, -- en %, 100 toujours compris
  },
  keyboard = {
    layout = "", -- comme "fr" ; vide, celle du système
    variant = "",
    model = "",
    options = "",
    rules = "",
    repeat_rate = 30, -- répétitions par seconde d'une touche tenue
    repeat_delay = 400, -- avant la première, en millisecondes
    numlock = false,
  },
  mouse = {
    follow = false, -- la fenêtre survolée devient active
    natural_scroll = false, -- la molette suit le contenu
    sensitivity = 0.0, -- vitesse du pointeur, de -1 à 1
    scroll_factor = 1.0, -- ce que fait défiler un cran de molette
    left_handed = false, -- les deux boutons principaux échangés
    no_warps = false, -- la souris reste sur son moniteur quand le clavier en change
    drag_threshold = 0, -- pixels parcourus avant de déplacer plutôt que cliquer
    acceleration = "", -- "adaptive" (comme vide), "flat" ou "custom <pas> <points>"
    no_acceleration = false, -- les pas bruts de la souris, sans vitesse ni courbe
  },
  touchpad = {
    natural_scroll = false, -- les doigts traînent la vue
    scroll_factor = 1.0, -- ce que fait défiler un glissement
    tap = true, -- une brève pose d'un à trois doigts clique
    flip_x = false,
    flip_y = false,
  },
  touchscreen = {
    enabled = true,
    output = "[[Auto]]", -- le moniteur que couvre la dalle ; "HDMI-A-2" pour le nommer
    transform = 0, -- la dalle tourne avec son moniteur ; 1 à 7, comme un moniteur
  },
  gestures = {
    -- Les doigts qui mènent la vue, par `hl.gesture` et l'action "workspace".
    distance = 300, -- pixels d'un écran au suivant
    invert = true, -- la vue va contre les doigts, comme s'ils la tenaient
    switch_ratio = 0.5, -- au-delà de cette part, l'écran change
    switch_speed = 30, -- assez vite, il change avant ; 0 : jamais
    create_new = true, -- au-delà du dernier, un écran neuf
    lock_direction = true, -- parti d'un côté, on ne va pas de l'autre
    lock_threshold = 10,
    endless = false, -- plusieurs écrans sans lever les doigts
    all_numbers = false, -- aussi les numéros sans fenêtre
    snap_to_columns = true, -- "scroll_move" s'arrête sur une colonne
    -- Sur le plan infini, trois doigts mènent la vue partout, et pincer à trois
    -- (à deux hors d'une fenêtre) fait reculer du plan. Un `hl.gesture` posé
    -- pour les mêmes doigts passe avant.
    plane_speed = 1.5, -- 1 : tout le pavé vaut une vue ; 0 : trois doigts n'y font rien
  },
  xwayland = {
    -- Vrai : les pixels X11 restent bruts, posés sur ceux de l'écran, nets.
    -- Faux : Xwayland les met à l'échelle de l'écran lui-même.
    raw_pixels = true,
  },
  -- Ce que les écrans peuvent faire de leur balayage (AFF-5). Défauts de
  -- Hyprland : `misc:vrr` à 0, `general:allow_tearing` à faux.
  display = {
    -- Le vrr demandé à chaque écran : 0 jamais, 1 toujours, 2 sur une
    -- fenêtre plein écran, 3 la même quand elle dit jeu ou vidéo.
    vrr = 0,
    -- Les images d'une fenêtre plein écran qui les demandent — par le
    -- protocole `tearing-control` ou la règle `immediate` — passées sans
    -- attendre le balayage. Éteint, chaque image attend son tour.
    allow_tearing = false,
    -- L'HDR qu'une fenêtre plein écran arme seule (AFF-6) : 0 jamais,
    -- 1 quand la fenêtre déclare une image HDR par le protocole
    -- color-management, 2 la même là où l'EDID dit HDR. Ni l'un ni l'autre
    -- n'existe encore — le protocole n'est pas servi par smithay à la
    -- révision épinglée, et Kinesis ne lit pas l'EDID — donc aucune
    -- fenêtre ne l'arme seule pour l'instant (PARITE.md). Le défaut est
    -- celui d'Hyprland 0.57.2, lu par le duel : 1.
    auto_hdr = 1,
  },
  -- Qui dessine : "gles", ou "wgpu" sur Vulkan. Lu au démarrage de la
  -- session ; sans Vulkan, GLES dessine quand même.
  render = { backend = "gles" },
  -- Les portes des protocoles sensibles (SEC-2). Lu à la connexion de chaque
  -- client : ceux déjà là gardent leur décision, les suivants prennent la
  -- nouvelle, sans rien relancer. Chaque refus est journalisé.
  -- Valeurs : "allow" ou "deny".
  permissions = {
    capture = "allow", -- zwlr_screencopy et la famille ext-image-copy-capture (PRO-2)
    virtual_keyboard = "allow", -- les claviers virtuels des méthodes de saisie (PRO-1)
    virtual_pointer = "allow", -- les pointeurs virtuels (PRO-1)
    input_capture = "allow", -- capture des entrées (ENT-3) : le portail InputCapture de hyprdesk la demande
  },
})

-- Les raccourcis. Dans le bac à sable, `Super` appartient à la session hôte :
-- Kinesis prend `Alt`.
local mod = "ALT"
local dsp = kinesis.dsp

for touche, sens in pairs({ left = "left", right = "right", up = "up", down = "down" }) do
  kinesis.bind(mod .. " + " .. touche, dsp.focus({ direction = sens }))
  kinesis.bind(mod .. " + SHIFT + " .. touche, dsp.window.move({ direction = sens }))
end
for touche, pas in pairs({ left = { -40, 0 }, right = { 40, 0 }, up = { 0, -40 }, down = { 0, 40 } }) do
  kinesis.bind(
    mod .. " + CTRL + " .. touche,
    dsp.window.resize({ x = pas[1], y = pas[2], relative = true }),
    { repeating = true }
  )
end

-- Les chiffres par leur place : la même sur tous les claviers. 1 a le code 10.
for numero = 1, 9 do
  local touche = "code:" .. (numero + 9)
  kinesis.bind(mod .. " + " .. touche, dsp.focus({ workspace = numero }))
  kinesis.bind(mod .. " + SHIFT + " .. touche, dsp.window.move({ workspace = numero }))
end
kinesis.bind(mod .. " + Home", dsp.focus({ workspace = 1 }))

kinesis.bind(mod .. " + Return", dsp.exec_cmd(os.getenv("KINESIS_TERMINAL") or "kitty"))
kinesis.bind(mod .. " + Q", dsp.window.close())
kinesis.bind(mod .. " + V", dsp.window.float())
-- En veille (DRI-5) : l'application se ferme, son image reste. Un clic, ou
-- ALT + SHIFT + S sur elle, la relance au même endroit.
kinesis.bind(mod .. " + S", dsp.window.sleep())
kinesis.bind(mod .. " + SHIFT + S", dsp.window.wake())
kinesis.bind(mod .. " + F", dsp.window.fullscreen())
kinesis.bind(mod .. " + M", dsp.window.fullscreen({ mode = "maximized" }))
kinesis.bind(mod .. " + P", dsp.window.pin())
-- Un widget (DRI-7) : fixée à son point du plan, elle défile avec lui.
kinesis.bind(mod .. " + SHIFT + P", dsp.window.anchor({ to = "plane" }))
kinesis.bind(mod .. " + C", dsp.window.center())
kinesis.bind(mod .. " + J", dsp.layout("togglesplit"))

-- À la souris : la vue, une fenêtre, son coin.
kinesis.bind(mod .. " + mouse:272", dsp.pan(), { mouse = true })
kinesis.bind(mod .. " + SHIFT + mouse:272", dsp.window.drag(), { mouse = true })
kinesis.bind(mod .. " + mouse:273", dsp.window.resize(), { mouse = true })

-- La loupe d'accessibilité (A11Y-1) : grossir l'écran autour du pointeur,
-- étape par étape, puis revenir à 100 %.
kinesis.bind(mod .. " + Z", dsp.zoom_in())
kinesis.bind(mod .. " + SHIFT + Z", dsp.zoom_out())

-- Le zoom du plan (ZOO-1), par la place des touches : `-` recule, `=`
-- s'approche, `0` revient à 100 %. De loin, un clic mène à ce qu'il touche.
kinesis.bind(mod .. " + code:20", dsp.scale("out"))
kinesis.bind(mod .. " + code:21", dsp.scale("in"))
kinesis.bind(mod .. " + code:19", dsp.scale(100))
-- L'atlas (ZOO-2) : tous les écrans d'un coup. On y porte une fenêtre à la
-- souris vers un autre écran, ou vers une place libre.
kinesis.bind(mod .. " + A", dsp.atlas())

-- Un univers par moniteur : `row` (côte à côte), `grid`, `pan` (plan sans
-- bords) ou `globe` (on en fait le tour), et son nombre d'écrans. Chaque
-- moniteur compte les siens à partir de 1. Le plan sans bords n'a pas
-- d'écrans : toutes les fenêtres y flottent, la vue va partout, et les
-- numéros sont des lieux où revenir.
-- hl.workspace_rule({ workspace = "m[*]", universe = "grid", workspaces = 6, columns = 3 })
-- kinesis.bind(mod .. " + CTRL + right", dsp.workspace.beside({ direction = "right" }))

-- Cet écran change de disposition : dwindle, master, scrolling, monocle, free,
-- et retrouve chacune comme il l'a laissée.
kinesis.bind(mod .. " + CTRL + L", dsp.workspace.layout({ name = "next" }))
-- Ce que chacune sait faire se demande par `dsp.layout`, comme :
-- kinesis.bind(mod .. " + E", dsp.layout("balance")) -- dwindle : parts égales
-- kinesis.bind(mod .. " + R", dsp.layout("orientationnext")) -- master
-- kinesis.bind(mod .. " + Tab", dsp.layout("focus last")) -- monocle

-- Un îlot (DISP-10) : des fenêtres du plan libre qui vont ensemble, sous un
-- nom. `I` en fait un de la fenêtre active et de celles qui lui sont collées,
-- SHIFT le défait, CTRL le range autrement, et la souris l'emporte entier.
kinesis.bind(mod .. " + I", dsp.island.create({ from = "snapped" }))
kinesis.bind(mod .. " + SHIFT + I", dsp.island.dissolve())
kinesis.bind(mod .. " + CTRL + I", dsp.island.layout({ layout = "next" }))
kinesis.bind(mod .. " + CTRL + SHIFT + mouse:272", dsp.island.drag(), { mouse = true })
-- La carte du plan libre (DISP-11) : un clic y mène la vue.
kinesis.bind(mod .. " + N", dsp.minimap())

-- Au pavé tactile, `hl.gesture` donne n'importe laquelle de ces actions aux
-- doigts :
-- hl.gesture({ fingers = 4, direction = "up", action = function()
--   hl.dispatch(dsp.workspace.layout({ name = "next" }))
-- end })

-- Un programme retient la souris (un jeu, une machine virtuelle) : la
-- libérer. Un clic dans sa fenêtre la lui rend (QUO-11).
kinesis.bind(mod .. " + Escape", dsp.release_pointer())

-- Un favori de lieu (DRI-4) : SHIFT garde ce qu'on regarde, sans SHIFT on y
-- revient, chaque fenêtre à sa place. Autant de noms que de touches.
kinesis.bind(mod .. " + SHIFT + B", dsp.bookmark.save("favorite"))
kinesis.bind(mod .. " + B", dsp.bookmark.go("favorite"))
