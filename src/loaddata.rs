//! vJASS's `//! loaddata "path.slk"`, as JassHelper's `loadStructs` makes
//! it (`../vjass/jasshelper.pas`, `slk.pas`): the table's cell (1, 1) a
//! struct with a static `getFromKey` taking one argument and returning a
//! value; its first row the struct's instance variables; each row after,
//! `set s = S.getFromKey(<key>)` and `set s.<field> = <value>` for each
//! value it has. Each value as the type it goes to takes it:
//!
//! - `integer`: digits as they are; else one or four characters a
//!   rawcode (`hfoo` is `'hfoo'`); else as written;
//! - `boolean`: `0` `false`, `1` `true`; else as written;
//! - `string`: between quotes (added where there's none);
//! - any other type: as written.
//!
//! A cell's value is its text (a string's without its quotes); an empty
//! cell, or one of `-` or `_` alone, is no value. The struct's types are
//! known once the code is read, so this runs then (`from_jass`), not in
//! the preprocessor, which only notes where each `//! loaddata` is
//! ([`crate::preprocess::Load`]).

use std::collections::HashMap;

/// A struct as `loaddata` looks at it: its variables (type, static), its
/// methods (static, parameters' types, return type), what it extends.
#[derive(Debug, Clone, Default)]
pub struct Struct {
    pub fields: HashMap<String, (String, bool)>,
    pub methods: HashMap<String, (bool, Vec<String>, Option<String>)>,
    pub extends: Option<String>,
}

/// The structs of `programs` (in their libraries and scopes too), by name.
pub fn structs<'a>(programs: impl IntoIterator<Item = &'a jass_rs::ast::Program>) -> HashMap<String, Struct> {
    use jass_rs::ast::{StructMember, TopLevel};
    fn members(out: &mut Struct, ms: &[StructMember]) {
        for m in ms {
            match m {
                StructMember::Field(g) => {
                    out.fields.entry(g.name.clone()).or_insert((g.type_name.clone(), g.modifiers.is_static));
                }
                StructMember::Method(md) => {
                    let s = &md.sig;
                    out.methods.entry(s.name.clone()).or_insert((s.modifiers.is_static, s.params.iter().map(|p| p.type_name.clone()).collect(), s.returns.clone()));
                }
                StructMember::StaticIf { branches, else_branch, .. } => {
                    for (_, b) in branches {
                        members(out, b);
                    }
                    if let Some(b) = else_branch {
                        members(out, b);
                    }
                }
                StructMember::Implement { .. } => {}
            }
        }
    }
    fn items(out: &mut HashMap<String, Struct>, of: &[TopLevel]) {
        for i in of {
            match i {
                TopLevel::Struct(st) => {
                    let mut s = Struct { extends: st.extends.clone().filter(|e| e != "array"), ..Struct::default() };
                    members(&mut s, &st.members);
                    out.entry(st.name.clone()).or_insert(s);
                }
                TopLevel::Library(l) => items(out, &l.items),
                _ => {}
            }
        }
    }
    let mut out = HashMap::new();
    for p in programs {
        items(&mut out, &p.items);
    }
    out
}

/// The text of the cell (`row`, `col`, from 1) as JassHelper reads it
/// (`TSLK.ParseK`): a string's without its quotes, else as written;
/// `None` for none.
fn cell(table: &slk_rs::Table, row: u32, col: u32) -> Option<String> {
    let c = table.get(row, col)?;
    let text = match &c.value {
        slk_rs::ast::Value::Number(v) => v.clone(),
        slk_rs::ast::Value::Bool(b) => if *b { "TRUE" } else { "FALSE" }.to_string(),
        slk_rs::ast::Value::Str(t) | slk_rs::ast::Value::Text(t) => t.clone(),
        _ => return None,
    };
    (!text.is_empty()).then_some(text)
}

/// `value` as type `ty` takes it (JassHelper's `fixInteger`,
/// `fixBoolean`, `fixString`).
fn as_type(value: &str, ty: &str) -> String {
    match ty {
        "integer" => {
            if value.chars().all(|c| c.is_ascii_digit()) {
                value.to_string()
            } else if value.len() == 4 || value.len() == 1 {
                format!("'{value}'")
            } else {
                value.to_string()
            }
        }
        "boolean" => match value {
            "0" => "false".into(),
            "1" => "true".into(),
            v => v.to_string(),
        },
        "string" => {
            let mut v = value.to_string();
            if v.is_empty() {
                return "\"\"".into();
            }
            if !v.ends_with('"') {
                v.push('"');
            }
            if !v.starts_with('"') {
                v.insert(0, '"');
            }
            v
        }
        _ => value.to_string(),
    }
}

/// A cell of `-` or `_` alone (spaces around): no value (`isDash`).
fn is_dash(value: &str) -> bool {
    matches!(value.trim(), "-" | "_")
}

/// A member `name` of struct `s` or of what it extends.
fn member<'a, T>(structs: &'a HashMap<String, Struct>, s: &'a Struct, of: impl Fn(&'a Struct) -> Option<&'a T>) -> Option<&'a T> {
    let mut at = Some(s);
    let mut depth = 0;
    while let Some(st) = at {
        if let Some(m) = of(st) {
            return Some(m);
        }
        at = st.extends.as_ref().and_then(|e| structs.get(e));
        depth += 1;
        if depth > 64 {
            break;
        }
    }
    None
}

/// The function (`function <name> ... endfunction`, vJASS) the table
/// `slk` (the file `path`) makes, with the structs `structs`; or what's
/// wrong, as JassHelper says it.
pub fn function(name: &str, path: &str, slk: &str, structs: &HashMap<String, Struct>) -> Result<String, String> {
    let doc = slk_rs::parse(slk);
    let table = slk_rs::Table::new(&doc);
    if table.cols() < 2 || table.rows() < 1 {
        return Err(format!("Too few cells in slk: {path}"));
    }
    let st = cell(&table, 1, 1).unwrap_or_default();
    let s = structs.get(&st).ok_or_else(|| format!("(row 1, column 1) Undeclared struct type: {st}"))?;
    let Some((is_static, params, returns)) = member(structs, s, |x| x.methods.get("getFromKey")) else {
        return Err(format!("(row 1, column 1) Struct {st} does not have a getFromKey static method"));
    };
    if !is_static {
        return Err("getFromKey must be a static method".into());
    }
    if params.len() != 1 || returns.is_none() {
        return Err("getFromKey must take one argument and a return value".into());
    }
    let key_type = params[0].clone();
    // The fields: each column's header, its type.
    let mut fields: Vec<(u32, String, String)> = Vec::new();
    for col in 2..=table.cols() {
        let Some(f) = cell(&table, 1, col) else { continue };
        let n = col - 1;
        let Some((ty, is_static)) = member(structs, s, |x| x.fields.get(&f)) else {
            if member(structs, s, |x| x.methods.get(&f)).is_some() {
                return Err(format!("{f} is not an instance variable of {st}"));
            }
            return Err(format!("(row 1, column {n}) {f} is not a member of {st}"));
        };
        if *is_static {
            return Err(format!("{f} is not an instance variable of {st}"));
        }
        fields.push((col, f, ty.clone()));
    }
    let v = format!("{}s", crate::preprocess::LOADDATA);
    let mut out = vec![format!("function {name} takes nothing returns nothing"), format!("local {st} {v}")];
    for row in 2..=table.rows() {
        // JassHelper's: a key for each row, its cell as it is (none: empty).
        let key = cell(&table, row, 1).unwrap_or_default();
        out.push(format!("set {v} = {st}.getFromKey({})", as_type(&key, &key_type)));
        for (col, f, ty) in &fields {
            if let Some(value) = cell(&table, row, *col).filter(|x| !is_dash(x)) {
                out.push(format!("set {v}.{f} = {}", as_type(&value, ty)));
            }
        }
    }
    out.push("endfunction".into());
    Ok(out.join("\n") + "\n")
}

#[cfg(test)]
#[path = "loaddata.test.rs"]
mod tests;
