-- Les tournures qu'on rencontre dans une vraie configuration.
local mod = "SUPER"
local couleurs = { "rgba(33ccffee)", "rgba(00ff99ee)" }

hl.monitor({ output = "DP-1", mode = "2560x1440@144", position = "0x0", scale = 1.25 })
hl.env("XCURSOR_SIZE", "24")
hl.config({
  general = { gaps_in = 5, gaps_out = { top = 8, left = 8 }, col = { active_border = { colors = couleurs, angle = 45 } } },
  decoration = { rounding = 10, blur = {} },
})
-- L'appel garde la valeur du moment.
couleurs[1] = "modifiée après coup"

for i = 1, 9 do
  hl.bind(mod .. " + " .. i, hl.dsp.focus({ workspace = i }))
  hl.bind(("%s + SHIFT + %d"):format(mod, i), hl.dsp.window.move({ workspace = i, follow = false }))
end
hl.bind(mod .. " + F", function()
  local fenetre = hl.get_active_window()
  if fenetre then hl.dispatch(hl.dsp.window.float({ action = "toggle" })) end
end)
hl.on("window.open", function(fenetre) hl.notification.create({ text = fenetre.class }) end)

local regle = hl.window_rule({ match = { class = "^(pavucontrol)$" }, float = true, size = { 800, 600 } })
regle:set_enabled(false)
for _, ecran in ipairs(hl.get_monitors()) do error("aucun écran au démarrage") end
hl.config({ misc = { vfr = 1 // 1 == 1, scale = 3 / 2, grand = 1 << 40 } })
