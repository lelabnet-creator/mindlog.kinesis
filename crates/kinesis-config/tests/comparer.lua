-- Joue une configuration et écrit tout ce qu'elle donne, sans ordre laissé au
-- hasard. Passé à luna et au Lua officiel, le résultat doit être le même.
local prelude, noms, fichier, sortie = ...
local dossier = fichier:match("^(.*)/")
local ecrit <close> = assert(io.open(sortie, "w"))
local recolter = assert(load(prelude, "=prelude"))(noms, dossier)

local function texte(valeur)
  if type(valeur) ~= "table" then
    return type(valeur) == "string" and string.format("%q", valeur) or tostring(valeur)
  end
  local morceaux = {}
  for cle, contenu in pairs(valeur) do
    -- Les paires d'une table n'ont pas d'ordre : le rang ne compte pas.
    local rang = valeur.genre == "table" and type(cle) == "number"
    morceaux[#morceaux + 1] = (rang and "" or texte(cle) .. "=") .. texte(contenu)
  end
  table.sort(morceaux)
  return "{" .. table.concat(morceaux, ",") .. "}"
end

local bien, erreur = pcall(dofile, fichier)
ecrit:write(tostring(bien), " ", tostring(erreur), "\n")
local appels, erreurs = recolter()
for _, appel in ipairs(appels) do ecrit:write(texte(appel), "\n") end
for _, rate in ipairs(erreurs) do ecrit:write(rate, "\n") end
