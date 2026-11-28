use super::*;

fn none(_: &str, _: &str) -> Option<(String, String)> {
    None
}

#[test]
fn textmacros_run_where_named_across_files() {
    let a = "//! textmacro Getter takes NAME, TYPE\nfunction Get$NAME$ takes nothing returns $TYPE$\n    return $NAME$\nendfunction\n//! endtextmacro\nglobals\nendglobals\n";
    let b = "//! runtextmacro Getter(\"Gold\", \"integer\")\n//! runtextmacro optional Missing()\n//! novjass\nnot code\n//! endnovjass\n//! runtextmacro Getter(\"x1\", \"real\")\n";
    let out = expand(&[("a.j", a), ("b.j", b)], &none).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(out[0].text, "globals\nendglobals\n");
    assert_eq!(out[0].lines, vec![6, 7]);
    assert_eq!(
        out[1].text,
        "function GetGold takes nothing returns integer\n    return Gold\nendfunction\nfunction Getx1 takes nothing returns real\n    return x1\nendfunction\n"
    );
    // Each line made: the line of the runtextmacro that put it there.
    assert_eq!(out[1].lines, vec![1, 1, 1, 6, 6, 6]);
}

#[test]
fn what_a_textmacro_cant_be() {
    let e = expand(
        &[("a.j", "//! textmacro A\n//! endtextmacro\n//! textmacro A\n//! endtextmacro\n//! textmacro_once B\n//! endtextmacro\n//! textmacro_once B\n//! endtextmacro\n//! runtextmacro A(\"x\")\n//! runtextmacro C()\n//! textmacro R\n//! runtextmacro R()\n//! endtextmacro\n//! textmacro Open\n")],
        &none,
    )
    .unwrap_err();
    let got: Vec<(usize, &str)> = e.iter().map(|e| (e.origin.line, e.message.as_str())).collect();
    assert_eq!(
        got,
        vec![
            (3, "textmacro A is declared already (a.j:1)"),
            (12, "a runtextmacro in the textmacro R (line 11): JassHelper runs none there"),
            (14, "`//! textmacro Open` has no `//! endtextmacro`"),
            (9, "textmacro A takes 0 argument(s), given 1"),
            (10, "no textmacro C"),
        ]
    );
}

/// `//! import`: JassHelper's text put in place, once however many times
/// (`doImport`); in a library, the library's; a Zinc one between
/// `//! zinc` and `//! endzinc`; each line where it's written.
#[test]
fn an_import_is_its_text_in_place() {
    let import = |_: &str, path: &str| -> Option<(String, String)> {
        match path {
            "lib.j" => Some(("lib.j".into(), "//! import \"a.j\"\nfunction L takes nothing returns nothing\nendfunction\n".into())),
            "z" => Some(("z".into(), "function Z() {}\n".into())),
            "a.j" => Some(("a.j".into(), String::new())),
            _ => None,
        }
    };
    let out = expand(&[("a.j", "library A\n//! import \"lib.j\"\nendlibrary\n//! import zinc \"z\"\n//! import comment \"docs\"\n//! import \"lib.j\"\n")], &import).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].text, "library A\nfunction L takes nothing returns nothing\nendfunction\nendlibrary\n//! zinc\nfunction Z() {}\n//! endzinc\n");
    // `function L`: lib.j's line 2, said at the import (a.j:2).
    assert_eq!(out[0].map.origin(2, 1).map(|(s, _)| (s.file, s.line)), Some(("lib.j".into(), 2)));
    assert_eq!(out[0].lines, [1, 2, 2, 3, 4, 4, 4]);
    let e = expand(&[("a.j", "//! import \"nope\"\n")], &import).unwrap_err();
    assert_eq!(e[0].message, "`//! import`: no file \"nope\"");
    // A given file imported by another: that one's, not read alone.
    let out = expand(&[("b.j", "//! import \"lib.j\"\n"), ("lib.j", "function L takes nothing returns nothing\nendfunction\n")], &|_, p| (p == "lib.j").then(|| ("lib.j".to_string(), "function L takes nothing returns nothing\nendfunction\n".to_string()))).unwrap();
    assert_eq!(out.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(), ["b.j"]);
}

#[test]
fn every_piece_knows_where_it_s_written() {
    let a = "//! textmacro Init takes NAME\nfunction $NAME$_init takes nothing returns nothing\nendfunction\n//! endtextmacro\n";
    let b = "\n//! runtextmacro Init(\"Hero\")\n";
    let out = expand(&[("a.j", a), ("b.j", b)], &|_, _| None).unwrap();
    let m = &out[1].map;
    assert_eq!(m.text, "\nfunction Hero_init takes nothing returns nothing\nendfunction\n");
    // `function ` is the macro's body (a.j:2), `Hero` the argument where
    // it's given (b.j:2, its column), `_init` the body again.
    assert_eq!(m.origin(2, 1).map(|(s, _)| (s.file, s.line, s.col)), Some(("a.j".into(), 2, 1)));
    assert_eq!(m.origin(2, 10).map(|(s, _)| (s.file, s.line, s.col)), Some(("b.j".into(), 2, 24)));
    assert_eq!(m.origin(2, 14).map(|(s, _)| (s.file, s.line, s.col)), Some(("a.j".into(), 2, 16)));
    // The expansion: Init, defined at a.j:1, used at b.j:2.
    let (_, e) = m.origin(2, 1).unwrap();
    let chain = m.chain(e);
    assert_eq!(chain.iter().map(|e| (e.name.as_str(), e.defined.line, e.used.file.as_str(), e.used.line)).collect::<Vec<_>>(), [("Init", 1, "b.j", 2)]);
    // And each line is said where the macro is used, as before.
    assert_eq!(out[1].lines, [1, 2, 2]);
}


/// As JassHelper 0.A.2.B reads its directives (`../vjass/jasshelper.pas`).
#[test]
fn directives_as_jasshelper_reads_them() {
    // Not in a `/* */` comment (nested ones counted); `//!word` no
    // directive; `novjass` nested; `textmacro_once` after a `textmacro`
    // none; `takes a b`; `\"` in an argument a `"`, after `)` passed
    // over; `$X$Y$`: `Y` not looked at.
    let a = "/* //! textmacro C\n /* */ //! novjass\n*/\n//!novjass\n//! textmacro T takes A B\nset s = \"$A$\" + $B$ // $X$B$\n//! endtextmacro\n//! textmacro_once T\n//! endtextmacro\n//! novjass\n//! novjass\n//! endnovjass\nhidden\n//! endnovjass\n//! runtextmacro T(\"\\\"q\\\"\", \"x\") // after\n";
    let out = expand(&[("a.j", a)], &none).unwrap_or_else(|e| panic!("{e:?}"));
    let made: Vec<&str> = out[0].text.lines().collect();
    assert_eq!(made, ["/* //! textmacro C", " /* */ //! novjass", "*/", "//!novjass", "set s = \"\"q\"\" + x // $X$B$"]);
}

#[test]
fn what_jasshelper_says_of_directives() {
    let e = expand(
        &[("a.j", "//! textmacro A takes 1x, b, b\n//! textmacro B\n//! endtextmacro\n//! endnovjass\n//! library L\n//! initstructs\n//! runtextmacro A(\"a\",)\n")],
        &none,
    )
    .unwrap_err();
    let got: Vec<(usize, &str)> = e.iter().map(|e| (e.origin.line, e.message.as_str())).collect();
    assert_eq!(
        got,
        [
            (1, "`//! textmacro A`: 1x isn't a parameter's name"),
            (1, "`//! textmacro A`: the parameter b twice"),
            (2, "a textmacro in the textmacro A (line 1): textmacros don't nest"),
            (4, "`//! endnovjass` without its `//! novjass`"),
            (5, "`//! library` is JassHelper's old syntax: `library` without the `//!`"),
            (6, "`//! initstructs` is JassHelper's own, not for code"),
            (7, "`//! runtextmacro A`: an argument expected after `,`"),
        ]
    );
}

/// An import: not in `novjass` nor a comment; in `//! zinc`, Zinc's; an
/// `externalblock`'s lines that aren't `//! i` stay code.
#[test]
fn imports_and_external_blocks_as_jasshelper_has_them() {
    let import = |_: &str, path: &str| Some((path.to_string(), String::new()));
    let a = "//! novjass\n//! import \"no.j\"\n//! endnovjass\n/* //! import \"no2.j\" */\n//! zinc\n//! import \"z\"\n//! endzinc\n//! externalblock T\n//! i one\ncode\n//! endexternalblock\n";
    let out = expand(&[("a.j", a)], &import).unwrap_or_else(|e| panic!("{e:?}"));
    assert_eq!(out.len(), 1);
    assert!(out[0].text.contains("//! zinc\n//! endzinc\n") && !out[0].text.contains("no.j") && out[0].text.contains("code\n"), "{}", out[0].text);
    assert_eq!(out[0].externals[0].input.as_deref(), Some("one\n"));
}

/// A file whose last line is empty (no line break after it): each line
/// looked at, none past the last.
#[test]
fn a_last_empty_line() {
    let out = expand(&[("a.j", "function F takes nothing returns nothing\nendfunction\n\n")], &none).unwrap();
    assert_eq!(out[0].text, "function F takes nothing returns nothing\nendfunction\n\n");
    let import = |_: &str, _: &str| Some(("b.j".to_string(), "\n".to_string()));
    assert!(expand(&[("a.j", "//! import \"b.j\"\n")], &import).is_ok());
}
