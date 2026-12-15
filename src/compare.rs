//! Two scripts compared by what their functions do, whatever their text:
//! a build's `war3map.j` and World Editor's of the same map (wc3-rs's
//! `wc3 check-we`).

use std::collections::{BTreeMap, BTreeSet};

use crate::ir::{BinOp, Expr, Function, Module, Stmt, UnaryOp};

/// How two scripts compare ([`modules`]).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Compared {
    /// Functions of both that do the same.
    pub alike: usize,
    /// Numbers one apart in their last digit, taken as the same (World
    /// Editor's angles: see `placed`'s `degrees`).
    pub near: usize,
    /// Functions of both that don't.
    pub differ: Vec<Differ>,
    pub only_ours: Vec<String>,
    pub only_theirs: Vec<String>,
    /// Triggers whose blocks World Editor makes functions of their own
    /// (`ForGroupBJ(..., function Trig_X_Func001A)`) and a build loops:
    /// not compared.
    pub apart: Vec<String>,
    /// Sounds whose length World Editor doesn't write and a build does.
    pub durations: usize,
    /// Globals (their type, array, name) one script has.
    pub globals_ours: Vec<String>,
    pub globals_theirs: Vec<String>,
}

/// A function the scripts make otherwise: its first differing
/// statements, `at` (from 0) among its statements.
#[derive(Debug, Clone, PartialEq)]
pub struct Differ {
    pub name: String,
    pub at: usize,
    pub ours: Vec<String>,
    pub theirs: Vec<String>,
}

impl Compared {
    pub fn same(&self) -> bool {
        self.differ.is_empty() && self.only_ours.is_empty() && self.only_theirs.is_empty() && self.globals_ours.is_empty() && self.globals_theirs.is_empty()
    }
}

/// What World Editor makes of the map's placed things.
pub fn made_by_map(name: &str) -> bool {
    ["CreateAll", "CreateUnitsForPlayer", "CreateBuildingsForPlayer", "CreateNeutral", "CreatePlayer"].iter().any(|p| name.starts_with(p))
        || ["Unit", "Doodad", "ItemTable"].iter().any(|k| {
            name.strip_prefix(k).and_then(|r| r.strip_suffix("_DropItems")).is_some_and(|n| n.len() == 6 && n.bytes().all(|b| b.is_ascii_digit()))
        })
        || ["InitUpgrades", "InitTechTree", "InitRandomGroups"].iter().any(|p| name.starts_with(p))
}

/// What World Editor makes of the map's files, triggers aside.
pub fn map_part(name: &str) -> bool {
    made_by_map(name) || sets_up(name) || ["main", "config", "InitCustomPlayerSlots", "InitCustomTeams", "InitAllyPriorities", "InitSounds", "CreateRegions", "CreateCameras"].contains(&name)
}

/// The functions World Editor's `main` sets the globals and the triggers
/// up by; a build does it in its `main`, each trigger made where it's
/// declared.
pub fn sets_up(name: &str) -> bool {
    matches!(name, "InitGlobals" | "InitCustomTriggers" | "RunInitializationTriggers") || name.starts_with("InitTrig_")
}

/// The statements of `main`, what sets up ([`sets_up`]) read where it's
/// called; the triggers' making left out.
pub fn main(m: &Module) -> Vec<String> {
    fn walk(m: &Module, name: &str, out: &mut Vec<String>) {
        let Some(f) = m.functions.iter().find(|f| f.sig.name == name) else { return };
        for s in statements(f).into_iter().skip(if out.is_empty() { 0 } else { 1 }) {
            let callee = s.split('(').next().unwrap_or("");
            if sets_up(callee) && s.ends_with("()") {
                walk(m, callee, out);
            } else if s == "local integer i = 0" {
                // `InitGlobals`': World Editor's for any array, ours for one
                // with a value to set.
            } else if !(s.starts_with("gg_trg_") && s.ends_with(" = CreateTrigger()")) {
                out.push(s);
            }
        }
    }
    let mut out = Vec::new();
    walk(m, "main", &mut out);
    out
}

/// Every function and global of `ours` against `theirs`'. `processed`:
/// the map's code is for a preprocessor (vJASS, Zinc ...), in World
/// Editor's script as it is and built in ours: only [`map_part`] is
/// compared, without what ours calls of the code.
pub fn modules(ours: &Module, theirs: &Module, processed: bool) -> Compared {
    let of = |m: &Module| -> BTreeMap<String, Vec<String>> {
        let all = main(m);
        m.functions.iter().filter(|f| !sets_up(&f.sig.name)).map(|f| (f.sig.name.clone(), without_nothings(if f.sig.name == "main" { all.clone() } else { statements(f) }))).collect()
    };
    let globals = |m: &Module| -> BTreeSet<String> { m.globals.iter().map(|g| format!("{}{} {}", g.ty, if g.array { " array" } else { "" }, g.name)).collect() };
    let (mut a, mut b) = (of(ours), of(theirs));
    if processed {
        let words = |s: &str| -> Vec<String> { s.split(|c: char| !(c.is_alphanumeric() || c == '_')).map(String::from).collect() };
        let code: BTreeSet<String> = ours.functions.iter().map(|f| &f.sig.name).chain(ours.globals.iter().map(|g| &g.name)).filter(|n| !map_part(n) && !n.starts_with("gg_") && !n.starts_with("udg_")).cloned().collect();
        a.retain(|n, _| map_part(n));
        b.retain(|n, _| map_part(n));
        for v in a.values_mut() {
            v.retain(|s| !words(s).iter().any(|w| code.contains(w)));
        }
    }
    let mut durations = 0;
    if let (Some(x), Some(y)) = (a.get_mut("InitSounds"), b.get("InitSounds")) {
        let sound = |s: &str| s.strip_prefix("SetSoundDuration(").and_then(|r| r.split(',').next()).map(String::from);
        let theirs: BTreeSet<String> = y.iter().filter_map(|s| sound(s)).collect();
        let n = x.len();
        x.retain(|s| sound(s).is_none_or(|v| theirs.contains(&v)));
        durations = n - x.len();
    }
    // In World Editor's own order within a type, each with what follows it.
    for name in ["CreateAllDestructables", "CreateAllItems"] {
        for m in [&mut a, &mut b] {
            if let Some(v) = m.get_mut(name) {
                *v = grouped(std::mem::take(v));
            }
        }
    }
    let (ga, gb) = (globals(ours), globals(theirs));
    let mut out = Compared {
        only_ours: a.keys().filter(|n| !b.contains_key(*n)).cloned().collect(),
        only_theirs: b.keys().filter(|n| !a.contains_key(*n)).cloned().collect(),
        globals_ours: ga.difference(&gb).cloned().collect(),
        globals_theirs: gb.difference(&ga).cloned().collect(),
        durations,
        ..Default::default()
    };
    let block = |n: &str| n.strip_prefix("Trig_").and_then(|r| r.rsplit_once("_Func")).filter(|(_, f)| f.starts_with(|c: char| c.is_ascii_digit())).map(|(t, _)| t.to_string());
    out.apart = out.only_theirs.iter().filter_map(|n| block(n)).collect::<BTreeSet<_>>().into_iter().collect();
    for (name, x) in &a {
        let Some(y) = b.get(name) else { continue };
        match first_difference(x, y) {
            None => {
                out.alike += 1;
                out.near += x.iter().zip(y).filter(|(p, q)| p != q).count();
            }
            Some(at) => {
                let part = |v: &[String]| v[at.min(v.len())..(at + 3).min(v.len())].to_vec();
                out.differ.push(Differ { name: name.clone(), at, ours: part(x), theirs: part(y) });
            }
        }
    }
    let apart = std::mem::take(&mut out.apart);
    let of = |n: &str| apart.iter().any(|t| n.strip_prefix("Trig_").and_then(|r| r.strip_prefix(t.as_str())).is_some_and(|r| r.starts_with('_')) || n.contains(&format!(" trg__{t}_")));
    out.differ.retain(|d| !of(&d.name));
    for l in [&mut out.only_ours, &mut out.only_theirs, &mut out.globals_ours] {
        l.retain(|n| !of(n));
    }
    out.globals_ours.retain(|g| !g.contains(RETURNED));
    // A thing the triggers name that isn't on the map (one of a trigger
    // that's off): World Editor declares it, though nothing uses it.
    out.globals_theirs.retain(|g| {
        let name = g.rsplit(' ').next().unwrap_or("");
        !name.starts_with("gg_") || b.values().flatten().any(|s| s.split(|c: char| !(c.is_alphanumeric() || c == '_')).any(|w| w == name))
    });
    if processed {
        out.globals_ours.retain(|g| g.contains(" gg_") || g.contains(" udg_"));
        out.globals_theirs.retain(|g| g.contains(" gg_") || g.contains(" udg_"));
    }
    out.apart = apart;
    out
}

/// A build's globals a `return` of a local's handle goes through
/// ([`crate::null_handles`]).
const RETURNED: &str = "wc3__ret_";

/// Statements without what does nothing: the nulls a build gives locals
/// before a function ends ([`crate::null_handles`]), or World Editor's
/// triggers' own; an `else` with nothing in it; World Editor's
/// `local weathereffect we` with no weather.
fn without_nothings(v: Vec<String>) -> Vec<String> {
    let locals: BTreeSet<String> = v.iter().filter_map(|s| s.strip_prefix("local ")).filter_map(|s| s.split_whitespace().nth(1)).map(String::from).collect();
    let mut out: Vec<String> = Vec::with_capacity(v.len());
    let drop = |out: &mut Vec<String>| {
        while out.last().is_some_and(|s| s.strip_suffix(" = null").is_some_and(|n| locals.contains(n))) {
            out.pop();
        }
    };
    for s in v {
        if s == "return" || s.starts_with("return ") {
            drop(&mut out);
            if let Some(g) = s.strip_prefix("return ").filter(|g| g.starts_with(RETURNED))
                && let Some(value) = out.last().and_then(|l| l.strip_prefix(&format!("{g} = "))).map(String::from)
            {
                out.pop();
                out.push(format!("return {value}"));
                continue;
            }
        }
        if s == "endif" && out.last().is_some_and(|l| l == "else") {
            out.pop();
        }
        out.push(s);
    }
    drop(&mut out);
    if !out.iter().any(|s| s.starts_with("we = ")) {
        out.retain(|s| s != "local weathereffect we");
    }
    out
}

/// Statements as groups each from a `Create...` on, sorted.
fn grouped(v: Vec<String>) -> Vec<String> {
    let mut groups: Vec<String> = Vec::new();
    for s in v {
        match groups.last_mut() {
            Some(g) if !s.contains("Create") || s.contains("CreateTrigger") => {
                g.push_str(" ; ");
                g.push_str(&s);
            }
            _ => groups.push(s),
        }
    }
    groups.sort();
    groups
}

/// Where two functions' statements part; `None` when they're alike
/// ([`near`]).
pub fn first_difference(a: &[String], b: &[String]) -> Option<usize> {
    let at = a.iter().zip(b).position(|(x, y)| !near(x, y)).unwrap_or(a.len().min(b.len()));
    (at < a.len().max(b.len())).then_some(at)
}

/// An expression as text, its numbers by their values.
pub fn expr(e: &Expr) -> String {
    match e {
        Expr::Literal(t) => t.parse::<f64>().map_or(t.clone(), |v| format!("{v}")),
        Expr::Var(n) => n.clone(),
        Expr::Index(n, i) => format!("{n}[{}]", expr(i)),
        Expr::Call(c) => format!("{}({})", c.name, c.args.iter().map(expr).collect::<Vec<_>>().join(", ")),
        Expr::Code(n) => format!("function {n}"),
        Expr::Unary(UnaryOp::Neg, x) if matches!(&**x, Expr::Literal(_)) => match &**x {
            Expr::Literal(t) => t.parse::<f64>().map_or(format!("-{t}"), |v| format!("{}", -v)),
            _ => unreachable!(),
        },
        Expr::Unary(op, x) => format!("{op:?} {}", expr(x)),
        // A chain of one operator, however it's grouped.
        Expr::Binary(_, op @ (BinOp::And | BinOp::Or), _) => {
            fn chain(e: &Expr, op: BinOp, out: &mut Vec<String>) {
                match e {
                    Expr::Binary(a, o, b) if *o == op => {
                        chain(a, op, out);
                        chain(b, op, out);
                    }
                    _ => out.push(expr(e)),
                }
            }
            let mut parts = Vec::new();
            chain(e, *op, &mut parts);
            format!("({})", parts.join(if *op == BinOp::And { " and " } else { " or " }))
        }
        Expr::Binary(a, op, b) => format!("({} {op:?} {})", expr(a), expr(b)),
        Expr::Member(x, n) => format!("{}.{n}", expr(x)),
        Expr::Method(m) => format!("{}.{}({})", expr(&m.object), m.name, m.args.iter().map(expr).collect::<Vec<_>>().join(", ")),
        Expr::Element(a, i) => format!("{}[{}]", expr(a), expr(i)),
    }
}

/// A function's statements, in order, as text, what's inside an `if` or a
/// `loop` after it.
pub fn statements(f: &Function) -> Vec<String> {
    fn walk(body: &[Stmt], out: &mut Vec<String>) {
        let at = |i: &Option<Expr>| i.as_ref().map_or(String::new(), |i| format!("[{}]", expr(i)));
        for s in body {
            match s {
                Stmt::Local { ty, name, array, init, .. } => {
                    out.push(format!("local {ty}{} {name}{}", if *array { " array" } else { "" }, init.as_ref().map_or(String::new(), |e| format!(" = {}", expr(e)))))
                }
                Stmt::Call { call, .. } => out.push(expr(&Expr::Call(call.clone()))),
                Stmt::CallMethod { call, .. } => out.push(expr(&Expr::Method(Box::new(call.clone())))),
                Stmt::Set { name, index, value, .. } => out.push(format!("{name}{} = {}", at(index), expr(value))),
                Stmt::SetMember { object, name, index, value, .. } => out.push(format!("{}.{name}{} = {}", expr(object), at(index), expr(value))),
                Stmt::SetElement { target, index, value, .. } => out.push(format!("{}[{}] = {}", expr(target), expr(index), expr(value))),
                Stmt::If { branches, otherwise, .. } => {
                    for (i, (c, b)) in branches.iter().enumerate() {
                        out.push(format!("{} {}", if i == 0 { "if" } else { "elseif" }, expr(c)));
                        walk(b, out);
                    }
                    if let Some(b) = otherwise {
                        out.push("else".into());
                        walk(b, out);
                    }
                    out.push("endif".into());
                }
                Stmt::StaticIf { cond, then, otherwise, .. } => {
                    out.push(format!("static if {}", expr(cond)));
                    walk(then, out);
                    if let Some(b) = otherwise {
                        out.push("else".into());
                        walk(b, out);
                    }
                    out.push("endif".into());
                }
                Stmt::Loop { body, .. } => {
                    out.push("loop".into());
                    walk(body, out);
                    out.push("endloop".into());
                }
                Stmt::ExitWhen { cond, .. } => out.push(format!("exitwhen {}", expr(cond))),
                Stmt::Return { value, .. } => out.push(value.as_ref().map_or("return".into(), |v| format!("return {}", expr(v)))),
                Stmt::Debug { stmt, .. } => {
                    out.push("debug".into());
                    walk(std::slice::from_ref(stmt), out);
                }
            }
        }
    }
    let mut out = vec![format!("takes {} returns {}", f.sig.params.iter().map(|p| format!("{} {}", p.ty, p.name)).collect::<Vec<_>>().join(", "), f.sig.returns.as_deref().unwrap_or("nothing"))];
    walk(&f.body, &mut out);
    out
}

/// Two statements alike but for numbers one apart in their last digit
/// (World Editor's angles: see `placed`'s `degrees`).
pub fn near(x: &str, y: &str) -> bool {
    if x == y {
        return true;
    }
    // Text and numbers, in turn.
    fn split(s: &str) -> Vec<(bool, String)> {
        let mut out: Vec<(bool, String)> = Vec::new();
        let mut chars = s.chars().peekable();
        while let Some(c) = chars.next() {
            let number = c.is_ascii_digit() || c == '.' || (c == '-' && chars.peek().is_some_and(|d| d.is_ascii_digit()));
            match out.last_mut() {
                Some((n, t)) if *n == number && !(number && c == '-') => t.push(c),
                _ => out.push((number, c.to_string())),
            }
        }
        out
    }
    let (a, b) = (split(x), split(y));
    a.len() == b.len()
        && a.iter().zip(&b).all(|((n, p), (m, q))| {
            n == m
                && (p == q || {
                    let (Ok(u), Ok(v)) = (p.parse::<f64>(), q.parse::<f64>()) else { return false };
                    let decimals = p.split_once('.').map_or(0, |(_, f)| f.len()).max(q.split_once('.').map_or(0, |(_, f)| f.len()));
                    (u - v).abs() <= 10f64.powi(-(decimals as i32)) * 1.0001
                })
        })
}

#[cfg(test)]
#[path = "compare.test.rs"]
mod tests;
