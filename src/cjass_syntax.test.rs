use super::*;

fn all(_: &str) -> bool {
    true
}

/// `text` (a.j) translated: its text, its errors' messages.
fn run(text: &str) -> (String, Vec<String>) {
    let lines: Vec<Line> = parser_rs::lines::lines(text).enumerate().map(|(i, l)| Line::written(l, Spelling::new("a.j", i + 1, 1), None)).collect();
    let (out, errors) = translate(lines, &all);
    // Lines kept as they are keep their indent; compared without it.
    (out.iter().map(|l| format!("{}\n", l.text.trim_start())).collect(), errors.into_iter().map(|(_, m)| m).collect())
}

#[test]
fn blocks_and_branches() {
    let (t, e) = run("function test takes integer i returns integer\n    if (i > 3) {\n        return --i\n    } else {\n        BJDebugMsg(\"i <= 3\")\n    }\n    return i\nendfunction\n");
    assert!(e.is_empty(), "{e:?}");
    assert_eq!(t, "function test takes integer i returns integer\nif (i > 3) then\nset i = i - 1\nreturn i\nelse\nBJDebugMsg(\"i <= 3\")\nendif\nreturn i\nendfunction\n");
}

#[test]
fn whilenot_and_do() {
    let (t, e) = run("integer res = 1, i = 0\nwhilenot (i++ >= pow) {\n    res *= num\n}\ndo {\n    res *= num\n} whilenot (i++ >= pow)\n");
    assert!(e.is_empty(), "{e:?}");
    assert_eq!(
        t,
        "integer res = 1\ninteger i = 0\nloop\nexitwhen (i >= pow)\nset i = i + 1\nres = res * (num)\nendloop\nloop\nres = res * (num)\nexitwhen (i >= pow)\nset i = i + 1\nendloop\n"
    );
}

#[test]
fn short_functions_and_methods() {
    let (t, e) = run("nothing test(integer x) {\n    BJDebugMsg(I2S(x))\n}\nstruct S {\n    static integer make() { return 0 }\n}\n");
    assert!(e.is_empty(), "{e:?}");
    assert_eq!(t, "function test takes integer x returns nothing\nBJDebugMsg(I2S(x))\nendfunction\nstruct S\nstatic method make takes nothing returns integer\nreturn 0\nendmethod\nendstruct\n");
}

#[test]
fn increments_and_line_control() {
    let (t, e) = run("a++\ninteger b; b = 3 + a--\nb--\nunit u; u = CreateUnit( Player(0),  \\\n    'hfoo', 0, 0, 0)\n");
    assert!(e.is_empty(), "{e:?}");
    assert_eq!(t, "set a = a + 1\ninteger b\nb = 3 + a\nset a = a - 1\nset b = b - 1\nunit u\nu = CreateUnit( Player(0),      'hfoo', 0, 0, 0)\n");
}

#[test]
fn zinc_is_left_as_it_is() {
    let (t, _) = run("//! zinc\nlibrary L { function f() { x++; } }\n//! endzinc\n");
    assert_eq!(t, "//! zinc\nlibrary L { function f() { x++; } }\n//! endzinc\n");
}

#[test]
fn unbalanced_braces_are_said() {
    let (_, e) = run("if (x) {\n}\n}\nloop {\n");
    assert_eq!(e, ["a `}` closes nothing", "a `{` without its `}`"]);
}

#[test]
fn every_piece_where_it_s_written() {
    let lines = vec![Line::written("nothing test(integer x) {", Spelling::new("a.j", 1, 1), None)];
    let (out, _) = translate(lines, &all);
    // `test` and `integer x` from where they're written.
    let l = &out[0];
    assert_eq!(l.text, "function test takes integer x returns nothing");
    assert_eq!(l.origin(10), Some((Spelling::new("a.j", 1, 9), None)));
    assert_eq!(l.origin(21), Some((Spelling::new("a.j", 1, 14), None)));
}

/// A `/* */` comment's lines as they are: what's in them isn't cJass's.
#[test]
fn a_block_comment_is_left_as_it_is() {
    let src = "/*\n    a, b; c { d }\n*/\nint i = 1, j\n";
    let lines: Vec<Line> = src.lines().enumerate().map(|(i, l)| Line::written(l, Spelling::new("a.j", i + 1, 1), None)).collect();
    let (out, errors) = translate(lines, &|_| true);
    assert!(errors.is_empty(), "{errors:?}");
    let text: Vec<&str> = out.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(&text[..3], ["/*", "    a, b; c { d }", "*/"]);
}

#[test]
fn several_arrays_in_one_declaration() {
    let lines = vec![Line::written("string array a, b", Spelling::new("a.j", 1, 1), None)];
    let (out, _) = translate(lines, &|_| true);
    let text: Vec<&str> = out.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(text, ["string array a", "string array b"]);
}

/// `type name[]`: an array (AdicHelper's, as a map it saved has it).
#[test]
fn arrays_as_c_declares_them() {
    let lines: Vec<Line> = ["unit Hero[]", "    private integer a[], b", "integer array c[10]", "set d[] = 1", "local real e[ ] // x", "unit Snakes[ MAX ]", "set f[1] = 2", "private static unit array B[] // c", "private static integer E[ 5 ][ 2 ]//2"].iter().enumerate().map(|(i, l)| Line::written(l, Spelling::new("a.j", i + 1, 1), None)).collect();
    let (out, _) = translate(lines, &|_| true);
    let text: Vec<&str> = out.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(text, ["unit array Hero", "    private integer array a", "    private integer b", "integer array c[10]", "set d[] = 1", "local real array e // x", "unit array Snakes[ MAX ]", "set f[1] = 2", "private static unit array B // c", "private static integer array E[ 5 ][ 2 ]//2"]);
}

/// An element's increment: `a[i]++`, `++a[i]`.
#[test]
fn an_element_s_increment() {
    let lines: Vec<Line> = ["    statistics_int[ 0 ]++", "x = ++a[i + 1] * 2", "    n++   // count", "list[i].key--"].iter().enumerate().map(|(i, l)| Line::written(l, Spelling::new("a.j", i + 1, 1), None)).collect();
    let (out, _) = translate(lines, &|_| true);
    let text: Vec<&str> = out.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(text, ["    set statistics_int[ 0 ] = statistics_int[ 0 ] + 1", "set a[i + 1] = a[i + 1] + 1", "x = a[i + 1] * 2", "    set n = n + 1 // count", "set list[i].key = list[i].key - 1"]);
}

/// `if c` without `then` (nor a brace): with it.
#[test]
fn then_left_out_is_put_in() {
    let lines: Vec<Line> = ["if a > b // c", "    x = 1", "elseif a < 0", "endif", "static if DEBUG then", "endif", "if a /* or b */then", "endif", "if f(x)then", "endif", "if(x)", "endif"].iter().enumerate().map(|(i, l)| Line::written(l, Spelling::new("a.j", i + 1, 1), None)).collect();
    let (out, _) = translate(lines, &|_| true);
    let text: Vec<&str> = out.iter().map(|l| l.text.as_str()).collect();
    assert_eq!(text, ["if a > b then // c", "    x = 1", "elseif a < 0 then", "endif", "static if DEBUG then", "endif", "if a /* or b */then", "endif", "if f(x)then", "endif", "if(x)", "endif"]);
}
