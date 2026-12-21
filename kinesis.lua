-- La configuration de Kinesis dans le bac à sable, avec les réglages d'origine.
-- Enregistrer suffit : ils prennent effet aussitôt, sans rien relancer.
--
-- Ailleurs, Kinesis lit ~/.config/kinesis/kinesis.lua.

kinesis.config({
  mouvement = {
    raideur = 13.0, -- vivacité du glissement d'un écran à l'autre (rad/s)
    elan = 0.18, -- part de la vitesse qui porte la vue après un lancer (s)
  },
  espace = {
    ecart = 120.0, -- vide entre deux écrans virtuels (pixels logiques)
    -- case = { 1920, 1080 }, -- taille d'un écran virtuel ; sans elle, celle de la vue
  },
  fenetres = {
    rangement = "dwindle", -- ou "master"
    bordure = 2,
    entre = 5, -- vide autour de chaque tuile, là où elle a une voisine
    autour = 20, -- vide entre les tuiles et le bord de l'écran
    active = "#73edc2",
    inactive = "#2a3134",
  },
  fond = {
    haut = "#101214",
    bas = "#0a0c0e",
    points_lointains = "#0e1214", -- ajoutés au fond
    points_proches = "#181c1f", -- ajoutés au fond
    contour = "#73edc2", -- contour des écrans virtuels
    force_contour = 0.30,
    parallaxe = 0.45, -- vitesse de la couche lointaine (1 = comme la proche)
  },
})
