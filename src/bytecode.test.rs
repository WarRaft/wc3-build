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

    fn handle(&mut self, _id: u32, _hold: bool) {}
}

/// The program of vJASS `text`, or why it can't be made.
fn compiled(text: &str) -> Result<Program, Vec<crate::ir::Error>> {
    let m = module(&[Source { name: "t.j", text }])?;
    let common = module_as(&[Source { name: "common.j", text: COMMON }], jass_rs::Dialect::Jass).unwrap();
    let blizzard = module_as(&[Source { name: "Blizzard.j", text: BLIZZARD }], jass_rs::Dialect::Jass).unwrap();
    let game = crate::from_jass::signatures(COMMON).into_iter().chain(crate::from_jass::signatures(BLIZZARD)).collect::<Vec<_>>();
    super::compiled(&m, &game, &common, &blizzard)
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
    let vm = Vm::new(Rc::new(program(text)), IEEE);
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

#[test]
fn a_null_objects_field_is_an_error() {
    let vm = Vm::new(
        Rc::new(program(
            "struct A
    integer x
endstruct
function main takes nothing returns nothing
    local A a = 0
    call Print(I2S(a.x))
endfunction
",
        )),
        IEEE,
    );
    let mut host = Mock::default();
    let mut t = vm.thread(vm.program.function("main").unwrap(), Vec::new(), &mut host);
    assert!(matches!(vm.run(&mut t, &mut host, 1000), Outcome::Fault(jass_vm::vm::Fault::Null { .. })));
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
