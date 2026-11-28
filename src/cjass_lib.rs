//! cJass's standard library (`CJASS.md`, the manual, section 6): the files
//! `include "cj_types.j"` and the like find when the project has no file
//! of that name (its own, AdicHelper's `lib` say, comes first). AdicHelper's
//! files aren't to be had, so these are made from what the manual says
//! they do, what is the game's made from the game's own scripts (the
//! project's `common.j`, `Blizzard.j`), never written in here:
//!
//! - `cj_types.j`: `int`, `bool`, `void`, `float` for `integer`,
//!   `boolean`, `nothing`, `real`.
//! - `cj_typesEx.j`: `new <type>` for each type a native of `common.j`
//!   makes taking nothing (`new timer` is `CreateTimer()`, `new hashtable`
//!   `InitHashtable()`).
//! - `cj_types_priv.j`, `cj_typesEx_priv.j`: the same, each macro private.
//! - `cj_order.j`: `order_<name>` for each order's id, `OrderId("<name>")`
//!   its id (the orders: `cjass_orders.txt`, from WarRaft/Order).
//! - `cj_antibj_base.j`: `Blizzard.j`'s constants of a literal value that
//!   value, and its functions that only call a native with their own
//!   parameters in order that native.
//! - `cj_print.j`: `sprintf`, `printf` and the `s<Native>` functions,
//!   their format strings made into strings joined at the build
//!   ([`format_calls`]), and the two functions they need.

/// The prefix of a library file's name, where its text is said to be
/// written.
pub const PREFIX: &str = "cJass:";

/// The library file `path` (`include "cj_types.j"`), its name and text;
/// `game` reads the game's scripts (`Scripts\common.j`, `Scripts\Blizzard.j`).
pub fn file(path: &str, game: &dyn Fn(&str) -> Option<String>) -> Option<(String, String)> {
    let base = path.rsplit(['\\', '/']).next().unwrap_or(path).to_ascii_lowercase();
    let text = match base.as_str() {
        "cj_types.j" => types(false),
        "cj_types_priv.j" => types(true),
        "cj_typesex.j" => types_ex(&game("Scripts\\common.j")?, false),
        "cj_typesex_priv.j" => types_ex(&game("Scripts\\common.j")?, true),
        "cj_order.j" => order(),
        "cj_antibj_base.j" => antibj(&game("Scripts\\common.j")?, &game("Scripts\\Blizzard.j")?),
        "cj_print.j" => PRINT.to_string(),
        _ => return None,
    };
    let name = match base.as_str() {
        "cj_typesex.j" => "cj_typesEx.j",
        "cj_typesex_priv.j" => "cj_typesEx_priv.j",
        _ => base.as_str(),
    };
    Some((format!("{PREFIX}{name}"), text))
}

/// Is `name` the library's `cj_print.j`?
pub fn is_print(name: &str) -> bool {
    name == format!("{PREFIX}cj_print.j")
}

fn block(guard: &str, private: bool, macros: impl IntoIterator<Item = String>) -> String {
    let p = if private { "private " } else { "" };
    let mut s = format!("#guard {guard}{}\ndefine {{\n", if private { "_priv" } else { "" });
    for m in macros {
        s.push_str(&format!("    {p}{m}\n"));
    }
    s.push_str("}\n");
    s
}

fn types(private: bool) -> String {
    block("cj_types", private, ["int = integer", "bool = boolean", "void = nothing", "float = real"].map(String::from))
}

/// `new <type>`: each type a native taking nothing makes, its name naming
/// the type and making it (`Create`, `Init`); the first such native.
fn types_ex(common: &str, private: bool) -> String {
    let mut seen = std::collections::HashSet::new();
    let mut macros = Vec::new();
    if let Ok(p) = jass_rs::parse(common) {
        for i in &p.items {
            let jass_rs::ast::TopLevel::Native(sig) = i else { continue };
            let Some(t) = &sig.returns else { continue };
            let name = sig.name.to_ascii_lowercase();
            let makes = name.contains("create") || name.starts_with("init");
            if sig.params.is_empty() && makes && name.contains(&t.to_ascii_lowercase()) && seen.insert(t.clone()) {
                macros.push(format!("<new {t}> = {}()", sig.name));
            }
        }
    }
    block("cj_typesEx", private, macros)
}

/// The orders: name, id, and does a string name it.
pub fn orders() -> impl Iterator<Item = (&'static str, u32, bool)> {
    include_str!("cjass_orders.txt").lines().filter(|l| !l.starts_with('#') && !l.is_empty()).filter_map(|l| {
        let mut w = l.split_whitespace();
        let name = w.next()?;
        let id = w.next()?.parse().ok()?;
        Some((name, id, w.next() != Some("hidden")))
    })
}

fn order() -> String {
    let mut macros = Vec::new();
    for (name, id, named) in orders() {
        macros.push(format!("order_{name} = {id}"));
        if named {
            macros.push(format!("<OrderId(\"{name}\")> = {id}"));
        }
    }
    block("cj_order", false, macros)
}

/// `Blizzard.j`'s constants of a literal value, and its functions that
/// only call a native of `common.j` with their parameters in order.
fn antibj(common: &str, blizzard: &str) -> String {
    use jass_rs::ast::{ExprKind, Stmt, TopLevel};
    let natives: std::collections::HashSet<String> = jass_rs::parse(common)
        .map(|p| p.items.iter().filter_map(|i| if let TopLevel::Native(s) = i { Some(s.name.clone()) } else { None }).collect())
        .unwrap_or_default();
    let mut macros = Vec::new();
    let Ok(p) = jass_rs::parse(blizzard) else { return block("cj_antibj_base", false, macros) };
    let lines: Vec<&str> = parser_rs::lines::lines(blizzard).collect();
    for i in &p.items {
        match i {
            TopLevel::Globals(gs) => {
                for g in gs.iter().filter(|g| g.is_constant && !g.is_array) {
                    let literal = matches!(
                        g.initializer.as_ref().map(|e| &e.kind),
                        Some(ExprKind::IntLiteral(_) | ExprKind::RealLiteral(_) | ExprKind::StringLiteral(_) | ExprKind::BoolLiteral(_))
                    ) || matches!(g.initializer.as_ref().map(|e| &e.kind), Some(ExprKind::Unary(_, e)) if matches!(e.kind, ExprKind::IntLiteral(_) | ExprKind::RealLiteral(_)));
                    let Some(line) = lines.get(g.line.wrapping_sub(1)).filter(|_| literal) else { continue };
                    let Some((_, value)) = line.split_once('=') else { continue };
                    let value = value.trim_start();
                    // A string to its closing quote (`//` in it is its own);
                    // else to a comment.
                    let value = if value.starts_with('"') {
                        let mut escaped = false;
                        let end = value.char_indices().skip(1).find(|&(_, c)| {
                            let close = c == '"' && !escaped;
                            escaped = c == '\\' && !escaped;
                            close
                        });
                        let Some((end, _)) = end else { continue };
                        &value[..=end]
                    } else {
                        value.split("//").next().unwrap_or(value).trim()
                    };
                    macros.push(format!("{} = {value}", g.name));
                }
            }
            TopLevel::Function(f) => {
                let [st] = f.body.as_slice() else { continue };
                let (callee, args) = match st {
                    Stmt::Call { name, args, .. } if f.sig.returns.is_none() => (name, args),
                    Stmt::Return { value: Some(e), .. } => match &e.kind {
                        ExprKind::Call(name, args) => (name, args),
                        _ => continue,
                    },
                    _ => continue,
                };
                let own = args.len() == f.sig.params.len() && args.iter().zip(&f.sig.params).all(|(a, p)| matches!(&a.kind, ExprKind::Var(v) if *v == p.name));
                if own && natives.contains(callee) {
                    macros.push(format!("{} = {callee}", f.sig.name));
                }
            }
            _ => {}
        }
    }
    block("cj_antibj_base", false, macros)
}

/// `cj_print.j`: the functions the formats' `%b`, `%pc` and `%ipc` call
/// (the players' colours, 24 of them, as the game shows them).
const PRINT: &str = "#guard cj_print
function cj_print_b takes boolean b returns string
    if b then
        return \"true\"
    endif
    return \"false\"
endfunction
function cj_print_pc takes player p returns string
    local integer i = GetHandleId(GetPlayerColor(p)) * 6
    return \"|cff\" + SubString(\"ff03030042ff1ce6b9540081fffc01fe8a0e20c000e55bb09596977ebff1106246\
4e2a049b00000000c300eaffbe00feebcd87f8a48bbfff80dcb9eb282828ebf0ff00781ea46f33\", i, i + 6) + GetPlayerName(p) + \"|r\"
endfunction
";

/// A function taking a format: the argument the format is (0-based), and
/// how many arguments come after the format's.
fn formatting(name: &str) -> Option<(&'static str, usize, usize)> {
    Some(match name {
        "sprintf" => ("", 0, 0),
        "printf" => ("DisplayTimedTextToPlayer", 0, 0),
        "sBJDebugMsg" => ("BJDebugMsg", 0, 0),
        "sDisplayTextToPlayer" => ("DisplayTextToPlayer", 3, 0),
        "sDisplayTimedTextToPlayer" => ("DisplayTimedTextToPlayer", 4, 0),
        "sDisplayTimedTextFromPlayer" => ("DisplayTimedTextFromPlayer", 4, 0),
        "sSetTextTagText" => ("SetTextTagText", 1, 1),
        "sQuestSetTitle" => ("QuestSetTitle", 1, 0),
        "sQuestSetDescription" => ("QuestSetDescription", 1, 0),
        "sQuestItemSetDescription" => ("QuestItemSetDescription", 1, 0),
        "sMultiboardSetTitleText" => ("MultiboardSetTitleText", 1, 0),
        "sMultiboardSetItemsValue" => ("MultiboardSetItemsValue", 1, 0),
        "sMultiboardSetItemValue" => ("MultiboardSetItemValue", 1, 0),
        "sDialogSetMessage" => ("DialogSetMessage", 1, 0),
        "sDialogAddButton" => ("DialogAddButton", 1, 1),
        "sDialogAddQuitButton" => ("DialogAddQuitButton", 2, 1),
        "sLeaderboardAddItem" => ("LeaderboardAddItem", 1, 1),
        _ => return None,
    })
}

/// How long `printf`'s text stays.
const PRINTF_SECONDS: &str = "10";

/// The format's kinds, the longest first: what each makes of its argument.
const KINDS: [&str; 12] = ["igold", "ilumb", "ipc", "ip", "pc", "p", "i", "b", "r", "s", "v", "h"];

use parser_rs::expand::{Line, Spelling};

/// A part of a string made: text in it (its characters as in a string
/// literal), or an expression of a string.
enum Part {
    Text(Line),
    Expr(Line),
}

/// Each call of `line` of a function taking a format (`sprintf("%i of
/// %i", a, b)`) made into what it means (`I2S(a) + " of " + I2S(b)`),
/// every piece where it's written (what's made: where the call's name
/// is); errors (a format that isn't a string literal, too few arguments)
/// with where.
pub fn format_calls(line: &Line) -> (Line, Vec<(Spelling, String)>) {
    let mut line = line.clone();
    let mut errors = Vec::new();
    // A call in another's arguments: made in turn.
    for _ in 0..16 {
        let (made, errs, changed) = format_once(&line);
        errors.extend(errs);
        line = made;
        if !changed {
            break;
        }
    }
    (line, errors)
}

fn format_once(line: &Line) -> (Line, Vec<(Spelling, String)>, bool) {
    let chars: Vec<char> = line.text.chars().collect();
    let mut errors = Vec::new();
    let mut i = 0;
    let mut quote: Option<char> = None;
    while i < chars.len() {
        let c = chars[i];
        if let Some(q) = quote {
            if c == '\\' {
                i += 1;
            } else if c == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if c == '"' || c == '\'' {
            quote = Some(c);
            i += 1;
            continue;
        }
        if c == '/' && chars.get(i + 1) == Some(&'/') {
            break;
        }
        if !(c.is_ascii_alphabetic() || c == '_') || (i > 0 && (chars[i - 1].is_ascii_alphanumeric() || chars[i - 1] == '_' || chars[i - 1] == '.')) {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
            i += 1;
        }
        let name: String = chars[start..i].iter().collect();
        let Some((native, at, after)) = formatting(&name) else { continue };
        let mut open = i;
        while open < chars.len() && chars[open] == ' ' {
            open += 1;
        }
        if chars.get(open) != Some(&'(') {
            continue;
        }
        let Some((args, past)) = crate::cjass::arguments(&chars, open + 1) else { continue };
        let here = line.origin(start + 1).map_or_else(|| Spelling::new("", 0, start + 1), |(s, _)| s);
        let arg = |k: usize| -> Line {
            let (a, b) = args[k];
            let text: String = chars[a - 1..b - 1].iter().collect();
            let lead = text.chars().take_while(|c| c.is_whitespace()).count();
            let trail = text.chars().rev().take_while(|c| c.is_whitespace()).count();
            let mut l = Line::default();
            l.push_part(line, a + lead, (b - trail).max(a + lead));
            l
        };
        if args.len() < at + 1 + after {
            errors.push((here, format!("{name} needs its format and arguments")));
            continue;
        }
        let format = arg(at);
        if !(format.text.len() >= 2 && format.text.starts_with('"') && format.text.ends_with('"')) {
            errors.push((here, format!("{name}'s format isn't a string literal: {}", format.text)));
            continue;
        };
        let values: Vec<Line> = (at + 1..args.len() - after).map(arg).collect();
        let (parts, err) = parse_format(&format, &values, &here);
        if let Some(e) = err {
            errors.push((here.clone(), format!("{name}: {e}")));
        }
        let made = joined(parts, &here);
        let mut out = Line::default();
        out.push_part(line, 1, start + 1);
        let put = |out: &mut Line, s: &str| out.push(s, here.clone(), None);
        match name.as_str() {
            "sprintf" => {
                let many = made.text.contains(" + ");
                if many {
                    put(&mut out, "(");
                }
                out.push_part(&made, 1, made.text.chars().count() + 1);
                if many {
                    put(&mut out, ")");
                }
            }
            _ => {
                put(&mut out, native);
                put(&mut out, "(");
                if name == "printf" {
                    put(&mut out, &format!("GetLocalPlayer(), 0, 0, {PRINTF_SECONDS}, "));
                }
                for k in 0..at {
                    let a = arg(k);
                    out.push_part(&a, 1, a.text.chars().count() + 1);
                    put(&mut out, ", ");
                }
                out.push_part(&made, 1, made.text.chars().count() + 1);
                for k in args.len() - after..args.len() {
                    put(&mut out, ", ");
                    let a = arg(k);
                    out.push_part(&a, 1, a.text.chars().count() + 1);
                }
                put(&mut out, ")");
            }
        }
        out.push_part(line, past, chars.len() + 1);
        return (out, errors, true);
    }
    (line.clone(), errors, false)
}

/// A format (`"..."`, as written) and its values, as parts; what's wrong.
fn parse_format(format: &Line, values: &[Line], here: &Spelling) -> (Vec<Part>, Option<String>) {
    let chars: Vec<char> = format.text.chars().collect();
    let mut parts = Vec::new();
    let mut text = Line::default();
    let mut next = 0;
    let mut err = None;
    // Columns of `format` (1-based); its quotes left out.
    let mut i = 2;
    let end = chars.len();
    let put = |l: &mut Line, s: &str| l.push(s, here.clone(), None);
    while i < end {
        let c = chars[i - 1];
        // `\%`, `\^`: the character itself.
        if c == '\\' && matches!(chars.get(i), Some('%' | '^')) && i < end {
            text.push_part(format, i + 1, i + 2);
            i += 2;
            continue;
        }
        if c == '\\' {
            text.push_part(format, i, (i + 2).min(end));
            i += 2;
            continue;
        }
        if c == '%' || c == '^' {
            let rest: String = chars[i..end - 1].iter().collect();
            if let Some(kind) = KINDS.iter().find(|k| rest.starts_with(**k)) {
                let Some(v) = values.get(next) else {
                    err.get_or_insert_with(|| format!("no argument for its %{kind}"));
                    i += 1 + kind.len();
                    continue;
                };
                next += 1;
                let literal = v.text.len() >= 2 && v.text.starts_with('"') && v.text.ends_with('"');
                let expr = |parts: &mut Vec<Part>, text: &mut Line, before: &str, after: &str| {
                    if !text.text.is_empty() {
                        parts.push(Part::Text(std::mem::take(text)));
                    }
                    let mut e = Line::default();
                    put(&mut e, before);
                    e.push_part(v, 1, v.text.chars().count() + 1);
                    put(&mut e, after);
                    parts.push(Part::Expr(e));
                };
                match *kind {
                    "i" => expr(&mut parts, &mut text, "I2S(", ")"),
                    "igold" => {
                        put(&mut text, "|cffffcc00");
                        expr(&mut parts, &mut text, "I2S(", ")");
                        put(&mut text, "|r");
                    }
                    "ilumb" => {
                        put(&mut text, "|cff00c850");
                        expr(&mut parts, &mut text, "I2S(", ")");
                        put(&mut text, "|r");
                    }
                    "ip" => expr(&mut parts, &mut text, "GetPlayerName(Player(", "))"),
                    "ipc" => expr(&mut parts, &mut text, "cj_print_pc(Player(", "))"),
                    "p" => expr(&mut parts, &mut text, "GetPlayerName(", ")"),
                    "pc" => expr(&mut parts, &mut text, "cj_print_pc(", ")"),
                    "b" => expr(&mut parts, &mut text, "cj_print_b(", ")"),
                    "r" => expr(&mut parts, &mut text, "R2S(", ")"),
                    "h" => expr(&mut parts, &mut text, "I2S(GetHandleId(", "))"),
                    // A string literal glued into the text; else as it is.
                    "s" if literal => text.push_part(v, 2, v.text.chars().count()),
                    "s" => {
                        let simple = !spaced(&v.text);
                        expr(&mut parts, &mut text, if simple { "" } else { "(" }, if simple { "" } else { ")" })
                    }
                    // `%v`: the argument's text put in the string.
                    _ => text.push_part(v, 1, v.text.chars().count() + 1),
                }
                i += 1 + kind.len();
                continue;
            }
        }
        text.push_part(format, i, i + 1);
        i += 1;
    }
    if !text.text.is_empty() {
        parts.push(Part::Text(text));
    }
    if next < values.len() && err.is_none() {
        err = Some(format!("{} argument(s) more than its format takes", values.len() - next));
    }
    (parts, err)
}

/// Has `text` a space outside its parentheses and strings (an operator's
/// sides, not a call's arguments)?
fn spaced(text: &str) -> bool {
    let (mut depth, mut quote, mut escaped) = (0, None, false);
    for c in text.chars() {
        match quote {
            Some(q) => {
                if escaped {
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == q {
                    quote = None;
                }
            }
            None => match c {
                '"' | '\'' => quote = Some(c),
                '(' | '[' => depth += 1,
                ')' | ']' => depth -= 1,
                c if c.is_whitespace() && depth == 0 => return true,
                _ => {}
            },
        }
    }
    false
}

/// The parts joined by `+`: a text in quotes; none an empty string.
fn joined(parts: Vec<Part>, here: &Spelling) -> Line {
    let mut out = Line::default();
    if parts.is_empty() {
        out.push("\"\"", here.clone(), None);
    }
    for (k, p) in parts.iter().enumerate() {
        if k > 0 {
            out.push(" + ", here.clone(), None);
        }
        match p {
            Part::Text(t) => {
                out.push("\"", here.clone(), None);
                out.push_part(t, 1, t.text.chars().count() + 1);
                out.push("\"", here.clone(), None);
            }
            Part::Expr(e) => out.push_part(e, 1, e.text.chars().count() + 1),
        }
    }
    out
}

#[cfg(test)]
#[path = "cjass_lib.test.rs"]
mod tests;
