//! The game's leak of locals' handles made up for: a script for the
//! game's VM ([`crate::jass::Script::Jass`]) gets `set x = null` for each
//! local of a handle's type (one whose types go back to `handle`: the
//! game's `common.j`'s, UjAPI's, the code's own `type`) before every
//! `return` and at the end of its function. The game's VM lets go of a
//! function's parameters' handles at its return, not its locals' (wc3-run
//! README, "No leak of locals' handles"); wc3-run's VM lets go of all, so
//! the code (jass-vm) writes no nulls and jass-vm's program gets none.
//!
//! A `return` reading such a local (`return g`) can't null it first: its
//! value goes through a global of the function's return type
//! (`wc3__ret_<type>`), set, the locals nulled, it returned. Nothing runs
//! between, so one global a type serves every function. Local arrays
//! aren't nulled (their elements aren't known).

use std::collections::{HashMap, HashSet};

use crate::ir::{Expr, Function, Global, Module, Origin, Owner, Stmt};

/// The types of `types` (name → what it extends: the game's and the
/// module's) that go back to `handle`.
pub fn handle_types(types: &HashMap<String, String>) -> HashSet<String> {
    let mut out = HashSet::new();
    for name in types.keys() {
        let mut t = name.as_str();
        for _ in 0..64 {
            if t == "handle" {
                out.insert(name.clone());
                break;
            }
            match types.get(t) {
                Some(up) => t = up,
                None => break,
            }
        }
    }
    out.insert("handle".into());
    out
}

/// `m`'s functions given their nulls; the globals returns go through
/// added. How many functions changed.
pub fn null_handles(m: &mut Module, game_types: &HashMap<String, String>) -> usize {
    let mut types = game_types.clone();
    for t in &m.types {
        types.insert(t.name.clone(), t.extends.clone());
    }
    let handles = handle_types(&types);
    let mut through: HashSet<String> = HashSet::new();
    let mut changed = 0;
    for f in &mut m.functions {
        if null_function(f, &handles, &mut through) {
            changed += 1;
        }
    }
    let mut through: Vec<String> = through.into_iter().collect();
    through.sort();
    for ty in through {
        let name = ret_global(&ty);
        if !m.globals.iter().any(|g| g.name == name) {
            m.globals.push(Global { name, ty, array: false, size: None, dims: None, constant: false, init: None, owner: Owner::default(), origin: Origin { file: String::new(), line: 0 } });
        }
    }
    changed
}

fn ret_global(ty: &str) -> String {
    format!("wc3__ret_{ty}")
}

fn null_function(f: &mut Function, handles: &HashSet<String>, through: &mut HashSet<String>) -> bool {
    // Its locals of a handle's type ever given what isn't null.
    let mut locals: Vec<(String, usize)> = Vec::new();
    for s in &f.body {
        if let Stmt::Local { ty, name, array: false, line, .. } = s
            && handles.contains(ty)
        {
            locals.push((name.clone(), *line));
        }
    }
    let mut given: HashSet<String> = HashSet::new();
    each(&f.body, &mut |s| match s {
        Stmt::Local { name, init: Some(v), .. } | Stmt::Set { name, index: None, value: v, .. } if !is_null(v) => {
            given.insert(name.clone());
        }
        _ => {}
    });
    locals.retain(|(n, _)| given.contains(n));
    if locals.is_empty() {
        return false;
    }
    let names: Vec<String> = locals.iter().map(|(n, _)| n.clone()).collect();
    let returns = f.sig.returns.clone();
    let body = std::mem::take(&mut f.body);
    let mut body = rewrite(body, &names, returns.as_deref(), through);
    // The end of a function returning nothing: nulls (none after a return).
    if !matches!(body.last(), Some(Stmt::Return { .. })) {
        let line = body.last().map_or(0, line_of);
        let already = nulled_before(&body, body.len());
        body.extend(names.iter().filter(|n| !already.contains(*n)).map(|n| null(n, line)));
    }
    f.body = body;
    true
}

/// `body` with nulls before each of its `return`s (nested ones too).
fn rewrite(body: Vec<Stmt>, names: &[String], returns: Option<&str>, through: &mut HashSet<String>) -> Vec<Stmt> {
    let mut out: Vec<Stmt> = Vec::with_capacity(body.len());
    for s in body {
        match s {
            Stmt::Return { value, line } => {
                let already = nulled_before(&out, out.len());
                let nulls: Vec<Stmt> = names.iter().filter(|n| !already.contains(*n)).map(|n| null(n, line)).collect();
                match value {
                    Some(v) if !nulls.is_empty() && reads_any(&v, names) => {
                        let ty = returns.unwrap_or("handle").to_string();
                        let g = ret_global(&ty);
                        through.insert(ty);
                        out.push(Stmt::Set { name: g.clone(), index: None, value: v, line });
                        out.extend(nulls);
                        out.push(Stmt::Return { value: Some(Expr::Var(g)), line });
                    }
                    value => {
                        out.extend(nulls);
                        out.push(Stmt::Return { value, line });
                    }
                }
            }
            Stmt::If { branches, otherwise, line } => out.push(Stmt::If {
                branches: branches.into_iter().map(|(c, b)| (c, rewrite(b, names, returns, through))).collect(),
                otherwise: otherwise.map(|b| rewrite(b, names, returns, through)),
                line,
            }),
            Stmt::Loop { body, line } => out.push(Stmt::Loop { body: rewrite(body, names, returns, through), line }),
            Stmt::StaticIf { cond, then, otherwise, line } => out.push(Stmt::StaticIf {
                cond,
                then: rewrite(then, names, returns, through),
                otherwise: otherwise.map(|b| rewrite(b, names, returns, through)),
                line,
            }),
            other => out.push(other),
        }
    }
    out
}

/// The locals set to null right before `at` in `body` (the code's own).
fn nulled_before(body: &[Stmt], at: usize) -> HashSet<String> {
    body[..at]
        .iter()
        .rev()
        .map_while(|s| match s {
            Stmt::Set { name, index: None, value, .. } if is_null(value) => Some(name.clone()),
            _ => None,
        })
        .collect()
}

fn null(name: &str, line: usize) -> Stmt {
    Stmt::Set { name: name.to_string(), index: None, value: Expr::Literal("null".into()), line }
}

fn is_null(e: &Expr) -> bool {
    matches!(e, Expr::Literal(l) if l == "null")
}

fn line_of(s: &Stmt) -> usize {
    match s {
        Stmt::Local { line, .. }
        | Stmt::Set { line, .. }
        | Stmt::Call { line, .. }
        | Stmt::If { line, .. }
        | Stmt::Loop { line, .. }
        | Stmt::ExitWhen { line, .. }
        | Stmt::Return { line, .. }
        | Stmt::Debug { line, .. }
        | Stmt::SetMember { line, .. }
        | Stmt::SetElement { line, .. }
        | Stmt::CallMethod { line, .. }
        | Stmt::StaticIf { line, .. } => *line,
    }
}

fn reads_any(e: &Expr, names: &[String]) -> bool {
    match e {
        Expr::Var(n) => names.contains(n),
        Expr::Index(_, i) => reads_any(i, names),
        Expr::Call(c) => c.args.iter().any(|a| reads_any(a, names)),
        Expr::Unary(_, x) | Expr::Member(x, _) => reads_any(x, names),
        Expr::Binary(a, _, b) | Expr::Element(a, b) => reads_any(a, names) || reads_any(b, names),
        Expr::Method(m) => reads_any(&m.object, names) || m.args.iter().any(|a| reads_any(a, names)),
        Expr::Literal(_) | Expr::Code(_) => false,
    }
}

/// Every statement, nested ones too.
fn each(body: &[Stmt], f: &mut impl FnMut(&Stmt)) {
    for s in body {
        f(s);
        match s {
            Stmt::If { branches, otherwise, .. } => {
                branches.iter().for_each(|(_, b)| each(b, f));
                otherwise.iter().for_each(|b| each(b, f));
            }
            Stmt::Loop { body, .. } => each(body, f),
            Stmt::StaticIf { then, otherwise, .. } => {
                each(then, f);
                otherwise.iter().for_each(|b| each(b, f));
            }
            Stmt::Debug { stmt, .. } => each(std::slice::from_ref(stmt), f),
            _ => {}
        }
    }
}

#[cfg(test)]
#[path = "null_handles.test.rs"]
mod tests;
