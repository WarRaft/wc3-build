//! A map's code (the IR, vJASS and Zinc lowered with their classes kept,
//! as for AngelScript) compiled to jass-vm's bytecode: what wc3-run runs
//! instead of the game's VM (a map's `[jass] vm=1`), carried in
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

use jass_rs::token::TokenKind;
use crate::ir::{BinOp, Call, Error, Expr, Function as IrFunction, MethodCall, Module, Origin, Stmt, UnaryOp};
use jass_vm::vm::{Bin, Class, Cmp, Function, Global, NONE, Native, Op, Program, Reg, Ty, Un};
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
    reals: HashMap<[i32; 3], u32>,
    /// The sources that weren't UTF-8, read as Latin-1 (each byte a
    /// character: the game's scripts are bytes).
    latin1_files: HashSet<String>,
    /// The source compiled now is one of them: its strings' characters
    /// made bytes again.
    latin1: bool,
}

/// Where a name's value is.
enum Place {
    Local(Reg, String),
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
            _ if let Some(&c) = self.class_index.get(name) => Ty::Object(c),
            _ if self.handles.contains(name) => Ty::Handle,
            _ => return Err(format!("unknown type {name}")),
        })
    }

    fn returns(&self, r: &Option<String>) -> R<Ty> {
        r.as_deref().map_or(Ok(Ty::Nothing), |t| self.ty(t))
    }

    /// A string of the program: its text's bytes (each character a byte
    /// if the source was read as Latin-1: [`Compiler::latin1`]).
    fn string(&mut self, s: &str) -> u32 {
        let b: Rc<[u8]> = if self.latin1 { s.chars().map(|c| c as u32 as u8).collect::<Vec<_>>().into() } else { s.as_bytes().into() };
        if let Some(&i) = self.strings.get(&b) {
            return i;
        }
        let i = self.program.strings.len() as u32;
        self.program.strings.push(b.clone());
        self.strings.insert(b, i);
        i
    }

    /// The literal of a real `l` in the program ([`Program::reals`]).
    fn real(&mut self, l: &str) -> R<u32> {
        let (int, frac) = l.split_once('.').unwrap_or((l, ""));
        if !int.bytes().chain(frac.bytes()).all(|c| c.is_ascii_digit()) {
            return Err(format!("a real {l} the game doesn't read"));
        }
        let digits = |s: &str| s.bytes().fold(0i32, |a, c| a.wrapping_mul(10).wrapping_add(i32::from(c - b'0')));
        let real = [digits(int), digits(frac), frac.bytes().fold(1i32, |a, _| a.wrapping_mul(10))];
        let next = self.program.reals.len() as u32;
        let i = *self.reals.entry(real).or_insert(next);
        if i == next {
            self.program.reals.push(real);
        }
        Ok(i)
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
        let params: Vec<Ty> = sig.params.iter().map(|t| self.ty(t)).collect::<R<_>>()?;
        self.program.functions.push(Function {
            name: name.to_string(),
            regs: params.clone(),
            vars: params.len() as u16,
            params,
            returns: self.returns(&sig.returns)?,
            arrays: Vec::new(),
            code: Vec::new(),
            lines: Vec::new(),
            file: String::new(),
            names: Vec::new(),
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
    /// registers its parameters, then `more`.
    fn made(&mut self, f: u32, more: &[Ty], code: Vec<Op>) {
        let func = &mut self.program.functions[f as usize];
        func.lines = vec![0; code.len()];
        func.regs = func.params.iter().chain(more).copied().collect();
        func.vars = func.params.len() as u16;
        func.code = code;
    }

    /// A body compiled put in function `f`.
    fn install(&mut self, f: u32, b: Made) {
        let func = &mut self.program.functions[f as usize];
        (func.regs, func.vars, func.arrays, func.code, func.lines, func.names) = (b.regs, b.vars, b.arrays, b.code, b.lines, b.names);
    }
}

/// A function's body compiled: its registers (its variables first), its
/// local arrays, its code.
struct Made {
    regs: Vec<Ty>,
    vars: u16,
    arrays: Vec<Ty>,
    code: Vec<Op>,
    lines: Vec<u32>,
    /// Its variables' names (a debugger's).
    names: Vec<String>,
}

/// Each `local` of `body` in order (its branches' and loops' too; a
/// `debug` one's not, as it isn't compiled): its name, type, whether an
/// array.
fn locals_of(body: &[Stmt], out: &mut Vec<(String, String, bool)>) {
    for s in body {
        match s {
            Stmt::Local { ty, name, array, .. } => out.push((name.clone(), ty.clone(), *array)),
            Stmt::If { branches, otherwise, .. } => {
                for (_, b) in branches {
                    locals_of(b, out);
                }
                if let Some(b) = otherwise {
                    locals_of(b, out);
                }
            }
            Stmt::Loop { body, .. } => locals_of(body, out),
            _ => {}
        }
    }
}

/// A function's body as it's compiled. Its registers: its variables (its
/// parameters and locals: a handle set in one is held), then temporaries,
/// each given back when its statement ends (taken again by one of its
/// type), and the blocks a call's arguments are put in (one register an
/// argument, of its parameter's type), given back so too.
struct Body<'a> {
    c: &'a mut Compiler,
    /// Each variable: its name and type; its register its place.
    vars: Vec<(String, String)>,
    /// How many are seen yet (the parameters, the locals declared so far).
    seen: usize,
    arrays: Vec<(String, String)>,
    seen_arrays: usize,
    regs: Vec<Ty>,
    /// Temporaries: each its register and whether it's taken.
    temps: Vec<(Reg, bool)>,
    blocks: Vec<(Vec<Ty>, Reg, bool)>,
    returns: Option<String>,
    code: Vec<Op>,
    lines: Vec<u32>,
    line: u32,
    exits: Vec<Vec<usize>>,
}

/// A literal's token as jass-rs reads it (its value the game's).
fn literal(l: &str) -> R<TokenKind> {
    match jass_rs::lexer::Lexer::tokenize(l).map(|t| t.into_iter().next().map(|t| t.kind)) {
        Ok(Some(k)) => Ok(k),
        _ => Err(format!("a literal {l} JASS doesn't read")),
    }
}

impl<'a> Body<'a> {
    /// The body of a function taking `params`, its own variables `own`
    /// (set by the compiler) and its `body`'s locals after them.
    fn new(c: &'a mut Compiler, params: Vec<(String, String)>, own: Vec<(String, String)>, body: &[Stmt], returns: Option<String>) -> R<Self> {
        let mut found = Vec::new();
        locals_of(body, &mut found);
        let seen = params.len() + own.len();
        let mut vars: Vec<(String, String)> = params.into_iter().chain(own).collect();
        let mut arrays = Vec::new();
        for (name, ty, array) in found {
            if array { &mut arrays } else { &mut vars }.push((name, ty));
        }
        let regs = vars.iter().map(|v| c.ty(&v.1)).collect::<R<_>>()?;
        Ok(Body { c, vars, seen, arrays, seen_arrays: 0, regs, temps: Vec::new(), blocks: Vec::new(), returns, code: Vec::new(), lines: Vec::new(), line: 0, exits: Vec::new() })
    }

    fn finish(self) -> R<Made> {
        if self.regs.len() >= NONE as usize {
            return Err("too many registers (over 65534 values in one function)".into());
        }
        let arrays = self.arrays.iter().map(|a| self.c.ty(&a.1)).collect::<R<_>>()?;
        Ok(Made { vars: self.vars.len() as u16, names: self.vars.iter().map(|v| v.0.clone()).collect(), regs: self.regs, arrays, code: self.code, lines: self.lines })
    }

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
            Op::Jump { .. } => Op::Jump { to },
            Op::JumpIf { c, .. } => Op::JumpIf { c, to },
            Op::JumpIfNot { c, .. } => Op::JumpIfNot { c, to },
            op => unreachable!("{op:?}"),
        };
    }

    /// A temporary of type `t`.
    fn temp(&mut self, t: Ty) -> Reg {
        if let Some(x) = self.temps.iter_mut().find(|x| !x.1 && self.regs[x.0 as usize] == t) {
            x.1 = true;
            return x.0;
        }
        let r = self.regs.len() as Reg;
        self.regs.push(t);
        self.temps.push((r, true));
        r
    }

    /// Registers in a row, of the types `ts`: the first's.
    fn block(&mut self, ts: &[Ty]) -> Reg {
        if ts.is_empty() {
            return 0;
        }
        if let Some(x) = self.blocks.iter_mut().find(|x| !x.2 && x.0 == ts) {
            x.2 = true;
            return x.1;
        }
        let r = self.regs.len() as Reg;
        self.regs.extend(ts);
        self.blocks.push((ts.to_vec(), r, true));
        r
    }

    /// The temporaries and blocks given back (a statement ended).
    fn free(&mut self) {
        self.temps.iter_mut().for_each(|x| x.1 = false);
        self.blocks.iter_mut().for_each(|x| x.2 = false);
    }

    fn place(&self, name: &str) -> R<Place> {
        if let Some(i) = self.vars[..self.seen].iter().rposition(|l| l.0 == name) {
            return Ok(Place::Local(i as Reg, self.vars[i].1.clone()));
        }
        if let Some(i) = self.arrays[..self.seen_arrays].iter().rposition(|l| l.0 == name) {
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

    /// The method `name` of the class `c`: its slot, its function, and
    /// its types (the object not among them).
    fn method(&self, c: u32, name: &str) -> R<(u16, u32, Sig)> {
        let info = &self.c.classes[c as usize];
        let slot = info.slots.iter().position(|s| s == name).ok_or_else(|| format!("{} has no method {name}", info.name))?;
        let f = self.c.program.classes[c as usize].methods[slot];
        let name = &self.c.program.functions[f as usize].name;
        let mut sig = self.c.callees[name].1.clone();
        sig.params.remove(0);
        Ok((slot as u16, f, sig))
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
                return Ok(self.method(self.class_of(&mc.object)?, &mc.name)?.2.returns);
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
            return Ok(self.method(k, m)?.2.returns);
        }
        Ok(self.sig(&c.name)?.1.returns)
    }

    /// The register `e`'s value of type `want` is in: a variable's own if
    /// it's one (read, not copied), else a temporary it's put in.
    fn expr_reg(&mut self, e: &Expr, want: &str) -> R<Reg> {
        let wt = self.c.ty(want)?;
        if let Expr::Var(n) = e
            && let Ok(Place::Local(r, t)) = self.place(n)
        {
            let ok = match (self.c.ty(&t)?, wt) {
                (Ty::Object(a), Ty::Object(b)) => self.c.is_a(a, b),
                (a, b) => a == b,
            };
            if ok {
                return Ok(r);
            }
        }
        let d = self.temp(wt);
        self.expr_at(e, want, d)?;
        Ok(d)
    }

    /// `e`'s value of type `want` put in register `d` (of that type), by
    /// its last operation (what comes before writes other registers).
    fn expr_at(&mut self, e: &Expr, want: &str, d: Reg) -> R<()> {
        let wt = self.c.ty(want)?;
        // `null` where any type goes: its zero (the game's null is 0: an
        // integer compared with it, `abilityId != null`, compiles).
        if matches!(e, Expr::Literal(l) if l == "null") || matches!(e, Expr::Call(c) if c.name == "wcb__null") {
            self.emit(Op::Null { d });
            return Ok(());
        }
        // `0` where an object goes (a global's value the lowering leaves
        // as written): none, instance 0 being no object.
        if matches!(wt, Ty::Object(_)) && matches!(e, Expr::Literal(l) if l == "0") {
            self.emit(Op::Null { d });
            return Ok(());
        }
        let got = self.type_of(e)?.unwrap_or_else(|| "handle".into());
        match (self.c.ty(&got)?, wt) {
            (Ty::Int, Ty::Real) => {
                let s = self.expr_reg(e, "integer")?;
                self.emit(Op::Unary { op: Un::I2R, d, s });
                return Ok(());
            }
            (Ty::Object(g), Ty::Object(w)) if !self.c.is_a(g, w) => return Err(format!("{got} where {want} goes")),
            (Ty::Object(_), Ty::Object(_)) => {}
            (a, b) if a == b => {}
            _ => return Err(format!("{got} where {want} goes")),
        }
        self.value_at(e, d)
    }

    /// `e`'s own value put in `d`.
    fn value_at(&mut self, e: &Expr, d: Reg) -> R<()> {
        match e {
            Expr::Literal(l) => match crate::lua::literal_type(l) {
                Some("boolean") => self.emit(Op::Bool { d, v: l == "true" }),
                None => self.emit(Op::Null { d }),
                // Read as jass-rs reads it (the game's reading).
                Some(_) => match literal(l)? {
                    TokenKind::Str(v) => {
                        let s = self.c.string(&v);
                        self.emit(Op::Str { d, s })
                    }
                    TokenKind::Real(_) => {
                        let r = self.c.real(l)?;
                        self.emit(Op::Real { d, r })
                    }
                    TokenKind::Int(v) => self.emit(Op::Int { d, v: v as u32 as i32 }),
                    _ => return Err(format!("a literal {l}")),
                },
            },
            Expr::Var(n) => match self.place(n)? {
                Place::Local(s, _) if s == d => return Ok(()),
                Place::Local(s, _) => self.emit(Op::Move { d, s }),
                Place::Global(g, _) => self.emit(Op::Global { d, g }),
                _ => return Err(format!("{n} is an array")),
            },
            Expr::Index(n, i) => {
                let p = self.place(n)?;
                let i = self.expr_reg(i, "integer")?;
                match p {
                    Place::LocalArray(a, _) => self.emit(Op::LocalArray { d, a, i }),
                    Place::GlobalArray(g, _) => self.emit(Op::GlobalArray { d, g, i }),
                    _ => return Err(format!("{n} isn't an array")),
                }
            }
            Expr::Call(c) => {
                self.call(c, d)?.ok_or_else(|| format!("{} returns nothing", c.name))?;
                return Ok(());
            }
            Expr::Code(f) => {
                let f = self.c.function(f)?;
                self.emit(Op::Code { d, f })
            }
            Expr::Unary(op, x) => match op {
                UnaryOp::Not => {
                    let s = self.expr_reg(x, "boolean")?;
                    self.emit(Op::Unary { op: Un::Not, d, s })
                }
                UnaryOp::Plus => return self.value_at(x, d),
                UnaryOp::Neg => {
                    let t = self.type_of(x)?.unwrap_or_default();
                    let op = match t.as_str() {
                        "real" => Un::NegR,
                        "integer" => Un::NegI,
                        t => return Err(format!("-{t}")),
                    };
                    let s = self.expr_reg(x, &t)?;
                    self.emit(Op::Unary { op, d, s })
                }
            },
            Expr::Binary(a, op, b) => {
                self.binary(a, *op, b, d)?;
                return Ok(());
            }
            Expr::Member(o, f) => {
                let c = self.class_of(o)?;
                let (i, _) = self.field(c, f, false)?;
                let o = self.expr_reg(o, &self.c.classes[c as usize].name.clone())?;
                self.emit(Op::Field { d, o, i })
            }
            Expr::Element(a, i) => {
                let Expr::Member(o, f) = &**a else { return Err("an element of what isn't a field".into()) };
                let c = self.class_of(o)?;
                let (a, _) = self.field(c, f, true)?;
                let o = self.expr_reg(o, &self.c.classes[c as usize].name.clone())?;
                let i = self.expr_reg(i, "integer")?;
                self.emit(Op::FieldArray { d, o, a, i })
            }
            Expr::Method(mc) => {
                self.method_call(mc, d)?.ok_or_else(|| format!("{} returns nothing", mc.name))?;
                return Ok(());
            }
        };
        Ok(())
    }

    /// `a op b` put in `d`: its type.
    fn binary(&mut self, a: &Expr, op: BinOp, b: &Expr, d: Reg) -> R<String> {
        if matches!(op, BinOp::And | BinOp::Or) {
            // Into a temporary if `d` is a variable (`b` may read it).
            let t = if (d as usize) < self.vars.len() { self.temp(Ty::Bool) } else { d };
            self.expr_at(a, "boolean", t)?;
            let j = self.emit(if op == BinOp::And { Op::JumpIfNot { c: t, to: 0 } } else { Op::JumpIf { c: t, to: 0 } });
            self.expr_at(b, "boolean", t)?;
            let h = self.here();
            self.patch(j, h);
            if t != d {
                self.emit(Op::Move { d, s: t });
            }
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
        let ty = self.c.ty(&t)?;
        let cmp = match ty {
            Ty::Int => Cmp::Int,
            Ty::Real => Cmp::Real,
            Ty::Bool => Cmp::Bool,
            Ty::Str => Cmp::Str,
            Ty::Code => Cmp::Code,
            Ty::Object(_) => Cmp::Object,
            _ => Cmp::Handle,
        };
        let (o, r) = match (op, ty) {
            (BinOp::Add, Ty::Int) => (Bin::AddI, "integer"),
            (BinOp::Add, Ty::Real) => (Bin::AddR, "real"),
            (BinOp::Add, Ty::Str) => (Bin::Concat, "string"),
            (BinOp::Sub, Ty::Int) => (Bin::SubI, "integer"),
            (BinOp::Sub, Ty::Real) => (Bin::SubR, "real"),
            (BinOp::Mul, Ty::Int) => (Bin::MulI, "integer"),
            (BinOp::Mul, Ty::Real) => (Bin::MulR, "real"),
            (BinOp::Div, Ty::Int) => (Bin::DivI, "integer"),
            (BinOp::Div, Ty::Real) => (Bin::DivR, "real"),
            (BinOp::Mod, Ty::Int) => (Bin::ModI, "integer"),
            (BinOp::Eq, _) => (Bin::Eq(cmp), "boolean"),
            (BinOp::NotEq, _) => (Bin::Ne(cmp), "boolean"),
            (BinOp::Lt, Ty::Int) => (Bin::LtI, "boolean"),
            (BinOp::LtEq, Ty::Int) => (Bin::LeI, "boolean"),
            (BinOp::Gt, Ty::Int) => (Bin::GtI, "boolean"),
            (BinOp::GtEq, Ty::Int) => (Bin::GeI, "boolean"),
            (BinOp::Lt, Ty::Real) => (Bin::LtR, "boolean"),
            (BinOp::LtEq, Ty::Real) => (Bin::LeR, "boolean"),
            (BinOp::Gt, Ty::Real) => (Bin::GtR, "boolean"),
            (BinOp::GtEq, Ty::Real) => (Bin::GeR, "boolean"),
            (op, _) => return Err(format!("{op:?} of {t}")),
        };
        let ra = self.expr_reg(a, &t)?;
        let rb = self.expr_reg(b, &t)?;
        self.emit(Op::Binary { op: o, d, a: ra, b: rb });
        Ok(r.into())
    }

    /// `args` put in a block of `params`' types (`first` before them, if
    /// given: an object, the block's first): the block.
    fn args(&mut self, name: &str, first: Option<(&Expr, String)>, args: &[Expr], params: &[String]) -> R<Reg> {
        if params.len() != args.len() {
            return Err(format!("{name} takes {} arguments, given {}", params.len(), args.len()));
        }
        let all: Vec<String> = first.iter().map(|f| f.1.clone()).chain(params.iter().cloned()).collect();
        let ts = all.iter().map(|t| self.c.ty(t)).collect::<R<Vec<_>>>()?;
        let base = self.block(&ts);
        let exprs: Vec<&Expr> = first.iter().map(|f| f.0).chain(args).collect();
        for (k, (e, t)) in exprs.into_iter().zip(&all).enumerate() {
            self.expr_at(e, t, base + k as Reg)?;
        }
        Ok(base)
    }

    /// A call, its value put in `d` ([`NONE`]: not kept): what it returns.
    fn call(&mut self, c: &Call, d: Reg) -> R<Option<String>> {
        if let Some(t) = c.name.strip_prefix("wcb__cast__") {
            let k = self.c.class(t).ok_or_else(|| format!("{t} isn't a struct"))?;
            let [x] = &c.args[..] else { return Err("a cast of one value".into()) };
            // None of the type (`S(0)`): instance 0's fields are a null's.
            if matches!(x, Expr::Call(n) if n.name == "wcb__null") {
                let d = if d == NONE { self.temp(Ty::Object(k)) } else { d };
                self.emit(Op::Null { d });
                return Ok(Some(t.into()));
            }
            let got = self.type_of(x)?.unwrap_or_default();
            if self.c.class(&got).is_none() {
                return Err(format!("{got} cast to {t}"));
            }
            let s = self.expr_reg(x, &got)?;
            let d = if d == NONE { self.temp(Ty::Object(k)) } else { d };
            self.emit(Op::Cast { d, s, class: k });
            return Ok(Some(t.into()));
        }
        if c.name == "wcb__same" {
            let [a, b] = &c.args[..] else { return Err("wcb__same of two values".into()) };
            let d = if d == NONE { self.temp(Ty::Bool) } else { d };
            self.binary(a, BinOp::Eq, b, d)?;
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
            let c = self.expr_reg(x, "code")?;
            self.emit(Op::Execute { c });
            return Ok(None);
        }
        // `P::m(...)`: the parent's method, on `this`, not dispatched.
        if let Some((class, m)) = c.name.split_once("::") {
            let k = self.c.class(class).ok_or_else(|| format!("{class} isn't a struct"))?;
            let (_, f, sig) = self.method(k, m)?;
            let this = Expr::var("this");
            let args = self.args(&c.name, Some((&this, class.to_string())), &c.args, &sig.params)?;
            self.emit(Op::Call { f, args, d });
            return Ok(sig.returns);
        }
        let (callee, sig) = self.sig(&c.name)?;
        let args = self.args(&c.name, None, &c.args, &sig.params)?;
        self.emit(match callee {
            Callee::Function(f) => Op::Call { f, args, d },
            Callee::Native(n) => Op::Native { n, args, d },
        });
        Ok(sig.returns)
    }

    fn method_call(&mut self, mc: &MethodCall, d: Reg) -> R<Option<String>> {
        let c = self.class_of(&mc.object)?;
        let class = self.c.classes[c as usize].name.clone();
        if mc.name == "wcb__type" {
            let o = self.expr_reg(&mc.object, &class)?;
            let d = if d == NONE { self.temp(Ty::Int) } else { d };
            self.emit(Op::TypeId { d, o });
            return Ok(Some("integer".into()));
        }
        let (slot, _, sig) = self.method(c, &mc.name)?;
        let args = self.args(&mc.name, Some((&mc.object, class)), &mc.args, &sig.params)?;
        self.emit(Op::CallMethod { slot, args, d });
        Ok(sig.returns)
    }

    fn set(&mut self, name: &str, index: Option<&Expr>, value: &Expr) -> R<()> {
        match (self.place(name)?, index) {
            (Place::Local(r, t), None) => self.expr_at(value, &t, r)?,
            (Place::Global(g, t), None) => {
                let s = self.expr_reg(value, &t)?;
                self.emit(Op::SetGlobal { g, s });
            }
            (Place::LocalArray(a, t), Some(i)) => {
                let i = self.expr_reg(i, "integer")?;
                let s = self.expr_reg(value, &t)?;
                self.emit(Op::SetLocalArray { a, i, s });
            }
            (Place::GlobalArray(g, t), Some(i)) => {
                let i = self.expr_reg(i, "integer")?;
                let s = self.expr_reg(value, &t)?;
                self.emit(Op::SetGlobalArray { g, i, s });
            }
            _ => return Err(format!("set {name}: an array and its index don't match")),
        }
        Ok(())
    }

    fn stmts(&mut self, body: &[Stmt]) -> R<()> {
        body.iter().try_for_each(|s| self.stmt(s))
    }

    fn stmt(&mut self, s: &Stmt) -> R<()> {
        self.free();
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
            Stmt::Local { name, array, init, .. } => {
                if *array {
                    self.seen_arrays += 1;
                } else {
                    self.seen += 1;
                    if let Some(e) = init {
                        self.set(name, None, e)?;
                    }
                }
            }
            Stmt::Set { name, index, value, .. } => self.set(name, index.as_ref(), value)?,
            Stmt::Call { call, .. } => {
                self.call(call, NONE)?;
            }
            Stmt::CallMethod { call, .. } => {
                self.method_call(call, NONE)?;
            }
            Stmt::SetMember { object, name, index, value, .. } => {
                let c = self.class_of(object)?;
                let class = self.c.classes[c as usize].name.clone();
                let (i, t) = self.field(c, name, index.is_some())?;
                let o = self.expr_reg(object, &class)?;
                if let Some(x) = index {
                    let x = self.expr_reg(x, "integer")?;
                    let s = self.expr_reg(value, &t)?;
                    self.emit(Op::SetFieldArray { o, a: i, i: x, s });
                } else {
                    let s = self.expr_reg(value, &t)?;
                    self.emit(Op::SetField { o, i, s });
                }
            }
            Stmt::If { branches, otherwise, .. } => {
                let mut ends = Vec::new();
                for (cond, body) in branches {
                    self.free();
                    let c = self.expr_reg(cond, "boolean")?;
                    let skip = self.emit(Op::JumpIfNot { c, to: 0 });
                    self.stmts(body)?;
                    ends.push(self.emit(Op::Jump { to: 0 }));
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
                self.emit(Op::Jump { to: start });
                let h = self.here();
                for j in self.exits.pop().unwrap_or_default() {
                    self.patch(j, h);
                }
            }
            Stmt::ExitWhen { cond, .. } => {
                let c = self.expr_reg(cond, "boolean")?;
                let j = self.emit(Op::JumpIf { c, to: 0 });
                self.exits.last_mut().ok_or("exitwhen outside a loop")?.push(j);
            }
            Stmt::Return { value, .. } => match (value, self.returns.clone()) {
                (Some(v), Some(t)) => {
                    let s = self.expr_reg(v, &t)?;
                    self.emit(Op::ReturnValue { s });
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
        self.free();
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
                let s = self.temp(t);
                self.emit(Op::Null { d: s });
                self.emit(Op::ReturnValue { s });
            }
        }
        Ok(())
    }
}

/// The map's code `m` (the IR as read) as the program a map carries
/// ([`FILE`]): lowered with its classes kept, compiled with the game's
/// `common.j` and `Blizzard.j` (their text) before it, written; its
/// arrays of `array_size` elements ([`crate::jass::Options::array_size`]).
pub fn of(m: &Module, game: &[crate::ir::Signature], common_j: &str, blizzard_j: &str, array_size: i64) -> Result<Vec<u8>, Vec<Error>> {
    use crate::from_jass::{Source, module_as};
    if common_j.is_empty() {
        return Err(vec![Error { origin: Origin::file("the build"), message: "the program for wc3-run's VM needs the game's Scripts\\common.j".into() }]);
    }
    let common = module_as(&[Source { name: "common.j", text: common_j }], jass_rs::Dialect::JassVm)?;
    let blizzard = if blizzard_j.is_empty() { Module::default() } else { module_as(&[Source { name: "Blizzard.j", text: blizzard_j }], jass_rs::Dialect::JassVm)? };
    Ok(compiled(m, game, &common, &blizzard, array_size)?.write())
}

/// A written program with its functions' files under `root` named from
/// it (`src/a.j`, `/` between): what a map carries names no folder of
/// the machine it was built on (a debugger finds them in the project).
pub fn files_from(program: &[u8], root: &str) -> Result<Vec<u8>, String> {
    let mut p = Program::read(program)?;
    let root = root.replace('\\', "/");
    let root = root.trim_end_matches('/');
    for f in &mut p.functions {
        let file = f.file.replace('\\', "/");
        if let Some(rest) = file.strip_prefix(root).and_then(|r| r.strip_prefix('/')) {
            f.file = rest.to_string();
        }
    }
    Ok(p.write())
}

/// [`of`]'s program, of the game's `common` and `blizzard` read.
pub fn compiled(m: &Module, game: &[crate::ir::Signature], common: &Module, blizzard: &Module, array_size: i64) -> Result<Program, Vec<Error>> {
    let mut m = crate::lower::lower_for(m, game, true, true, crate::structs::Arrays::default())?;
    let errors = m.not_lowered_with(true);
    if !errors.is_empty() {
        return Err(errors);
    }
    execute_func_unrolled(&mut m, blizzard)?;
    crate::jass::classes_made(&mut m)?;
    crate::dead_code::declarations_unused(&mut m);
    program_with(&m, common, blizzard, HashSet::new(), array_size)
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

/// The program of the game's strict JASS (what it compiles when it loads
/// a map: `common.j`, `Blizzard.j`, `war3map.j`; or an AI's: `common.j`,
/// `common.ai`, the `.ai`), each source its name and bytes: what wc3-run
/// runs instead of the game's VM. As the game reads it: a source UTF-8 as
/// it is, else each byte a character (Latin-1), a string's bytes kept
/// either way (a rawcode of bytes past 127 in a source not UTF-8 jass-rs
/// can't read: refused, the game's VM runs it); no preprocessor, nothing lowered or reordered; `ExecuteFunc` the game's
/// native (its name looked up as the game runs). The second source's
/// functions and globals come before the last's, as the game's do.
pub fn strict(sources: &[(&str, &[u8])]) -> Result<Program, String> {
    strict_sized(sources, crate::jass::ARRAY_SIZE)
}

/// [`strict`], the arrays of `array_size` elements
/// ([`crate::jass::Options::array_size`]).
pub fn strict_sized(sources: &[(&str, &[u8])], array_size: i64) -> Result<Program, String> {
    use crate::from_jass::{Source, module_strict};
    let mut latin1 = HashSet::new();
    let texts: Vec<(&str, String)> = sources
        .iter()
        .map(|(n, b)| match std::str::from_utf8(b) {
            Ok(t) => (*n, t.to_string()),
            Err(_) => {
                latin1.insert(n.to_string());
                (*n, b.iter().map(|&c| c as char).collect())
            }
        })
        .collect();
    let read = |k: usize| match texts.get(k) {
        Some((name, text)) => module_strict(&[Source { name, text }]).map_err(|e| e.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("; ")),
        None => Ok(Module::default()),
    };
    let (common, second, script) = match texts.len() {
        3 => (read(0)?, read(1)?, read(2)?),
        2 => (read(0)?, Module::default(), read(1)?),
        n => return Err(format!("{n} sources: common.j, then Blizzard.j or common.ai, then the script")),
    };
    program_with(&script, &common, &second, latin1, array_size).map_err(|e| e.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("; "))
}

/// `program` (written) with the game's script it carries
/// (`Program::script`) the declarations of `script` (the JASS made of the
/// same code): what the game is given as a map's `war3map.j` when it has
/// none (`[build] script=jvm`).
pub fn with_script(program: &[u8], script: &[u8]) -> Result<Vec<u8>, String> {
    let mut p = jass_vm::vm::Program::read(program)?;
    p.script = declarations(script)?.into_bytes();
    Ok(p.write())
}

/// A script's declarations only, for the game's compiler where ours runs
/// the script (wc3-run): its types, natives, globals (no values: ours
/// has them, the game only their names, a variable's event), and its
/// functions with no bodies (a `return` of nothing's value where one
/// returns: ours runs them, the game only their names and addresses).
/// What the game parses then is a few lines a function, not the script.
pub fn declarations(script: &[u8]) -> Result<String, String> {
    declarations_kept(script, &|_| true)
}

/// [`declarations`] of the globals and functions `keep` says (natives and
/// types all): Blizzard.j's those a map's program has.
pub fn declarations_kept(script: &[u8], keep: &dyn Fn(&str) -> bool) -> Result<String, String> {
    use crate::from_jass::{Source, module_strict};
    use std::fmt::Write;
    let text = match std::str::from_utf8(script) {
        Ok(t) => t.to_string(),
        Err(_) => script.iter().map(|&c| c as char).collect(),
    };
    let m = module_strict(&[Source { name: "war3map.j", text: &text }]).map_err(|e| e.iter().map(|e| e.to_string()).collect::<Vec<_>>().join("; "))?;
    let sig = |s: &crate::ir::Signature| {
        let takes = if s.params.is_empty() { "nothing".to_string() } else { s.params.iter().map(|p| format!("{} {}", p.ty, p.name)).collect::<Vec<_>>().join(", ") };
        format!("{} takes {takes} returns {}", s.name, s.returns.as_deref().unwrap_or("nothing"))
    };
    let mut out = String::new();
    for t in &m.types {
        writeln!(out, "type {} extends {}", t.name, t.extends).unwrap();
    }
    for n in &m.natives {
        writeln!(out, "{}native {}", if n.sig.constant { "constant " } else { "" }, sig(&n.sig)).unwrap();
    }
    if !m.globals.is_empty() {
        out.push_str("globals\n");
        for g in m.globals.iter().filter(|g| keep(&g.name)) {
            writeln!(out, "{}{} {}", g.ty, if g.array { " array" } else { "" }, g.name).unwrap();
        }
        out.push_str("endglobals\n");
    }
    for f in m.functions.iter().filter(|f| keep(&f.sig.name)) {
        writeln!(out, "function {}", sig(&f.sig)).unwrap();
        if let Some(r) = &f.sig.returns {
            let zero = match r.as_str() {
                "integer" => "0",
                "real" => "0.0",
                "boolean" => "false",
                _ => "null",
            };
            writeln!(out, "return {zero}").unwrap();
        }
        out.push_str("endfunction\n");
    }
    Ok(out)
}

/// The program's file in a map, beside `war3map.j`.
pub const FILE: &str = "war3map.jvm";

/// The program of the map's code `m` (lowered with its classes kept, made
/// a script's: [`crate::jass::classes_made`]), the game's `common` and
/// `blizzard` before it.
pub fn program(m: &Module, common: &Module, blizzard: &Module) -> Result<Program, Vec<Error>> {
    program_with(m, common, blizzard, HashSet::new(), crate::jass::ARRAY_SIZE)
}

/// Blizzard.j's functions and globals the map uses: what its code names
/// (calls, `function` values, variables, `ExecuteFunc("name")`), and what
/// those name, through, and every global made by a call (its handle given
/// as on the game's VM); the rest left out of its program (Blizzard.j is a
/// library: 926 functions, a map uses tens). All of it when an
/// `ExecuteFunc` names a function only as the game runs.
fn blizzard_used(m: &Module, blizzard: &Module) -> Module {
    use crate::angelscript::{names_in, names_in_global};
    use crate::dead_code::executed;
    let as_body = |e: &Expr| vec![Stmt::Return { value: Some(e.clone()), line: 0 }];
    let mut queue: Vec<String> = Vec::new();
    let mut by_name = HashSet::new();
    let mut known = true;
    let mut bodies: Vec<&[Stmt]> = m.functions.iter().map(|f| f.body.as_slice()).collect();
    for st in &m.structs {
        bodies.extend(st.methods.iter().map(|me| me.function.body.as_slice()));
        st.fields.iter().filter_map(|f| f.init.as_ref()).for_each(|e| names_in(&as_body(e), &mut queue));
    }
    for i in &m.interfaces {
        i.methods.iter().filter_map(|me| me.defaults.as_ref()).for_each(|e| names_in(&as_body(e), &mut queue));
    }
    for b in bodies {
        names_in(b, &mut queue);
        known &= executed(b, &mut by_name);
    }
    m.globals.iter().for_each(|g| names_in_global(g, &mut queue));
    // A global whose value is made by a call (`CreateGroup()` ...): kept,
    // used or not (what it makes, a handle's id, is the game's state).
    queue.extend(blizzard.globals.iter().filter(|g| g.init.as_ref().is_some_and(|e| !crate::ir::called_in(e).is_empty())).map(|g| g.name.clone()));
    let own: HashSet<&str> = m.functions.iter().map(|f| f.sig.name.as_str()).collect();
    let functions: HashMap<&str, &IrFunction> = blizzard.functions.iter().filter(|f| !own.contains(f.sig.name.as_str())).map(|f| (f.sig.name.as_str(), f)).collect();
    let globals: HashMap<&str, &crate::ir::Global> = blizzard.globals.iter().map(|g| (g.name.as_str(), g)).collect();
    let mut seen: HashSet<String> = HashSet::new();
    queue.extend(by_name.drain());
    while known && let Some(n) = queue.pop() {
        if !seen.insert(n.clone()) {
            continue;
        }
        if let Some(f) = functions.get(n.as_str()) {
            names_in(&f.body, &mut queue);
            known &= executed(&f.body, &mut by_name);
            queue.extend(by_name.drain());
        }
        if let Some(g) = globals.get(n.as_str()) {
            names_in_global(g, &mut queue);
        }
    }
    if !known {
        return blizzard.clone();
    }
    Module {
        types: blizzard.types.clone(),
        natives: blizzard.natives.clone(),
        globals: blizzard.globals.iter().filter(|g| seen.contains(&g.name)).cloned().collect(),
        functions: blizzard.functions.iter().filter(|f| seen.contains(&f.sig.name)).cloned().collect(),
        ..Module::default()
    }
}

/// [`program`], the sources named in `latin1_files` read as Latin-1, the
/// arrays of `array_size` elements (an array declared with more has its
/// own), which `JASS_MAX_ARRAY_SIZE` then is.
fn program_with(m: &Module, common: &Module, blizzard: &Module, latin1_files: HashSet<String>, array_size: i64) -> Result<Program, Vec<Error>> {
    let sized;
    let common = if array_size == crate::jass::ARRAY_SIZE {
        common
    } else {
        let mut c = common.clone();
        c.globals.iter_mut().filter(|g| g.name == "JASS_MAX_ARRAY_SIZE").for_each(|g| g.init = Some(Expr::int(array_size)));
        sized = c;
        &sized
    };
    let constants = |n: &str| m.globals.iter().chain(&common.globals).find(|g| g.name == n && g.constant && !g.array).and_then(|g| g.init.clone());
    let blizzard = &blizzard_used(m, blizzard);
    let fail = |origin: &Origin, e: String| vec![Error { origin: origin.clone(), message: e }];
    let build = Origin::file("the build");
    let mut c = Compiler {
        handles: HashSet::new(),
        classes: Vec::new(),
        class_index: HashMap::new(),
        callees: HashMap::new(),
        globals: HashMap::new(),
        program: Program { array_size: u32::try_from(array_size).unwrap_or(u32::MAX), ..Program::default() },
        strings: HashMap::new(),
        reals: HashMap::new(),
        latin1_files,
        latin1: false,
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
        let size = match &g.size {
            Some(e) if g.array => match crate::ir::const_int(e, &constants).and_then(|n| u32::try_from(n).ok()) {
                Some(n) => n,
                None => return Err(fail(&g.origin, format!("{}'s size isn't a number known before the game runs (a literal or a constant)", g.name))),
            },
            _ => 0,
        };
        c.program.globals.push(Global { name: g.name.clone(), ty, array: g.array, size });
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
            if let Some(Some(e)) = &f.array
                && let Some(n) = crate::ir::const_int(e, &constants).filter(|&n| n > array_size)
            {
                return Err(fail(&f.origin, format!("{name}.{}[{n}]: an instance's array has at most {array_size} elements ([build] array_size=)", f.name)));
            }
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
        let obj = Ty::Object(r);
        helpers.push((at, vec![obj], vec![Op::At { d: 1, family, i: 0 }, Op::ReturnValue { s: 1 }]));
        helpers.push((id, vec![Ty::Int], vec![Op::Number { d: 1, o: 0 }, Op::ReturnValue { s: 1 }]));
        // Given back once: a number 0 (destroyed, or null) nothing.
        let zero = [Op::Number { d: 1, o: 0 }, Op::Int { d: 2, v: 0 }, Op::Binary { op: Bin::Eq(Cmp::Int), d: 3, a: 1, b: 2 }];
        let more = vec![Ty::Int, Ty::Int, Ty::Bool];
        helpers.push((dealloc, more.clone(), [&zero[..], &[Op::JumpIf { c: 3, to: 5 }, Op::Release { o: 0 }, Op::Return]].concat()));
        helpers.push((destroy, more, [&zero[..], &[Op::JumpIf { c: 3, to: 6 }, Op::CallMethod { slot: 0, args: 0, d: NONE }, Op::Release { o: 0 }, Op::Return]].concat()));
    }
    for (f, more, code) in helpers {
        c.made(f, &more, code);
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
        let mut b = Body::new(&mut c, Vec::new(), Vec::new(), &[], None).map_err(|e| fail(&build, e))?;
        for g in &globals {
            if let Some(e) = &g.init {
                b.free();
                b.c.latin1 = b.c.latin1_files.contains(&g.origin.file);
                b.line = g.origin.line as u32;
                b.set(&g.name, None, e).map_err(|e| fail(&g.origin, format!("{}: {e}", g.name)))?;
            }
        }
        b.end().map_err(|e| fail(&build, e))?;
        let made = b.finish().map_err(|e| fail(&build, e))?;
        c.install(init, made);
    }
    // The allocators: a new object, its fields' values (its parents'
    // first) set.
    for (f, k) in allocators {
        let class_name = c.classes[k as usize].name.clone();
        let mut chain = vec![k];
        while let Some(p) = c.classes[*chain.last().unwrap() as usize].parent {
            chain.push(p);
        }
        let mut b = Body::new(&mut c, Vec::new(), vec![("this".into(), class_name.clone())], &[], Some(class_name)).map_err(|e| fail(&build, e))?;
        b.emit(Op::New { d: 0, class: k });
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
        b.emit(Op::ReturnValue { s: 0 });
        let made = b.finish().map_err(|e| fail(&build, e))?;
        c.install(f, made);
    }
    // `wcb__onDestroy`: the class's own `onDestroy`, then its parent's.
    for k in 0..c.classes.len() {
        let name = c.classes[k].name.clone();
        let f = tables[k][0];
        let mut code = Vec::new();
        if let Ok(own) = c.function(&format!("{name}.onDestroy__{name}")) {
            code.push(Op::Call { f: own, args: 0, d: NONE });
        }
        if let Some(p) = c.classes[k].parent {
            code.push(Op::Call { f: tables[p as usize][0], args: 0, d: NONE });
        }
        code.push(Op::Return);
        c.made(f, &[], code);
    }
    // An interface's methods: its `defaults`, or nothing's value.
    for (f, defaults, returns) in interface_defaults {
        let params = c.program.functions[f as usize].params.len();
        let names = (0..params).map(|k| (format!("wcb__p{k}"), String::new())).collect::<Vec<_>>();
        let tys = c.program.functions[f as usize].params.clone();
        // Its parameters by type (they're not read): registers of theirs.
        let mut b = Body::new(&mut c, Vec::new(), Vec::new(), &[], returns.clone()).map_err(|e| fail(&build, e))?;
        b.vars = names;
        b.seen = params;
        b.regs = tys;
        if let (Some(d), Some(t)) = (defaults, &returns) {
            let s = b.expr_reg(&d, t).map_err(|e| fail(&build, e))?;
            b.emit(Op::ReturnValue { s });
        }
        b.end().map_err(|e| fail(&build, e))?;
        let made = b.finish().map_err(|e| fail(&build, e))?;
        c.install(f, made);
    }
    // The functions' and methods' bodies.
    for (i, f, class) in bodies {
        let mut params: Vec<(String, String)> = Vec::new();
        if let Some(k) = class {
            params.push(("this".into(), c.classes[k as usize].name.clone()));
        }
        params.extend(f.sig.params.iter().map(|p| (p.name.clone(), p.ty.clone())));
        c.latin1 = c.latin1_files.contains(&f.origin.file);
        let mut b = Body::new(&mut c, params, Vec::new(), &f.body, f.sig.returns.clone()).map_err(|e| fail(&f.origin, format!("{}: {e}", f.sig.name)))?;
        b.line = f.origin.line as u32;
        let done = b.stmts(&f.body).and_then(|_| b.end());
        let origin = Origin { file: f.origin.file.clone(), line: b.line as usize };
        let made = done.and_then(|_| b.finish()).map_err(|e| fail(&origin, format!("{}: {e}", f.sig.name)))?;
        c.install(i, made);
        c.program.functions[i as usize].file = f.origin.file.clone();
    }
    Ok(c.program)
}

#[cfg(test)]
#[path = "bytecode.test.rs"]
mod tests;
