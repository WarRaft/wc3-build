//! cJass's syntax (AdicHelper's `cJass Manual.html`, section 2) written as jass-vm and
//! vJASS, as AdicHelper translates it, line by line, every piece made
//! keeping where it's written (`parser_rs::expand`): the parser and the
//! build read what this makes, and a problem in it is said where it's
//! written. Each construct is its feature's (`[cjass]`):
//!
//! - `line_end`: `;` between statements on a line; a `\` at a line's end
//!   joins the next to it.
//! - `blocks`: `{ }` for `loop`, `if` (`then` may be left out), `else`,
//!   `elseif` (`else if` too), and vJASS's `library`, `scope`, `struct`,
//!   `interface`, `module`, `function` and `method`.
//! - `whilenot`: `whilenot (c) { }` (a loop leaving when `c`), `do { }
//!   whilenot (c)` (its test after the body), `do` for `loop`.
//! - `functions`: `type name(type a, type b) { }`, a function (a method in
//!   a struct, an interface or a module), its modifiers kept.
//! - `increment`: `++` and `--`, alone or in an expression: before it
//!   (`++a`, set before its statement) or after (`a++`, set after it).
//! - `assignment`: `*=`, `/=`.
//! - `declarations`: `integer i = 7, j, k`.
//!
//! A `//! zinc` block is Zinc's: left as it is.

use parser_rs::expand::{Line, Spelling};

/// Which words open a vJASS block, and the word that ends each.
const BLOCKS: [(&str, &str); 7] = [
    ("library", "endlibrary"),
    ("library_once", "endlibrary"),
    ("scope", "endscope"),
    ("struct", "endstruct"),
    ("interface", "endinterface"),
    ("module", "endmodule"),
    ("globals", "endglobals"),
];

/// The modifiers a function or a method may have before it.
const MODIFIERS: [&str; 6] = ["private", "public", "static", "stub", "constant", "debug"];

/// Words that start a statement or a declaration, never a type.
const STATEMENTS: [&str; 24] = [
    "set", "call", "local", "return", "if", "elseif", "else", "endif", "loop", "endloop", "exitwhen", "function", "endfunction", "method", "endmethod", "globals",
    "endglobals", "native", "type", "library", "scope", "struct", "debug", "do",
];

/// A block open: what ends it.
#[derive(Debug, Clone, PartialEq)]
enum Open {
    If,
    Loop,
    /// `do { } whilenot (c)`: a loop whose test may follow it.
    Do,
    Function,
    Method,
    Other(&'static str),
}

/// cJass's syntax of `lines` written as JASS's (see the module), with
/// `feature` telling which constructs are on; what's wrong, where.
pub fn translate(lines: Vec<Line>, feature: &dyn Fn(&str) -> bool) -> (Vec<Line>, Vec<(Spelling, String)>) {
    let mut errors = Vec::new();
    // `\`: lines joined.
    let lines = if feature("line_end") { join(lines) } else { lines };
    let mut out: Vec<Line> = Vec::new();
    let mut stack: Vec<(Open, Spelling)> = Vec::new();
    let mut zinc = false;
    // The segments of every line: `;`, `{`, `}` apart.
    let mut segs: Vec<Line> = Vec::new();
    // A line of a `/* */` comment: as it is, here and below.
    let mut block = false;
    for line in lines {
        let (comment, after) = block_comment(&line.text, block);
        block = after;
        if comment {
            segs.push(line);
            continue;
        }
        let t = line.text.trim_start();
        if let Some(d) = t.strip_prefix("//!") {
            let d = d.trim();
            if d == "zinc" || d.starts_with("zinc ") {
                zinc = true;
            } else if d == "endzinc" {
                zinc = false;
            }
            segs.push(line);
            continue;
        }
        if zinc {
            segs.push(line);
            continue;
        }
        let parts = segments(&line, feature("line_end"), feature("blocks"));
        if parts.len() > 1 {
            let at = where_of(&line);
            if parts.iter().any(|p| matches!(p.text.trim(), "{" | "}")) {
                crate::cjass::note("blocks", &at);
            }
            if find_top(&line.text, ";").is_some() {
                crate::cjass::note("line_end", &at);
            }
        }
        segs.extend(parts);
    }
    let mut zinc = false;
    let mut i = 0;
    let mut block = false;
    while i < segs.len() {
        let seg = segs[i].clone();
        i += 1;
        let (comment, after) = block_comment(&seg.text, block);
        block = after;
        if comment {
            out.push(seg);
            continue;
        }
        let t = seg.text.trim().to_string();
        if let Some(d) = t.strip_prefix("//!") {
            let d = d.trim();
            zinc = if d == "zinc" || d.starts_with("zinc ") { true } else if d == "endzinc" { false } else { zinc };
            out.push(seg);
            continue;
        }
        if zinc {
            out.push(seg);
            continue;
        }
        let at = where_of(&seg);
        if t == "{" {
            errors.push((at, "a `{` opens nothing".into()));
            continue;
        }
        // A block's head: the next segment is its `{` (on this line or the next).
        if t != "}" && segs.get(i).is_some_and(|s| s.text.trim() == "{") {
            i += 1;
            let (made, open) = open_block(&seg, &stack, feature);
            match open {
                Some(open) => {
                    stack.push((open, at));
                    for l in made {
                        statement(&l, feature, &mut out);
                    }
                }
                None => {
                    errors.push((at, format!("a `{{` after `{t}`: no block opens there")));
                    out.push(seg);
                }
            }
            continue;
        }
        if t == "}" {
            let Some((open, _)) = stack.pop() else {
                errors.push((at, "a `}` closes nothing".into()));
                continue;
            };
            let next = segs.get(i).map(|s| s.text.trim().to_string()).unwrap_or_default();
            match open {
                // `} else`, `} elseif`: the `if` goes on.
                Open::If if next == "else" || next.starts_with("else ") || next.starts_with("elseif") => {
                    stack.push((Open::If, at.clone()));
                    // The branch's head: written as one, its `{` after it.
                    let head = segs[i].clone();
                    i += 1;
                    let made = branch(&head);
                    if segs.get(i).is_some_and(|s| s.text.trim() == "{") {
                        i += 1;
                        for l in made {
                            statement(&l, feature, &mut out);
                        }
                    } else {
                        errors.push((where_of(&head), format!("`{}` after a `}}` needs its `{{`", head.text.trim())));
                    }
                }
                Open::Do if next.starts_with("whilenot") && feature("whilenot") => {
                    crate::cjass::note("whilenot", &at);
                    let cond = segs[i].clone();
                    i += 1;
                    let c = cond.text.trim_start();
                    let skip = cond.text.chars().count() - c.chars().count() + "whilenot".len();
                    let mut exit = Line::written("exitwhen", where_of(&cond), None);
                    exit.push_part(&cond, skip + 1, cond.text.chars().count() + 1);
                    statement(&exit, feature, &mut out);
                    out.push(Line::written("endloop", at, None));
                }
                Open::If => out.push(Line::written("endif", at, None)),
                Open::Loop | Open::Do => out.push(Line::written("endloop", at, None)),
                Open::Function => out.push(Line::written("endfunction", at, None)),
                Open::Method => out.push(Line::written("endmethod", at, None)),
                Open::Other(end) => out.push(Line::written(end, at, None)),
            }
            continue;
        }
        statement(&seg, feature, &mut out);
    }
    for (_, at) in stack {
        errors.push((at, "a `{` without its `}`".into()));
    }
    (out, errors)
}

/// Where a line made is written (its first piece's place).
fn where_of(line: &Line) -> Spelling {
    line.pieces.first().map_or_else(|| Spelling::new("", 0, 1), |(_, _, s, _)| s.clone())
}

fn part(line: &Line, from: usize, to: usize) -> Line {
    let mut l = Line::default();
    l.push_part(line, from, to);
    if l.pieces.is_empty()
        && let Some((_, _, s, e)) = line.pieces.first()
    {
        l.pieces.push((1, 0, s.at(from.saturating_sub(1)), *e));
    }
    l
}

fn trimmed(line: &Line) -> Line {
    let chars: Vec<char> = line.text.chars().collect();
    let a = chars.iter().take_while(|c| c.is_whitespace()).count();
    let b = chars.len() - chars.iter().rev().take_while(|c| c.is_whitespace()).count();
    part(line, a + 1, b.max(a) + 1)
}

/// Lines ending in `\` joined to the next, the `\` left out; a `//`
/// comment after it is the line's end, and left out too (AdicHelper's
/// 1.3.4.4).
pub(crate) fn join(lines: Vec<Line>) -> Vec<Line> {
    let mut out: Vec<Line> = Vec::new();
    let mut open = false;
    let mut block = false;
    for line in lines {
        let (comment, after) = block_comment(&line.text, block);
        block = after;
        let chars: Vec<char> = line.text.chars().collect();
        let code = if comment { chars.len() } else { code_end(&chars) };
        let end = chars[..code].iter().rposition(|c| !c.is_whitespace()).map_or(0, |k| k + 1);
        let cont = !comment && end > 0 && chars[end - 1] == '\\';
        if cont {
            crate::cjass::note("line_end", &where_of(&line));
        }
        let body = if cont { part(&line, 1, end) } else { line.clone() };
        if open {
            let last = out.last_mut().expect("open");
            last.push_part(&body, 1, body.text.chars().count() + 1);
        } else {
            out.push(body);
        }
        open = cont;
    }
    out
}

/// Where the `//` comment of `chars` starts (outside strings and
/// rawcodes); its end when it has none.
pub(crate) fn code_end(chars: &[char]) -> usize {
    let mut quote: Option<char> = None;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match quote {
            Some(q) => {
                if c == '\\' {
                    i += 1;
                } else if c == q {
                    quote = None;
                }
            }
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == '/' && chars.get(i + 1) == Some(&'/') => return i,
            None => {}
        }
        i += 1;
    }
    chars.len()
}

/// A line of `text`, `block` whether a `/* */` comment is open before it:
/// is it all comment (in one, or starting one), and is one open after it.
pub(crate) fn block_comment(text: &str, block: bool) -> (bool, bool) {
    let whole = block || text.trim_start().starts_with("/*");
    let mut open = block;
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    let mut quote: Option<char> = None;
    while i < chars.len() {
        let (c, n) = (chars[i], chars.get(i + 1).copied());
        if open {
            if c == '*' && n == Some('/') {
                open = false;
                i += 1;
            }
        } else if let Some(q) = quote {
            if c == '\\' {
                i += 1;
            } else if c == q {
                quote = None;
            }
        } else if c == '"' || c == '\'' {
            quote = Some(c);
        } else if c == '/' && n == Some('/') {
            break;
        } else if c == '/' && n == Some('*') {
            open = true;
            i += 1;
        }
        i += 1;
    }
    (whole, open)
}

/// `line` split at `;` (`semis`) and around `{` and `}` (`braces`) outside
/// strings, rawcodes, parentheses, brackets and comments: its segments,
/// trimmed, the empty left out (a comment stays with the segment before).
fn segments(line: &Line, semis: bool, braces: bool) -> Vec<Line> {
    if !semis && !braces {
        return vec![line.clone()];
    }
    let chars: Vec<char> = line.text.chars().collect();
    let mut cuts: Vec<(usize, bool)> = Vec::new(); // (column, is a brace kept as a segment)
    let mut depth = 0;
    let mut i = 0;
    let mut end = chars.len();
    while i < chars.len() {
        let c = chars[i];
        match c {
            '"' | '\'' => {
                i += 1;
                while i < chars.len() && chars[i] != c {
                    if chars[i] == '\\' && c == '"' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            '/' if chars.get(i + 1) == Some(&'/') => {
                end = i;
                break;
            }
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ';' if semis && depth == 0 => cuts.push((i + 1, false)),
            '{' | '}' if braces && depth == 0 => cuts.push((i + 1, true)),
            _ => {}
        }
        i += 1;
    }
    if cuts.is_empty() {
        return vec![line.clone()];
    }
    let mut out = Vec::new();
    let mut from = 1;
    for (col, brace) in cuts {
        let s = trimmed(&part(line, from, col));
        if !s.text.is_empty() {
            out.push(s);
        }
        if brace {
            out.push(part(line, col, col + 1));
        }
        from = col + 1;
    }
    let rest = trimmed(&part(line, from, chars.len() + 1));
    if !rest.text.is_empty() {
        // Only a comment left: with the segment before.
        if rest.text.starts_with("//") && end < chars.len() {
            match out.last_mut() {
                Some(last) if last.text != "{" && last.text != "}" => {
                    last.push(" ", where_of(&rest), None);
                    last.push_part(&rest, 1, rest.text.chars().count() + 1);
                }
                _ => out.push(rest),
            }
        } else {
            out.push(rest);
        }
    }
    out
}

/// The head of a block, `{` after it: the lines it's written as, and what
/// the block is (`None`: no block opens with that head).
fn open_block(head: &Line, stack: &[(Open, Spelling)], feature: &dyn Fn(&str) -> bool) -> (Vec<Line>, Option<Open>) {
    let text = head.text.trim().to_string();
    let at = where_of(head);
    let first = text.split(|c: char| c.is_whitespace() || c == '(').next().unwrap_or("");
    match first {
        "if" => (vec![with_then(head)], Some(Open::If)),
        "loop" => (vec![head.clone()], Some(Open::Loop)),
        "do" if feature("whilenot") => {
            crate::cjass::note("whilenot", &at);
            (vec![Line::written("loop", at, None)], Some(Open::Do))
        }
        "whilenot" if feature("whilenot") => {
            crate::cjass::note("whilenot", &at);
            let c = head.text.trim_start();
            let skip = head.text.chars().count() - c.chars().count() + "whilenot".len();
            let mut exit = Line::written("exitwhen", at.clone(), None);
            exit.push_part(head, skip + 1, head.text.chars().count() + 1);
            (vec![Line::written("loop", at, None), exit], Some(Open::Loop))
        }
        _ => {
            // A vJASS block's head, a function's, a method's: as written.
            let words: Vec<&str> = text.split_whitespace().collect();
            let bare: Vec<&str> = words.iter().copied().skip_while(|w| MODIFIERS.contains(w)).collect();
            if let Some((_, end)) = BLOCKS.iter().find(|(w, _)| bare.first() == Some(w)) {
                return (vec![head.clone()], Some(Open::Other(end)));
            }
            match bare.first().copied() {
                Some("function") => return (vec![head.clone()], Some(Open::Function)),
                Some("method") => return (vec![head.clone()], Some(Open::Method)),
                _ => {}
            }
            if feature("functions")
                && let Some(made) = short_function(head, stack)
            {
                crate::cjass::note("functions", &at);
                let method = made.text.contains("method ");
                return (vec![made], Some(if method { Open::Method } else { Open::Function }));
            }
            (Vec::new(), None)
        }
    }
}

/// `if (c)` with `then` after it, unless it has one.
fn with_then(head: &Line) -> Line {
    let mut l = trimmed(head);
    if !l.text.ends_with("then") {
        l.push(" then", where_of(head), None);
    }
    l
}

/// A branch's head after `} `: `else`, `elseif (c)` or `else if (c)`.
fn branch(head: &Line) -> Vec<Line> {
    let t = head.text.trim();
    if t == "else" {
        return vec![trimmed(head)];
    }
    if let Some(rest) = t.strip_prefix("else").map(str::trim_start).filter(|r| r.starts_with("if")) {
        // `else if (c)`: `elseif (c) then`.
        let skip = head.text.chars().count() - rest.chars().count() + 2;
        let mut l = Line::written("elseif", where_of(head), None);
        l.push_part(head, skip + 1, head.text.chars().count() + 1);
        return vec![with_then(&l)];
    }
    vec![with_then(head)]
}

/// `[modifiers] type name(args)` as `[modifiers] function name takes args
/// returns type` (a method inside a struct, an interface or a module).
fn short_function(head: &Line, stack: &[(Open, Spelling)]) -> Option<Line> {
    let text = head.text.trim();
    let open = text.find('(')?;
    let close = text.rfind(')')?;
    if close < open || !text[close + 1..].trim().is_empty() {
        return None;
    }
    let words: Vec<&str> = text[..open].split_whitespace().collect();
    let (name, ty) = (*words.last()?, *words.get(words.len().checked_sub(2)?)?);
    let mods = &words[..words.len() - 2];
    let ident = |w: &str| !w.is_empty() && w.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && w.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !ident(name) || !ident(ty) || STATEMENTS.contains(&ty) || !mods.iter().all(|m| MODIFIERS.contains(m)) {
        return None;
    }
    let in_type = stack.iter().any(|(o, _)| matches!(o, Open::Other("endstruct" | "endinterface" | "endmodule")));
    let at = where_of(head);
    let lead = head.text.chars().count() - head.text.trim_start().chars().count();
    let col = |byte: usize| lead + text[..byte].chars().count() + 1;
    let mut l = Line::default();
    for m in mods {
        l.push(&format!("{m} "), at.clone(), None);
    }
    l.push(if in_type { "method " } else { "function " }, at.clone(), None);
    let name_at = text[..open].rfind(name).unwrap_or(0);
    l.push_part(head, col(name_at), col(name_at + name.len()));
    l.push(" takes ", at.clone(), None);
    let args = text[open + 1..close].trim();
    if args.is_empty() {
        l.push("nothing", at.clone(), None);
    } else {
        let a = text[..open + 1].len() + (text[open + 1..close].len() - text[open + 1..close].trim_start().len());
        l.push_part(head, col(a), col(a + args.len()));
    }
    l.push(" returns ", at, None);
    let ty_at = text[..open].rfind(&format!("{ty} ")).unwrap_or(0);
    l.push_part(head, col(ty_at), col(ty_at + ty.len()));
    Some(l)
}

/// One statement (or a block's head) written as JASS's into `out`: its
/// `++`/`--` set before or after it, `*=`/`/=` and several variables in
/// one declaration made plain.
fn statement(line: &Line, feature: &dyn Fn(&str) -> bool, out: &mut Vec<Line>) {
    let mut line = line.clone();
    let mut after: Vec<Line> = Vec::new();
    let at = where_of(&line);
    if feature("increment") {
        let (made, before, then) = increments(&line);
        if made.text != line.text || !before.is_empty() || !then.is_empty() {
            crate::cjass::note("increment", &at);
        }
        out.extend(before);
        line = made;
        after = then;
    }
    if feature("assignment") {
        let made = assignment(&line);
        if made.text != line.text {
            crate::cjass::note("assignment", &at);
        }
        line = made;
    }
    if feature("blocks") {
        let made = then_left_out(&line);
        if made.text != line.text {
            crate::cjass::note("blocks", &at);
        }
        line = made;
    }
    if feature("declarations") {
        let made: Vec<Line> = declarations(&line).iter().map(c_array).collect();
        if made.len() != 1 || made[0].text != line.text {
            crate::cjass::note("declarations", &at);
        }
        out.extend(made);
    } else {
        out.push(line);
    }
    out.extend(after);
}

/// `if c` (`elseif c`, `static if c`) on a line of its own without
/// `then`: with it, before a comment, as AdicHelper writes it (a map it
/// saved has 288 of them, its `war3map.j` each with `then`).
fn then_left_out(line: &Line) -> Line {
    let chars: Vec<char> = line.text.chars().collect();
    let code = code_end(&chars);
    // Its words, a `/* */` comment in it a space.
    let mut visible = String::new();
    let mut k = 0;
    while k < code {
        if chars[k] == '/' && chars.get(k + 1) == Some(&'*') {
            match (k + 2..code.saturating_sub(1)).find(|&j| chars[j] == '*' && chars[j + 1] == '/') {
                Some(j) => {
                    visible.push(' ');
                    k = j + 2;
                    continue;
                }
                None => return line.clone(),
            }
        }
        visible.push(chars[k]);
        k += 1;
    }
    let words: Vec<String> = visible.split_whitespace().map(String::from).collect();
    let head = if words.first().is_some_and(|w| w == "static") { words.get(1) } else { words.first() };
    // `then` at its end, whatever's before it (`f(x)then`).
    let v = visible.trim_end();
    let ends_then = v.strip_suffix("then").is_some_and(|b| !b.ends_with(|c: char| c.is_ascii_alphanumeric() || c == '_'));
    let head = head.map(|w| w.split('(').next().unwrap_or(w));
    if !head.is_some_and(|w| w == "if" || w == "elseif") || words.len() < 2 || ends_then {
        return line.clone();
    }
    let end = chars[..code].iter().rposition(|c| !c.is_whitespace()).map_or(0, |k| k + 1);
    let mut out = part(line, 1, end + 1);
    out.push(" then", where_of(line), None);
    out.push_part(line, end + 1, chars.len() + 1);
    out
}

/// `x *= v` as `x = x * (v)`, `/=` likewise (`set` kept as written).
fn assignment(line: &Line) -> Line {
    let text = &line.text;
    for (op, sign) in [("*=", "*"), ("/=", "/")] {
        let Some(b) = find_top(text, op) else { continue };
        let target_from = text.trim_start().strip_prefix("set ").map_or(text.len() - text.trim_start().len(), |r| text.len() - r.len());
        let target = text[target_from..b].trim_end();
        if target.is_empty() {
            continue;
        }
        let col = |byte: usize| text[..byte].chars().count() + 1;
        let at = where_of(line);
        let mut l = part(line, 1, col(target_from + target.len()));
        l.push(" = ", at.clone(), None);
        l.push_part(line, col(target_from), col(target_from + target.len()));
        l.push(&format!(" {sign} ("), at.clone(), None);
        let value = text[b + 2..].trim();
        let vb = b + 2 + (text[b + 2..].len() - text[b + 2..].trim_start().len());
        l.push_part(line, col(vb), col(vb + value.len()));
        l.push(")", at, None);
        return l;
    }
    line.clone()
}

/// The byte of `pat` in `text` outside strings, rawcodes and parentheses.
fn find_top(text: &str, pat: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    let mut depth = 0i32;
    let mut quote: Option<u8> = None;
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        match quote {
            Some(q) => {
                if c == b'\\' && q == b'"' {
                    i += 1;
                } else if c == q {
                    quote = None;
                }
            }
            None => match c {
                b'"' | b'\'' => quote = Some(c),
                b'(' | b'[' => depth += 1,
                b')' | b']' => depth -= 1,
                b'/' if bytes.get(i + 1) == Some(&b'/') => return None,
                _ if depth == 0 && bytes[i..].starts_with(pat.as_bytes()) => return Some(i),
                _ => {}
            },
        }
        i += 1;
    }
    None
}

/// `++`/`--` of `line` (a name, `++a`, `a--`): the line with each one its
/// name alone; the sets before it (prefix ones) and after it (postfix);
/// a statement that's one alone, its set alone.
fn increments(line: &Line) -> (Line, Vec<Line>, Vec<Line>) {
    let chars: Vec<char> = line.text.chars().collect();
    let name_char = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '.';
    let at = where_of(line);
    let set = |name: &Line, op: char| {
        let mut l = Line::written("set ", at.clone(), None);
        l.push_part(name, 1, name.text.chars().count() + 1);
        l.push(" = ", at.clone(), None);
        l.push_part(name, 1, name.text.chars().count() + 1);
        l.push(&format!(" {op} 1"), at.clone(), None);
        l
    };
    let (mut before, mut after) = (Vec::new(), Vec::new());
    let mut out = Line::default();
    let mut from = 1;
    let mut i = 0;
    let mut quote: Option<char> = None;
    while i + 1 < chars.len() {
        let c = chars[i];
        if let Some(q) = quote {
            if c == q {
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
        if c == '/' && chars[i + 1] == '/' {
            break;
        }
        if (c == '+' || c == '-') && chars[i + 1] == c {
            let op = c;
            // Postfix: a name right before it, or an element (`a[i]++`,
            // its index read twice, as `+=`'s).
            // Names, members and elements, back to where they start
            // (`list[i].key--`).
            let mut s = i;
            loop {
                let before = s;
                while s > 0 && name_char(chars[s - 1]) {
                    s -= 1;
                }
                if s > 0 && chars[s - 1] == ']' {
                    let mut depth = 0;
                    let mut k = s;
                    while k > 0 {
                        k -= 1;
                        match chars[k] {
                            ']' => depth += 1,
                            '[' => {
                                depth -= 1;
                                if depth == 0 {
                                    break;
                                }
                            }
                            _ => {}
                        }
                    }
                    if depth != 0 {
                        break;
                    }
                    s = k;
                    while s > 0 && chars[s - 1] == ' ' {
                        s -= 1;
                    }
                }
                if s == before {
                    break;
                }
            }
            if s < i && (chars[s].is_ascii_alphabetic() || chars[s] == '_' || chars[s] == '.') {
                let name = part(line, s + 1, i + 1);
                out.push_part(line, from, i + 1);
                after.push(set(&name, op));
                from = i + 3;
                i += 2;
                continue;
            }
            // Prefix: a name right after it.
            let mut e = i + 2;
            while e < chars.len() && name_char(chars[e]) {
                e += 1;
            }
            // `++a[i]`: its element.
            if e > i + 2 && chars.get(e) == Some(&'[') {
                let mut depth = 0;
                let mut k = e;
                while k < chars.len() {
                    match chars[k] {
                        '[' => depth += 1,
                        ']' => {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        }
                        _ => {}
                    }
                    k += 1;
                }
                if depth == 0 && k < chars.len() {
                    e = k + 1;
                }
            }
            if e > i + 2 && (chars[i + 2].is_ascii_alphabetic() || chars[i + 2] == '_' || chars[i + 2] == '.') {
                let name = part(line, i + 3, e + 1);
                out.push_part(line, from, i + 1);
                before.push(set(&name, op));
                from = i + 3;
                i = e;
                continue;
            }
        }
        i += 1;
    }
    out.push_part(line, from, chars.len() + 1);
    // `a++` alone: its set is the statement.
    // Its code, a comment after it aside.
    let out_chars: Vec<char> = out.text.chars().collect();
    let comment_at = code_end(&out_chars);
    let rest_owned: String = out_chars[..comment_at].iter().collect();
    let rest = rest_owned.trim();
    let operand = |l: &Line| l.text.strip_prefix("set ").and_then(|t| t.split(" = ").next()).map(str::to_string);
    let alone = before.first().or(after.first()).and_then(operand).is_some_and(|o| o == rest);
    if before.len() + after.len() == 1 && !rest.is_empty() && alone {
        let only = before.pop().or_else(|| after.pop()).expect("one");
        let mut l = Line::default();
        let lead = line.text.chars().take_while(|c| c.is_whitespace()).count();
        l.push_part(line, 1, lead + 1);
        l.push_part(&only, 1, only.text.chars().count() + 1);
        // The comment after it, as written.
        if comment_at < out_chars.len() {
            l.push(" ", where_of(line), None);
            l.push_part(&out, comment_at + 1, out_chars.len() + 1);
        }
        return (l, Vec::new(), Vec::new());
    }
    (out, before, after)
}

/// `[modifiers] type name[]`: `type array name`, as an AdicHelper newer
/// than 1.4.1.5 (its source) writes it (a map it saved: `unit Hero[]` made `unit array
/// Hero`); `type name[N]` vJASS's sized array, `type array name[N]`.
fn c_array(line: &Line) -> Line {
    let chars: Vec<char> = line.text.chars().collect();
    let code = code_end(&chars);
    let end = chars[..code].iter().rposition(|c| !c.is_whitespace()).map_or(0, |k| k + 1);
    if end < 2 || chars[end - 1] != ']' {
        return line.clone();
    }
    // Its brackets, each `[...]` back from the end (`a[5][2]`: two).
    let mut open = end;
    let mut groups = 0;
    while open > 0 && chars[open - 1] == ']' {
        let Some(o) = chars[..open - 1].iter().rposition(|c| *c == '[') else { break };
        groups += 1;
        open = o;
        while open > 0 && chars[open - 1] == ' ' {
            open -= 1;
        }
        if chars[open..].first() != Some(&'[') && open > 0 && chars[open - 1] != ']' {
            break;
        }
    }
    let open = (open..end).find(|&k| chars[k] == '[').unwrap_or(end);
    if groups == 0 || open >= end {
        return line.clone();
    }
    let sized = chars[open + 1..end - 1].iter().any(|c| !c.is_whitespace() && *c != '[' && *c != ']');
    let name_end = chars[..open].iter().rposition(|c| !c.is_whitespace()).map_or(0, |k| k + 1);
    let ident = |c: &char| c.is_ascii_alphanumeric() || *c == '_';
    let name_start = chars[..name_end].iter().rposition(|c| !ident(c)).map_or(0, |k| k + 1);
    let words: Vec<String> = chars[..name_start].iter().collect::<String>().split_whitespace().map(String::from).collect();
    let lead = words.iter().take_while(|w| matches!(w.as_str(), "local" | "constant" | "private" | "public" | "static" | "readonly")).count();
    // `type array name[]`: the brackets left out.
    let arrayed = words.len() == lead + 2 && words[lead + 1] == "array";
    if arrayed && !sized && name_start < name_end {
        let mut out = part(line, 1, name_end + 1);
        out.push_part(line, end + 1, chars.len() + 1);
        return out;
    }
    // One type before the name, nothing else (`set a[] = ...` isn't one).
    if name_start == name_end || words.len() != lead + 1 || STATEMENTS.contains(&words[lead].as_str()) || !words[lead].chars().all(|c| ident(&c)) {
        return line.clone();
    }
    let at = where_of(line);
    let mut out = part(line, 1, name_start + 1);
    out.push("array ", at, None);
    out.push_part(line, name_start + 1, name_end + 1);
    // `[N]`: vJASS's sized array, its size kept.
    if sized {
        out.push_part(line, open + 1, end + 1);
    }
    out.push_part(line, end + 1, chars.len() + 1);
    out
}

/// `[local|constant] type [array] a = 1, b, c`: a declaration a name.
fn declarations(line: &Line) -> Vec<Line> {
    let text = &line.text;
    let t = text.trim_start();
    let words: Vec<&str> = t.split_whitespace().collect();
    let lead_words = words.iter().take_while(|w| matches!(**w, "local" | "constant" | "private" | "public" | "static")).count();
    let Some(&ty) = words.get(lead_words) else { return vec![line.clone()] };
    if STATEMENTS.contains(&ty) || !ty.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') || find_top(text, ",").is_none() {
        return vec![line.clone()];
    }
    // Its first name: right after the type (and `array`).
    let mut after_ty = t.find(ty).map(|b| b + ty.len()).unwrap_or(0);
    // `type array a, b`: every name an array (AdicHelper's own
    // `cj_print.j` declares its two so).
    let spaced = t[after_ty..].len() - t[after_ty..].trim_start().len();
    if t[after_ty + spaced..].starts_with("array") && t[after_ty + spaced + 5..].starts_with(char::is_whitespace) {
        after_ty += spaced + 5;
    }
    let rest = &t[after_ty..];
    let rest_words: Vec<&str> = rest.split_whitespace().collect();
    let is_name = |w: &str| w.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_');
    let first = rest_words.first().copied().map(|w| w.trim_end_matches(','));
    if !first.is_some_and(|w| is_name(w.split('=').next().unwrap_or(w))) {
        return vec![line.clone()];
    }
    let col = |byte: usize| text[..byte].chars().count() + 1;
    let head_end = text.len() - rest.len();
    // The parts, split at commas outside parentheses and strings.
    let mut parts: Vec<(usize, usize)> = Vec::new();
    let mut from = head_end;
    loop {
        match find_top(&text[from..], ",") {
            Some(b) => {
                parts.push((from, from + b));
                from += b + 1;
            }
            None => {
                parts.push((from, text.len()));
                break;
            }
        }
    }
    // Every part a name (perhaps `= value`): else it isn't a declaration.
    if !parts.iter().all(|(a, b)| is_name(text[*a..*b].trim())) {
        return vec![line.clone()];
    }
    let head = part(line, 1, col(head_end));
    parts
        .iter()
        .map(|(a, b)| {
            let mut l = head.clone();
            let s = *a + (text[*a..*b].len() - text[*a..*b].trim_start().len());
            l.push(" ", where_of(line), None);
            l.push_part(line, col(s), col(*b));
            trimmed_end(&l)
        })
        .collect()
}

fn trimmed_end(line: &Line) -> Line {
    let n = line.text.trim_end().chars().count();
    part(line, 1, n + 1)
}

#[cfg(test)]
#[path = "cjass_syntax.test.rs"]
mod tests;
