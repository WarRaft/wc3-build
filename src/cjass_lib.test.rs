use crate::cjass::{preprocess, Options};

/// `text` (the file `a.j`, cJass all on) preprocessed: its text and errors.
fn run(text: &str) -> (String, Vec<String>) {
    let include = |_: &str, _: &str| None;
    let o = Options { feature: &|_| true, include: &include, debug: false, date: String::new(), time: String::new() };
    let made = preprocess("a.j", text, &o);
    (made.map.text.clone(), made.errors.iter().map(|(s, m)| format!("{}:{}: {m}", s.file, s.line)).collect())
}

/// The last lines `text` makes past the library (its own), trimmed.
fn made(text: &str) -> (Vec<String>, Vec<String>) {
    let (t, e) = run(text);
    let lines: Vec<String> = t.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
    let from = lines.iter().rposition(|l| l == "endlibrary").map_or(0, |k| k + 1);
    (lines[from..].to_vec(), e)
}

#[test]
fn every_library_file_reads_clean() {
    for f in ["cj_types.j", "cj_types_priv.j", "cj_typesEx.j", "cj_typesEX_priv.j", "cj_order.j", "cj_print.j"] {
        let (_, e) = run(&format!("include \"{f}\"\n"));
        assert!(e.is_empty(), "{f}: {e:?}");
    }
}

#[test]
fn formats_as_adichelper_makes_them() {
    let (t, e) = made("include \"cj_print.j\"\nprintf(\"%i of %p: %s, %b \\% %r^ilumb\", i, p, \"you\", ok, x, w)\ns = sprintf(\"%h\", u)\ns = sprintf(name)\nsDialogAddButton(d, \"%ipc\", 0, 'A')\n");
    assert!(e.is_empty(), "{e:?}");
    assert_eq!(
        t,
        [
            "DisplayTimedTextToPlayer(GetLocalPlayer(), 0., 0., 60.,  I2S(i) + \" of \" + cj_sprintf_p[GetPlayerId(p)] + \": you, \" + cj_sprintf_b2s(ok) + \" % \" + R2S(x) + \"|cff00c850\" + I2S(w) + \"|r\" )",
            "s = I2S(GetHandleId(u))",
            "s = name",
            "DialogAddButton (d,  cj_sprintf_pc[0], 'A' )",
        ]
    );
}

/// The manual's 6.3.2: a user's kinds, `setdef cj_sprintf_argTyp_User`,
/// after the library's own, and back to none.
#[test]
fn a_user_s_kinds() {
    let (t, e) = made("include \"cj_print.j\"\nsetdef cj_sprintf_argTyp_User = \"^u^=<GetUnitName($)>^xy^=(<R2S(GetUnitX($))>, <R2S(GetUnitY($))>)\"\ns = sprintf(\"%u at %xy\", a, b, b)\nsetdef cj_sprintf_argTyp_User =\ns = sprintf(\"%u\", a)\n");
    assert_eq!(t[0], "s = GetUnitName(a) + \" at (\" + R2S(GetUnitX(b)) + \", \" + R2S(GetUnitY(b)) + \")\"");
    assert_eq!(t[1], "s = (***unknown type***) + \"u\"");
    assert_eq!(e, ["a.j:5: an unknown type in the format: %u"]);
}

#[test]
fn a_format_wrong_is_said() {
    let (t, e) = made("include \"cj_print.j\"\ns = sprintf(\"%i and %i\", a)\n");
    assert_eq!(t, ["s = I2S(a) + \" and \" + I2S((***unknown arg***))"]);
    assert_eq!(e, ["a.j:2: no argument for the format's %i"]);
}

#[test]
fn the_other_files() {
    let (t, e) = made("include \"cj_typesEX.j\"\ninclude \"cj_order.j\"\nt = new timer\nu = new unit(p, 'hfoo')\nq = new player()\nIssueImmediateOrderById(u, OrderId(\"stop\"))\no = order_itemuse00\n");
    assert!(e.is_empty(), "{e:?}");
    let t = t.join("\n");
    for want in ["t = CreateTimer()", "u = CreateUnit(p,'hfoo',0,0,0)", "q = GetLocalPlayer()", "IssueImmediateOrderById(u, 851972)", "o = 852008"] {
        assert!(t.contains(want), "{want}:\n{t}");
    }
}

/// `cj_antibj_base.j` isn't the library's: said why; the project's own is
/// still read.
#[test]
fn antibj_left_out() {
    let (_, e) = run("include \"cj_antibj_base.j\"\n");
    assert_eq!(e.len(), 1);
    assert!(e[0].starts_with("a.j:1: cj_antibj_base.j isn't in the library"), "{e:?}");
}
