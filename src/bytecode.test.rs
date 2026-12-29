use crate::from_jass::{Source, module, module_as};
use jass_vm::vm::{Host, IEEE, Outcome, Program, Stop, Value, Vm, saved};
use std::rc::Rc;

const COMMON: &str = "
type agent extends handle
type unit extends agent
native Print takes string s returns nothing
native I2S takes integer i returns string
native R2S takes real r returns string
native Sleep takes real s returns nothing
native ExecuteFunc takes string name returns nothing
";

const BLIZZARD: &str = "
globals
    integer bj_count = 3
endglobals
function TwiceBJ takes integer i returns integer
    return i * 2
endfunction
function ModuloInteger takes integer dividend, integer divisor returns integer
    local integer modulus = dividend - (dividend / divisor) * divisor
    if (modulus < 0) then
        set modulus = modulus + divisor
    endif
    return modulus
endfunction
";

#[derive(Default)]
struct Mock {
    printed: Vec<String>,
    /// Threads `ExecuteFunc` ran that wait.
    waiting: Vec<jass_vm::vm::Thread>,
    held: Vec<(u32, bool)>,
    next: u32,
}

impl Host for Mock {
    fn native(&mut self, vm: &Vm, n: u32, args: Vec<Value>) -> Result<Value, Stop> {
        let name = vm.program.natives[n as usize].name.clone();
        Ok(match (name.as_str(), &args[..]) {
            ("Print", [Value::Str(s)]) => {
                self.printed.push(s.as_deref().map_or("(null)".into(), |b| String::from_utf8_lossy(b).into_owned()));
                Value::Unset
            }
            ("I2S", [Value::Int(i)]) => Value::Str(Some(i.to_string().as_bytes().into())),
            ("R2S", [Value::Real(r)]) => Value::Str(Some(format!("{:.1}", f32::from_bits(*r)).as_bytes().into())),
            ("Sleep", _) => return Err(Stop::Sleep(Value::Unset)),
            ("R2I", [Value::Real(r)]) => Value::Int(f32::from_bits(*r) as i32),
            ("CreateUnit", [Value::Int(_)]) => {
                self.next += 1;
                Value::Handle(0x100000 + self.next)
            }
            ("Wait", _) => return Err(Stop::Sleep(Value::Bool(true))),
            ("Each", [Value::Code(Some(f))]) => {
                for _ in 0..2 {
                    let mut t = vm.thread(*f, Vec::new(), self);
                    assert_eq!(vm.run(&mut t, self, 1000), Outcome::Done(Value::Unset));
                }
                Value::Unset
            }
            ("Stop", _) => return Err(Stop::Abort),
            (n, a) => panic!("{n}{a:?}"),
        })
    }

    /// As the game: run till it ends or waits (then kept, going on later).
    fn execute(&mut self, vm: &Vm, f: u32) -> Result<(), Stop> {
        let mut t = vm.thread(f, Vec::new(), self);
        match vm.run(&mut t, self, 100000) {
            Outcome::Done(_) => {}
            Outcome::Slept => self.waiting.push(t),
            o => panic!("{o:?}"),
        }
        Ok(())
    }

    fn handle(&mut self, id: u32, hold: bool) {
        self.held.push((id, hold));
    }
}

/// The program of vJASS `text`, or why it can't be made.
fn compiled(text: &str) -> Result<Program, Vec<crate::ir::Error>> {
    sized(text, crate::jass::ARRAY_SIZE)
}

/// [`compiled`], the arrays of `size` elements.
fn sized(text: &str, size: i64) -> Result<Program, Vec<crate::ir::Error>> {
    let m = module(&[Source { name: "t.j", text }])?;
    let common = module_as(&[Source { name: "common.j", text: COMMON }], jass_rs::Dialect::JassVm).unwrap();
    let blizzard = module_as(&[Source { name: "Blizzard.j", text: BLIZZARD }], jass_rs::Dialect::JassVm).unwrap();
    let game = crate::from_jass::signatures(COMMON).into_iter().chain(crate::from_jass::signatures(BLIZZARD)).collect::<Vec<_>>();
    super::compiled(&m, &game, &common, &blizzard, size)
}

/// The program of vJASS `text`.
fn program(text: &str) -> Program {
    let p = compiled(text).unwrap_or_else(|e| panic!("{e:?}"));
    // Written and read back as the map carries it.
    let bytes = p.write();
    let q = Program::read(&bytes).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(q.write(), bytes);
    q
}

/// The globals, then `main`: what it printed.
fn printed(text: &str) -> Vec<String> {
    run(program(text))
}

fn run(p: Program) -> Vec<String> {
    let vm = Vm::new(Rc::new(p), IEEE);
    let mut host = Mock::default();
    let mut t = vm.thread(vm.program.init, Vec::new(), &mut host);
    assert_eq!(vm.run(&mut t, &mut host, 100000), Outcome::Done(Value::Unset));
    let mut t = vm.thread(vm.program.function("main").unwrap(), Vec::new(), &mut host);
    assert_eq!(vm.run(&mut t, &mut host, 100000), Outcome::Done(Value::Unset));
    // Those waiting, woken.
    while !host.waiting.is_empty() {
        for mut t in std::mem::take(&mut host.waiting) {
            if vm.run(&mut t, &mut host, 100000) == Outcome::Slept {
                host.waiting.push(t);
            }
        }
    }
    host.printed
}

/// The arrays' elements: the game's 8192, an array declared with more its
/// own, `[build] array_size=` all of them (the locals' and instances' too).
#[test]
fn arrays_have_the_elements_the_build_says() {
    let text = r#"
globals
    integer array plain
    integer array big[20000]
endglobals
struct S
    integer array of[100]
endstruct
function main takes nothing returns nothing
    local integer array l
    local S s = S.create()
    set plain[8191] = 1
    set plain[8192] = 2
    set plain[32767] = 3
    set plain[32768] = 4
    set big[19999] = 5
    set l[9000] = 6
    set s.of[9000] = 7
    call Print(I2S(plain[8191]) + I2S(plain[8192]) + I2S(plain[32767]) + I2S(plain[32768]) + I2S(big[19999]) + I2S(l[9000]) + I2S(s.of[9000]))
endfunction
"#;
    let run = |size: i64| run(Program::read(&sized(text, size).unwrap_or_else(|e| panic!("{e:?}")).write()).unwrap());
    assert_eq!(run(8192), ["1000500"]);
    assert_eq!(run(32768), ["1230567"]);
    let long = |size: i64| sized("struct S\n    integer array of[10000]\nendstruct\nfunction main takes nothing returns nothing\n    local S s = S.create()\nendfunction\n", size).err().map(|e| e[0].message.clone());
    assert_eq!(long(8192).as_deref(), Some("S.of[10000]: an instance's array has at most 8192 elements ([build] array_size=)"));
    assert_eq!(long(32768), None);
}

/// A child's own `create`, allocating by its parent's: a child, its
/// parent's `create` run on it.
#[test]
fn a_childs_create_allocates_by_its_parents() {
    let out = printed(
        r#"
struct Icon
    real size = 2.0
    string name
    static method create takes string name, real size returns thistype
        local thistype this = thistype.allocate()
        set .name = name
        set .size = size
        return this
    endmethod
    stub method title takes nothing returns string
        return "icon"
    endmethod
endstruct
struct Titled extends Icon
    string text = "t"
    static method create takes string name returns thistype
        local thistype this = thistype.allocate(name, 3)
        set .text = .text + name
        return this
    endmethod
    method title takes nothing returns string
        return .text + " " + R2S(.size)
    endmethod
endstruct
struct Last extends Titled
    static method create takes nothing returns thistype
        return thistype.allocate("z")
    endmethod
endstruct
function main takes nothing returns nothing
    local Icon a = Icon.create("a", 1)
    local Icon b = Titled.create("b")
    local Icon c = Last.create()
    call Print(a.title() + " " + b.title() + " " + c.title() + " " + c.name)
endfunction
"#,
    );
    assert_eq!(out, ["icon tb 3.0 tz 3.0 z"]);
}

#[test]
fn structs_are_objects() {
    let out = printed(
        r#"
interface Shape
    method area takes nothing returns real defaults 0.0
    method name takes nothing returns string
endinterface
struct Square extends Shape
    real side = 2.0
    static integer made = 0
    method area takes nothing returns real
        return side * side
    endmethod
    method name takes nothing returns string
        return "square"
    endmethod
    static method make takes real s returns thistype
        local thistype q = thistype.allocate()
        set q.side = s
        set made = made + 1
        return q
    endmethod
    method onDestroy takes nothing returns nothing
        set made = made - 1
        call Print("square gone")
    endmethod
endstruct
struct Dot extends Shape
    method name takes nothing returns string
        return "dot"
    endmethod
endstruct
struct Node
    Node next
    integer v = 5
    integer array marks[4]
    stub method name takes nothing returns string
        return "node"
    endmethod
    method onDestroy takes nothing returns nothing
        call Print("node gone")
    endmethod
endstruct
struct Leaf extends Node
    method name takes nothing returns string
        return "leaf/" + super.name()
    endmethod
    method onDestroy takes nothing returns nothing
        call Print("leaf gone")
    endmethod
endstruct
function main takes nothing returns nothing
    local Shape s = Square.make(3.0)
    local Shape d = Dot.create()
    local Node n = Leaf.create()
    local Node m = Node.create()
    local integer i = n
    call Print(R2S(s.area()) + " " + s.name() + " " + R2S(d.area()) + " " + d.name())
    call Print(n.name() + " " + m.name() + " " + I2S(n.v) + " " + I2S(i) + " " + I2S(m))
    set n.next = Node(i)
    set n.marks[2] = 7
    call Print(I2S(n.next.marks[2]) + " " + I2S(Square.made) + " " + I2S(TwiceBJ(bj_count)))
    if n.getType() == Leaf.typeid and m.getType() == Node.typeid and s.getType() == Square.typeid then
        call Print("types")
    endif
    if n.next == n then
        call Print("same")
    endif
    call s.destroy()
    call n.destroy()
    call Print(I2S(Square.made))
    // A number given back given again.
    set m = Node.create()
    call Print(I2S(m))
endfunction
"#,
    );
    assert_eq!(out, ["9.0 square 0.0 dot", "leaf/node node 5 1 2", "7 1 6", "types", "same", "square gone", "leaf gone", "node gone", "0", "1"]);
}

/// A null object's field is instance 0's (a variable of the struct set to
/// 0, as `thistype(0)`); a method dispatched by its class is an error.
#[test]
fn a_null_objects_stub_method_is_an_error() {
    let vm = Vm::new(
        Rc::new(program(
            "struct A
    integer x
    stub method m takes nothing returns nothing
    endmethod
endstruct
function main takes nothing returns nothing
    local A a = 0
    set a.x = 4
    call Print(I2S(A(0).x))
    call a.m()
endfunction
",
        )),
        IEEE,
    );
    let mut host = Mock::default();
    let mut t = vm.thread(vm.program.function("main").unwrap(), Vec::new(), &mut host);
    assert!(matches!(vm.run(&mut t, &mut host, 1000), Outcome::Fault(jass_vm::vm::Fault::Null { .. })));
    assert_eq!(host.printed, ["4"]);
}

#[test]
fn objects_saved_and_loaded() {
    let text = r#"
struct Cell
    Cell other
    integer v
endstruct
globals
    Cell kept = 0
endglobals
function main takes nothing returns nothing
    local Cell a = Cell.create()
    local Cell b = Cell.create()
    set a.other = b
    set b.other = a
    set b.v = 9
    set kept = b
    call Sleep(1.0)
    call Print(I2S(a.other.v) + " " + I2S(a.other.other) + " " + I2S(kept) + " " + I2S(Cell(2).v))
    if kept.other.other == kept then
        call Print("a cycle")
    endif
endfunction
"#;
    let p = Rc::new(program(text));
    let vm = Vm::new(p.clone(), IEEE);
    let mut host = Mock::default();
    let mut t = vm.thread(vm.program.init, Vec::new(), &mut host);
    assert_eq!(vm.run(&mut t, &mut host, 1000), Outcome::Done(Value::Unset));
    let mut t = vm.thread(vm.program.function("main").unwrap(), Vec::new(), &mut host);
    assert!(matches!(vm.run(&mut t, &mut host, 1000), Outcome::Slept));
    let mut w = Vec::new();
    vm.save(&[&t], &mut w);
    let vm2 = Vm::new(p, IEEE);
    let mut t = vm2.load(&mut saved::Reader(&w)).unwrap().pop().unwrap();
    assert_eq!(vm2.run(&mut t, &mut host, 1000), Outcome::Done(Value::Unset));
    assert_eq!(host.printed, ["9 1 2 9", "a cycle"]);
}

#[test]
fn zinc_runs_as_vjass_does() {
    let out = printed(
        r#"
//! zinc
library Counts {
    struct Pair {
        integer a, b;
        method sum() -> integer { return this.a + this.b; }
        static method of(integer a, integer b) -> thistype {
            thistype p = thistype.allocate();
            p.a = a; p.b = b;
            return p;
        }
    }
    function onInit() {
        integer i;
        integer total = 0;
        for (1 <= i <= 4) {
            total += Pair.of(i, i * 10).sum();
        }
        Print(I2S(total) + " " + I2S(17 % 5));
    }
}
//! endzinc
function main takes nothing returns nothing
endfunction
"#,
    );
    assert_eq!(out, ["110 2"]);
}

#[test]
fn execute_func_is_a_call_or_an_error() {
    let out = printed(
        r#"
globals
    constant string NAME = "Sa"
endglobals
function Say takes nothing returns nothing
    call Print("said")
    call Sleep(0.5)
    call Print("said after its wait")
endfunction
function Other takes nothing returns nothing
    call Print("other")
endfunction
function main takes nothing returns nothing
    local code c = function Other
    call ExecuteFunc(NAME + "y")
    call Print("main goes on")
    call ExecuteCode(c)
    set c = null
    call ExecuteCode(c)
endfunction
"#,
    );
    // A thread of its own, as the game's: its caller goes on when it waits;
    // ExecuteCode the same, of a code value (null: nothing).
    assert_eq!(out, ["said", "main goes on", "other", "said after its wait"]);
    let errors = |text: &str| compiled(text).err().unwrap_or_default().into_iter().map(|e| (e.origin.line, e.message)).collect::<Vec<_>>();
    let why = "(wc3-run's VM runs only functions the build knows: give it a name known before the game runs)";
    assert_eq!(
        errors("function F takes integer i returns nothing\nendfunction\nfunction main takes nothing returns nothing\n    local string s = \"F\"\n    call ExecuteFunc(s)\n    call ExecuteFunc(\"F\")\n    call ExecuteFunc(\"G\")\nendfunction\n"),
        [
            (5, format!("ExecuteFunc of a name told only as the game runs: which function it calls can't be worked out {why}")),
            (6, format!("ExecuteFunc(\"F\"): F takes arguments, which ExecuteFunc can't give {why}")),
            (7, format!("ExecuteFunc(\"G\"): there's no function G {why}")),
        ]
    );
}

/// The game's own JASS, as wc3-run compiles a map's `war3map.j`.
mod strict {
    use super::*;
    use jass_vm::vm::Fault;

    const COMMON: &str = r#"
type agent extends handle
type unit extends agent
native Print takes string s returns nothing
native I2S takes integer i returns string
native R2I takes real r returns integer
native CreateUnit takes integer id returns unit
native Sleep takes real s returns nothing
native Wait takes nothing returns boolean
native Each takes code c returns nothing
native Stop takes nothing returns nothing
"#;

    fn program(script: &[u8]) -> Result<Program, String> {
        let p = crate::bytecode::strict(&[("common.j", COMMON.as_bytes()), ("war3map.j", script)])?;
        // Written and read back (verified) as the VM is given it.
        Program::read(&p.write())
    }

    fn vm(script: &str) -> Vm {
        Vm::new(Rc::new(program(script.as_bytes()).unwrap_or_else(|e| panic!("{e}"))), IEEE)
    }

    /// The globals, then `main`: the host and how `main` ended.
    fn run(script: &str) -> (Mock, Outcome) {
        let vm = vm(script);
        let mut host = Mock::default();
        let mut t = vm.thread(vm.program.init, Vec::new(), &mut host);
        assert_eq!(vm.run(&mut t, &mut host, 300000), Outcome::Done(Value::Unset));
        let mut t = vm.thread(vm.program.function("main").unwrap(), Vec::new(), &mut host);
        let r = vm.run(&mut t, &mut host, 300000);
        (host, r)
    }

    fn printed(script: &str) -> Vec<String> {
        let (h, r) = run(script);
        assert_eq!(r, Outcome::Done(Value::Unset));
        h.printed
    }

    #[test]
    fn arithmetic_and_calls() {
        let p = printed(
            r#"
globals
    integer g = 40
    real array ra
endglobals
function Add takes integer a, integer b returns integer
    return a + b
endfunction
function Fact takes integer n returns integer
    if n <= 1 then
        return 1
    endif
    return n * Fact(n - 1)
endfunction
function main takes nothing returns nothing
    local integer i = 0
    local integer s = 0
    call Print(I2S(Add(g, 2)))
    call Print(I2S(Fact(10)))
    loop
        exitwhen i >= 10
        set s = s + i
        set i = i + 1
    endloop
    call Print(I2S(s))
    call Print(I2S(7 / 2) + "," + I2S(-7 / 2) + "," + I2S(2147483647 + 1))
    set ra[3] = 2
    call Print(I2S(R2I(ra[3] * 2.5 + ra[4])))
    call Print(I2S(R2I(5 / 2)) + I2S(R2I(5 / 2.0 * 2)))
    call Print(I2S('A') + " " + I2S('hfoo') + " " + I2S($10) + " " + I2S(0x10) + " " + I2S(010))
endfunction
"#,
        );
        assert_eq!(p, ["42", "3628800", "45", "3,-3,-2147483648", "5", "25", "65 1751543663 16 16 8"]);
    }

    /// A literal in parentheses is the literal (its text had them, a
    /// string was typed an integer: Last Guards' `(c[22]+("1|r"))`).
    #[test]
    fn literals_in_parentheses() {
        let p = printed(
            r#"
globals
    string array c
endglobals
function main takes nothing returns nothing
    set c[22] = "x"
    call Print((c[22] + ("1|r")))
    call Print(( ("ab") ))
    call Print(I2S((7)) + I2S(R2I((2.5) * 2)) + I2S(('A')))
endfunction
"#,
        );
        assert_eq!(p, ["x1|r", "ab", "7565"]);
    }

    #[test]
    fn comparisons_and_logic() {
        let p = printed(
            r#"
function T takes boolean b returns nothing
    if b then
        call Print("t")
    else
        call Print("f")
    endif
endfunction
function Side takes nothing returns boolean
    call Print("side")
    return true
endfunction
function main takes nothing returns nothing
    local string s
    local boolean b = true
    call T(0.1 + 0.2 == 0.3)
    call T(1.0 != 1.0005)
    call T(1.0 == 1.0005)
    call T(1 == 1.0)
    call T(false and Side())
    call T(true or Side())
    call T(true and Side())
    call T("a" + "b" == "ab")
    set s = null
    call T(s == null)
    call T(s == "")
    call T(null == s)
    call T(not (1 < 2))
    // `b` read on the right of what's set to it: its value before.
    set b = false or b
    call T(b)
endfunction
"#,
        );
        assert_eq!(p, ["t", "t", "t", "t", "f", "t", "side", "t", "t", "t", "f", "t", "f", "t"]);
    }

    #[test]
    fn unset_and_division() {
        let (h, r) = run("function main takes nothing returns nothing\n local integer i\n call Print(\"a\")\n call Print(I2S(i))\nendfunction\n");
        assert_eq!(h.printed, ["a"]);
        assert!(matches!(r, Outcome::Fault(Fault::Unset { line: 4, .. })), "{r:?}");
        let (_, r) = run("globals\n integer z = 0\nendglobals\nfunction main takes nothing returns nothing\n call Print(I2S(1 / z))\nendfunction\n");
        assert!(matches!(r, Outcome::Fault(Fault::DivisionByZero { .. })), "{r:?}");
        let (_, r) = run("function main takes nothing returns nothing\n loop\n endloop\nendfunction\n");
        assert_eq!(r, Outcome::Limit);
        let (h, r) = run("function main takes nothing returns nothing\n call Stop()\n call Print(\"no\")\nendfunction\n");
        assert_eq!((h.printed.len(), r), (0, Outcome::Aborted));
    }

    #[test]
    fn sleeping_threads_go_on() {
        let vm = vm(r#"
function Inner takes integer n returns integer
    call Print("before " + I2S(n))
    call Sleep(1.0)
    call Print("after " + I2S(n))
    return n * 2
endfunction
function main takes nothing returns nothing
    local boolean w
    call Print(I2S(Inner(21)))
    set w = Wait()
    if w then
        call Print("waited")
    endif
endfunction
"#);
        let mut host = Mock::default();
        let mut t = vm.thread(vm.program.function("main").unwrap(), Vec::new(), &mut host);
        assert_eq!(vm.run(&mut t, &mut host, 300000), Outcome::Slept);
        assert_eq!(host.printed, ["before 21"]);
        assert_eq!(vm.run(&mut t, &mut host, 300000), Outcome::Slept);
        assert_eq!(host.printed, ["before 21", "after 21", "42"]);
        assert_eq!(vm.run(&mut t, &mut host, 300000), Outcome::Done(Value::Unset));
        assert_eq!(host.printed.last().unwrap(), "waited");
    }

    #[test]
    fn saved_and_loaded_threads_go_on() {
        let script = r#"
globals
    integer g = 1
    string array names
endglobals
function Inner takes integer n returns integer
    local string s = "x" + I2S(n)
    call Sleep(1.0)
    set g = g + n
    return n * 2
endfunction
function main takes nothing returns nothing
    set names[5] = "five"
    call Print(I2S(10 + Inner(21)) + " " + I2S(g) + " " + names[5])
endfunction
"#;
        let vm1 = vm(script);
        let mut host = Mock::default();
        let mut t = vm1.thread(vm1.program.init, Vec::new(), &mut host);
        assert_eq!(vm1.run(&mut t, &mut host, 1000), Outcome::Done(Value::Unset));
        vm1.initialized.set(true);
        let mut t = vm1.thread(vm1.program.function("main").unwrap(), Vec::new(), &mut host);
        assert_eq!(vm1.run(&mut t, &mut host, 1000), Outcome::Slept);
        // Saved as it waits (`10` in a register, `Inner`'s frame on
        // `main`'s), loaded into another VM of the same script.
        let mut w = Vec::new();
        vm1.save(&[&t], &mut w);
        let vm2 = vm(script);
        let mut r = saved::Reader(&w);
        let mut t = vm2.load(&mut r).unwrap().pop().unwrap();
        assert!(r.0.is_empty() && vm2.initialized.get());
        let mut host = Mock::default();
        assert_eq!(vm2.run(&mut t, &mut host, 1000), Outcome::Done(Value::Unset));
        assert_eq!(host.printed, ["52 22 five"]);
    }

    #[test]
    fn handles_held_by_variables() {
        let (h, _) = run(r#"
globals
    unit g = null
    unit array ga
endglobals
function Take takes unit p returns nothing
    local unit l = p
endfunction
function main takes nothing returns nothing
    local unit u = CreateUnit(1)
    set g = u
    set g = u
    call Take(u)
    set ga[2] = u
    set ga[2] = null
    set u = null
endfunction
"#);
        let u = 0x100001;
        // Held: u, g, Take's p and l; both let go on return (jass-vm's
        // default: no leak of locals); ga[2] held and let go; u let go.
        assert_eq!(h.held, [(u, true), (u, true), (u, true), (u, true), (u, false), (u, false), (u, true), (u, false), (u, false)]);
    }

    #[test]
    fn code_called_back() {
        let p = printed(
            r#"
globals
    integer n = 0
endglobals
function Back takes nothing returns nothing
    set n = n + 1
    call Print("back " + I2S(n))
endfunction
function main takes nothing returns nothing
    call Each(function Back)
    call Print(I2S(n))
endfunction
"#,
        );
        assert_eq!(p, ["back 1", "back 2", "2"]);
    }

    #[test]
    fn bytes_kept_as_the_game_reads_them() {
        // A rawcode of four bytes (two UTF-8 characters): its value of its
        // bytes, as the game's; a string's bytes, UTF-8 or cp1251.
        let run = |src: &[u8]| {
            let vm = Vm::new(Rc::new(program(src).unwrap()), IEEE);
            let mut host = Mock::default();
            let mut t = vm.thread(vm.program.function("main").unwrap(), Vec::new(), &mut host);
            assert_eq!(vm.run(&mut t, &mut host, 1000), Outcome::Done(Value::Unset));
            host.printed
        };
        let script = |rawcode: &[u8], string: &[u8]| [&b"function main takes nothing returns nothing\n call Print(I2S('"[..], rawcode, b"'))\n call Print(\"", string, b"\")\nendfunction\n"].concat();
        let utf8 = run(&script("ЖЖ".as_bytes(), "При".as_bytes()));
        assert_eq!(utf8, [(0xD096D096u32 as i32).to_string(), "При".to_string()]);
        let cp1251 = [0xCF, 0xF0, 0xE8, 0xE2];
        let p = program(&script(b"hfoo", &cp1251)).unwrap();
        assert!(p.strings.iter().any(|s| s[..] == cp1251));
        // A source not UTF-8: its rawcode's bytes past 127 jass-rs can't
        // tell (it reads them as characters).
        assert!(program(&script(&cp1251, b"")).is_err());
    }

    #[test]
    fn vjass_refused_and_no_preprocessor() {
        assert!(program(b"struct S\nendstruct\n").is_err());
        // A `//!` line is a comment to the game.
        let p = program(b"//! textmacro M\nfunction main takes nothing returns nothing\nendfunction\n").unwrap();
        assert!(p.function("main").is_some());
    }

    /// `JASS_SCRIPTS` (a folder with the game's `common.j`, `Blizzard.j`,
    /// `common.ai`) and `JASS_MAPS` (`war3map.j` files, `.ai` files, `:`
    /// between them): each compiled (and verified). An `.ai`
    /// after `common.j` and `common.ai`, as the game compiles AI scripts.
    #[test]
    fn real_scripts_compile() {
        let (Ok(dir), Ok(maps)) = (std::env::var("JASS_SCRIPTS"), std::env::var("JASS_MAPS")) else { return };
        let common = std::fs::read(format!("{dir}/common.j")).unwrap();
        let blizzard = std::fs::read(format!("{dir}/Blizzard.j")).unwrap();
        let ai = std::fs::read(format!("{dir}/common.ai")).unwrap();
        let (mut ok, mut failed) = (0, Vec::new());
        for map in maps.split(':') {
            let lower = map.to_ascii_lowercase();
            let Ok(text) = std::fs::read(map) else { continue };
            let t = std::time::Instant::now();
            let second: &[u8] = if lower.ends_with(".ai") { &ai } else { &blizzard };
            match crate::bytecode::strict(&[("common.j", &common), (if lower.ends_with(".ai") { "common.ai" } else { "Blizzard.j" }, second), (map, &text)]).and_then(|p| Program::read(&p.write())) {
                Ok(p) => {
                    ok += 1;
                    eprintln!("{map}: {} functions in {:?}", p.functions.len(), t.elapsed())
                }
                Err(e) => failed.push(format!("{map}: {e}")),
            }
        }
        eprintln!("{ok} compiled, refused: {failed:#?}");
    }
}


/// A script's declarations: what the game needs of it where ours runs it.
#[test]
fn a_scripts_declarations() {
    let script = r#"
globals
    constant integer K = 5
    string array names
    unit u = null
endglobals
function F takes integer a, unit b returns real
    local integer i = a * 2
    return i * 1.5
endfunction
function main takes nothing returns nothing
    call F(1, null)
endfunction
function B takes nothing returns boolean
    return true
endfunction
"#;
    assert_eq!(
        crate::bytecode::declarations(script.as_bytes()).unwrap(),
        "globals\ninteger K\nstring array names\nunit u\nendglobals\nfunction F takes integer a, unit b returns real\nreturn 0.0\nendfunction\nfunction main takes nothing returns nothing\nendfunction\nfunction B takes nothing returns boolean\nreturn false\nendfunction\n"
    );
}




/// Blizzard.j's functions and globals the map names (and what those
/// name) in its program, the rest not; all of them when an ExecuteFunc's
/// name is known only as the game runs.
#[test]
fn only_blizzards_used() {
    let common = "native Print takes string s returns nothing\nnative ExecuteFunc takes string f returns nothing\n";
    let blizzard = r#"
globals
    integer bj_used = 1
    integer bj_unused = 2
    integer bj_byInit = 3
    integer bj_init = 0
    integer bj_made = Made()
endglobals
function Used takes nothing returns nothing
    call Helper()
    set bj_init = bj_byInit
endfunction
function Helper takes nothing returns nothing
    set bj_used = 2
endfunction
function Unused takes nothing returns nothing
    set bj_unused = 3
endfunction
function ByName takes nothing returns nothing
endfunction
function Made takes nothing returns integer
    return 1
endfunction
function ByCode takes nothing returns nothing
endfunction
"#;
    let names = |script: &str| {
        let p = crate::bytecode::strict(&[("common.j", common.as_bytes()), ("Blizzard.j", blizzard.as_bytes()), ("war3map.j", script.as_bytes())]).unwrap();
        let mut f: Vec<String> = p.functions.iter().map(|f| f.name.clone()).filter(|n| !n.starts_with("wcb") && n != "main").collect();
        f.sort();
        let mut g: Vec<String> = p.globals.iter().map(|g| g.name.clone()).collect();
        g.sort();
        (f, g)
    };
    let (f, g) = names("function main takes nothing returns nothing\ncall Used()\ncall ExecuteFunc(\"ByName\")\nset bj_used = 0\ncall Each(function ByCode)\nendfunction\nfunction Each takes code c returns nothing\nendfunction\n");
    assert!(["ByCode", "ByName", "Helper", "Made", "Used"].iter().all(|n| f.contains(&n.to_string())) && !f.contains(&"Unused".to_string()), "{f:?}");
    assert_eq!(g, ["bj_byInit", "bj_init", "bj_made", "bj_used"]);
    let (f, _) = names("function main takes nothing returns nothing\nlocal string s = \"ByName\"\ncall ExecuteFunc(s)\nendfunction\n");
    assert!(f.contains(&"Unused".to_string()), "{f:?}");
}

/// vJASS's list whose head is instance 0 (`thistype(0).next`, as most
/// maps' libraries keep theirs): a null object's fields are instance 0's,
/// of the class declaring them (a child's `thistype(0)` its parent's).
#[test]
fn instance_zero_is_a_lists_head() {
    let out = printed(
        r#"
struct Item
    thistype next
    thistype prev
    integer v
    static method add takes integer v returns thistype
        local thistype this = thistype.allocate()
        set .v = v
        set .next = thistype(0)
        set .prev = thistype(0).prev
        set thistype(0).prev.next = this
        set thistype(0).prev = this
        return this
    endmethod
    method remove takes nothing returns nothing
        set .prev.next = .next
        set .next.prev = .prev
        call .destroy()
    endmethod
    static method list takes nothing returns string
        local thistype n = thistype(0).next
        local string s = ""
        loop
            exitwhen n == 0
            set s = s + I2S(n.v) + " "
            set n = n.next
        endloop
        return s
    endmethod
endstruct
struct Special extends Item
endstruct
function main takes nothing returns nothing
    local Item a = Item.add(1)
    local Item b = Item.add(2)
    call Item.add(3)
    call Print(Item.list())
    call b.remove()
    call a.remove()
    call Print(Item.list())
    call Print(I2S(Special(0).next.v))
endfunction
"#,
    );
    assert_eq!(out, ["1 2 3 ", "3 ", "3"]);
}

#[test]
fn a_static_methods_thistype_takes_an_object() {
    let out = printed(
        r#"
module List
    thistype next
    static method push takes thistype t returns nothing
        set t.next = thistype(0).next
        set thistype(0).next = t
    endmethod
endmodule
struct A
    integer v
    implement List
    static method show takes thistype t returns thistype
        call Print(I2S(t.v))
        return t
    endmethod
    static method make takes integer v returns thistype
        local thistype x = thistype.allocate()
        set x.v = v
        call thistype.push(x)
        return show(x)
    endmethod
endstruct
function main takes nothing returns nothing
    call A.make(4)
    call A.make(7)
    call Print(I2S(A(0).next.v) + " " + I2S(A(0).next.next.v))
endfunction
"#,
    );
    assert_eq!(out, ["4", "7", "7 4"]);
}

#[test]
fn a_colon_is_an_element() {
    let out = printed(r#"
globals
    integer array X
endglobals
function main takes nothing returns nothing
    local integer a = 3
    set a:X = 10
    set a:X = a:X + 5
    call Print(I2S(X[3]))
endfunction
"#);
    assert_eq!(out, ["15"]);
}

#[test]
fn a_colon_after_any_operand() {
    let out = printed(r#"
globals
    integer array X
    integer array I
endglobals
function f takes nothing returns integer
    return 2
endfunction
function main takes nothing returns nothing
    set I[1] = 4
    set X[4] = 7
    set X[2] = 8
    call Print(I2S(I[1]:X) + " " + I2S(f():X) + " " + I2S((1+1):X))
endfunction
"#);
    assert_eq!(out, ["7 8 8"]);
}

#[test]
fn a_colon_names_an_array_struct() {
    let out = printed(r#"
struct D extends array
    integer v
endstruct
function main takes nothing returns nothing
    local integer i = 5
    set i:D.v = 9
    call Print(I2S(D[5].v) + " " + I2S(i:D.v))
endfunction
"#);
    assert_eq!(out, ["9 9"]);
}

#[test]
fn a_colon_after_a_member() {
    let out = printed(r#"
globals
    integer array X
endglobals
struct S
    integer i = 6
    method go takes nothing returns nothing
        set this.i:X = 11
        call Print(I2S(X[6]) + " " + I2S(.i:X) + " " + I2S(i:X))
    endmethod
endstruct
function main takes nothing returns nothing
    call S.create().go()
endfunction
"#);
    assert_eq!(out, ["11 11 11"]);
}

#[test]
fn scopes_initializers_run() {
    let out = printed(r#"
scope A initializer Init
    globals
        private integer N = 3
    endglobals
    private function Init takes nothing returns nothing
        call Print("A " + I2S(N))
    endfunction
endscope
scope B initializer Init
    private function Init takes nothing returns nothing
        call Print("B")
    endfunction
endscope
function main takes nothing returns nothing
endfunction
"#);
    assert_eq!(out, ["A 3", "B"]);
}

#[test]
fn scopes_public_nested_and_prefix() {
    let out = printed(r#"
library L
    scope A
        globals
            private integer N = 4
        endglobals
        public function display takes nothing returns nothing
            call Print(I2S(N))
        endfunction
    endscope
    scope B
        globals
            public integer N = 5
        endglobals
        public function display takes nothing returns nothing
            call Print(I2S(N))
        endfunction
    endscope
    function nestedDoTest takes nothing returns nothing
        call B_display()
        call A_display()
    endfunction
endlibrary
scope Outer
    public function f takes nothing returns nothing
        call Print("f")
    endfunction
    function g takes nothing returns nothing
        call f()
        call Outer_f()
        call ExecuteFunc(SCOPE_PREFIX + "f")
    endfunction
endscope
function main takes nothing returns nothing
    set L_B_N = -4
    call nestedDoTest()
    call L_A_display()
    call g()
endfunction
"#);
    assert_eq!(out, ["-4", "4", "4", "f", "f", "f"]);
}

#[test]
fn a_scopes_keyword_and_private_struct() {
    let out = printed(r#"
scope S initializer Init
    private keyword N
    private struct P
        integer x = 2
    endstruct
    private function get takes nothing returns integer
        return N
    endfunction
    globals
        private integer N = 7
    endglobals
    private function Init takes nothing returns nothing
        call Print(I2S(get()) + " " + I2S(P.create().x))
    endfunction
endscope
function main takes nothing returns nothing
endfunction
"#);
    assert_eq!(out, ["7 2"]);
}

#[test]
fn a_scopes_public_inittrig_is_the_triggers() {
    let out = printed(r#"
scope Spell
    public function InitTrig takes nothing returns nothing
        call Print("init")
    endfunction
endscope
function main takes nothing returns nothing
    call InitTrig_Spell()
    call ExecuteFunc("InitTrig_Spell")
endfunction
"#);
    assert_eq!(out, ["init", "init"]);
}
