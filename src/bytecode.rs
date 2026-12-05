//! A map's code (the IR, vJASS and Zinc lowered with their classes kept,
//! as for AngelScript) compiled to jass-vm's bytecode: what wc3-run runs
//! instead of the game's VM (a map's `[features]` `jass=1`), carried in
//! the map beside `war3map.j` (which the game still compiles: its `main`
//! and `config`, the functions it calls back).
//!
//! The program is the game's `common.j` (its types, natives, globals),
//! `Blizzard.j` (all of it: `ExecuteFunc` may name any of its functions),
//! then the map's code. Structs and interfaces are the VM's classes: an
//! object of its own (no arrays of fields), its methods in its class's
//! table (a child's over its parent's: `stub`s and interfaces dispatched
//! by the object), numbered in its family as vJASS's instances are (what
//! it is as an integer). The lowering's helpers ([`crate::structs`]'s
//! classes) are the VM's operations: `s__R__at(i)` is the object of `R`'s
//! family numbered `i`, `s__R__id(x)` its number, `s__R__deallocate(x)`
//! its number given back, `s__R__destroy(x)` its `onDestroy`s (its own,
//! then its parents') before; `s__S__allocate()` (`s__S__new()`) a new
//! one, its fields given their values (its parents' first);
//! `wcb__cast__S(x)` `x` if it's an `S` (or a child), else null;
//! `wcb__same(a, b)` the same object; `x.wcb__type()` its struct's
//! `typeid`; `P::m(...)` the parent's method, not dispatched.
//!
//! Types are checked as they're compiled: each value is of the kind
//! wanted (an integer an integer, an object an object, a handle a handle;
//! an integer made a real where a real goes), so no value of the VM is
//! ever of a kind other than its variable's.

use crate::angelscript::string_value;
use crate::ir::{BinOp, Call, Error, Expr, Function as IrFunction, MethodCall, Module, Origin, Stmt, UnaryOp};
use jass_vm::vm::{Class, Cmp, Function, Global, Native, Op, Program, Ty};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

/// A callee: a function of the program, or a native.
#[derive(Clone, Copy)]
enum Callee {
    Function(u32),
    Native(u32),
}

/// A function's or native's types, by name (`None`: it returns nothing).
#[derive(Clone)]
struct Sig {
    params: Vec<String>,
    returns: Option<String>,
}

/// What a class has: its parent, its fields and arrays (its parents'
/// first), its methods' names (each a slot of its table).
#[derive(Clone, Default)]
struct ClassInfo {
    name: String,
    parent: Option<u32>,
    fields: Vec<(String, String)>,
    arrays: Vec<(String, String)>,
    slots: Vec<String>,
}

struct Compiler {
    /// The game's handle types (`common.j`'s `type`s).
    handles: HashSet<String>,
    classes: Vec<ClassInfo>,
    class_index: HashMap<String, u32>,
    callees: HashMap<String, (Callee, Sig)>,
    /// Each global: its index and type.
    globals: HashMap<String, (u32, String)>,
    program: Program,
    strings: HashMap<Rc<[u8]>, u32>,
}

/// Where a name's value is.
enum Place {
    Local(u16, String),
    LocalArray(u16, String),
    Global(u32, String),
    GlobalArray(u32, String),
}

type R<T> = Result<T, String>;

impl Compiler {
    fn ty(&self, name: &str) -> R<Ty> {
        Ok(match name {
            "integer" => Ty::Int,
            "real" => Ty::Real,
            "boolean" => Ty::Bool,
            "string" => Ty::Str,
            "code" => Ty::Code,
            "handle" => Ty::Handle,
            "nothing" => Ty::Nothing,
            _ if self.class_index.contains_key(name) => Ty::Object,
            _ if self.handles.contains(name) => Ty::Handle,
            _ => return Err(format!("unknown type {name}")),
        })
    }

    fn returns(&self, r: &Option<String>) -> R<Ty> {
        r.as_deref().map_or(Ok(Ty::Nothing), |t| self.ty(t))
    }

    fn string(&mut self, b: &[u8]) -> u32 {
        let b: Rc<[u8]> = b.into();
        if let Some(&i) = self.strings.get(&b) {
            return i;
        }
        let i = self.program.strings.len() as u32;
        self.program.strings.push(b.clone());
        self.strings.insert(b, i);
        i
    }

    fn class(&self, name: &str) -> Option<u32> {
        self.class_index.get(name).copied()
    }

    /// Whether the class `c` is `p` or one of its children.
    fn is_a(&self, mut c: u32, p: u32) -> bool {
        loop {
            if c == p {
                return true;
            }
            match self.classes[c as usize].parent {
                Some(x) => c = x,
                None => return false,
            }
        }
    }

    /// A function declared (its body set later): its index.
    fn declare(&mut self, name: &str, sig: Sig) -> R<u32> {
        let i = self.program.functions.len() as u32;
        self.program.functions.push(Function {
            name: name.to_string(),
            params: sig.params.iter().map(|t| self.ty(t)).collect::<R<_>>()?,
            returns: self.returns(&sig.returns)?,
            locals: Vec::new(),
            arrays: Vec::new(),
            code: Vec::new(),
            lines: Vec::new(),
        });
        self.callees.insert(name.to_string(), (Callee::Function(i), sig));
        Ok(i)
    }

    fn function(&self, name: &str) -> R<u32> {
        match self.callees.get(name) {
            Some((Callee::Function(f), _)) => Ok(*f),
            _ => Err(format!("no function {name}")),
        }
    }

    /// A body made of operations (no source): the function `f`'s, its
    /// locals its parameters.
    fn made(&mut self, f: u32, code: Vec<Op>) {
        let func = &mut self.program.functions[f as usize];
        func.lines = vec![0; code.len()];
        func.locals = func.params.clone();
        func.code = code;
    }
}

struct Body<'a> {
    c: &'a mut Compiler,
    locals: Vec<(String, String)>,
    arrays: Vec<(String, String)>,
    returns: Option<String>,
    code: Vec<Op>,
    lines: Vec<u32>,
    line: u32,
    exits: Vec<Vec<usize>>,
}

/// An integer literal's value as JASS reads it: decimal, `$` or `0x`
/// hexadecimal, `0` octal, `'abcd'` a rawcode (each byte, in order),
/// wrapping past 32 bits as the game's do.
fn int_literal(t: &str) -> Option<i32> {
    let n: i64 = if let Some(code) = t.strip_prefix('\'').and_then(|r| r.strip_suffix('\'')) {
        let mut v: i64 = 0;
        let mut b = code.bytes();
        while let Some(c) = b.next() {
            let c = if c == b'\\' { b.next().unwrap_or(b'\\') } else { c };
            v = v.wrapping_mul(256).wrapping_add(c as i64);
        }
        v
    } else if let Some(h) = t.strip_prefix('$').or_else(|| t.strip_prefix("0x")).or_else(|| t.strip_prefix("0X")) {
        u64::from_str_radix(h, 16).ok()? as i64
    } else if t.len() > 1 && t.starts_with('0') && t.bytes().all(|b| b.is_ascii_digit()) {
        u64::from_str_radix(&t[1..], 8).ok()? as i64
    } else {
        t.parse::<u64>().ok()? as i64
    };
    Some(n as u32 as i32)
}

impl Body<'_> {
    fn emit(&mut self, op: Op) -> usize {
        self.code.push(op);
        self.lines.push(self.line);
        self.code.len() - 1
    }

    fn here(&self) -> u32 {
        self.code.len() as u32
    }

    fn patch(&mut self, at: usize, to: u32) {
        self.code[at] = match self.code[at] {
            Op::Jump(_) => Op::Jump(to),
            Op::JumpIfFalse(_) => Op::JumpIfFalse(to),
            Op::JumpIfTrue(_) => Op::JumpIfTrue(to),
            Op::AndJump(_) => Op::AndJump(to),
            Op::OrJump(_) => Op::OrJump(to),
            op => unreachable!("{op:?}"),
        };
    }

    fn place(&self, name: &str) -> R<Place> {
        if let Some(i) = self.locals.iter().rposition(|l| l.0 == name) {
            return Ok(Place::Local(i as u16, self.locals[i].1.clone()));
        }
        if let Some(i) = self.arrays.iter().rposition(|l| l.0 == name) {
            return Ok(Place::LocalArray(i as u16, self.arrays[i].1.clone()));
        }
        let (g, t) = self.c.globals.get(name).ok_or_else(|| format!("unknown variable {name}"))?;
        Ok(if self.c.program.globals[*g as usize].array { Place::GlobalArray(*g, t.clone()) } else { Place::Global(*g, t.clone()) })
    }

    fn sig(&self, name: &str) -> R<(Callee, Sig)> {
        self.c.callees.get(name).cloned().ok_or_else(|| format!("unknown function {name}"))
    }

    /// The class of an object's expression.
    fn class_of(&self, e: &Expr) -> R<u32> {
        match self.type_of(e)? {
            Some(t) => self.c.class(&t).ok_or_else(|| format!("{t} isn't a struct")),
            None => Err("null isn't an object".into()),
        }
    }

    /// A field of the class `c` (its own or a parent's): its index, its
    /// type.
    fn field(&self, c: u32, name: &str, array: bool) -> R<(u16, String)> {
        let info = &self.c.classes[c as usize];
        let list = if array { &info.arrays } else { &info.fields };
        let i = list.iter().rposition(|f| f.0 == name).ok_or_else(|| format!("{} has no field {name}", info.name))?;
        Ok((i as u16, list[i].1.clone()))
    }

    /// The method `name` of the class `c`: its slot, and its function's
    /// types (the object not among them).
    fn method(&self, c: u32, name: &str) -> R<(u16, Sig)> {
        let info = &self.c.classes[c as usize];
        let slot = info.slots.iter().position(|s| s == name).ok_or_else(|| format!("{} has no method {name}", info.name))?;
        let f = self.c.program.classes[c as usize].methods[slot];
        let name = &self.c.program.functions[f as usize].name;
        let mut sig = self.c.callees[name].1.clone();
        sig.params.remove(0);
        Ok((slot as u16, sig))
    }

    /// An expression's type name (`None`: `null`, the type wanted).
    fn type_of(&self, e: &Expr) -> R<Option<String>> {
        Ok(Some(match e {
            Expr::Literal(l) => match crate::lua::literal_type(l) {
                Some(t) => t.to_string(),
                None => return Ok(None),
            },
            Expr::Var(n) => match self.place(n)? {
                Place::Local(_, t) | Place::Global(_, t) => t,
                _ => return Err(format!("{n} is an array")),
            },
            Expr::Index(n, _) => match self.place(n)? {
                Place::LocalArray(_, t) | Place::GlobalArray(_, t) => t,
                _ => return Err(format!("{n} isn't an array")),
            },
            Expr::Call(c) => return self.call_type(c),
            Expr::Code(_) => "code".into(),
            Expr::Unary(UnaryOp::Not, _) => "boolean".into(),
            Expr::Unary(_, x) => self.type_of(x)?.unwrap_or_else(|| "integer".into()),
            Expr::Binary(a, op, b) => match op {
                BinOp::Eq | BinOp::NotEq | BinOp::Gt | BinOp::Lt | BinOp::GtEq | BinOp::LtEq | BinOp::And | BinOp::Or => "boolean".into(),
                _ => match (self.type_of(a)?.as_deref(), self.type_of(b)?.as_deref()) {
                    (Some("real"), _) | (_, Some("real")) => "real".into(),
                    (Some("string"), _) | (_, Some("string")) => "string".into(),
                    _ => "integer".into(),
                },
            },
            Expr::Member(o, f) => self.field(self.class_of(o)?, f, false)?.1,
            Expr::Element(a, _) => match &**a {
                Expr::Member(o, f) => self.field(self.class_of(o)?, f, true)?.1,
                _ => return Err("an element of what isn't a field".into()),
            },
            Expr::Method(mc) => {
                if mc.name == "wcb__type" {
                    return Ok(Some("integer".into()));
                }
                return Ok(self.method(self.class_of(&mc.object)?, &mc.name)?.1.returns);
            }
        }))
    }

    fn call_type(&self, c: &Call) -> R<Option<String>> {
        if c.name == "wcb__null" {
            return Ok(None);
        }
        if let Some(t) = c.name.strip_prefix("wcb__cast__") {
            return Ok(Some(t.into()));
        }
        if c.name == "wcb__same" {
            return Ok(Some("boolean".into()));
        }
        if let Some((class, m)) = c.name.split_once("::") {
            let k = self.c.class(class).ok_or_else(|| format!("{class} isn't a struct"))?;
            return Ok(self.method(k, m)?.1.returns);
        }
        Ok(self.sig(&c.name)?.1.returns)
    }

    /// `e`'s code, its value of type `want`.
    fn expr_as(&mut self, e: &Expr, want: &str) -> R<()> {
        let wt = self.c.ty(want)?;
        if matches!(e, Expr::Literal(l) if l == "null") || matches!(e, Expr::Call(c) if c.name == "wcb__null") {
            if wt == Ty::Object || wt == Ty::Handle || wt == Ty::Str || wt == Ty::Code {
                self.emit(Op::Zero(wt));
                return Ok(());
            }
            return Err(format!("null where {want} goes"));
        }
        // `0` where an object goes (a global's value the lowering leaves
        // as written): none, instance 0 being no object.
        if wt == Ty::Object && matches!(e, Expr::Literal(l) if l == "0") {
            self.emit(Op::Zero(wt));
            return Ok(());
        }
        let got = self.expr(e)?;
        let gt = self.c.ty(&got)?;
        match (gt, wt) {
            (Ty::Int, Ty::Real) => {
                self.emit(Op::I2R);
            }
            (Ty::Object, Ty::Object) => {
                let (g, w) = (self.c.class(&got).unwrap(), self.c.class(want).unwrap());
                if !self.c.is_a(g, w) {
                    return Err(format!("{got} where {want} goes"));
                }
            }
            (a, b) if a == b => {}
            _ => return Err(format!("{got} where {want} goes")),
        }
        Ok(())
    }

    /// `e`'s code: its type.
    fn expr(&mut self, e: &Expr) -> R<String> {
        Ok(match e {
            Expr::Literal(l) => match crate::lua::literal_type(l) {
                Some("boolean") => {
                    self.emit(Op::Bool(l == "true"));
                    "boolean".into()
                }
                Some("string") => {
                    let s = string_value(l).ok_or_else(|| format!("a string {l}"))?;
                    let i = self.c.string(s.as_bytes());
                    self.emit(Op::Str(i));
                    "string".into()
                }
                Some("real") => {
                    let v: f64 = l.parse().map_err(|_| format!("a real {l}"))?;
                    self.emit(Op::Real((v as f32).to_bits()));
                    "real".into()
                }
                Some(_) => {
                    self.emit(Op::Int(int_literal(l).ok_or_else(|| format!("an integer {l}"))?));
                    "integer".into()
                }
                None => {
                    self.emit(Op::Zero(Ty::Handle));
                    "handle".into()
                }
            },
            Expr::Var(n) => match self.place(n)? {
                Place::Local(i, t) => {
                    self.emit(Op::Local(i));
                    t
                }
                Place::Global(g, t) => {
                    self.emit(Op::Global(g));
                    t
                }
                _ => return Err(format!("{n} is an array")),
            },
            Expr::Index(n, i) => {
                let p = self.place(n)?;
                self.expr_as(i, "integer")?;
                match p {
                    Place::LocalArray(a, t) => {
                        self.emit(Op::LocalArray(a));
                        t
                    }
                    Place::GlobalArray(g, t) => {
                        self.emit(Op::GlobalArray(g));
                        t
                    }
                    _ => return Err(format!("{n} isn't an array")),
                }
            }
            Expr::Call(c) => self.call(c)?.ok_or_else(|| format!("{} returns nothing", c.name))?,
            Expr::Code(f) => {
                let f = self.c.function(f)?;
                self.emit(Op::Code(f));
                "code".into()
            }
            Expr::Unary(op, x) => match op {
                UnaryOp::Not => {
                    self.expr_as(x, "boolean")?;
                    self.emit(Op::Not);
                    "boolean".into()
                }
                UnaryOp::Plus => self.expr(x)?,
                UnaryOp::Neg => {
                    let t = self.expr(x)?;
                    match t.as_str() {
                        "real" => self.emit(Op::NegR),
                        "integer" => self.emit(Op::NegI),
                        t => return Err(format!("-{t}")),
                    };
                    t
                }
            },
            Expr::Binary(a, op, b) => self.binary(a, *op, b)?,
            Expr::Member(o, f) => {
                let c = self.class_of(o)?;
                let (i, t) = self.field(c, f, false)?;
                self.expr(o)?;
                self.emit(Op::Field(i));
                t
            }
            Expr::Element(a, i) => {
                let Expr::Member(o, f) = &**a else { return Err("an element of what isn't a field".into()) };
                let c = self.class_of(o)?;
                let (k, t) = self.field(c, f, true)?;
                self.expr(o)?;
                self.expr_as(i, "integer")?;
                self.emit(Op::FieldArray(k));
                t
            }
            Expr::Method(mc) => self.method_call(mc)?.ok_or_else(|| format!("{} returns nothing", mc.name))?,
        })
    }

    fn binary(&mut self, a: &Expr, op: BinOp, b: &Expr) -> R<String> {
        if matches!(op, BinOp::And | BinOp::Or) {
            self.expr_as(a, "boolean")?;
            let j = self.emit(if op == BinOp::And { Op::AndJump(0) } else { Op::OrJump(0) });
            self.expr_as(b, "boolean")?;
            let h = self.here();
            self.patch(j, h);
            return Ok("boolean".into());
        }
        let (ta, tb) = (self.type_of(a)?, self.type_of(b)?);
        // Both of one type: an integer made a real beside a real; a null
        // the other's; objects of one family as the parent.
        let t = match (ta.as_deref(), tb.as_deref()) {
            (Some("real"), Some("integer")) | (Some("integer"), Some("real")) => "real".to_string(),
            (Some(x), Some(y)) if self.c.class(x).is_some() && self.c.class(y).is_some() => {
                let (cx, cy) = (self.c.class(x).unwrap(), self.c.class(y).unwrap());
                if self.c.is_a(cx, cy) { y.to_string() } else { x.to_string() }
            }
            (Some(x), _) => x.to_string(),
            (None, Some(y)) => y.to_string(),
            (None, None) => "handle".into(),
        };
        self.expr_as(a, &t)?;
        self.expr_as(b, &t)?;
        let ty = self.c.ty(&t)?;
        let cmp = match ty {
            Ty::Int => Cmp::Int,
            Ty::Real => Cmp::Real,
            Ty::Bool => Cmp::Bool,
            Ty::Str => Cmp::Str,
            Ty::Code => Cmp::Code,
            Ty::Object => Cmp::Object,
            _ => Cmp::Handle,
        };
        let (o, r) = match (op, ty) {
            (BinOp::Add, Ty::Int) => (Op::AddI, "integer"),
            (BinOp::Add, Ty::Real) => (Op::AddR, "real"),
            (BinOp::Add, Ty::Str) => (Op::Concat, "string"),
            (BinOp::Sub, Ty::Int) => (Op::SubI, "integer"),
            (BinOp::Sub, Ty::Real) => (Op::SubR, "real"),
            (BinOp::Mul, Ty::Int) => (Op::MulI, "integer"),
            (BinOp::Mul, Ty::Real) => (Op::MulR, "real"),
            (BinOp::Div, Ty::Int) => (Op::DivI, "integer"),
            (BinOp::Div, Ty::Real) => (Op::DivR, "real"),
            (BinOp::Mod, Ty::Int) => (Op::ModI, "integer"),
            (BinOp::Eq, _) => (Op::Eq(cmp), "boolean"),
            (BinOp::NotEq, _) => (Op::Ne(cmp), "boolean"),
            (BinOp::Lt, Ty::Int) => (Op::LtI, "boolean"),
            (BinOp::LtEq, Ty::Int) => (Op::LeI, "boolean"),
            (BinOp::Gt, Ty::Int) => (Op::GtI, "boolean"),
            (BinOp::GtEq, Ty::Int) => (Op::GeI, "boolean"),
            (BinOp::Lt, Ty::Real) => (Op::LtR, "boolean"),
            (BinOp::LtEq, Ty::Real) => (Op::LeR, "boolean"),
            (BinOp::Gt, Ty::Real) => (Op::GtR, "boolean"),
            (BinOp::GtEq, Ty::Real) => (Op::GeR, "boolean"),
            (op, _) => return Err(format!("{op:?} of {t}")),
        };
        self.emit(o);
        Ok(r.into())
    }

    fn args(&mut self, name: &str, args: &[Expr], params: &[String]) -> R<()> {
        if params.len() != args.len() {
            return Err(format!("{name} takes {} arguments, given {}", params.len(), args.len()));
        }
        for (a, t) in args.iter().zip(params) {
            self.expr_as(a, t)?;
        }
        Ok(())
    }

    /// A call: what it returns.
    fn call(&mut self, c: &Call) -> R<Option<String>> {
        if let Some(t) = c.name.strip_prefix("wcb__cast__") {
            let k = self.c.class(t).ok_or_else(|| format!("{t} isn't a struct"))?;
            let [x] = &c.args[..] else { return Err("a cast of one value".into()) };
            let got = self.expr(x)?;
            if self.c.class(&got).is_none() {
                return Err(format!("{got} cast to {t}"));
            }
            self.emit(Op::Cast(k));
            return Ok(Some(t.into()));
        }
        if c.name == "wcb__same" {
            let [a, b] = &c.args[..] else { return Err("wcb__same of two values".into()) };
            self.binary(a, BinOp::Eq, b)?;
            return Ok(Some("boolean".into()));
        }
        if c.name == "wcb__null" {
            return Err("null where no type is known".into());
        }
        // UjAPI's `ExecuteCode(c)` (an `ExecuteFunc` worked out is one:
        // `execute_func_unrolled`), whether the game's `common.j` has it
        // or not: `c` run in a thread of its own, as `ExecuteFunc` runs.
        if c.name == "ExecuteCode" {
            let [x] = &c.args[..] else { return Err("ExecuteCode takes a code".into()) };
            self.expr_as(x, "code")?;
            self.emit(Op::Execute);
            return Ok(None);
        }
        // `P::m(...)`: the parent's method, on `this`.
        if let Some((class, m)) = c.name.split_once("::") {
            let k = self.c.class(class).ok_or_else(|| format!("{class} isn't a struct"))?;
            let (slot, sig) = self.method(k, m)?;
            let f = self.c.program.classes[k as usize].methods[slot as usize];
            self.expr(&Expr::var("this"))?;
            self.args(&c.name, &c.args, &sig.params)?;
            self.emit(Op::Call(f));
            return Ok(sig.returns);
        }
        let (callee, sig) = self.sig(&c.name)?;
        self.args(&c.name, &c.args, &sig.params)?;
        self.emit(match callee {
            Callee::Function(f) => Op::Call(f),
            Callee::Native(n) => Op::Native(n),
        });
        Ok(sig.returns)
    }

    fn method_call(&mut self, mc: &MethodCall) -> R<Option<String>> {
        let c = self.class_of(&mc.object)?;
        self.expr(&mc.object)?;
        if mc.name == "wcb__type" {
            self.emit(Op::TypeId);
            return Ok(Some("integer".into()));
        }
        let (slot, sig) = self.method(c, &mc.name)?;
        self.args(&mc.name, &mc.args, &sig.params)?;
        self.emit(Op::CallMethod { slot, args: mc.args.len() as u8 });
        Ok(sig.returns)
    }

    fn set(&mut self, name: &str, index: Option<&Expr>, value: &Expr) -> R<()> {
        match (self.place(name)?, index) {
            (Place::Local(i, t), None) => {
                self.expr_as(value, &t)?;
                self.emit(Op::SetLocal(i));
            }
            (Place::Global(g, t), None) => {
                self.expr_as(value, &t)?;
                self.emit(Op::SetGlobal(g));
            }
            (Place::LocalArray(a, t), Some(i)) => {
                self.expr_as(i, "integer")?;
                self.expr_as(value, &t)?;
                self.emit(Op::SetLocalArray(a));
            }
            (Place::GlobalArray(g, t), Some(i)) => {
                self.expr_as(i, "integer")?;
                self.expr_as(value, &t)?;
                self.emit(Op::SetGlobalArray(g));
            }
            _ => return Err(format!("set {name}: an array and its index don't match")),
        }
        Ok(())
    }

    fn stmts(&mut self, body: &[Stmt]) -> R<()> {
        body.iter().try_for_each(|s| self.stmt(s))
    }

    fn stmt(&mut self, s: &Stmt) -> R<()> {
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
            | Stmt::StaticIf { line, .. } => self.line = *line as u32,
        }
        match s {
            Stmt::Local { ty, name, array, init, .. } => {
                self.c.ty(ty)?;
                if *array {
                    self.arrays.push((name.clone(), ty.clone()));
                } else {
                    self.locals.push((name.clone(), ty.clone()));
                    if let Some(e) = init {
                        self.set(name, None, e)?;
                    }
                }
            }
            Stmt::Set { name, index, value, .. } => self.set(name, index.as_ref(), value)?,
            Stmt::Call { call, .. } => {
                if self.call(call)?.is_some() {
                    self.emit(Op::Pop);
                }
            }
            Stmt::CallMethod { call, .. } => {
                if self.method_call(call)?.is_some() {
                    self.emit(Op::Pop);
                }
            }
            Stmt::SetMember { object, name, index, value, .. } => {
                let c = self.class_of(object)?;
                let (i, t) = self.field(c, name, index.is_some())?;
                self.expr(object)?;
                if let Some(x) = index {
                    self.expr_as(x, "integer")?;
                    self.expr_as(value, &t)?;
                    self.emit(Op::SetFieldArray(i));
                } else {
                    self.expr_as(value, &t)?;
                    self.emit(Op::SetField(i));
                }
            }
            Stmt::If { branches, otherwise, .. } => {
                let mut ends = Vec::new();
                for (cond, body) in branches {
                    self.expr_as(cond, "boolean")?;
                    let skip = self.emit(Op::JumpIfFalse(0));
                    self.stmts(body)?;
                    ends.push(self.emit(Op::Jump(0)));
                    let h = self.here();
                    self.patch(skip, h);
                }
                if let Some(body) = otherwise {
                    self.stmts(body)?;
                }
                let h = self.here();
                for j in ends {
                    self.patch(j, h);
                }
            }
            Stmt::Loop { body, .. } => {
                let start = self.here();
                self.exits.push(Vec::new());
                self.stmts(body)?;
                self.emit(Op::Jump(start));
                let h = self.here();
                for j in self.exits.pop().unwrap_or_default() {
                    self.patch(j, h);
                }
            }
            Stmt::ExitWhen { cond, .. } => {
                self.expr_as(cond, "boolean")?;
                let j = self.emit(Op::JumpIfTrue(0));
                self.exits.last_mut().ok_or("exitwhen outside a loop")?.push(j);
            }
            Stmt::Return { value, .. } => match (value, self.returns.clone()) {
                (Some(v), Some(t)) => {
                    self.expr_as(v, &t)?;
                    self.emit(Op::ReturnValue);
                }
                (None, _) => {
                    self.emit(Op::Return);
                }
                (Some(_), None) => return Err("a value returned from a function returning nothing".into()),
            },
            // As the game when it isn't debugging.
            Stmt::Debug { .. } => {}
            Stmt::SetElement { .. } | Stmt::StaticIf { .. } => return Err("not lowered".into()),
        }
        Ok(())
    }

    /// The function's end: its type's zero if it returns a value.
    fn end(&mut self) -> R<()> {
        match self.returns.clone() {
            None => {
                self.emit(Op::Return);
            }
            Some(t) => {
                let t = self.c.ty(&t)?;
                self.emit(Op::Zero(t));
                self.emit(Op::ReturnValue);
            }
        }
        Ok(())
    }
}

/// The map's code `m` (the IR as read) as the program a map carries
/// ([`FILE`]): lowered with its classes kept, compiled with the game's
/// `common.j` and `Blizzard.j` (their text) before it, written.
pub fn of(m: &Module, game: &[crate::ir::Signature], common_j: &str, blizzard_j: &str) -> Result<Vec<u8>, Vec<Error>> {
    use crate::from_jass::{Source, module_as};
    if common_j.is_empty() {
        return Err(vec![Error { origin: Origin::file("the build"), message: "the program for wc3-run's VM needs the game's Scripts\\common.j".into() }]);
    }
    let common = module_as(&[Source { name: "common.j", text: common_j }], jass_rs::Dialect::Jass)?;
    let blizzard = if blizzard_j.is_empty() { Module::default() } else { module_as(&[Source { name: "Blizzard.j", text: blizzard_j }], jass_rs::Dialect::Jass)? };
    Ok(compiled(m, game, &common, &blizzard)?.write())
}

/// [`of`]'s program, of the game's `common` and `blizzard` read.
pub fn compiled(m: &Module, game: &[crate::ir::Signature], common: &Module, blizzard: &Module) -> Result<Program, Vec<Error>> {
    let mut m = crate::lower::lower_for(m, game, true)?;
    let errors = m.not_lowered_with(true);
    if !errors.is_empty() {
        return Err(errors);
    }
    execute_func_unrolled(&mut m, blizzard)?;
    crate::jass::classes_made(&mut m)?;
    program(&m, common, blizzard)
}

/// Each `ExecuteFunc("Name")` made UjAPI's `ExecuteCode(function Name)`
/// (the name a literal, or constants and `+` of them), compiled to
/// `Execute` (as an `ExecuteCode` of the code's own is): run
/// as the game runs it, a thread of its own (it may wait, its caller
/// going on), with its caller's event responses. One whose function
/// can't be told before the game runs, or takes arguments, or isn't
/// there, is an error: the program has no function by its name.
fn execute_func_unrolled(m: &mut Module, blizzard: &Module) -> Result<(), Vec<Error>> {
    let problems = crate::angelscript::unroll_execute_func(m, blizzard, true, "(wc3-run's VM runs only functions the build knows: give it a name known before the game runs)");
    if problems.is_empty() { Ok(()) } else { Err(problems) }
}

/// The program's file in a map, beside `war3map.j`.
pub const FILE: &str = "war3map.jvm";

/// The program of the map's code `m` (lowered with its classes kept, made
/// a script's: [`crate::jass::classes_made`]), the game's `common` and
/// `blizzard` before it.
pub fn program(m: &Module, common: &Module, blizzard: &Module) -> Result<Program, Vec<Error>> {
    let fail = |origin: &Origin, e: String| vec![Error { origin: origin.clone(), message: e }];
    let build = Origin::file("the build");
    let mut c = Compiler {
        handles: HashSet::new(),
        classes: Vec::new(),
        class_index: HashMap::new(),
        callees: HashMap::new(),
        globals: HashMap::new(),
        program: Program::default(),
        strings: HashMap::new(),
    };
    for t in common.types.iter().chain(&blizzard.types).chain(&m.types) {
        c.handles.insert(t.name.clone());
    }
    // The classes: interfaces, then structs (a parent before its
    // children).
    for i in &m.interfaces {
        c.class_index.insert(i.name.clone(), c.classes.len() as u32);
        c.classes.push(ClassInfo { name: i.name.clone(), ..Default::default() });
    }
    let mut left: Vec<&crate::ir::Struct> = m.structs.iter().collect();
    while !left.is_empty() {
        let before = left.len();
        left.retain(|st| {
            let parent = st.extends.as_deref().filter(|p| *p != "array");
            if parent.is_some_and(|p| !c.class_index.contains_key(p)) {
                return true;
            }
            c.class_index.insert(st.name.clone(), c.classes.len() as u32);
            c.classes.push(ClassInfo { name: st.name.clone(), parent: parent.map(|p| c.class_index[p]), ..Default::default() });
            false
        });
        if left.len() == before {
            return Err(fail(&left[0].origin, format!("{} extends what isn't a struct", left[0].name)));
        }
    }
    // Natives.
    for n in common.natives.iter().chain(&blizzard.natives).chain(&m.natives) {
        if c.callees.contains_key(&n.sig.name) {
            continue;
        }
        let sig = Sig { params: n.sig.params.iter().map(|p| p.ty.clone()).collect(), returns: n.sig.returns.clone() };
        let native = Native {
            name: n.sig.name.clone(),
            params: sig.params.iter().map(|t| c.ty(t)).collect::<R<_>>().map_err(|e| fail(&n.origin, e))?,
            returns: c.returns(&sig.returns).map_err(|e| fail(&n.origin, e))?,
        };
        c.callees.insert(n.sig.name.clone(), (Callee::Native(c.program.natives.len() as u32), sig));
        c.program.natives.push(native);
    }
    // Globals.
    let mut globals = Vec::new();
    for g in common.globals.iter().chain(&blizzard.globals).chain(&m.globals) {
        if c.globals.contains_key(&g.name) {
            continue;
        }
        let ty = c.ty(&g.ty).map_err(|e| fail(&g.origin, e))?;
        c.globals.insert(g.name.clone(), (c.program.globals.len() as u32, g.ty.clone()));
        c.program.globals.push(Global { name: g.name.clone(), ty, array: g.array });
        globals.push(g);
    }
    // Functions: Blizzard.j's (those the map hasn't of its own), the
    // map's, the classes' methods.
    let own: HashSet<&str> = m.functions.iter().map(|f| f.sig.name.as_str()).collect();
    let mut bodies: Vec<(u32, &IrFunction, Option<u32>)> = Vec::new();
    let sig_of = |f: &IrFunction, this: Option<&str>| Sig {
        params: this.map(String::from).into_iter().chain(f.sig.params.iter().map(|p| p.ty.clone())).collect(),
        returns: f.sig.returns.clone(),
    };
    for f in blizzard.functions.iter().filter(|f| !own.contains(f.sig.name.as_str())).chain(&m.functions) {
        let i = c.declare(&f.sig.name, sig_of(f, None)).map_err(|e| fail(&f.origin, e))?;
        bodies.push((i, f, None));
    }
    // Each class's table: its parent's, its own methods over them or
    // after; `wcb__onDestroy` first.
    let mut tables: Vec<Vec<u32>> = Vec::new();
    let mut interface_defaults: Vec<(u32, Option<Expr>, Option<String>)> = Vec::new();
    for k in 0..c.classes.len() {
        let name = c.classes[k].name.clone();
        let (mut slots, mut table) = match c.classes[k].parent {
            Some(p) => (c.classes[p as usize].slots.clone(), tables[p as usize].clone()),
            None => (Vec::new(), Vec::new()),
        };
        let destroy = c.declare(&format!("{name}.wcb__onDestroy"), Sig { params: vec![name.clone()], returns: None }).map_err(|e| fail(&build, e))?;
        if slots.is_empty() {
            slots.push("wcb__onDestroy".to_string());
            table.push(destroy);
        } else {
            table[0] = destroy;
        }
        let methods: Vec<(&IrFunction, Option<&Expr>, bool)> = match m.interfaces.iter().find(|i| i.name == name) {
            Some(i) => i.methods.iter().filter(|me| !me.is_static).map(|me| (&me.function, me.defaults.as_ref(), true)).collect(),
            None => m.structs.iter().find(|s| s.name == name).map(|s| s.methods.iter().filter(|me| !me.is_static).map(|me| (&me.function, None, false)).collect()).unwrap_or_default(),
        };
        for (f, defaults, interface) in methods {
            let i = c.declare(&format!("{name}.{}", f.sig.name), sig_of(f, Some(&name))).map_err(|e| fail(&f.origin, e))?;
            if interface {
                interface_defaults.push((i, defaults.cloned(), f.sig.returns.clone()));
            } else {
                bodies.push((i, f, Some(k as u32)));
            }
            match slots.iter().position(|s| *s == f.sig.name) {
                Some(s) => table[s] = i,
                None => {
                    slots.push(f.sig.name.clone());
                    table.push(i);
                }
            }
        }
        c.classes[k].slots = slots;
        tables.push(table);
    }
    // Fields, parents' first.
    for k in 0..c.classes.len() {
        let name = c.classes[k].name.clone();
        let (mut fields, mut arrays) = match c.classes[k].parent {
            Some(p) => (c.classes[p as usize].fields.clone(), c.classes[p as usize].arrays.clone()),
            None => (Vec::new(), Vec::new()),
        };
        let own = m.interfaces.iter().find(|i| i.name == name).map(|i| &i.fields).or_else(|| m.structs.iter().find(|s| s.name == name).map(|s| &s.fields));
        for f in own.into_iter().flatten().filter(|f| !f.is_static) {
            if f.array.is_some() { &mut arrays } else { &mut fields }.push((f.name.clone(), f.ty.clone()));
        }
        c.classes[k].fields = fields;
        c.classes[k].arrays = arrays;
    }
    // Families (each root's) and types (numbered as the lowering numbers
    // them: in a family of several, or an interface's, from 1).
    let root = |c: &Compiler, mut k: u32| {
        while let Some(p) = c.classes[k as usize].parent {
            k = p;
        }
        k
    };
    // Roots in their order: each one's family's number.
    let mut roots: Vec<u32> = Vec::new();
    for k in 0..c.classes.len() as u32 {
        let r = root(&c, k);
        if !roots.contains(&r) {
            roots.push(r);
        }
    }
    let families: HashMap<u32, u32> = roots.iter().enumerate().map(|(i, &r)| (r, i as u32)).collect();
    let mut members: HashMap<u32, Vec<u32>> = HashMap::new();
    for st in &m.structs {
        let k = c.class_index[&st.name];
        members.entry(root(&c, k)).or_default().push(k);
    }
    let interfaces: HashSet<u32> = m.interfaces.iter().map(|i| c.class_index[&i.name]).collect();
    for k in 0..c.classes.len() as u32 {
        let r = root(&c, k);
        let list = members.get(&r).cloned().unwrap_or_default();
        let type_id = if interfaces.contains(&r) || list.len() > 1 { list.iter().position(|&x| x == k).map_or(0, |p| p + 1) } else { 0 };
        let info = &c.classes[k as usize];
        c.program.classes.push(Class {
            name: info.name.clone(),
            parent: info.parent,
            family: families[&r],
            type_id: type_id as i32,
            fields: info.fields.iter().map(|f| c.ty(&f.1)).collect::<R<_>>().map_err(|e| fail(&build, e))?,
            arrays: info.arrays.iter().map(|f| c.ty(&f.1)).collect::<R<_>>().map_err(|e| fail(&build, e))?,
            methods: tables[k as usize].clone(),
        });
    }
    c.program.families = families.len() as u32;
    // Each family's helpers, each struct's allocator.
    let mut helpers = Vec::new();
    for (family, &r) in roots.iter().enumerate() {
        let family = family as u32;
        let name = c.classes[r as usize].name.clone();
        let o = name.clone();
        let decl = |c: &mut Compiler, what: &str, params: Vec<String>, returns: Option<String>| c.declare(&format!("s__{name}__{what}"), Sig { params, returns });
        let at = decl(&mut c, "at", vec!["integer".into()], Some(o.clone())).map_err(|e| fail(&build, e))?;
        let id = decl(&mut c, "id", vec![o.clone()], Some("integer".into())).map_err(|e| fail(&build, e))?;
        let dealloc = decl(&mut c, "deallocate", vec![o.clone()], None).map_err(|e| fail(&build, e))?;
        let destroy = decl(&mut c, "destroy", vec![o.clone()], None).map_err(|e| fail(&build, e))?;
        helpers.push((at, vec![Op::Local(0), Op::At(family), Op::ReturnValue]));
        helpers.push((id, vec![Op::Local(0), Op::Number, Op::ReturnValue]));
        helpers.push((dealloc, vec![Op::Local(0), Op::Number, Op::Int(0), Op::Eq(Cmp::Int), Op::JumpIfTrue(7), Op::Local(0), Op::Release, Op::Return]));
        helpers.push((
            destroy,
            vec![Op::Local(0), Op::Number, Op::Int(0), Op::Eq(Cmp::Int), Op::JumpIfTrue(9), Op::Local(0), Op::CallMethod { slot: 0, args: 0 }, Op::Local(0), Op::Release, Op::Return],
        ));
    }
    for (f, code) in helpers {
        c.made(f, code);
    }
    let mut allocators = Vec::new();
    for st in &m.structs {
        let via = m.functions.iter().any(|f| f.sig.name == format!("s__{}__allocate", st.name));
        let name = format!("s__{}__{}", st.name, if via { "new" } else { "allocate" });
        let f = c.declare(&name, Sig { params: Vec::new(), returns: Some(st.name.clone()) }).map_err(|e| fail(&st.origin, e))?;
        allocators.push((f, c.class_index[&st.name]));
    }
    // The globals' values, in their order.
    let init = c.declare("<globals>", Sig { params: Vec::new(), returns: None }).map_err(|e| fail(&build, e))?;
    c.program.init = init;
    {
        let mut b = Body { c: &mut c, locals: Vec::new(), arrays: Vec::new(), returns: None, code: Vec::new(), lines: Vec::new(), line: 0, exits: Vec::new() };
        for g in &globals {
            if let Some(e) = &g.init {
                b.line = g.origin.line as u32;
                b.set(&g.name, None, e).map_err(|e| fail(&g.origin, format!("{}: {e}", g.name)))?;
            }
        }
        b.end().map_err(|e| fail(&build, e))?;
        let (code, lines) = (b.code, b.lines);
        let func = &mut c.program.functions[init as usize];
        func.code = code;
        func.lines = lines;
    }
    // The allocators: a new object, its fields' values (its parents'
    // first) set.
    for (f, k) in allocators {
        let class_name = c.classes[k as usize].name.clone();
        let mut chain = vec![k];
        while let Some(p) = c.classes[*chain.last().unwrap() as usize].parent {
            chain.push(p);
        }
        let mut b = Body { c: &mut c, locals: vec![("this".into(), class_name.clone())], arrays: Vec::new(), returns: Some(class_name), code: Vec::new(), lines: Vec::new(), line: 0, exits: Vec::new() };
        b.emit(Op::New(k));
        b.emit(Op::SetLocal(0));
        for &x in chain.iter().rev() {
            let name = b.c.classes[x as usize].name.clone();
            let fields = m.interfaces.iter().find(|i| i.name == name).map(|i| &i.fields).or_else(|| m.structs.iter().find(|s| s.name == name).map(|s| &s.fields));
            for fd in fields.into_iter().flatten().filter(|f| !f.is_static && f.array.is_none()) {
                if let Some(e) = &fd.init {
                    b.line = 0;
                    b.stmt(&Stmt::SetMember { object: Expr::var("this"), name: fd.name.clone(), index: None, value: e.clone(), line: 0 }).map_err(|e| fail(&build, format!("{name}.{}: {e}", fd.name)))?;
                }
            }
        }
        b.emit(Op::Local(0));
        b.emit(Op::ReturnValue);
        let (code, lines) = (b.code, b.lines);
        let func = &mut c.program.functions[f as usize];
        func.locals = vec![Ty::Object];
        func.code = code;
        func.lines = lines;
    }
    // `wcb__onDestroy`: the class's own `onDestroy`, then its parent's.
    for k in 0..c.classes.len() {
        let name = c.classes[k].name.clone();
        let f = tables[k][0];
        let mut code = Vec::new();
        if let Ok(own) = c.function(&format!("{name}.onDestroy__{name}")) {
            code.extend([Op::Local(0), Op::Call(own)]);
        }
        if let Some(p) = c.classes[k].parent {
            code.extend([Op::Local(0), Op::Call(tables[p as usize][0])]);
        }
        code.push(Op::Return);
        c.made(f, code);
    }
    // An interface's methods: its `defaults`, or nothing's value.
    for (f, defaults, returns) in interface_defaults {
        let params = c.program.functions[f as usize].params.clone();
        let mut b = Body { c: &mut c, locals: Vec::new(), arrays: Vec::new(), returns: returns.clone(), code: Vec::new(), lines: Vec::new(), line: 0, exits: Vec::new() };
        if let (Some(d), Some(t)) = (defaults, &returns) {
            b.expr_as(&d, t).map_err(|e| fail(&build, e))?;
            b.emit(Op::ReturnValue);
        }
        b.end().map_err(|e| fail(&build, e))?;
        let (code, lines) = (b.code, b.lines);
        let func = &mut c.program.functions[f as usize];
        func.locals = params;
        func.code = code;
        func.lines = lines;
    }
    // The functions' and methods' bodies.
    for (i, f, class) in bodies {
        let mut locals: Vec<(String, String)> = Vec::new();
        if let Some(k) = class {
            locals.push(("this".into(), c.classes[k as usize].name.clone()));
        }
        locals.extend(f.sig.params.iter().map(|p| (p.name.clone(), p.ty.clone())));
        let mut b = Body { c: &mut c, locals, arrays: Vec::new(), returns: f.sig.returns.clone(), code: Vec::new(), lines: Vec::new(), line: f.origin.line as u32, exits: Vec::new() };
        let done = b.stmts(&f.body).and_then(|_| b.end());
        if let Err(e) = done {
            let origin = Origin { file: f.origin.file.clone(), line: b.line as usize };
            return Err(fail(&origin, format!("{}: {e}", f.sig.name)));
        }
        let (locals, arrays, code, lines) = (b.locals, b.arrays, b.code, b.lines);
        let locals = locals.iter().map(|l| c.ty(&l.1)).collect::<R<_>>().map_err(|e| fail(&f.origin, e))?;
        let arrays = arrays.iter().map(|l| c.ty(&l.1)).collect::<R<_>>().map_err(|e| fail(&f.origin, e))?;
        let func = &mut c.program.functions[i as usize];
        func.locals = locals;
        func.arrays = arrays;
        func.code = code;
        func.lines = lines;
    }
    Ok(c.program)
}

#[cfg(test)]
#[path = "bytecode.test.rs"]
mod tests;
