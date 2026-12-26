# wc3-build

Builds a Warcraft III map's script. Every source (JASS, vJASS, Zinc,
cJass, GUI triggers, the map's data) goes into one model of the code
(the IR, `ir`), and each output is made from it: the game's JASS, Lua,
UjAPI's AngelScript, jass-vm's bytecode. The plan and its decisions are in
the [wc3-rs README](../wc3-rs/docs/build.md); the IR keeps
what's object-oriented (libraries, structs, methods) for an output that
has classes. Used by the wc3-rs server's `build` (`wc3 build`) and
wc3-mcp's `jass_build`.

## At a glance

- **Code (`src/`):**

  | module | what |
  |---|---|
  | `ir` | the model: types, natives, globals, functions, statements, expressions; vJASS/Zinc items (libraries, scopes, structs, interfaces, modules, function interfaces, dynamic arrays); `Owner`, `Origin` |
  | `preprocess` | JassHelper's preprocessor (`//! import`, `textmacro`, `novjass`, `inject`, `loaddata`, `external`) |
  | `cjass`, `cjass_syntax`, `cjass_lib` (+ `cjass_lib/`) | cJass (AdicHelper's): preprocessor on `parser_rs::expand`, its syntax written as jass-vm/vJASS line by line, its standard library (AdicHelper's own files) |
  | `from_jass`, `from_zinc` | sources into the IR |
  | `lower`, `structs` | vJASS/Zinc features made plain (stage 4), structs as JassHelper does |
  | `loaddata` | `//! loaddata` as JassHelper's `loadStructs` |
  | `jass` | the game's JASS out (`jass_of`); `unshadow`, `split_big_arrays` |
  | `lua`, `angelscript`, `bytecode` | other outputs |
  | `inline`, `dead_code`, `string_hash`, `uglify` | `[build]` options |
  | `map`, `placed`, `tables`, `objects`, `audio`, `resource` | the map's own part of its script (as World Editor writes it) |
  | `assets` | a map's `assets.bni`: the site's models and textures it uses, made into its files (website-rs README "Asset store") |
  | `whole` | a map's whole script (`whole::script`) |
  | `compare` | two scripts compared by what they do (`wc3 check-we`: a build's and World Editor's) |

- **Build / test:** `cargo test` (each output read back by jass-rs: no
  `strict` rule broken, no duplicate, clean names and types, calls only
  up). Ignored tests with corpora: `tests/real.rs`, `tests/manual.rs`
  (below). The map's part against World Editor's own: `wc3 check-we`
  (wc3-rs), which compares by `compare.rs`.
- **References:** the JassHelper manual (`../JassHelper-manual`: check it
  before lowering a feature), JassHelper's sources (`../vjass`),
  AdicHelper (`../AdicHelper`) for cJass.

## Rules

- **As JassHelper / AdicHelper do,** unless decided otherwise; the whole
  JassHelper manual is read and built.
- **As World Editor writes it** for the map's part: compared call by call
  with real `war3map.j`s.
- **Every piece of code knows where it's written** (`Origin`, macros'
  lines mapped to their `runtextmacro`: `Module::map_lines`), so what's
  said of the code is said of the lines written.
- **What isn't lowered yet is refused,** each item with where it is
  ("interface Shape isn't built into JASS yet").
- **No folders in the build:** every file comes from the caller's lookup
  (`Input::read`, `read_patched`); the server gives a project's.
- **Structs as classes in AngelScript** (2026-11-25): an object is a
  handle, `S@`.

## Status

What's left is at the end of [wc3-rs's docs/build.md](../wc3-rs/docs/build.md).

## Reference: modules

- **`ir`**: the model: types, natives, globals, functions, statements,
  expressions, and what vJASS and Zinc add as items of their own:
  libraries and scopes (`requires`, initializer, the scope they're in),
  structs (size, `extends`, fields, methods, the modules they take in),
  interfaces (with `defaults`), modules, function interfaces, dynamic
  array types. Every global, function, struct ... has its `Owner`: its
  library or scope, and who sees it (everyone; vJASS's `public`, as
  `Scope_name` outside; private). A name is kept as written there, and
  `a.b`, `a.b()`, `a.b[i]`, `set a.b = v`, `static if` and `%` as they
  are: what `a` is takes the types, which lowering has (the build's stage
  4). Each item knows its file and line (`Origin`) for errors; a literal
  is kept as it was written (`'hfoo'`, `$FF`, `.5`).
- **`preprocess`**: JassHelper's preprocessor, on all the code at once,
  before any of it is read (`from_jass::module_with`): `//! import
  [vjass|zinc|comment] "path"` (each file once, as a file of its own;
  where the path leads is the caller's: the project's build looks beside
  the importing file, then in the project's folder, then in its layers),
  `//! textmacro NAME [takes a, b]` ... `//! endtextmacro` (two of a
  name an error; `textmacro_once` may be declared again, the first
  kept), `//! runtextmacro [optional] NAME("x", ...)` (its lines in its
  place, `$a$` the argument, its own `runtextmacro`s run too, 64 deep at
  most; `optional`: nothing without the macro), `//! novjass` ...
  `//! endnovjass` (left out). Each line made keeps where it comes from:
  a macro's, the line of the `runtextmacro` that put it there, so what's
  said of the code is said of the lines written (`Module::map_lines`).
  `//! inject main/config` ... `//! endinject` (a function of its own,
  `//! dovjassinit` in it), `//! loaddata "x.slk"` (below);
  `//! external NAME args` and `//! externalblock [extension=x] NAME
  args` ... `//! i line` ... `//! endexternalblock`: a tool to run on the
  map built (`ir::External`: the tool, its arguments, the block's `//!
  i` lines, at its line), gathered into `Module::externals` and
  `whole::Script::externals`; the caller (the wc3-rs server's build,
  `[external]` of the project) runs them, as JassHelper does.
- **`from_jass`**: JASS and vJASS files (parsed by `jass-rs`) into one
  module, in their order; a `.zn` file and a `//! zinc` block go to
  `from_zinc`. A statement outside a function is an error. A `static
  if` with `elseif`s is one in each one's `else`; a `keyword` is left
  out; a `hook` goes in as it is (`lower` makes it).
- **`from_zinc`**: Zinc into the same IR. A library's members are
  private unless `public` and its `onInit` is its initializer; outside a
  library (this toolchain's global scope) everything is everyone's.
  Zinc's own forms become JASS's: `while` and `do ... while` a `loop`
  with an `exitwhen not (...)`; `for (0 <= i < n)` sets `i` to the first
  value (one past a strict bound), leaves when past the other
  (`exitwhen i >= n`), and steps by 1 at the end, up or down as the
  bounds say; C's `for (init; cond; step)` its `init` once, then a
  `loop` with `exitwhen not (cond)`, the body, the `step`s; `break` is
  `exitwhen true`; `x += v` is `set x = x + v`;
  `else if` an `elseif`; a block its statements. An anonymous function is
  a function of its own (`wcb__anon_<n>`, private to its library), named
  where it was. An array of more than one dimension isn't read yet.
- **`jass`**: the game's JASS out of a module:
  1. Every `main` and every `config` (taking and returning nothing)
     merged into one, their statements in the order of the files; a local
     of a later one named as an earlier one's is renamed (`i__2`).
  2. Globals into `globals`, each after those its initial value reads
     (a cycle is an error). An initial value that calls a function of the
     module, which the game hasn't read at `globals`, is set at the start
     of `main` instead; a constant can't wait, and is an error.
  3. Functions sorted so that each comes after those it calls or names as
     code (strongly connected components, in their order otherwise),
     `config` and `main` last. A call below the caller (a cycle) goes
     through a trigger, as JassHelper's `.evaluate`: `wcb__call_F`, above
     every function, puts the arguments into `F`'s own globals and
     evaluates `wcb__trig_F`, whose condition `wcb__thunk_F` (right after
     `F`) calls `F` and keeps what it returns. JASS runs one thing at a
     time and an evaluated function takes no arguments, so no two calls
     race for those globals. The triggers are made at the start of
     `config` and `main` (a `main` is made if there's none). Lowering's
     `F.evaluate(...)` (`wcb__call_F`) goes the same way wherever `F` is,
     and `F.execute(...)` (`wcb__exec_F`) too, but runs the trigger's
     action (`wcb__action_F`): a thread of its own, which reads the
     arguments before it can wait.
  4. Locals to the top of their function: those before its first other
     statement stay; any other is declared at the top and set where it
     was.
  5. Printed with `set`, `call`, `local` and `takes nothing returns
     nothing`, in parentheses where the game's precedence needs them
     (`and` looser than `or`).

`jass_of(files)` is the two together. `wc3-mcp`'s `jass_build` runs it on
files or a folder. Before step 1 the module is lowered (`lower`); what
isn't lowered yet is refused, each item with where it is ("interface
Shape isn't built into JASS yet").

- **`lua`** (`jass::Options::script` `Lua`): the same tree, after the same
  steps, written in the game's Lua (see the module's comment).
- **`angelscript`** (`Script::AngelScript`): UjAPI's AngelScript, as
  decided with its author: after the same steps but sorting (AngelScript
  calls a function wherever it is), `common.j`'s natives and globals in
  `Jass::` (`jass::Options::common_j`), every handle type a type of its
  own with `nil`, `int`/`float`/`bool`/`string`, `function F` as `@F`,
  `code` one of UjAPI's funcdefs (`void CallbackFunc()`; `bool
  BoolexprFunc()` for `Condition` and `Filter`, and for a `code`
  variable or parameter passed on to them: `bool_code`; a function
  unlike the funcdef it's given as through one written for it,
  `wcb__bool_F`, `wcb__void_F`), `'hfoo'` as in JASS, `void main()`
  and `void config()` (without `SetMapName` and `SetMapDescription`: a string
  given to a native there closes the game, and `war3map.w3i` has the names).
  UjAPI ships no `Blizzard.j`: what the code uses
  of it (`Options::blizzard_j`), and what that uses, is taken in
  (`take_used`, tree-shaking) and written too. An array is a class of
  the namespace `WC3` for each type of element used (`WC3::int_array`):
  AngelScript's `array<T>` has a size, a JASS array has none, so its
  `get_opIndex`/`set_opIndex` (`property`: UjAPI wants the word) read any index (what's never set, the
  type's empty value) and grow as it's set; `a[i] = x` reads as in JASS.
  A string is never null (`null` where one goes is `""`), a variable
  always has a value, a name that's one of AngelScript's words gets the
  build's prefix (`wcb__in`). **Structs as classes** (decided
  2026-11-25: an object is a handle, `S@`): `lower_for(.., classes)`
  keeps them (see `structs::lower`), the printer writes a class for each
  struct and interface (an interface a base class whose methods give
  back their `defaults`; `extends` its parent; instance fields with
  their values, methods virtual, so a `stub` or an interface's method
  is AngelScript's own call; `wcb__type()` the type's number as
  lowering's, `wcb__onDestroy()` its `onDestroy__S` then its parent's);
  static members are globals and functions (`s__S_x`, `s__S_m`), as
  AngelScript's classes have none. Every family (its root `R`) keeps
  its objects by number (`si__R_all`, numbers given back reused), so
  where vJASS takes a struct as an integer the number goes
  (`SaveInteger(ht, k, 0, s__R__id(x))`) and comes back
  (`cast<S>(s__R__at(LoadInteger(...)))`); `0` where an object goes is
  `null`, `a == b` of objects `a is b`. Instance 0 is no object:
  `thistype(0).next` is an error in AngelScript (a static field
  instead); in jass-vm's bytecode (`lower_for(.., zero)`) it's
  `wcb__cast__S(wcb__null()).next`, and a null object's fields are
  instance 0's (jass-vm: one object per class declaring the field), so
  vJASS's lists headed by instance 0 run as they do in the game
  (`instance_zero_is_a_lists_head`).
  `ExecuteFunc(name)` (AngelScript has none) is a call of the function
  named when the name is worked out before the game runs (literals, `+`
  of them, constants of them: `unroll_execute_func`, after lowering, so
  a `Blizzard.j` function called so is taken in); else it's left and is
  one of `Built::problems`, which don't stop the script. A struct
  `extends array` (the manual's array struct: its instances integers,
  no `allocate`) stays JASS's form, its fields `WC3::` arrays and its
  methods functions; `x.m.execute(...)` of an object runs a function
  taking it first (`wcb__x_S_m`) through a trigger, as any function's;
  `S[i]` of an array struct is instance `i`, and `F.name`, `S.m.name`
  the name built (JASS's output too). What the manual says an array
  struct can't have is an error each, said with why, for both outputs: a
  member's default value, an array member, `onDestroy`, `.allocate`,
  `.create` without one of its own, `.destroy`, `.deallocate` (a static
  member's value is a global's: allowed). In AngelScript `S.m.name` of
  an object's method is an error too (no function of its own to name).
  **The author's AngelScript beside it** (`jass::Options::beside`,
  `whole::Input::beside`: the names it uses and declares; the caller joins
  the two into one script): what it uses is made (a placed thing's
  `gg_unit_…`, a function of `Blizzard.j` it hasn't itself), kept by
  `dead_code`, and no name of its is changed or given by `uglify`.
- **`bytecode`**: the one compiler to jass-vm's register bytecode (each
  function's values in typed registers: its variables, then temporaries
  given back as each statement ends; a call's arguments in a row; the
  program passes jass-vm's verifier). `bytecode::strict` compiles the
  game's own JASS as the game reads it (`common.j`, `Blizzard.j` or
  `common.ai`, a `war3map.j` or `.ai`: UTF-8, else Latin-1 bytes; no
  preprocessor, nothing lowered; literals as jass-rs reads them;
  `ExecuteFunc` the game's native): what wc3-run runs instead of the
  game's VM when it loads a map: of `Blizzard.j` only what the map uses
  (the functions and globals its code names, `ExecuteFunc("name")` and
  `function` values too, and what those name, through; every global made
  by a call, `CreateGroup()` ..., kept: its handle given as on the
  game's VM), all of it when an `ExecuteFunc`'s name is known only as
  the game runs (Last Guards: 1657 of 2404 functions, the program
  1.86 MB, not 2.06). And a map's vJASS and Zinc
  (`whole::Input::program`, `[build] script=jvm`): the program wc3-run's VM runs (the file
  `war3map.jvm`, with the declarations of the JASS made of the same code,
  which wc3-run gives the game as `war3map.j`). The code is lowered with its classes kept, as for
  AngelScript, and compiled with the game's `common.j` and all of
  `Blizzard.j` before it. Structs and interfaces are the VM's classes:
  objects of their own, each class's methods a table (a child's over its
  parent's, so `stub`s and interfaces are dispatched by the object),
  numbered in their family as vJASS's instances (`s__R__at`, `s__R__id`,
  `s__R__deallocate` and `s__R__destroy` the VM's operations;
  `s__S__allocate` a new object with its fields' values, its parents'
  first). Types are checked as compiled: each value of its variable's
  kind (an integer made a real where a real goes, `0` where an object
  goes none), so the VM never holds a value of another kind. Each
  `ExecuteFunc` names its function as for AngelScript, but runs it as the
  game does (UjAPI's `ExecuteCode(function F)`, jass-vm's `Execute`, as
  an `ExecuteCode` of the code's own is, whatever the game's `common.j`
  has): a thread of its own, which may wait
  (its caller going on) wherever it's called from, a timer's callback too,
  with its caller's event responses (the game's, checked by wc3-run's
  `tests/maps/execute.sh`). One whose name can't be worked out before
  the game runs, or whose function takes arguments or isn't there, is an
  error that stops the build (the program runs only what the build
  knows).
- **`lower`** (the build's stage 4): what vJASS and Zinc add, made into
  JASS, for the JASS output; for AngelScript all of it but structs and
  interfaces (`lower_for`).
  - Libraries in the order of `requires` (one required and not there is
    an error, unless `optional`; so is a cycle). A private name is
    `<scope>__<name>` (a scope in a scope `<outer>_<inner>__<name>`), a
    public one `<scope>_<name>`; a name used in a scope is its own, then
    its parent's ..., then everyone's, a function's parameters and locals
    first.
  - Initializers run at map initialization, a library's and a struct's
    `onInit` each by `ExecuteFunc` (a thread of its own), a scope's
    called straight (as JassHelper's in Diablo III beta; the others
    aren't seen in a map yet). As JassHelper's
    `jasshelper__initstructs`, before any library's initializer: every
    module's `onInit`, then every struct's, the structs in JassHelper's
    order (its text after moving the libraries up: those in a library, a
    scope in one too, by the libraries' order, then the rest as written;
    across files "as written" is the files' order, by path); then the
    libraries' initializers in order, then the scopes'. They're called right after `InitBlizzard()`, as
    JassHelper does (before `InitGlobals` sets the triggers' variables);
    without it, a `main` of their own after the first.
  - A trigger's `InitTrig_<name>` that no code has (custom text that's
    a scope or a library with an initializer of its own) isn't called,
    as JassHelper does.
  - `static if` keeps the branch its constants choose: `LIBRARY_<name>`,
    `DEBUG_MODE` (false), constant boolean globals, `S.m.exists` (does
    struct `S` declare method `m`, its modules' taken in; `thistype` the
    struct a method or a module's member is of: in a module, the struct
    implementing it, so `static if thistype.onInit.exists` is each
    struct's own), `not`, `and`, `or`, `==`, `!=`; anything else is an
    error. Among members, a struct's modules are taken in and its `static
    if`s chosen in turn, until neither is left (a branch may implement a
    module, a module bring a `static if`). `%` is `ModuloInteger`
    (`ModuloReal` by a real literal).
- **`structs`** (part of `lower`), as JassHelper does: an instance's field
  `f` of `S` the array `s__S_f` (a field array of `k` by `this * k + i`),
  a static one the global `s__S_f`; a method the function `s__S_m`,
  `this` first; an allocator but for `extends array` (a free list,
  `si__S_F`, `si__S_I`, `si__S_V`: `s__S__allocate` gives back the last
  instance given back or a new one, none (0) past the size (in the
  game's JASS, a family without one whose structs have array members:
  as many as their elements fit in one array, the biggest member's `k`
  by `this * k + i`, `places / k` but instance 0, as JassHelper's
  `8191 / k - 1`; an error when none fits; with a size its elements
  split as any big array; Lua's tables have no end), and sets the
  fields that have a value; `s__S_destroy` runs `onDestroy` and gives it
  back, but not one that isn't taken; `s__S_deallocate` only gives it
  back). `S.create` is the struct's own `create`, else `allocate`;
  `S(x)` and `thistype(x)` are `x`; modules are taken in.
  `F.evaluate(...)` and `F.execute(...)`, of a function or a method
  (`x.m.evaluate(...)`), go through its trigger, the arguments in globals
  (above). A family of several (an interface's structs, a struct and its
  children) shares its root's free list and keeps each instance's type
  (`si__R_type`); a parent's fields are the parent's, and allocating a
  child sets its parent's fields too. A method of an interface, a `stub`
  method and `destroy` go by the instance's type: `wcb__d_R_m` puts the
  arguments into globals of its own and evaluates the type's trigger
  (`wcb__dt_R_m[type]`), whose condition calls that struct's method (or
  its parent's) and keeps what it returns in `wcb__r_<type>` (one a
  type, as JassHelper's `f__result_<type>`), set to the type's zero
  first, so a call with no trigger (`this` 0, a destroyed instance)
  returns `false`, `0`, `null`, not what the last call left; a type
  without one returns the interface's `defaults`; destroying runs the struct's `onDestroy`,
  then its parents'. The triggers are made before any initializer runs.
  Every other call is straight, `super.m()` to the parent's.
  `S.typeid` is the struct's type, `x.getType()` the instance's. A struct
  must have every method of its interface that has no `defaults`. What
  `a` in `a.b` is comes from the types: parameters, locals, globals,
  fields, what functions and methods return, casts. A struct's type is
  `integer`. A `hook Name Target` (`Target` a function, or a struct's
  static method `S.m`): `h__Name`, taking and giving back what `Name`
  does (a native's from the game's `common.j` and `Blizzard.j`:
  `jass::Options::game`), calls each of its targets in turn, then
  `Name`; every call of `Name` but in the targets themselves (a hook
  calling what it hooks would run itself) is a call of it. A target
  taking something else is an error. A function interface `I` is `integer` too: `I.f` is `f`'s
  number among all the functions taken as values (one number a function
  in the whole map, our own order, not JassHelper's; a bare `f` where an
  integer is wanted is it too, as JassHelper has it, so `integer i = f`
  and `I(i).evaluate()` calls `f`; interfaces taking and returning the same
  are run as one, the first by name), and `x.evaluate(...)` /
  `x.execute(...)` (`wcb__fi_I`, `wcb__fx_I`) put the arguments into
  `I`'s globals and evaluate or execute the trigger of that number
  (`wcb__fit_I[x]`), which calls the function; a function that doesn't
  take and return what `I` does is an error. Operators are methods
  named as JassHelper's: `a.x` and `set a.x = v` of a struct without a
  field `x` call `s__S__get_x` and `s__S__set_x`, `a[i]` and `set a[i] =
  v` of a struct (that isn't an array; `S[i]` a static one)
  `s__S__getindex` and `s__S__setindex`, `a < b` `s__S__lt(a, b)` (`a >
  b` is `b < a`, `<=` and `>=` the other's `not`). A `delegate` field
  gives its struct what its type has: `a.x` and `a.m()` of a struct
  without them are `a.d.x` and `a.d.m()`, through a delegate's own
  delegates too; an operator of an interface or a `stub` one by the
  instance's type, as a method (`wcb__d_R_wcb__getindex`, named as the
  class's operator). Not lowered yet (errors): a static `delegate` or an
  array of them.

- **`map`**: the map's own part of its script, out of its files, as World
  Editor makes it, made as the IR's nodes (`ir`'s `Expr::call`,
  `Stmt::set` ...: every output converts the same tree). Two parts around
  the rest of the code, whose `main`s merge with them in order:
  - `start`: `config` (`SetMapName`, players, teams, placement, start
    locations; `InitCustomPlayerSlots`, then with forces of the map's own
    `InitCustomTeams` (what each force's players share, allied victory),
    else each slot a user's and `InitGenericPlayerSlots`;
    `InitAllyPriorities` when any start location prefers another, whatever
    the flag says), and a `main` setting the map up: camera bounds
    (`war3map.w3i`'s, less the camera's margins), day and night models,
    terrain fog (its color stored blue, green, red), the map's weather
    over the whole map, water tint, sound environment (the tileset's when
    none), ambient sounds, music, then `InitSounds` (`war3map.w3s`),
    `CreateRegions` (`war3map.w3r`, each with its weather and its sound;
    two of a name declared once, each set),
    `CreateCameras` (`war3map.w3c`), `InitUpgrades`, `InitTechTree`,
    `InitRandomGroups` (`tables`), what's placed
    (`CreateAllDestructables`, `CreateAllItems`, `CreateAllUnits`:
    `placed`), `InitBlizzard` and `InitGlobals`. The triggers' `main`s
    follow (World Editor's `InitCustomTriggers`).
    - The players: a start location forced when it's fixed (1, not 2,
      whatever the map's flag); a race chosen when it's random, the
      players' settings aren't fixed, or the map is Reign of Chaos's
      (`war3map.w3i` 18); a start location's priority "low" when it's
      both. The game's placement: teams together when two slots or more
      are users', else `MAP_PLACEMENT_USE_MAP_SETTINGS`, whatever the forces
      (worldedit.exe 1.26a, 0x5CC940; 176 maps of 176).
  - `end`: `RunInitializationTriggers`, the triggers of map
    initialization run once every `main` has.

  What the game's files decide is read from them (`GameData`, through the
  project's lookup): the camera's margins (`UI\MiscData.txt`), and by
  tileset the day and night models, the ambient sounds and the sound
  environment (`UI\WorldEditData.txt`), the labels of the game's sounds
  (`UI\SoundInfo\*.slk`, by their files). The triggers' variables and
  which triggers run at initialization are `wtg-rs`'s
  (`jass::map_variable`, `jass::initialization_triggers`). Random groups
  and item tables, upgrades and the tech tree are `tables`'.
  - Sounds: music is a string, its file; any other is made
    (`CreateSound`), with its label's settings when it's one of the
    game's (`SetSoundParamsFromLabel`), how long it plays, and each
    setting the file gives rather than World Editor's "default"; without
    a label, its channel, volume and pitch whatever they are (-1,
    4294967296.0 too).
- **`placed`**: what `war3map.doo` and `war3mapUnits.doo` place, as
  World Editor's script makes it. A thing is named (`gg_dest_B000_0261`,
  `gg_unit_hfoo_0012`, `gg_item_ratc_0003`: type and number) only when
  the rest of the code uses that name (`map::used_names`); else it's a
  local, or isn't kept.
  - Destructables: those the game doesn't make (the file's flag 2 clear:
    World Editor clears it for those its script makes) and those the
    code names; the named first, by type. `CreateDestructableZ` with the
    flag "fixed height" (4), `CreateDeadDestructable` with no life, part
    of its life set (`0.10 * life`).
  - Items: `CreateItem`, by type.
  - Random ones (`uDNR`, `bDNR`, `iDNR`): the type set first
    (`unitID`, `itemID`: a column of one of the map's random groups,
    `gg_rg_000[1]`, the group by its number in the file and its global by
    its place; one of its own list by chance; any of a level), and the
    thing made only when one is chosen (not `-1`). A random unit is red
    unless it has a color.
  - Units: a function each for each owner's buildings and units
    (`CreateBuildingsForPlayer7`, `CreateUnitsForPlayer11`,
    `CreateNeutralHostile(Buildings)`, `CreateNeutralPassive(Buildings)`;
    the neutral owners are 12 and 15, or 24 and 27 from 1.29), by their
    numbers; `CreatePlayerBuildings` and `CreatePlayerUnits` even when
    empty. On each: a hero's level and attributes, life, mana, a gold
    mine's gold (any other's, 0 or 12500, isn't), a waygate's destination
    (none to a region the map hasn't), its color (the file's, else its
    type's team color; a mine's never), acquisition range (200 for
    "camp"), each hero ability chosen as many times as its level, the
    order that turns each ability's autocast on or off, inventory.
  - What something drops when it dies: a trigger on its death (a unit's
    change of owner too) and `<Doodad|Unit><its place in the file>_DropItems`,
    or one of the map's item tables' `ItemTable<number>_DropItems`;
    one item of each set that has any (a set short of 100% may drop none,
    `-1`; a random item `YlI1` is `ChooseRandomItemEx(ITEM_TYPE_ARTIFACT, 1)`).

  Within a type, World Editor's order of destructables and items is its
  own (neither their numbers nor their places in the file); ours is the
  file's. An angle is the file's in degrees: World Editor 6052 and 6059
  write each so, 6030 and 6031 (Blizzard's maps) one less in the last
  digit in about 2% of units, which no way of working it out from the
  file's `f32` matches. What hasn't been seen in a map yet, and is made
  as World Editor is known to: a hero's attributes, life, inventory,
  random items placed, random units of any level (`ChooseRandomCreep`,
  `ChooseRandomNPBuilding`).
- **`tables`**: what `war3map.w3i` says of the game beyond its players:
  `InitUpgrades` (each player's: an upgrade researched, its highest level
  counting from 1, `SetPlayerTechResearched`; unavailable from a level,
  `SetPlayerTechMaxAllowed`; a function per player that has any),
  `InitTechTree` (what each can't make, `SetPlayerTechMaxAllowed` 0),
  `InitRandomGroups` (each group's row chosen by its chances, its ids put
  in `gg_rg_<its place, 000>`, `-1` for an empty cell or no row) and each
  item table's `ItemTable<number>_DropItems`, as a thing's own drops.
- **`objects`**: what `placed` needs of the types, read as World Editor
  reads it: the game's tables (`UnitBalance.slk` `isbldg`, `unitUI.slk`
  `teamColor`, `UnitAbilities.slk` `abilList` (a gold mine has `Agld`),
  `ItemData.slk`, `AbilityData.slk` `hero`,
  `*AbilityFunc.txt` `Orderon`/`Orderoff`), then the map's object data,
  a custom object taking its standard one's. World Editor's quirks: a
  custom ability's order is always written, `""` when its standard one
  has none (a standard ability with none gets no call). An item of a set
  of drops is written as itself whatever its level (Diablo III beta's of
  11 and 13); CruiserCommand's `war3map.j` writes one of level 50 as none
  (`-1`), which nothing in its files explains.
- **Hidden names** (`jass::unshadow`, JASS only): jass-vm lets a
  parameter or a local take any name; the game, only a global
  variable's, and inlining mustn't have a local take a global's place.
  Every parameter and local named as a global, a function, a native, a
  type (one the code names, the primitives) or `alias` is renamed
  (`x__l`), so the output reads as strict JASS (`shadowed-name`) and a
  function inlines where its global would have been hidden.
- **`uglify`**: shorter names, on the finished tree (`jass::Options`'s
  `uglify`, `jass::build_with`): every name the module declares that the
  game doesn't need as it is (its functions but `main` and `config`,
  globals, types; each function's parameters and locals) renamed to the
  shortest free one (`a` ... `Z`, `aa` ...), the names used most getting
  the shortest. Natives and whatever the module uses without declaring
  (the game's names) are kept and never given, nor are JASS's words. A
  function's locals and parameters take the shortest names again in each
  function, clear of what it uses and of every function, type and global
  (a local hides none: see below) (they're given names nothing else can
  have first, so a top-level name given later is never taken for one). A
  literal naming a function in `ExecuteFunc("F")` or a global in
  `TriggerRegisterVariableEvent(t, "udg_x", ...)` is renamed with it;
  where `ExecuteFunc` is given a name that isn't a literal, every function
  taking nothing keeps its name, and the build says so (`Built::notes`).
  Three maps' scripts come out with the same problems, rule by rule, at
  64% to 76% of their size.
- **`audio`**: how long a sound file plays, as World Editor works it out:
  a WAV's data over its bytes a second; an MP3's size from its first frame
  over that frame's bit rate (so a variable bit rate file with a Xing
  frame comes out longer than it plays), an ID3v1 tag at its end taken for
  128 bytes more; rounded to the millisecond. The caller reads the file.
- What a build does to the finished module, each by its own name
  (`jass::Options`, `[build]`), in this order, before names are
  shortened (`uglify`), for every output:
  - **`string_hash`** (`string_hash=1`): `StringHash("text")` of a
    literal the number the game gives: Storm's `SStrHash2` (pjass's
    `sstrhash.c`, from the game): Jenkins' lookup2, seed 0, `a`-`z` as
    `A`-`Z`, `/` as `\`. Only an ASCII literal shorter than its 1024-byte
    buffer (how the game hashes what isn't ASCII changed with versions);
    not when the code has a `StringHash` of its own. 10013 strings hash
    the same as `sstrhash.c` compiled (`lookup2_against_c`).
  - **`inline`** (`inline=1`): as JassHelper's, a one-line function's
    calls inlined where nothing can change (each parameter read once and
    in order, calls after them, not a `set` of a parameter, no local of
    the caller hiding a name the line reads).
  - **`dead_code`** (`dead_code=1`): the functions and globals nothing
    reachable from `main`, `config`, `ExecuteFunc("name")` or a class's
    methods uses left out (every function kept when an `ExecuteFunc`'s
    name is told only as the game runs).
  - **`ai_natives`** (always, JASS): `common.ai`'s natives the script
    calls (`Options::ai_natives`; `UnitAlive` ...) and neither it nor the
    game's `common.j`/`Blizzard.j` declares, declared as its natives
    (before its first function): the code uses them as the game's.
    `whole::script` declares them in the whole module first (jass-vm's
    program sees them too).
  - **`null_handles`** (always, `script=jass` only): the game's VM keeps
    a handle a local is left holding (it lets go of parameters' only), so
    each local of a type going back to `handle` (`Options::game_types`,
    `common.j`'s and UjAPI's types, and the code's own `type`) that is
    ever given what isn't null gets `set x = null` before every `return`
    and at its function's end (not where the code's own null is right
    before). A `return` reading such a local goes through a global of
    the return type (`wc3__ret_group`): set, nulls, returned. Local
    arrays aren't nulled. jass-vm's program, Lua and AngelScript get
    none (their VMs let go of everything). Last Guards: 477 functions.
- **`whole`**: a map's whole script (`whole::script`): the map's part
  made of its files, the code between its start and its end (the
  triggers' JASS, the map's custom script, the project's code, each with
  its dialect when its header names none: `from_jass::module_as`), built
  into the game's JASS. It knows no folders: every file comes from the
  caller's lookup (`Input::read`, and `read_patched` for the editor's
  files with their patches: `UI\WorldEditData.txt`): `war3map.w3i` (no
  map without it), `.w3r`, `.w3c`, `.w3s`, `.doo`, `Units.doo`, the
  object data, and the game's `UI\MiscData.txt`, `UI\SoundInfo\*.slk`,
  `Units\*.slk` and abilities' texts. `wc3-server`'s `build` gives it a
  project's.

## Reference: tests and what they taught

`cargo test`: each output is read back by `jass-rs` and must break no
rule of the group `strict`, have no duplicate, and check clean for names and
types; calls only go up.

`tests/real.rs`'s `built_scripts_check_clean` (ignored) reads scripts a
build wrote (`BUILT_FILES`) as the game does, over `JASS_GAME`: no
problem of names, types or `strict`'s. Diablo III beta's whole map built
with `inline=1` and `dead_code=1` (6 calls inlined, 53 functions and 66
globals left out)
and with `uglify=1` too: 0 problems (2026-11-25).

three-corridors (`../maps`: 95 textmacros, 13 Zinc blocks, 43 libraries
and 29 structs of Nestharus', Bribe's and BPower's: Table, Queue, Font,
TextSplat ...) built from its sources by `wc3 build`: 0 problems, and so
with `uglify=1`, `inline=1`, `dead_code=1` and `string_hash=1` (272
StringHashes worked out, 485 calls inlined, 311 functions and 60
globals left out; 7236 lines to 5629) (2026-11-25). What it taught, each
as JassHelper does: `key`s are constant integers of their own
(`lower::keys`, after modules are taken in); `function F` given to a
native or a function of the game's scripts taking a `boolexpr` is
`Condition(function F)`; a member of type `thistype` is of its struct's;
a struct's own `destroy` replaces the one made, `deallocate()` and
`allocate()` written bare are this one's and the struct's; a static
`operator []` is `s__S__staticgetindex`, apart from the instances'
`s__S__getindex`; `SCOPE_PREFIX` and `SCOPE_PRIVATE` are their scope's
strings (joined to a literal: one literal); debug lines are taken out (a
build isn't in debug mode); `static if` around declarations and among
members is chosen by `DEBUG_MODE`, `LIBRARY_` and the library's
constants.

`tests/manual.rs` (ignored) runs every example of JassHelper's manual
(`JASSHELPER_MANUAL`: its `topics` folder; a Zinc topic's as Zinc)
through the editor's parser and the build, and writes what each says to
`MANUAL_OUT`, for a person to read: an example may be a fragment, show
an error on purpose, or have the manual's own typo. From it (2026-11-25):
`/* */` nesting, `a:X`, `defaults nothing`, a cast as what's set
(`set C(x).z = 5`), a member `integer a[2]`, `S.destroy(x)`, `.size` of
a sized array or member, a nested scope's names (`Outer_Inner_name`,
`Inner_name` in `Outer`), a child's `allocate` through its parent's own
`create` (taking what it takes; in AngelScript that `create` made to make
the child), a global's or a member's value using a struct an error (it
panicked); an interface's members (a parent's to its structs: arrays
`s__I_x`, their defaults set by each struct's allocator; in AngelScript
its class's), `I.create(typeid)` (`s__I__create_by_type`: the struct's
`create` taking nothing, else its allocator; 0 for none), a function
interface's value from a function's name (`repeater3(2.0, double)`), a
static method (`f = S.m`) or an object's (`S.m`, taking its instance
first; in AngelScript `wcb__p_S_m` taking its number), `x.m.exists`
(known from the declarations, else by the instance's type). A class
named as a word of AngelScript's (`try`) is written with the build's
prefix. Then the big ones: more index space than one of the game's
arrays (sized arrays, `struct X[10000]`, `interface A[20000]`,
`extends array [20000]`, Zinc's: in JASS split into arrays of 8191 (`Options::array_size` but
the last: the game's `JASS_MAX_ARRAY_SIZE`, 8192 unless a modified game has more) behind
`wcb__ag_a`/`wcb__as_a`, `jass::split_big_arrays`), vJASS's 2D arrays
(`a[10][20]`, `a[i][j]`, `.width`/`.height`), dynamic arrays (`type T
extends E array [size(, space)]`: storage `s__T`, a free list,
`T.create`/`destroy`, `r[i]`, `T.size`, `T(x)`, `integer(x)`), Zinc's
function types, anonymous methods, `struct[N] X`, `struct X[]` (an array
struct), interface defaults `= value`; a struct's members written bare
in its methods; `//! inject main/config` with `//! dovjassinit` (the
injected `main` the map's, World Editor's replaced, the other `main`s
`InitCustomTriggers`), `//! loaddata` (an SLK made `wcb__loaddata_<n>`,
run after vJASS's initialization), `//! external` (run by the caller).
The whole of JassHelper's manual is read and built. What's left is in
[wc3-rs's docs/build.md](../wc3-rs/docs/build.md).

`tests/real.rs` (ignored) builds real scripts: `JASS_GAME` (folders with
the game's `common.j` and `Blizzard.j`) and `JASS_FILES` (each built
alone) or `JASS_DIR` (its `.j` files built together, the script written
next to them as `built.j.out`). The `war3map.j` of three maps build with
the problems of names and types they had and no more; the 752 triggers of
The Castle (the server's ignored test `wtg_jass_files` writes their JASS),
its variables and the header of its `war3map.wct` build into one script
whose only problems are the `gg_` names of the map's data, which the map's
script will make (the build's stage 2).

**Against World Editor.** `wc3 check-we <map or folder or .mpq>...`
(wc3-rs, `editor/src/check_we.rs`) has the original World Editor (wc3-we)
save a map, builds what it saved and compares the two scripts function by
function (`compare::modules`): statements on the IR, numbers by their
values, one off in the last digit the same (its angles). What a build makes
its own way counts as the same: the triggers set up in `main`, handles given
back, the order of destructables and items. Not compared: triggers whose
blocks World Editor makes functions (a build loops), sounds' lengths (no
sound in wc3-we). What worldedit.exe does is read there by the addresses in
wc3-we's `symbols/`; the code here names the function it follows.

Blizzard's 196 maps in `War3.mpq` and `War3x.mpq` (the campaign's and
melee): all the same, every file and every function compared. World Editor's own
bug not followed: it takes an id that ends in `Q` for a random group's
number and writes `-1`, so an item `I00Q` never drops (CruiserCommand, the
one difference there). A change of the map's
part is checked by that run (20 minutes, `--jobs 10`).
