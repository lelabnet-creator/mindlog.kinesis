---@meta
-- L'API de Kinesis, pour la complétion et la vérification dans l'éditeur.
-- `kinesis --types` écrit ce fichier. `kinesis` offre aussi tout ce qu'offre
-- `hl`, l'API d'Hyprland.

---Une couleur, sous la forme "#rrggbb".
---@alias kinesis.Couleur string

---@class kinesis.Mouvement
---Vivacité du glissement d'un écran à l'autre, en rad/s. Plus que zéro.
---@field raideur? number
---Part de la vitesse qui porte la vue après un lancer, en secondes.
---@field elan? number

---@class kinesis.Espace
---Vide entre deux écrans virtuels, en pixels logiques. Plus que zéro.
---@field ecart? number
---Taille d'un écran virtuel, en pixels logiques : largeur, hauteur. Sans elle,
---celle de la vue.
---@field case? [integer, integer]

---@class kinesis.Fenetres
---Comment les tuiles se partagent l'écran.
---@field rangement? "dwindle"|"master"
---Épaisseur de la bordure, de 0 à 255 pixels.
---@field bordure? integer
---Vide autour de chaque tuile, là où elle a une voisine, de 0 à 255 pixels.
---@field entre? integer
---Vide entre les tuiles et le bord de l'écran, de 0 à 255 pixels.
---@field autour? integer
---Bordure de la fenêtre active.
---@field active? kinesis.Couleur
---Bordure des autres.
---@field inactive? kinesis.Couleur

---@class kinesis.Fond
---@field haut? kinesis.Couleur
---@field bas? kinesis.Couleur
---Lumière ajoutée au fond par la couche lointaine.
---@field points_lointains? kinesis.Couleur
---Lumière ajoutée au fond par la couche proche.
---@field points_proches? kinesis.Couleur
---Contour des écrans virtuels.
---@field contour? kinesis.Couleur
---De 0 (invisible) à 1.
---@field force_contour? number
---Vitesse de la couche lointaine. 1 : comme la proche.
---@field parallaxe? number

---@class kinesis.Reglages
---@field mouvement? kinesis.Mouvement
---@field espace? kinesis.Espace
---@field fenetres? kinesis.Fenetres
---@field fond? kinesis.Fond

---@class kinesis.API : HL.API
kinesis = {}

---Change des réglages. Ceux qu'on ne nomme pas gardent leur valeur.
---@param reglages kinesis.Reglages
function kinesis.config(reglages) end

---La valeur d'un réglage, ou d'un groupe : `"mouvement.raideur"`, `"fond"`.
---@param chemin string
---@return any
function kinesis.get_config(chemin) end
