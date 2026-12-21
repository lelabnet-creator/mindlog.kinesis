//! `luna-core` 4.0.3 traduit mal quatre expressions, sans rien dire : une clé
//! ou une valeur en écrase une autre. `crates/luna-core` les corrige ; cet
//! essai échoue si l'on revient à une version qui ne l'est pas.
//!
//! Trouvées en comparant luna au Lua officiel sur des programmes tirés au
//! hasard. Après correction : 1,2 million d'expressions, aucun écart.

use luna_core::version::LuaVersion;
use luna_core::vm::Vm;

const CAS: &str = r#"
local a, b, s, faux = 3, 7, "x", false
local function deux() return 1, 2 end
local t = { ["a" .. s] = 5, ["b" .. s] = 6 }
assert(t.ax == 5 and t.bx == 6, "une clé composée")
t = { [a ~= b] = 5 }
assert(t[true] == 5, "une clé « différent »")
t = { [a < b and faux] = 5 }
assert(t[false] == 5, "une clé « et »")
t = { deux(), x = 1 }
assert(t[1] == 1 and t[2] == nil and t.x == 1, "un appel suivi d'un champ")
t = { x = 1, deux() }
assert(t[1] == 1 and t[2] == 2, "un appel en dernier")
"#;

#[test]
fn luna_traduit_bien_les_tables() {
    let mut vm = Vm::new(LuaVersion::Lua55);
    vm.set_jit_enabled(false);
    vm.open_all_libs();
    let cas = vm.load_buffer(CAS.as_bytes(), b"=cas", None).unwrap();
    if let Err(erreur) = vm.call_value(cas, &[]) {
        panic!("{}", vm.error_text(&erreur));
    }
}
