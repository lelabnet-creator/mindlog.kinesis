-- ~/.config/kinesis/kinesis.lua : hyprdesk sur Kinesis (QUO-19).
--
-- La configuration d'Hyprland, que hyprdesk écrit, est lue telle quelle et
-- reste valide sous Hyprland. Ce qui est propre à Kinesis vient ensuite, ici
-- et nulle part ailleurs : le même geste posé deux fois, le dernier l'emporte.
kinesis.include("~/.config/hypr/hyprland.lua")

kinesis.config({
  session = { reprendre = true },
  bords = { defiler = false },
})
