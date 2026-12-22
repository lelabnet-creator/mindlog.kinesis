//! `luna-core` 4.0.3 mistranslates four expressions, without saying anything:
//! a key or a value erases another one. `crates/luna-core` fixes them; this
//! test fails if one goes back to a version that is not.
//!
//! Found by comparing luna to the official Lua on programs drawn at random.
//! After the fix: 1.2 million expressions, no difference.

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
fn luna_translates_tables_correctly() {
    let mut vm = Vm::new(LuaVersion::Lua55);
    vm.set_jit_enabled(false);
    vm.open_all_libs();
    let cas = vm.load_buffer(CAS.as_bytes(), b"=cas", None).unwrap();
    if let Err(erreur) = vm.call_value(cas, &[]) {
        panic!("{}", vm.error_text(&erreur));
    }
}
