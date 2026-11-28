use super::*;
use crate::from_jass::{Source, module};

const COMMON: &str = "\
type agent extends handle
type trigger extends agent
type unit extends agent
type boolexpr extends agent
type conditionfunc extends boolexpr
type triggercondition extends agent
native CreateTrigger takes nothing returns trigger
native TriggerEvaluate takes trigger t returns boolean
native Condition takes code func returns conditionfunc
native TriggerAddCondition takes trigger t, boolexpr c returns triggercondition
native KillUnit takes unit u returns nothing
native I2S takes integer i returns string
";

/// What `files` build into, checked: it reads as the game's JASS (no rule
/// of `pure`), and its names and types are right over `COMMON`.
fn built(files: &[(&str, &str)]) -> String {
    let sources: Vec<Source> = files.iter().map(|(name, text)| Source { name, text }).collect();
    let out = build(&module(&sources).unwrap()).unwrap_or_else(|e| panic!("{e:?}"));
    let program = jass_rs::parse(&out).unwrap_or_else(|e| panic!("line {}: {}\n{out}", e.line, e.message));
    let pure: Vec<_> = jass_rs::lint(&program)
        .into_iter()
        .filter(|d| parser_rs::find_rule(d.rule).is_some_and(|r| r.groups.contains(&parser_rs::group::STRICT)) || d.rule == parser_rs::rule::DUPLICATE_DECLARATION)
        .collect();
    assert!(pure.is_empty(), "{pure:?}\n{out}");
    let common = jass_rs::names::Declarations::of(&jass_rs::parse(COMMON).unwrap());
    // Errors, and what a build must take care of (a name hidden).
    let problems: Vec<_> = jass_rs::names::check(&program, &[&common]).into_iter().filter(|d| d.level == jass_rs::Level::Error || d.rule == parser_rs::rule::SHADOWED_GLOBAL || d.rule == parser_rs::rule::SHADOWED_NAME).collect();
    assert!(problems.is_empty(), "{problems:?}\n{out}");
    // Calls go only up.
    let mut seen: HashSet<String> = common.functions.keys().cloned().collect();
    for item in &program.items {
        if let jass_rs::ast::TopLevel::Function(f) = item {
            seen.insert(f.sig.name.clone());
            let ir = crate::from_jass::module(&[Source { name: "x", text: &out }]).unwrap();
            let me = ir.functions.iter().find(|g| g.sig.name == f.sig.name).unwrap();
            for c in called(&me.body) {
                assert!(seen.contains(&c), "{} calls {c}, which is below it\n{out}", f.sig.name);
            }
        }
    }
    out
}

#[test]
fn this_toolchains_jass_as_the_games() {
    let out = built(&[(
        "a.j",
        "\
function F returns integer
    integer i = 1
    i = i + 2 * (3 - 1)
    KillUnit(null)
    if i > 0 then
        string s = I2S(i)
        unit array us
        us[i] = null
    endif
    return -(-i)
endfunction
",
    )]);
    assert_eq!(
        out,
        "\
globals
endglobals

function F takes nothing returns integer
    local integer i = 1
    local string s
    local unit array us
    set i = i + 2 * (3 - 1)
    call KillUnit(null)
    if i > 0 then
        set s = I2S(i)
        set us[i] = null
    endif
    return - -i
endfunction
"
    );
}

#[test]
fn extended_jass_as_the_games() {
    // `!`, `&&`, `||`, `+=`, `-=` are written as `not`, `and`, `or`,
    // `set x = x + (v)`: the output reads as strict JASS (`built`).
    let out = built(&[(
        "a.j",
        "\
function F takes boolean a, boolean b, integer n returns boolean
    local integer array xs
    local integer i = 0
    set i += 1
    set i -= n - 2
    set xs[i] += 2 * n
    i += 3
    return !a && b || !(i == 1)
endfunction
",
    )]);
    assert!(out.contains("    set i = i + 1\n    set i = i - (n - 2)\n    set xs[i] = xs[i] + 2 * n\n    set i = i + 3\n"), "{out}");
    assert!(out.contains("    return not a and b or not (i == 1)\n"), "{out}");
}

#[test]
fn precedence_as_the_game_reads_it() {
    // `and` binds looser than `or`: what's written is kept.
    let out = built(&[(
        "a.j",
        "function F takes boolean a, boolean b, boolean c returns boolean\n    return (a and b) or c\nendfunction\nfunction G takes boolean a, boolean b, boolean c returns boolean\n    return a and (b or c)\nendfunction\nfunction H takes integer x returns boolean\n    return not (x == 1) and x - (1 - 2) > 0\nendfunction\n",
    )]);
    assert!(out.contains("return (a and b) or c\n"), "{out}");
    assert!(out.contains("return a and b or c\n"), "{out}");
    assert!(out.contains("return not (x == 1) and x - (1 - 2) > 0\n"), "{out}");
}

#[test]
fn functions_after_what_they_call() {
    let out = built(&[
        ("a.j", "function A\n    B()\nendfunction\nfunction main\n    A()\nendfunction\n"),
        ("b.j", "function B\n    C()\nendfunction\nfunction C\nendfunction\nfunction config\nendfunction\n"),
    ]);
    let order: Vec<&str> = out.lines().filter_map(|l| l.strip_prefix("function ")).map(|l| l.split(' ').next().unwrap()).collect();
    assert_eq!(order, ["C", "B", "A", "config", "main"]);
}

#[test]
fn calls_in_a_cycle_go_through_a_trigger() {
    let out = built(&[(
        "a.j",
        "\
function Even takes integer n returns boolean
    if n == 0 then
        return true
    endif
    return Odd(n - 1)
endfunction
function Odd takes integer n returns boolean
    if n == 0 then
        return false
    endif
    return Even(n - 1)
endfunction
function Start
    Condition(function Start)
endfunction
",
    )]);
    for part in [
        "    trigger wcb__trig_Odd\n    integer wcb__arg_Odd_0\n    boolean wcb__ret_Odd\n",
        "function wcb__call_Odd takes integer n returns boolean\n    set wcb__arg_Odd_0 = n\n    call TriggerEvaluate(wcb__trig_Odd)\n    return wcb__ret_Odd\nendfunction\n",
        "    return wcb__call_Odd(n - 1)\n",
        "function wcb__thunk_Odd takes nothing returns boolean\n    set wcb__ret_Odd = Odd(wcb__arg_Odd_0)\n    return true\nendfunction\n",
        // Made where the game starts.
        "function main takes nothing returns nothing\n    set wcb__trig_Odd = CreateTrigger()\n    call TriggerAddCondition(wcb__trig_Odd, Condition(function wcb__thunk_Odd))\nendfunction\n",
        // Itself: fine as it is.
        "    call Condition(function Start)\n",
    ] {
        assert!(out.contains(part), "{part}\n---\n{out}");
    }
}

#[test]
fn mains_and_configs_merged() {
    let out = built(&[
        ("a.j", "function main\n    integer i = 1\n    KillUnit(null)\nendfunction\nfunction config\n    integer i = 2\nendfunction\n"),
        ("b.j", "function main\n    integer i = 3\n    I2S(i)\nendfunction\n"),
    ]);
    assert!(out.contains("function main takes nothing returns nothing\n    local integer i = 1\n    local integer i__2\n    call KillUnit(null)\n    set i__2 = 3\n    call I2S(i__2)\nendfunction\n"), "{out}");
    assert_eq!(out.matches("function main").count(), 1);
}

#[test]
fn globals_after_what_they_read_and_calls_into_main() {
    let out = built(&[(
        "a.j",
        "integer b = a + 1\ninteger a = 1\ntrigger t = CreateTrigger()\nstring s = Name(a)\nfunction Name takes integer i returns string\n    return I2S(i)\nendfunction\n",
    )]);
    assert!(out.starts_with("globals\n    integer a = 1\n    integer b = a + 1\n    trigger t = CreateTrigger()\n    string s\nendglobals\n"), "{out}");
    assert!(out.contains("function main takes nothing returns nothing\n    set s = Name(a)\nendfunction\n"), "{out}");
    // A constant can't wait for main.
    let e = build(&module(&[Source { name: "c.j", text: "constant string S = N()\nfunction N returns string\n    return \"\"\nendfunction\n" }]).unwrap()).unwrap_err();
    assert!(e[0].message.contains("the constant 'S' is set by calling 'N'"), "{e:?}");
    let e = build(&module(&[Source { name: "c.j", text: "integer a = b\ninteger b = a\n" }]).unwrap()).unwrap_err();
    assert!(e[0].message.contains("reads itself"), "{e:?}");
}

/// Extended JASS hides any name; the game, only a global variable's. A
/// build renames every parameter and local named as a global, a function,
/// a type or `alias` (`x__l`), so the output reads as strict JASS and a
/// local never takes a global's place.
#[test]
fn hidden_names_renamed() {
    let out = built(&[(
        "a.j",
        "\
globals
    integer g = 1
endglobals
function Helper takes nothing returns integer
    return g
endfunction
function F takes integer g, unit unit returns integer
    local integer Helper = g
    local integer alias = Helper + 1
    return alias + Helper()
endfunction
",
    )]);
    assert!(out.contains("function F takes integer g__l, unit unit__l returns integer\n    local integer Helper__l = g__l\n    local integer alias__l = Helper__l + 1\n    return alias__l + Helper()\n"), "{out}");
}

/// A local declared again in another block (cJass's blocks): of its type,
/// the one there is; of another, a name of its own for the rest of its
/// block.
#[test]
fn locals_declared_again_in_blocks() {
    let src = "// vJASS\nfunction F takes boolean b returns nothing\n    if b then\n        local integer cam = 1\n        call G(cam)\n    else\n        local integer cam = 2\n        call G(cam)\n    endif\n    if b then\n        local real cam = 1.5\n        call H(cam)\n    endif\nendfunction\nfunction G takes integer i returns nothing\nendfunction\nfunction H takes real r returns nothing\nendfunction\n";
    let m = crate::from_jass::module(&[crate::from_jass::Source { name: "t.j", text: src }]).unwrap();
    let out = build(&m).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(out.matches("local integer cam\n").count(), 1, "{out}");
    assert!(out.contains("local real cam__2") && out.contains("call H(cam__2)") && out.contains("call G(cam)"), "{out}");
}

/// A local of a parameter's name in a block: of its type, the parameter;
/// of another, a name of its own.
#[test]
fn a_local_of_a_parameter_s_name() {
    let src = "// vJASS\nfunction F takes integer e returns nothing\n    if e > 0 then\n        local integer e = 2\n        call G(e)\n    endif\n    if e > 0 then\n        local real e = 1.5\n    endif\nendfunction\nfunction G takes integer i returns nothing\nendfunction\n";
    let m = crate::from_jass::module(&[crate::from_jass::Source { name: "t.j", text: src }]).unwrap();
    let out = build(&m).unwrap_or_else(|e| panic!("{e:?}"));
    assert!(!out.contains("local integer e\n") && out.contains("set e = 2") && out.contains("local real e__2"), "{out}");
}
