use super::*;

fn line(s: &str) -> Line {
    Line::written(s, Spelling::new("a.j", 1, 1), None)
}

fn made(s: &str) -> (String, Vec<String>) {
    let (l, e) = format_calls(&line(s));
    (l.text, e.into_iter().map(|(_, m)| m).collect())
}

#[test]
fn formats_made_into_strings() {
    assert_eq!(made("set s = sprintf(\"%i of %i\", a, b + 1)").0, "set s = (I2S(a) + \" of \" + I2S(b + 1))");
    assert_eq!(made("set s = sprintf(\"hi %s!\", \"you\")").0, "set s = \"hi you!\"");
    assert_eq!(made("set s = sprintf(\"%s\", name)").0, "set s = name");
    assert_eq!(made("set s = sprintf(\"\\%i is %v\", 5)").0, "set s = \"%i is 5\"");
    assert_eq!(made("printf(\"%p has %igold, %b\", p, g, ok)").0, "DisplayTimedTextToPlayer(GetLocalPlayer(), 0, 0, 10, GetPlayerName(p) + \" has |cffffcc00\" + I2S(g) + \"|r, \" + cj_print_b(ok))");
    assert_eq!(made("call sDialogAddButton(d, \"^ipc: %r\", 0, x, 'A')").0, "call DialogAddButton(d, cj_print_pc(Player(0)) + \": \" + R2S(x), 'A')");
    assert_eq!(made("sSetTextTagText(t, \"%h\", u, 0.02)").0, "SetTextTagText(t, I2S(GetHandleId(u)), 0.02)");
    // In another's arguments; the same name as a part of another's.
    assert_eq!(made("printf(\"<%s>\", sprintf(\"%i\", 1))").0, "DisplayTimedTextToPlayer(GetLocalPlayer(), 0, 0, 10, \"<\" + I2S(1) + \">\")");
    assert_eq!(made("call my_sprintf(\"%i\")").0, "call my_sprintf(\"%i\")");
    assert_eq!(made("set s = \"sprintf(\\\"%i\\\")\"").0, "set s = \"sprintf(\\\"%i\\\")\"");
}

#[test]
fn a_format_wrong_is_said() {
    assert_eq!(made("printf(s, 1)").1, ["printf's format isn't a string literal: s"]);
    assert_eq!(made("printf(\"%i %i\", 1)").1, ["printf: no argument for its %i"]);
    assert_eq!(made("printf(\"%i\", 1, 2)").1, ["printf: 1 argument(s) more than its format takes"]);
}

#[test]
fn what_is_made_is_where_the_call_is_and_its_arguments_where_they_are() {
    let (l, _) = format_calls(&line("x = sprintf(\"%i\", count)"));
    assert_eq!(l.text, "x = I2S(count)");
    assert_eq!(l.origin(5).map(|(s, _)| s.col), Some(5));
    // `count`: column 19 written.
    assert_eq!(l.origin(9).map(|(s, _)| s.col), Some(19));
}

#[test]
fn the_orders() {
    let all: Vec<_> = orders().collect();
    assert!(all.contains(&("smart", 851971, true)) && all.contains(&("stunned", 851973, false)), "{}", all.len());
    let text = order();
    assert!(text.contains("order_smart = 851971") && text.contains("<OrderId(\"smart\")> = 851971") && !text.contains("<OrderId(\"stunned\")>"));
}

/// Over the game's scripts (`War3.mpq/extract`, when there).
#[test]
#[ignore]
fn over_the_game_s_scripts() {
    let read = |n: &str| std::fs::read(format!("../War3.mpq/extract/Scripts/{n}")).ok().map(|b| String::from_utf8_lossy(&b).into_owned());
    let common = read("common.j").unwrap();
    let blizzard = read("Blizzard.j").unwrap();
    let ex = types_ex(&common, false);
    let anti = antibj(&common, &blizzard);
    println!("{ex}\n{}", anti.lines().count());
    for l in anti.lines().filter(|l| !l.contains("bj_")).take(40) {
        println!("{l}");
    }
}
