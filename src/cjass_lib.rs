//! cJass's standard library (AdicHelper's `cJass Manual.html`, section 6): the files
//! `include "cj_types.j"` and the like find when the project has no file
//! of that name (its own comes first). They are AdicHelper's own
//! (`cjass_lib/`, as AdicHelper ships them in its `lib`), run by the
//! preprocessor as any file; what they need of AdicHelper itself is its
//! string formatter ([`format`]), which `cj_print.j`'s macros make the
//! text for.

/// The library's files, as AdicHelper ships them; `cj_antibj_base.j`
/// left out ([`left_out`]).
const FILES: [(&str, &[u8]); 6] = [
    ("cj_types.j", include_bytes!("cjass_lib/cj_types.j")),
    ("cj_types_priv.j", include_bytes!("cjass_lib/cj_types_priv.j")),
    ("cj_typesEX.j", include_bytes!("cjass_lib/cj_typesEX.j")),
    ("cj_typesEX_priv.j", include_bytes!("cjass_lib/cj_typesEX_priv.j")),
    ("cj_order.j", include_bytes!("cjass_lib/cj_order.j")),
    ("cj_print.j", include_bytes!("cjass_lib/cj_print.j")),
];

/// The prefix of a library file's name, where its text is said to be
/// written.
pub const PREFIX: &str = "cJass:";

/// The library file `path` (`include "cj_types.j"`; its name's case
/// doesn't matter, as on Windows), its name and text.
pub fn file(path: &str) -> Option<(String, String)> {
    let base = path.rsplit(['\\', '/']).next().unwrap_or(path);
    let (name, bytes) = FILES.iter().find(|(n, _)| n.eq_ignore_ascii_case(base))?;
    // Windows-1251, its only letter past ASCII the headers' `©`.
    let text = bytes.iter().map(|&b| if b == 0xA9 { '©' } else { b as char }).collect();
    Some((format!("{PREFIX}{name}"), text))
}

/// Why the library hasn't AdicHelper's file `path`, when it's one it
/// leaves out.
pub fn left_out(path: &str) -> Option<&'static str> {
    let base = path.rsplit(['\\', '/']).next().unwrap_or(path);
    base.eq_ignore_ascii_case("cj_antibj_base.j").then_some(
        "cj_antibj_base.j isn't in the library: its replacements of Blizzard.j's names are written in, not read from the code, and wrong under a Blizzard.j of the project's own (a project may still have the file)",
    )
}

use parser_rs::expand::{Line, Spelling};

/// The start and end of what AdicHelper's string formatter makes a string
/// of, and the mark between the format and its types.
pub const START: &str = "!@@s";
const END: &str = "!@@e";
const TYPES: &str = "!@@a";

/// The first `!@@s ... !@@e` of `line` made into the string it says, as
/// AdicHelper does (`cj_print.j`'s macros make the text: `!@@s"format"
/// !@@a"types""user types""error types"@arg@arg... !@@e`):
///
/// - the format copied, each `%` or `^` in it the type its name starts
///   with (the first in the types that fits; an empty name fits any:
///   the error types', last), `\%` and `\^` the character itself;
/// - a type's template (`^name^=template`) put in its place, its `<` a
///   string's end and ` + `, its `>` ` + ` and a string's start, each `$`
///   the next argument (each argument after an `@`).
///
/// Then what's joined of literals is one (`"a" + "b"` is `"ab"`, an empty
/// one left out), the manual's "an immediate value glues to its source".
/// What it makes is where `at` is (the call), each argument where it's
/// written. `None` when the line has none; else the line, and what's
/// wrong (a type unknown, an argument missing: the error types' text,
/// which is in the line too, as AdicHelper leaves it).
pub fn format(line: &Line, at: &Spelling) -> Option<(Line, Vec<String>)> {
    let chars: Vec<char> = line.text.chars().collect();
    let find = |what: &str, from: usize| -> Option<usize> {
        let w: Vec<char> = what.chars().collect();
        (from..(chars.len() + 1).saturating_sub(w.len())).find(|&i| chars[i..i + w.len()] == w[..])
    };
    let s = find(START, 0)?;
    let e = find(END, s + 4)?;
    let a = find(TYPES, s + 4).filter(|&a| a < e)?;
    // Char `i` is column `i + 1`.
    let mut out = Line::default();
    let mut errors = Vec::new();
    let put = |out: &mut Line, text: &str| out.push(text, at.clone(), None);
    let copy = |out: &mut Line, i: usize| out.push_part(line, i + 1, i + 2);
    let types = a + 4;
    let types_end = (types..e).find(|&i| chars[i] == '@').unwrap_or(e);
    // The arguments: after the first `@` past the types.
    let mut arg = if types_end < e { types_end + 1 } else { e };
    // The format, the spaces `##` left between it and the marks off.
    let mut i = (s + 4..a).find(|&i| !chars[i].is_whitespace()).unwrap_or(a);
    let format_end = (i..a).rev().find(|&k| !chars[k].is_whitespace()).map_or(i, |k| k + 1);
    while i < format_end {
        let c = chars[i];
        if c == '\\' && i + 1 < format_end {
            if !matches!(chars[i + 1], '%' | '^') {
                copy(&mut out, i);
            }
            copy(&mut out, i + 1);
            i += 2;
            continue;
        }
        if c != '%' && c != '^' {
            copy(&mut out, i);
            i += 1;
            continue;
        }
        i += 1;
        // The type: from the types' first name (past `"^`), then each
        // after a `^`, the first whose characters the format's are.
        let mut p = types + 2;
        let found = loop {
            if p >= types_end {
                break None;
            }
            let mut q = i;
            while p < types_end && chars[p] != '^' && q < format_end && chars[p] == chars[q] {
                p += 1;
                q += 1;
            }
            if p < types_end && chars[p] == '^' {
                break Some((p, q));
            }
            while p < types_end && chars[p] != '^' {
                p += 1;
            }
            p += 1;
        };
        let Some((p, q)) = found else {
            // No types at all: the character as it is.
            copy(&mut out, i - 1);
            continue;
        };
        let name: String = chars[i..q].iter().collect();
        i = q;
        // The template, past `^=`, to the next `^` or `"`.
        let mut t = p + 2;
        let template_start = t;
        while t < types_end && chars[t] != '^' && chars[t] != '"' {
            match chars[t] {
                '<' => put(&mut out, "\" + "),
                '>' => put(&mut out, " + \""),
                '$' => {
                    let from = arg;
                    while arg < e && chars[arg] != '@' {
                        arg += 1;
                    }
                    let text: String = chars[from..arg].iter().collect();
                    let lead = text.chars().take_while(|c| c.is_whitespace()).count();
                    let trail = text.chars().rev().take_while(|c| c.is_whitespace()).count();
                    out.push_part(line, from + lead + 1, (arg - trail).max(from + lead) + 1);
                    if text.contains("***unknown arg***") {
                        errors.push(format!("no argument for the format's %{name}"));
                    }
                    if arg < e {
                        arg += 1;
                    }
                }
                _ => copy(&mut out, t),
            }
            t += 1;
        }
        let template: String = chars[template_start..t].iter().collect();
        if template.contains("unknown type***") {
            let next = chars.get(i).filter(|_| i < format_end).map_or(String::new(), |c| c.to_string());
            errors.push(format!("an unknown type in the format: %{next}"));
        }
    }
    let tidy = joined(&out);
    let mut made = Line::default();
    made.push_part(line, 1, s + 1);
    made.push_part(&tidy, 1, tidy.text.chars().count() + 1);
    made.push_part(line, e + 4 + 1, chars.len() + 1);
    Some((made, errors))
}

/// `line` (what the formatter made, a sum of terms) with literals one
/// after another one, and an empty literal left out (all empty: one).
fn joined(line: &Line) -> Line {
    let chars: Vec<char> = line.text.chars().collect();
    // Its terms (chars, end exclusive), split at a `+` outside strings and
    // parentheses, their spaces off.
    let mut terms = Vec::new();
    let (mut depth, mut quote, mut start, mut i) = (0i32, false, 0, 0);
    while i < chars.len() {
        let c = chars[i];
        if quote {
            if c == '\\' {
                i += 1;
            } else if c == '"' {
                quote = false;
            }
        } else {
            match c {
                '"' => quote = true,
                '(' | '[' => depth += 1,
                ')' | ']' => depth -= 1,
                '+' if depth == 0 => {
                    terms.push((start, i));
                    start = i + 1;
                }
                _ => {}
            }
        }
        i += 1;
    }
    terms.push((start, chars.len()));
    let terms: Vec<(usize, usize)> = terms
        .iter()
        .map(|&(a, b)| {
            let a = (a..b).find(|&k| !chars[k].is_whitespace()).unwrap_or(b);
            let b = (a..b).rev().find(|&k| !chars[k].is_whitespace()).map_or(a, |k| k + 1);
            (a, b)
        })
        .collect();
    // A term of nothing (`a +`, a unary `+`): not the formatter's sum.
    if terms.iter().any(|&(a, b)| a == b) {
        return line.clone();
    }
    let literal = |&(a, b): &(usize, usize)| chars[a] == '"' && closes_at_end(&chars[a..b]);
    let empty = |t: &(usize, usize)| t.1 == t.0 + 2 && literal(t);
    let kept: Vec<(usize, usize)> = terms.iter().copied().filter(|t| !empty(t)).collect();
    let kept = if kept.is_empty() { vec![terms[0]] } else { kept };
    let mut out = Line::default();
    let mut k = 0;
    while k < kept.len() {
        let t = kept[k];
        if k > 0 {
            // The `+`: where the term after it is.
            let at = line.origin(t.0 + 1).map_or_else(|| Spelling::new("", 0, 1), |(s, _)| s);
            out.push(" + ", at, None);
        }
        if literal(&t) {
            let mut run = vec![t];
            while k + 1 < kept.len() && literal(&kept[k + 1]) {
                k += 1;
                run.push(kept[k]);
            }
            // One literal: the first's quote, each's text, the last's quote.
            out.push_part(line, run[0].0 + 1, run[0].0 + 2);
            for r in &run {
                out.push_part(line, r.0 + 2, r.1);
            }
            let last = run[run.len() - 1];
            out.push_part(line, last.1, last.1 + 1);
        } else {
            out.push_part(line, t.0 + 1, t.1 + 1);
        }
        k += 1;
    }
    out
}

/// Is `s` (starting with `"`) one string literal, its closing quote its
/// last character?
fn closes_at_end(s: &[char]) -> bool {
    let mut i = 1;
    while i < s.len() {
        match s[i] {
            '\\' => i += 2,
            '"' => return i == s.len() - 1,
            _ => i += 1,
        }
    }
    false
}

#[cfg(test)]
#[path = "cjass_lib.test.rs"]
mod tests;
