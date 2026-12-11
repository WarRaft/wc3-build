use crate::from_jass::{Source, module};
use crate::jass::{Options, Script, build_with};

const COMMON: &str = "type agent extends handle\ntype widget extends agent\ntype unit extends widget\ntype group extends agent\ntype player extends handle\n";

/// `text` built for `script` with [`COMMON`]'s types, each line trimmed.
fn built(text: &str, script: Script) -> String {
    let m = module(&[Source { name: "t.j", text }]).unwrap_or_else(|e| panic!("{e:?}"));
    let options = Options { script, game_types: crate::from_jass::types(COMMON), ..Default::default() };
    let out = build_with(&m, &options).unwrap_or_else(|e| panic!("{e:?}")).script;
    out.lines().map(str::trim).collect::<Vec<_>>().join("\n")
}

#[test]
fn handle_types_by_extends() {
    let h = super::handle_types(&crate::from_jass::types(COMMON));
    for t in ["handle", "agent", "widget", "unit", "group", "player"] {
        assert!(h.contains(t), "{t}");
    }
    assert!(!h.contains("integer"));
}

#[test]
fn locals_nulled_at_the_end_and_before_returns() {
    let out = built(
        "function F takes unit u returns nothing\n    local unit v = u\n    local integer i = 0\n    local group g = null\n    if i == 1 then\n        return\n    endif\n    call KillUnit(v)\nendfunction\nfunction main takes nothing returns nothing\nendfunction\n",
        Script::Jass,
    );
    // v given a unit: nulled; g never given one: not; the parameter: not.
    assert!(out.contains("if i == 1 then\nset v = null\nreturn\nendif\ncall KillUnit(v)\nset v = null\nendfunction"), "{out}");
    assert!(!out.contains("set g = null\n") && !out.contains("set u = null"), "{out}");
}

#[test]
fn a_returned_local_goes_through_a_global() {
    let out = built(
        "function F takes nothing returns group\n    local group g = CreateGroup()\n    return g\nendfunction\nfunction main takes nothing returns nothing\nendfunction\n",
        Script::Jass,
    );
    assert!(out.contains("group wc3__ret_group"), "{out}");
    assert!(out.contains("set wc3__ret_group = g\nset g = null\nreturn wc3__ret_group"), "{out}");
}

#[test]
fn the_codes_own_null_not_doubled() {
    let out = built(
        "function F takes nothing returns nothing\n    local unit v = CreateUnit(Player(0), 'hfoo', 0, 0, 0)\n    set v = null\nendfunction\nfunction main takes nothing returns nothing\nendfunction\n",
        Script::Jass,
    );
    assert_eq!(out.matches("set v = null").count(), 1, "{out}");
}

#[test]
fn other_scripts_untouched() {
    let text = "function F takes nothing returns nothing\n    local unit v = CreateUnit(Player(0), 'hfoo', 0, 0, 0)\nendfunction\nfunction main takes nothing returns nothing\nendfunction\n";
    assert!(!built(text, Script::Lua).contains("v = nil"));
}

#[test]
fn common_ais_natives_declared_when_called() {
    let m = module(&[Source { name: "t.j", text: "function F takes unit u returns boolean\n    return UnitAlive(u)\nendfunction\nfunction main takes nothing returns nothing\nendfunction\n" }]).unwrap_or_else(|e| panic!("{e:?}"));
    let ai = crate::from_jass::native_signatures("native UnitAlive takes unit id returns boolean\nnative GetUnitGoldCost takes integer unitid returns integer\n");
    let out = build_with(&m, &Options { ai_natives: ai, ..Default::default() }).unwrap_or_else(|e| panic!("{e:?}")).script;
    // Before the globals (a constant's value may be a native's).
    assert!(out.find("native UnitAlive takes unit id returns boolean\n").is_some_and(|n| n < out.find("globals\n").unwrap()), "{out}");
    assert!(!out.contains("GetUnitGoldCost"), "{out}");
}
