//! The game's JASS out of a [`Module`]: what the game reads, whatever the
//! sources let themselves (see the README, "Outputs").
//!
//! 1. Every `main` and every `config` (taking and returning nothing) is
//!    merged into one, their statements in the order of the files; a
//!    local of a later one named as an earlier one's is renamed.
//! 2. Globals go into `globals`, each after those its initial value reads.
//!    An initial value that calls a function of the module (which the
//!    game hasn't read yet at `globals`) is set at the start of `main`
//!    instead; a constant can't be, and is an error.
//! 3. Functions are sorted so that each comes after those it calls or
//!    names as code (`main` and `config` last). A call that can't be sorted
//!    (A calls B, B calls A) goes through a trigger, as JassHelper's
//!    `.evaluate`: `wcb__call_F` (above every function) puts the
//!    arguments into globals of `F`'s own, evaluates `wcb__trig_F`, whose
//!    condition `wcb__thunk_F` (after `F`) calls `F` with them and keeps
//!    what it returns. JASS runs one thing at a time, and an evaluated
//!    function takes no arguments, so no two calls race for those globals.
//!    The triggers are made at the start of `config` and of `main`.
//!    Lowering's `F.evaluate(...)` (`wcb__call_F`) goes through it
//!    wherever `F` is, and `F.execute(...)` (`wcb__exec_F`) too, but runs
//!    the trigger's action (`wcb__action_F`, a thread of its own, which
//!    reads the arguments before it can wait).
//! 4. Locals go to the top of their function: one declared after a
//!    statement is declared there and set where it was.
//! 5. `set`, `call`, `local` and `takes nothing returns nothing` are
//!    written; parentheses where the game's precedence needs them.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use crate::ir::*;

/// What a class's method is named while looked into with the functions.
const METHOD_MARK: &str = "\u{0}method";

/// The prefix of every name the build makes.
pub const PREFIX: &str = "wcb__";

/// Code in the script beside the module's, not a build's to change (its
/// author's AngelScript, one module with what's made): the names it uses
/// and those it declares.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Beside {
    pub uses: HashSet<String>,
    pub declares: HashSet<String>,
}

/// How a build makes its JASS.
#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    /// Shorter names ([`crate::uglify`]): everything the game doesn't need
    /// as it is renamed `a`, `b` ...
    pub uglify: bool,
    /// The game's natives and functions (`common.j`, `Blizzard.j`): what
    /// the code calls without declaring, for what a hook of one takes and
    /// gives back.
    pub game: Vec<Signature>,
    /// The language written ([`Script`]).
    pub script: Script,
    /// One-line functions' calls inlined ([`crate::inline`]).
    pub inline: bool,
    /// What nothing reachable uses left out ([`crate::dead_code`]).
    pub dead_code: bool,
    /// `StringHash` of a literal worked out ([`crate::string_hash`]).
    pub string_hash: bool,
    /// The game's `common.j` and `Blizzard.j` as text, for AngelScript
    /// ([`crate::angelscript`]): `common.j`'s names are in `Jass::`, and
    /// what the code uses of `Blizzard.j` is written with it.
    pub common_j: String,
    pub blizzard_j: String,
    /// The game's types (`common.j`'s, UjAPI's: name → what it extends):
    /// which go back to `handle`, their locals nulled in the game's JASS
    /// ([`crate::null_handles`]).
    pub game_types: std::collections::HashMap<String, String>,
    /// `common.ai`'s natives (`UnitAlive` ...): the code uses them as the
    /// game's; the game's JASS made declares those it calls (the game
    /// loads `common.ai` only for AI scripts).
    pub ai_natives: Vec<Signature>,
    /// The elements of one of the game's arrays, its `JASS_MAX_ARRAY_SIZE`
    /// ([`ARRAY_SIZE`]; more in some modified games). The last one is
    /// left unused (unsafe in saved games, as JassHelper says): an array
    /// sized past the rest is split ([`split_big_arrays`]), and a family
    /// of structs without a size whose structs have array members has as
    /// many instances as their elements fit in the rest
    /// ([`crate::structs::Arrays`]). In a program (jvm) every array has as
    /// many, one declared with more its own, and `JASS_MAX_ARRAY_SIZE` is
    /// this number. Lua's and AngelScript's arrays have no end.
    pub array_size: i64,
    /// Its author's code beside the module's ([`Beside`]): what it uses is
    /// made and keeps its name.
    pub beside: Beside,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            uglify: false,
            game: Vec::new(),
            script: Script::default(),
            inline: false,
            dead_code: false,
            string_hash: false,
            common_j: String::new(),
            blizzard_j: String::new(),
            game_types: Default::default(),
            ai_natives: Vec::new(),
            array_size: ARRAY_SIZE,
            beside: Beside::default(),
        }
    }
}

/// The language a build writes the script in (`[build] script=`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Script {
    /// The game's JASS (`war3map.j`).
    #[default]
    Jass,
    /// The game's Lua (`war3map.lua`, [`crate::lua`]).
    Lua,
    /// UjAPI's AngelScript (`war3map.as`, [`crate::angelscript`]).
    AngelScript,
    /// wc3-run's VM's program alone (`war3map.jvm`, [`crate::bytecode`]):
    /// no `war3map.j`; the JASS made as for [`Script::Jass`] gives the
    /// program the declarations the game is given in its place
    /// (`jass_vm`'s `Program::script`).
    Jvm,
}

impl Script {
    /// By its name in `wc3.bni`, the extension of what's in the map's
    /// root: `j`, `lua`, `as`, `jvm`.
    pub fn from_name(name: &str) -> Option<Script> {
        match name {
            "j" => Some(Script::Jass),
            "lua" => Some(Script::Lua),
            "as" => Some(Script::AngelScript),
            "jvm" => Some(Script::Jvm),
            _ => None,
        }
    }

    /// Its file's extension (`war3map.<it>`), its name in `wc3.bni` too.
    pub fn extension(self) -> &'static str {
        match self {
            Script::Jass => "j",
            Script::Lua => "lua",
            Script::AngelScript => "as",
            Script::Jvm => "jvm",
        }
    }

    /// Whether JASS is made of the code: the game's script, or the one a
    /// program's declarations are taken from.
    pub fn jass(self) -> bool {
        matches!(self, Script::Jass | Script::Jvm)
    }
}

/// What a build made: the script, and what it says about it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Built {
    pub script: String,
    /// Why some names weren't shortened, when they were asked to be.
    pub notes: Vec<String>,
    /// What's wrong with the script made, which is made all the same
    /// (AngelScript's `ExecuteFunc` of a name that can't be told).
    pub problems: Vec<Error>,
}

/// The game's JASS of `m`, or why it can't be made.
pub fn build(m: &Module) -> Result<String, Vec<Error>> {
    build_with(m, &Options::default()).map(|b| b.script)
}

/// [`build`], as `options` say.
pub fn build_with(m: &Module, options: &Options) -> Result<Built, Vec<Error>> {
    let angelscript = match options.script {
        Script::AngelScript => Some(game_scripts(options)?),
        _ => None,
    };
    let classes = angelscript.is_some();
    // A struct's array members in one of the game's arrays: the game's JASS.
    let arrays = crate::structs::Arrays { places: options.array_size - 1, limited: options.script.jass() };
    let m = crate::lower::lower_for(m, &options.game, classes, false, arrays)?;
    let errors = m.not_lowered_with(classes);
    if !errors.is_empty() {
        return Err(errors);
    }
    let mut m = m;
    let mut problems = Vec::new();
    if let Some((_, blizzard)) = &angelscript {
        problems = crate::angelscript::unroll_execute_func(&mut m, blizzard, false, "(AngelScript has no ExecuteFunc: left as it is)");
        crate::angelscript::take_used(&mut m, blizzard, &options.beside);
    }
    let mut errors = Vec::new();
    if classes {
        classes_made(&mut m)?;
    } else {
        merge_entries(&mut m);
        // The game's JASS: a name hidden only where the game allows it.
        if options.script.jass() {
            unshadow(&mut m, &options.game);
        }
        let deferred = order_globals(&mut m, &mut errors);
        if !errors.is_empty() {
            return Err(errors);
        }
        if !deferred.is_empty() {
            let main = entry(&mut m, "main");
            let mut body = deferred;
            body.append(&mut main.body);
            main.body = body;
        }
        let order = sort_functions(&m);
        let functions: Vec<Function> = order.into_iter().map(|i| m.functions[i].clone()).collect();
        let (functions, globals) = evaluate_forward_calls(functions, false);
        m.globals.extend(globals);
        m.functions = functions.into_iter().map(hoist_locals).collect();
    }
    let mut notes = Vec::new();
    // Each as the build asks, in this order: a hash worked out first (what
    // it was a call of may be left out then), inlining before what's left
    // unused is.
    if options.string_hash {
        notes.push(format!("string_hash: {} StringHash(\"...\") worked out", crate::string_hash::hash_strings(&mut m)));
    }
    if options.inline {
        notes.push(format!("inline: {} call(s) inlined", crate::inline::inline(&mut m)));
    }
    if options.script == Script::Jvm {
        crate::dead_code::declarations_unused(&mut m);
    }
    if options.dead_code {
        let (f, g) = crate::dead_code::dead_code(&mut m, &options.beside.uses);
        notes.push(format!("dead_code: {f} function(s) and {g} global(s) nothing uses left out"));
    }
    // The game's arrays have 8191 places (more in some modified games);
    // Lua's and AngelScript's no end.
    if options.script.jass() {
        let mut errors = Vec::new();
        split_big_arrays(&mut m, options.array_size - 1, &mut errors);
        if !errors.is_empty() {
            return Err(errors);
        }
    }
    // common.ai's natives the script calls, declared (not its own).
    if options.script.jass() {
        let n = declare_ai_natives(&mut m, &options.ai_natives, &options.game);
        if n > 0 {
            notes.push(format!("ai_natives: {n} of common.ai's natives declared"));
        }
    }
    // The game's VM keeps a handle a local is left holding: nulled.
    if options.script == Script::Jass {
        let n = crate::null_handles::null_handles(&mut m, &options.game_types);
        if n > 0 {
            notes.push(format!("null_handles: {n} function(s) given nulls of their handles' locals"));
        }
    }
    if options.uglify {
        notes.extend(crate::uglify::uglify(&mut m, &options.beside).kept);
    }
    let script = match options.script {
        Script::Jass | Script::Jvm => print(&m),
        Script::Lua => crate::lua::print(&m, &options.game),
        Script::AngelScript => {
            let (common, _) = angelscript.as_ref().expect("read above");
            crate::angelscript::print(&m, &options.game, common)
        }
    };
    Ok(Built { script, notes, problems })
}

/// `ai`'s natives `m` calls that neither it nor `game` declares, given to
/// `m` as its natives (in the order `ai` has them). How many.
pub(crate) fn declare_ai_natives(m: &mut Module, ai: &[Signature], game: &[Signature]) -> usize {
    if ai.is_empty() {
        return 0;
    }
    let mut called: HashSet<String> = HashSet::new();
    for f in &m.functions {
        called.extend(crate::ir::called(&f.body));
    }
    for g in &m.globals {
        if let Some(e) = &g.init {
            called.extend(crate::ir::called_in(e));
        }
    }
    let declared: HashSet<&str> = m.natives.iter().map(|n| n.sig.name.as_str()).chain(m.functions.iter().map(|f| f.sig.name.as_str())).chain(game.iter().map(|s| s.name.as_str())).collect();
    let add: Vec<Native> = ai
        .iter()
        .filter(|s| called.contains(&s.name) && !declared.contains(s.name.as_str()))
        .map(|s| Native { sig: s.clone(), origin: Origin { file: "Scripts\\common.ai".into(), line: 0 } })
        .collect();
    let n = add.len();
    m.natives.extend(add);
    n
}

/// A module lowered with its classes kept (AngelScript's, jass-vm's) made
/// a script's: one `main` and one `config`, globals in order (those that
/// can't be set at `globals` set at the start of `main`), `.evaluate` and
/// `.execute` through triggers (the classes' methods' too, looked into as
/// functions of their own); no sorting: both call a function wherever it
/// is.
pub(crate) fn classes_made(m: &mut Module) -> Result<(), Vec<Error>> {
    let mut errors = Vec::new();
    merge_entries(m);
    let deferred = order_globals(m, &mut errors);
    if !errors.is_empty() {
        return Err(errors);
    }
    if !deferred.is_empty() {
        let main = entry(m, "main");
        let mut body = deferred;
        body.append(&mut main.body);
        main.body = body;
    }
    let mut functions = std::mem::take(&mut m.functions);
    for st in &m.structs {
        functions.extend(st.methods.iter().map(|me| Function { sig: Signature { name: METHOD_MARK.into(), params: Vec::new(), returns: None, constant: false }, ..me.function.clone() }));
    }
    let (functions, globals) = evaluate_forward_calls(functions, true);
    m.globals.extend(globals);
    m.functions = functions.into_iter().filter(|f| f.sig.name != METHOD_MARK).map(hoist_locals).collect();
    Ok(())
}

/// `common.j`'s names and `Blizzard.j`'s module, for AngelScript.
fn game_scripts(options: &Options) -> Result<(crate::angelscript::Common, Module), Vec<Error>> {
    use crate::from_jass::{Source, module_as};
    if options.common_j.is_empty() {
        return Err(vec![Error { origin: Origin::file("the build"), message: "AngelScript (script=as) needs the game's Scripts\\common.j: its natives are called in Jass::".into() }]);
    }
    let common = module_as(&[Source { name: "common.j", text: &options.common_j }], jass_rs::Dialect::JassVm)?;
    let blizzard = if options.blizzard_j.is_empty() { Module::default() } else { module_as(&[Source { name: "Blizzard.j", text: &options.blizzard_j }], jass_rs::Dialect::JassVm)? };
    Ok((crate::angelscript::Common::of(&common), blizzard))
}

/// The elements of one of the game's arrays (its `JASS_MAX_ARRAY_SIZE`),
/// [`Options::array_size`] unless given.
pub const ARRAY_SIZE: i64 = 8192;

/// Each global array sized past `places` (the places of one of the
/// game's: [`Options::array_size`] but the last; a sized array, a struct
/// with more index space, a 2D or dynamic array's storage) made of several
/// of the game's: `a`, `a__1`, `a__2` ... of `places` each, read
/// through `wcb__ag_a(i)` and set through `wcb__as_a(i, v)` (first among
/// the functions), each choosing its array by `i`, as JassHelper does.
fn split_big_arrays(m: &mut Module, places: i64, errors: &mut Vec<Error>) {
    let max = crate::structs::Arrays { places, limited: true }.max_space();
    let mut big: HashMap<String, (String, i64)> = HashMap::new();
    for g in m.globals.iter().filter(|g| g.array) {
        let Some(size) = &g.size else { continue };
        match m.const_int(size) {
            Some(n) if n > max => errors.push(Error { origin: g.origin.clone(), message: format!("{}[{n}]: an array has at most {max} places (50 of the game's)", g.name) }),
            Some(n) if n > places => {
                big.insert(g.name.clone(), (g.ty.clone(), (n + places - 1) / places));
            }
            Some(_) => {}
            None => errors.push(Error { origin: g.origin.clone(), message: format!("{}'s size isn't a number known before the game runs (a literal or a constant)", g.name) }),
        }
    }
    if big.is_empty() {
        return;
    }
    let mut names: Vec<&String> = big.keys().collect();
    names.sort();
    let mut accessors = Vec::new();
    for name in names {
        let (ty, k) = &big[name];
        let part = |c: i64| if c == 0 { name.clone() } else { format!("{name}__{c}") };
        let origin = m.globals.iter().find(|g| &g.name == name).map(|g| g.origin.clone()).expect("a global");
        for c in 1..*k {
            let mut g = Global::new(part(c), ty.clone(), None, origin.clone());
            g.array = true;
            m.globals.push(g);
        }
        // `i` in the array `c`, from its start.
        let at = |c: i64| if c == 0 { Expr::var("i") } else { Expr::binary(Expr::var("i"), BinOp::Sub, Expr::int(c * places)) };
        let below = |c: i64| Expr::binary(Expr::var("i"), BinOp::Lt, Expr::int((c + 1) * places));
        let mut get = Vec::new();
        let mut set = Vec::new();
        for c in 0..*k {
            let read = Stmt::Return { value: Some(Expr::Index(part(c), Box::new(at(c)))), line: 0 };
            let write = vec![Stmt::set_at(part(c), at(c), Expr::var("v")), Stmt::Return { value: None, line: 0 }];
            if c + 1 < *k {
                get.push(Stmt::If { branches: vec![(below(c), vec![read])], otherwise: None, line: 0 });
                set.push(Stmt::If { branches: vec![(below(c), write)], otherwise: None, line: 0 });
            } else {
                get.push(read);
                set.extend(write.into_iter().take(1));
            }
        }
        let mut g = Function::new(format!("{PREFIX}ag_{name}"), get, origin.clone());
        g.sig.params = vec![Param { ty: "integer".into(), name: "i".into() }];
        g.sig.returns = Some(ty.clone());
        let mut s = Function::new(format!("{PREFIX}as_{name}"), set, origin);
        s.sig.params = vec![Param { ty: "integer".into(), name: "i".into() }, Param { ty: ty.clone(), name: "v".into() }];
        accessors.push(g);
        accessors.push(s);
    }
    for f in &mut m.functions {
        let mut own: HashSet<String> = f.sig.params.iter().map(|p| p.name.clone()).collect();
        locals_of(&f.body, &mut |n| {
            own.insert(n.to_string());
        });
        let big: HashSet<&str> = big.keys().map(String::as_str).filter(|n| !own.contains(*n)).collect();
        through_accessors(&mut f.body, &big);
    }
    accessors.append(&mut m.functions);
    m.functions = accessors;
}

/// Reads and sets of the arrays `big` in `body` made calls of their
/// accessors ([`split_big_arrays`]).
fn through_accessors(body: &mut [Stmt], big: &HashSet<&str>) {
    fn expr(e: &mut Expr, big: &HashSet<&str>) {
        for x in e.children_mut() {
            expr(x, big);
        }
        if let Expr::Index(n, i) = e
            && big.contains(n.as_str())
        {
            *e = Expr::call(format!("{PREFIX}ag_{n}"), vec![std::mem::replace(&mut **i, Expr::int(0))]);
        }
    }
    for s in body {
        match s {
            Stmt::Local { init, .. } => init.iter_mut().for_each(|e| expr(e, big)),
            Stmt::Set { name, index, value, line } => {
                index.iter_mut().for_each(|e| expr(e, big));
                expr(value, big);
                if big.contains(name.as_str())
                    && let Some(i) = index.take()
                {
                    let v = std::mem::replace(value, Expr::int(0));
                    *s = Stmt::Call { call: Call { name: format!("{PREFIX}as_{name}"), args: vec![i, v] }, line: *line };
                }
            }
            Stmt::Call { call, .. } => call.args.iter_mut().for_each(|a| expr(a, big)),
            Stmt::If { branches, otherwise, .. } => {
                for (c, b) in branches.iter_mut() {
                    expr(c, big);
                    through_accessors(b, big);
                }
                if let Some(b) = otherwise {
                    through_accessors(b, big);
                }
            }
            Stmt::Loop { body, .. } => through_accessors(body, big),
            Stmt::ExitWhen { cond, .. } => expr(cond, big),
            Stmt::Return { value, .. } => value.iter_mut().for_each(|e| expr(e, big)),
            Stmt::Debug { stmt, .. } => through_accessors(std::slice::from_mut(&mut **stmt), big),
            other => {
                let (es, bs) = other.oop_parts_mut();
                es.into_iter().for_each(|e| expr(e, big));
                bs.into_iter().for_each(|b| through_accessors(b, big));
            }
        }
    }
}

/// Is `f` a `main` or a `config` the build merges?
fn is_entry(f: &Function) -> bool {
    (f.sig.name == "main" || f.sig.name == "config") && f.sig.params.is_empty() && f.sig.returns.is_none()
}

/// The module's `name` (`main`, `config`), made if it has none.
fn entry<'a>(m: &'a mut Module, name: &str) -> &'a mut Function {
    if !m.functions.iter().any(|f| f.sig.name == name) {
        m.functions.push(Function {
            sig: Signature { name: name.into(), params: Vec::new(), returns: None, constant: false },
            body: Vec::new(),
            owner: Owner::default(),
            origin: Origin { file: String::new(), line: 0 },
        });
    }
    m.functions.iter_mut().find(|f| f.sig.name == name).expect("just made")
}

/// Every `main` into the first one, every `config` into the first one (and
/// every `InitCustomTriggers` of an `//! inject main`).
fn merge_entries(m: &mut Module) {
    // `InitCustomTriggers`: the `main`s an `//! inject main` took the place of.
    for name in ["main", "config", "InitCustomTriggers"] {
        let parts: Vec<usize> = (0..m.functions.len()).filter(|&i| m.functions[i].sig.name == name && m.functions[i].sig.params.is_empty() && m.functions[i].sig.returns.is_none()).collect();
        let Some((&first, rest)) = parts.split_first() else { continue };
        let mut taken: HashSet<String> = HashSet::new();
        locals_of(&m.functions[first].body, &mut |n| {
            taken.insert(n.to_string());
        });
        let mut body = std::mem::take(&mut m.functions[first].body);
        for (k, &i) in rest.iter().enumerate() {
            let mut part = m.functions[i].body.clone();
            let mut renames = HashMap::new();
            locals_of(&part, &mut |n| {
                if taken.contains(n) {
                    let mut new = format!("{n}__{}", k + 2);
                    while taken.contains(&new) {
                        new.push('_');
                    }
                    renames.insert(n.to_string(), new);
                }
            });
            if !renames.is_empty() {
                rename(&mut part, &renames);
            }
            locals_of(&part, &mut |n| {
                taken.insert(n.to_string());
            });
            body.extend(part);
        }
        m.functions[first].body = body;
        let rest: HashSet<usize> = rest.iter().copied().collect();
        let mut i = 0;
        m.functions.retain(|_| {
            i += 1;
            !rest.contains(&(i - 1))
        });
    }
}

/// The game's names a variable can't take (the primitive types) or
/// mustn't, for the game's sake (`alias`).
const KEPT_NAMES: &[&str] = &["integer", "real", "boolean", "string", "code", "handle", "nothing", "alias"];

/// Every parameter and local named as a global variable, a function, a
/// native or a type (`m`'s, the game's `game` functions) renamed
/// (`x__l`): jass-vm lets a name be hidden anywhere, the game only a
/// global variable's, and a build that moves code (inlining) mustn't have
/// a local take a global's place.
fn unshadow(m: &mut Module, game: &[Signature]) {
    let mut taken: HashSet<String> = KEPT_NAMES.iter().map(|s| s.to_string()).collect();
    taken.extend(m.globals.iter().map(|g| g.name.clone()));
    taken.extend(m.functions.iter().map(|f| f.sig.name.clone()));
    taken.extend(m.natives.iter().map(|n| n.sig.name.clone()));
    taken.extend(m.types.iter().map(|t| t.name.clone()));
    taken.extend(game.iter().map(|s| s.name.clone()));
    // The game's types the code names (`unit` of `unit u`).
    taken.extend(m.globals.iter().map(|g| g.ty.clone()));
    for f in &m.functions {
        taken.extend(f.sig.params.iter().map(|p| p.ty.clone()));
        taken.extend(f.sig.returns.clone());
        locals_typed(&f.body, &mut |t| {
            taken.insert(t.to_string());
        });
    }
    for f in &mut m.functions {
        let mut own: HashSet<String> = f.sig.params.iter().map(|p| p.name.clone()).collect();
        locals_of(&f.body, &mut |n| {
            own.insert(n.to_string());
        });
        let mut renames: HashMap<String, String> = HashMap::new();
        for n in own.iter().filter(|n| taken.contains(*n)) {
            let mut new = format!("{n}__l");
            while taken.contains(&new) || own.contains(&new) {
                new.push('_');
            }
            renames.insert(n.clone(), new);
        }
        if renames.is_empty() {
            continue;
        }
        for p in &mut f.sig.params {
            if let Some(t) = renames.get(&p.name) {
                p.name = t.clone();
            }
        }
        rename(&mut f.body, &renames);
    }
}

/// Calls `f` with the type of every local declared in `body`.
fn locals_typed(body: &[Stmt], f: &mut impl FnMut(&str)) {
    for s in body {
        match s {
            Stmt::Local { ty, .. } => f(ty),
            Stmt::If { branches, otherwise, .. } => {
                branches.iter().for_each(|(_, b)| locals_typed(b, f));
                if let Some(b) = otherwise {
                    locals_typed(b, f);
                }
            }
            Stmt::Loop { body, .. } => locals_typed(body, f),
            Stmt::Debug { stmt, .. } => locals_typed(std::slice::from_ref(stmt), f),
            _ => {}
        }
    }
}

/// Calls `f` with the name of every local declared in `body`.
fn locals_of(body: &[Stmt], f: &mut impl FnMut(&str)) {
    for s in body {
        match s {
            Stmt::Local { name, .. } => f(name),
            Stmt::If { branches, otherwise, .. } => {
                branches.iter().for_each(|(_, b)| locals_of(b, f));
                if let Some(b) = otherwise {
                    locals_of(b, f);
                }
            }
            Stmt::Loop { body, .. } => locals_of(body, f),
            _ => {}
        }
    }
}

/// Renames variables in `body` (locals declared, set and read).
fn rename(body: &mut [Stmt], to: &HashMap<String, String>) {
    fn expr(e: &mut Expr, to: &HashMap<String, String>) {
        match e {
            Expr::Var(n) => {
                if let Some(t) = to.get(n) {
                    *n = t.clone();
                }
            }
            Expr::Index(n, i) => {
                if let Some(t) = to.get(n) {
                    *n = t.clone();
                }
                expr(i, to);
            }
            Expr::Call(c) => c.args.iter_mut().for_each(|a| expr(a, to)),
            Expr::Unary(_, x) => expr(x, to),
            Expr::Binary(a, _, b) => {
                expr(a, to);
                expr(b, to);
            }
            other => other.children_mut().into_iter().for_each(|x| expr(x, to)),
        }
    }
    for s in body {
        match s {
            Stmt::Local { name, init, .. } => {
                if let Some(t) = to.get(name) {
                    *name = t.clone();
                }
                init.iter_mut().for_each(|e| expr(e, to));
            }
            Stmt::Set { name, index, value, .. } => {
                if let Some(t) = to.get(name) {
                    *name = t.clone();
                }
                index.iter_mut().for_each(|e| expr(e, to));
                expr(value, to);
            }
            Stmt::Call { call, .. } => call.args.iter_mut().for_each(|a| expr(a, to)),
            Stmt::If { branches, otherwise, .. } => {
                for (c, b) in branches.iter_mut() {
                    expr(c, to);
                    rename(b, to);
                }
                if let Some(b) = otherwise {
                    rename(b, to);
                }
            }
            Stmt::Loop { body, .. } => rename(body, to),
            Stmt::ExitWhen { cond, .. } => expr(cond, to),
            Stmt::Return { value, .. } => value.iter_mut().for_each(|e| expr(e, to)),
            Stmt::Debug { stmt, .. } => rename(std::slice::from_mut(stmt), to),
            other => {
                let (es, bs) = other.oop_parts_mut();
                es.into_iter().for_each(|e| expr(e, to));
                bs.into_iter().for_each(|b| rename(b, to));
            }
        }
    }
}

/// The variables an expression reads.
fn read_vars(e: &Expr, out: &mut Vec<String>) {
    let mut f = |e: &Expr| match e {
        Expr::Var(n) | Expr::Index(n, _) => out.push(n.clone()),
        _ => {}
    };
    each_expr(&[Stmt::Return { value: Some(e.clone()), line: 0 }], &mut f);
}

/// Sorts the globals so that each comes after those its initial value
/// reads, and takes out the initial values that call the module's
/// functions: the statements that set them, for the start of `main`.
fn order_globals(m: &mut Module, errors: &mut Vec<Error>) -> Vec<Stmt> {
    let functions: HashSet<&str> = m.functions.iter().map(|f| f.sig.name.as_str()).collect();
    let mut deferred = Vec::new();
    for g in &mut m.globals {
        let Some(init) = &g.init else { continue };
        let calls = called_in(init);
        let Some(f) = calls.iter().find(|c| functions.contains(c.as_str())) else { continue };
        if g.constant {
            errors.push(Error {
                origin: g.origin.clone(),
                message: format!("the constant '{}' is set by calling '{f}', a function of the map's code, which the game reads after the globals: set it without calling one, or make it a variable", g.name),
            });
            continue;
        }
        let init = g.init.take().expect("checked");
        deferred.push(Stmt::Set { name: g.name.clone(), index: None, value: init, line: g.origin.line });
    }
    // After what each reads, in their order otherwise.
    let index: HashMap<String, usize> = m.globals.iter().enumerate().map(|(i, g)| (g.name.clone(), i)).collect();
    let deps: Vec<Vec<usize>> = m
        .globals
        .iter()
        .map(|g| {
            let mut vars = Vec::new();
            if let Some(e) = &g.init {
                read_vars(e, &mut vars);
            }
            vars.iter().filter_map(|v| index.get(v).copied()).collect()
        })
        .collect();
    let mut state = vec![0u8; m.globals.len()];
    let mut order = Vec::new();
    fn visit(i: usize, deps: &[Vec<usize>], state: &mut [u8], order: &mut Vec<usize>, cycle: &mut Option<usize>) {
        match state[i] {
            2 => return,
            1 => {
                *cycle = Some(i);
                return;
            }
            _ => {}
        }
        state[i] = 1;
        for &d in &deps[i] {
            visit(d, deps, state, order, cycle);
        }
        state[i] = 2;
        order.push(i);
    }
    let mut cycle = None;
    for i in 0..m.globals.len() {
        visit(i, &deps, &mut state, &mut order, &mut cycle);
    }
    if let Some(i) = cycle {
        let g = &m.globals[i];
        errors.push(Error { origin: g.origin.clone(), message: format!("the initial value of '{}' reads itself, through other globals", g.name) });
    }
    let old = std::mem::take(&mut m.globals);
    let mut slots: Vec<Option<Global>> = old.into_iter().map(Some).collect();
    m.globals = order.into_iter().filter_map(|i| slots[i].take()).collect();
    deferred
}

/// The functions' order: each after those it calls or names as code,
/// `config` and `main` last; within a cycle, as written.
fn sort_functions(m: &Module) -> Vec<usize> {
    let n = m.functions.len();
    let index: HashMap<&str, usize> = m.functions.iter().enumerate().map(|(i, f)| (f.sig.name.as_str(), i)).collect();
    let edges: Vec<Vec<usize>> = m
        .functions
        .iter()
        .map(|f| {
            let mut out: Vec<usize> = called(&f.body).iter().filter_map(|c| index.get(c.as_str()).copied()).collect();
            out.dedup();
            out
        })
        .collect();
    // Tarjan's strongly connected components: each comes out after every
    // component it reaches, so callees first.
    struct T<'a> {
        edges: &'a [Vec<usize>],
        index: Vec<Option<usize>>,
        low: Vec<usize>,
        on: Vec<bool>,
        stack: Vec<usize>,
        next: usize,
        out: Vec<Vec<usize>>,
    }
    impl T<'_> {
        fn visit(&mut self, v: usize) {
            self.index[v] = Some(self.next);
            self.low[v] = self.next;
            self.next += 1;
            self.stack.push(v);
            self.on[v] = true;
            for k in 0..self.edges[v].len() {
                let w = self.edges[v][k];
                match self.index[w] {
                    None => {
                        self.visit(w);
                        self.low[v] = self.low[v].min(self.low[w]);
                    }
                    Some(iw) if self.on[w] => self.low[v] = self.low[v].min(iw),
                    Some(_) => {}
                }
            }
            if Some(self.low[v]) == self.index[v] {
                let mut c = Vec::new();
                loop {
                    let w = self.stack.pop().expect("on the stack");
                    self.on[w] = false;
                    c.push(w);
                    if w == v {
                        break;
                    }
                }
                c.sort();
                self.out.push(c);
            }
        }
    }
    let mut t = T { edges: &edges, index: vec![None; n], low: vec![0; n], on: vec![false; n], stack: Vec::new(), next: 0, out: Vec::new() };
    for v in 0..n {
        if t.index[v].is_none() {
            t.visit(v);
        }
    }
    let mut order: Vec<usize> = t.out.into_iter().flatten().collect();
    // The entry points last: the game calls them.
    for name in ["config", "main"] {
        if let Some(p) = order.iter().position(|&i| m.functions[i].sig.name == name && is_entry(&m.functions[i])) {
            let i = order.remove(p);
            order.push(i);
        }
    }
    order
}

/// Every call (or code value) of a function below the caller goes
/// through that function's trigger (see the module docs): the functions
/// with what that takes added, and the globals it needs.
///
/// `explicit_only` (AngelScript's, which calls a function wherever it is):
/// only lowering's `.evaluate` and `.execute` go through triggers.
fn evaluate_forward_calls(functions: Vec<Function>, explicit_only: bool) -> (Vec<Function>, Vec<Global>) {
    let at: HashMap<String, usize> = functions.iter().enumerate().map(|(i, f)| (f.sig.name.clone(), i)).collect();
    let mut forward: Vec<usize> = Vec::new();
    // Run in a thread of their own (`wcb__exec_F`, `.execute`).
    let mut executed: Vec<usize> = Vec::new();
    for (i, f) in functions.iter().enumerate() {
        for c in called(&f.body) {
            // Called through the trigger wherever they are (lowering's
            // `.evaluate`, `.execute`).
            let (through, exec) = match (c.strip_prefix(&format!("{PREFIX}call_")), c.strip_prefix(&format!("{PREFIX}exec_"))) {
                (Some(n), _) => (at.get(n).copied(), false),
                (_, Some(n)) => (at.get(n).copied(), true),
                _ => (None, false),
            };
            if let Some(j) = through {
                if !forward.contains(&j) {
                    forward.push(j);
                }
                if exec && !executed.contains(&j) {
                    executed.push(j);
                }
                continue;
            }
            if let Some(&j) = at.get(&c)
                && !explicit_only
                && j > i
                && !forward.contains(&j)
            {
                forward.push(j);
            }
        }
    }
    if forward.is_empty() {
        return (functions, Vec::new());
    }
    forward.sort();
    let names: HashMap<String, String> = forward.iter().map(|&j| (functions[j].sig.name.clone(), format!("{PREFIX}call_{}", functions[j].sig.name))).collect();
    let mut globals = Vec::new();
    let mut callers = Vec::new();
    let mut thunks: HashMap<usize, Function> = HashMap::new();
    let mut actions: HashMap<usize, Function> = HashMap::new();
    let mut setup = Vec::new();
    let origin = |f: &Function| f.origin.clone();
    for &j in &forward {
        let f = &functions[j];
        let name = &f.sig.name;
        let trig = format!("{PREFIX}trig_{name}");
        let arg = |k: usize| format!("{PREFIX}arg_{name}_{k}");
        let ret = format!("{PREFIX}ret_{name}");
        globals.push(Global { name: trig.clone(), ty: "trigger".into(), array: false, size: None, dims: None, constant: false, init: None, owner: Owner::default(), origin: origin(f) });
        for (k, p) in f.sig.params.iter().enumerate() {
            globals.push(Global { name: arg(k), ty: p.ty.clone(), array: false, size: None, dims: None, constant: false, init: None, owner: Owner::default(), origin: origin(f) });
        }
        if let Some(r) = &f.sig.returns {
            globals.push(Global { name: ret.clone(), ty: r.clone(), array: false, size: None, dims: None, constant: false, init: None, owner: Owner::default(), origin: origin(f) });
        }
        // Above every function: the arguments into the globals, the
        // trigger evaluated, what it returned.
        let mut body: Vec<Stmt> = f
            .sig
            .params
            .iter()
            .enumerate()
            .map(|(k, p)| Stmt::Set { name: arg(k), index: None, value: Expr::Var(p.name.clone()), line: 0 })
            .collect();
        body.push(Stmt::Call { call: Call { name: "TriggerEvaluate".into(), args: vec![Expr::Var(trig.clone())] }, line: 0 });
        if f.sig.returns.is_some() {
            body.push(Stmt::Return { value: Some(Expr::Var(ret.clone())), line: 0 });
        }
        callers.push(Function {
            sig: Signature { name: names[name].clone(), params: f.sig.params.clone(), returns: f.sig.returns.clone(), constant: false },
            body,
            owner: Owner::default(),
            origin: origin(f),
        });
        // `.execute`: the arguments into the globals, the trigger's action
        // run (a thread of its own, which reads them before it can wait).
        if executed.contains(&j) {
            let mut body: Vec<Stmt> = f.sig.params.iter().enumerate().map(|(k, p)| Stmt::Set { name: arg(k), index: None, value: Expr::Var(p.name.clone()), line: 0 }).collect();
            body.push(Stmt::Call { call: Call { name: "TriggerExecute".into(), args: vec![Expr::Var(trig.clone())] }, line: 0 });
            callers.push(Function {
                sig: Signature { name: format!("{PREFIX}exec_{name}"), params: f.sig.params.clone(), returns: None, constant: false },
                body,
                owner: Owner::default(),
                origin: origin(f),
            });
        }
        // After it: its trigger's condition calls it.
        let call = Call { name: name.clone(), args: (0..f.sig.params.len()).map(|k| Expr::Var(arg(k))).collect() };
        let mut body = vec![match f.sig.returns {
            Some(_) => Stmt::Set { name: ret.clone(), index: None, value: Expr::Call(call), line: 0 },
            None => Stmt::Call { call, line: 0 },
        }];
        let mut action = body.clone();
        body.push(Stmt::Return { value: Some(Expr::Literal("true".into())), line: 0 });
        let thunk = format!("{PREFIX}thunk_{name}");
        thunks.insert(
            j,
            Function {
                sig: Signature { name: thunk.clone(), params: Vec::new(), returns: Some("boolean".into()), constant: false },
                body,
                owner: Owner::default(),
                origin: origin(f),
            },
        );
        let action_name = format!("{PREFIX}action_{name}");
        if executed.contains(&j) {
            // An action keeps nothing it returns.
            if let Some(Stmt::Set { value: Expr::Call(call), .. }) = action.first().cloned() {
                action[0] = Stmt::Call { call, line: 0 };
            }
            actions.insert(j, Function::new(action_name.clone(), action, origin(f)));
        }
        setup.push(Stmt::Set { name: trig.clone(), index: None, value: Expr::Call(Call { name: "CreateTrigger".into(), args: Vec::new() }), line: 0 });
        setup.push(Stmt::Call {
            call: Call {
                name: "TriggerAddCondition".into(),
                args: vec![Expr::Var(trig.clone()), Expr::Call(Call { name: "Condition".into(), args: vec![Expr::Code(thunk)] })],
            },
            line: 0,
        });
        if executed.contains(&j) {
            setup.push(Stmt::call("TriggerAddAction", vec![Expr::Var(trig), Expr::Code(action_name)]));
        }
    }
    // The calls below go through the callers above.
    let mut out = callers;
    for (i, mut f) in functions.into_iter().enumerate() {
        let below: HashMap<String, String> =
            names.iter().filter(|(n, _)| at[n.as_str()] > i).map(|(n, c)| (n.clone(), c.clone())).collect();
        if !below.is_empty() && !explicit_only {
            retarget(&mut f.body, &below);
        }
        if is_entry(&f) {
            let mut body = setup.clone();
            body.append(&mut f.body);
            f.body = body;
        }
        out.push(f);
        if let Some(t) = thunks.remove(&i) {
            out.push(t);
        }
        if let Some(a) = actions.remove(&i) {
            out.push(a);
        }
    }
    // Without a main, one of its own makes them.
    if !out.iter().any(|f| f.sig.name == "main" && is_entry(f)) {
        out.push(Function {
            sig: Signature { name: "main".into(), params: Vec::new(), returns: None, constant: false },
            body: setup,
            owner: Owner::default(),
            origin: Origin { file: String::new(), line: 0 },
        });
    }
    (out, globals)
}

/// Calls and code values of the functions `to` names, made of the ones
/// it names for them.
fn retarget(body: &mut [Stmt], to: &HashMap<String, String>) {
    fn expr(e: &mut Expr, to: &HashMap<String, String>) {
        match e {
            Expr::Call(c) => {
                if let Some(t) = to.get(&c.name) {
                    c.name = t.clone();
                }
                c.args.iter_mut().for_each(|a| expr(a, to));
            }
            Expr::Code(n) => {
                if let Some(t) = to.get(n) {
                    *n = t.clone();
                }
            }
            Expr::Index(_, i) => expr(i, to),
            Expr::Unary(_, x) => expr(x, to),
            Expr::Binary(a, _, b) => {
                expr(a, to);
                expr(b, to);
            }
            other => other.children_mut().into_iter().for_each(|x| expr(x, to)),
        }
    }
    for s in body {
        match s {
            Stmt::Local { init, .. } => init.iter_mut().for_each(|e| expr(e, to)),
            Stmt::Set { index, value, .. } => {
                index.iter_mut().for_each(|e| expr(e, to));
                expr(value, to);
            }
            Stmt::Call { call, .. } => {
                if let Some(t) = to.get(&call.name) {
                    call.name = t.clone();
                }
                call.args.iter_mut().for_each(|a| expr(a, to));
            }
            Stmt::If { branches, otherwise, .. } => {
                for (c, b) in branches.iter_mut() {
                    expr(c, to);
                    retarget(b, to);
                }
                if let Some(b) = otherwise {
                    retarget(b, to);
                }
            }
            Stmt::Loop { body, .. } => retarget(body, to),
            Stmt::ExitWhen { cond, .. } => expr(cond, to),
            Stmt::Return { value, .. } => value.iter_mut().for_each(|e| expr(e, to)),
            Stmt::Debug { stmt, .. } => retarget(std::slice::from_mut(stmt), to),
            other => {
                let (es, bs) = other.oop_parts_mut();
                es.into_iter().for_each(|e| expr(e, to));
                bs.into_iter().for_each(|b| retarget(b, to));
            }
        }
    }
}

/// `f` with its locals at its top: those declared before its first other
/// statement stay as they are; any other is declared at the top and set
/// where it was (or, without a value, only declared).
fn hoist_locals(mut f: Function) -> Function {
    let lead = f.body.iter().take_while(|s| matches!(s, Stmt::Local { .. })).count();
    let mut top: Vec<Stmt> = f.body.drain(..lead).collect();
    // A name declared again (cJass's blocks, each its own): of the same
    // type, the one there is; of another, a name of its own for the rest
    // of its block (`cam__2`), as AdicHelper's `cjlocgn_` names are.
    fn lift(mut body: Vec<Stmt>, top: &mut Vec<Stmt>, params: &[(String, String)]) -> Vec<Stmt> {
        let mut out = Vec::new();
        let mut k = 0;
        while k < body.len() {
            let s = body[k].clone();
            k += 1;
            match s {
                Stmt::Local { ty, mut name, array, init, line } => {
                    // A parameter of the name is one declared too.
                    let had = top
                        .iter()
                        .find_map(|t| match t {
                            Stmt::Local { ty: t2, name: n2, array: a2, .. } if *n2 == name => Some((t2.clone(), *a2)),
                            _ => None,
                        })
                        .or_else(|| params.iter().find(|(n, _)| *n == name).map(|(_, t)| (t.clone(), false)));
                    match had {
                        Some((t2, a2)) if t2 == ty && a2 == array => {}
                        Some(_) => {
                            let mut n = 2;
                            while top.iter().any(|t| matches!(t, Stmt::Local { name: x, .. } if *x == format!("{name}__{n}"))) || params.iter().any(|(x, _)| *x == format!("{name}__{n}")) {
                                n += 1;
                            }
                            let new = format!("{name}__{n}");
                            let to: HashMap<String, String> = [(name.clone(), new.clone())].into_iter().collect();
                            crate::uglify::rename_locals_in(&mut body[k..], &to);
                            name = new;
                            top.push(Stmt::Local { ty, name: name.clone(), array, init: None, line });
                        }
                        None => top.push(Stmt::Local { ty, name: name.clone(), array, init: None, line }),
                    }
                    if let Some(value) = init {
                        out.push(Stmt::Set { name, index: None, value, line });
                    }
                }
                Stmt::If { branches, otherwise, line } => out.push(Stmt::If {
                    branches: branches.into_iter().map(|(c, b)| (c, lift(b, top, params))).collect(),
                    otherwise: otherwise.map(|b| lift(b, top, params)),
                    line,
                }),
                Stmt::Loop { body, line } => out.push(Stmt::Loop { body: lift(body, top, params), line }),
                other => out.push(other),
            }
        }
        out
    }
    let rest = std::mem::take(&mut f.body);
    let params: Vec<(String, String)> = f.sig.params.iter().map(|p| (p.name.clone(), p.ty.clone())).collect();
    let rest = lift(rest, &mut top, &params);
    top.extend(rest);
    f.body = top;
    f
}

// ------------------------------------------------------------- printing

/// The game's JASS of `m` as it is, no build's steps (nothing merged,
/// sorted or lowered): each function's locals at its top, its globals in a
/// `globals` block when it has some. For a piece of code of its own, a
/// trigger's made custom text (Convert to Custom Text).
pub fn print_code(m: &Module) -> String {
    let mut m = m.clone();
    m.functions = std::mem::take(&mut m.functions).into_iter().map(hoist_locals).collect();
    let text = print(&m);
    if m.globals.is_empty() && m.types.is_empty() { text.replacen("globals\nendglobals\n", "", 1).trim_start_matches('\n').to_string() } else { text }
}

fn print(m: &Module) -> String {
    let mut out = String::new();
    for t in &m.types {
        let _ = writeln!(out, "type {} extends {}", t.name, t.extends);
    }
    if !m.types.is_empty() {
        out.push('\n');
    }
    // Natives before the globals, as in common.j: a constant's value may
    // be a native's (`ConvertOriginFrameType(0)`).
    for n in &m.natives {
        let constant = if n.sig.constant { "constant " } else { "" };
        let _ = writeln!(out, "{constant}native {}", signature(&n.sig));
    }
    out += "globals\n";
    for g in &m.globals {
        let constant = if g.constant { "constant " } else { "" };
        let array = if g.array { " array" } else { "" };
        let _ = write!(out, "    {constant}{}{array} {}", g.ty, g.name);
        if let Some(e) = &g.init {
            let _ = write!(out, " = {}", expr(e, 0));
        }
        out.push('\n');
    }
    out += "endglobals\n";
    for f in &m.functions {
        out.push('\n');
        let constant = if f.sig.constant { "constant " } else { "" };
        let _ = writeln!(out, "{constant}function {}", signature(&f.sig));
        statements(&f.body, 1, &mut out);
        out += "endfunction\n";
    }
    out
}

fn signature(s: &Signature) -> String {
    let takes = if s.params.is_empty() {
        "nothing".to_string()
    } else {
        s.params.iter().map(|p| format!("{} {}", p.ty, p.name)).collect::<Vec<_>>().join(", ")
    };
    format!("{} takes {takes} returns {}", s.name, s.returns.as_deref().unwrap_or("nothing"))
}

fn statements(body: &[Stmt], depth: usize, out: &mut String) {
    for s in body {
        statement(s, depth, out);
    }
}

fn call(c: &Call) -> String {
    format!("{}({})", c.name, c.args.iter().map(|a| expr(a, 0)).collect::<Vec<_>>().join(", "))
}

fn statement(s: &Stmt, depth: usize, out: &mut String) {
    let pad = "    ".repeat(depth);
    match s {
        Stmt::Local { ty, name, array, init, .. } => {
            let array = if *array { " array" } else { "" };
            let _ = write!(out, "{pad}local {ty}{array} {name}");
            if let Some(e) = init {
                let _ = write!(out, " = {}", expr(e, 0));
            }
            out.push('\n');
        }
        Stmt::Set { name, index, value, .. } => {
            let index = index.as_ref().map_or(String::new(), |i| format!("[{}]", expr(i, 0)));
            let _ = writeln!(out, "{pad}set {name}{index} = {}", expr(value, 0));
        }
        Stmt::Call { call: c, .. } => {
            let _ = writeln!(out, "{pad}call {}", call(c));
        }
        Stmt::If { branches, otherwise, .. } => {
            for (i, (c, b)) in branches.iter().enumerate() {
                let word = if i == 0 { "if" } else { "elseif" };
                let _ = writeln!(out, "{pad}{word} {} then", expr(c, 0));
                statements(b, depth + 1, out);
            }
            if let Some(b) = otherwise {
                let _ = writeln!(out, "{pad}else");
                statements(b, depth + 1, out);
            }
            let _ = writeln!(out, "{pad}endif");
        }
        Stmt::Loop { body, .. } => {
            let _ = writeln!(out, "{pad}loop");
            statements(body, depth + 1, out);
            let _ = writeln!(out, "{pad}endloop");
        }
        Stmt::ExitWhen { cond, .. } => {
            let _ = writeln!(out, "{pad}exitwhen {}", expr(cond, 0));
        }
        Stmt::Return { value, .. } => match value {
            Some(v) => {
                let _ = writeln!(out, "{pad}return {}", expr(v, 0));
            }
            None => {
                let _ = writeln!(out, "{pad}return");
            }
        },
        Stmt::Debug { stmt, .. } => {
            let mut inner = String::new();
            statement(stmt, depth, &mut inner);
            let _ = write!(out, "{pad}debug {}", inner.trim_start());
        }
        Stmt::SetMember { .. } | Stmt::SetElement { .. } | Stmt::CallMethod { .. } | Stmt::StaticIf { .. } => unreachable!("not lowered: build checks Module::not_lowered"),
    }
}

/// How tightly an operator binds, as the game reads JASS (`and` looser
/// than `or`).
fn precedence(op: BinOp) -> u8 {
    match op {
        BinOp::And => 1,
        BinOp::Or => 2,
        BinOp::Eq | BinOp::NotEq => 3,
        BinOp::Gt | BinOp::Lt | BinOp::GtEq | BinOp::LtEq => 4,
        BinOp::Add | BinOp::Sub => 5,
        BinOp::Mul | BinOp::Div | BinOp::Mod => 6,
    }
}

const UNARY: u8 = 7;

/// `e`, in parentheses when it binds looser than `min`.
fn expr(e: &Expr, min: u8) -> String {
    let (text, p) = match e {
        Expr::Literal(t) => (t.clone(), 8),
        Expr::Var(n) => (n.clone(), 8),
        Expr::Index(n, i) => (format!("{n}[{}]", expr(i, 0)), 8),
        Expr::Call(c) => (call(c), 8),
        Expr::Code(n) => (format!("function {n}"), 8),
        Expr::Member(..) | Expr::Method(_) | Expr::Element(..) => unreachable!("not lowered: build checks Module::not_lowered"),
        Expr::Unary(op, x) => {
            let inner = expr(x, UNARY);
            let text = match op {
                UnaryOp::Not => format!("not {inner}"),
                // `- -x` reads as two signs, never as a comment.
                UnaryOp::Neg if inner.starts_with('-') => format!("- {inner}"),
                UnaryOp::Neg => format!("-{inner}"),
                UnaryOp::Plus => format!("+{inner}"),
            };
            (text, UNARY)
        }
        Expr::Binary(a, op, b) => {
            let p = precedence(*op);
            let sign = match op {
                BinOp::Add => "+",
                BinOp::Sub => "-",
                BinOp::Mul => "*",
                BinOp::Div => "/",
                BinOp::Eq => "==",
                BinOp::NotEq => "!=",
                BinOp::Gt => ">",
                BinOp::Lt => "<",
                BinOp::GtEq => ">=",
                BinOp::LtEq => "<=",
                BinOp::And => "and",
                BinOp::Mod => unreachable!("not lowered: build checks Module::not_lowered"),
                BinOp::Or => "or",
            };
            // Left to right: the right side binds tighter.
            (format!("{} {sign} {}", expr(a, p), expr(b, p + 1)), p)
        }
    };
    if p < min { format!("({text})") } else { text }
}

#[cfg(test)]
#[path = "jass.test.rs"]
mod tests;
