//! A map's whole script: the map's part ([`crate::map`], [`crate::placed`],
//! [`crate::tables`]) made of its files, the triggers and the code between
//! its start and its end, built into the game's JASS ([`crate::jass`]).
//!
//! It knows no folders and no projects: every file comes from `read`, the
//! project's lookup (the game's folders, then the map's roots, the last
//! that has a file winning), and the code comes as texts, already made
//! (the triggers' JASS) or as written (the map's custom script, the
//! project's code). The caller (`wc3-server`'s `build`) knows where each
//! is.

use std::collections::HashSet;

use crate::from_jass::Source;
use crate::ir::{Error, Module, Origin};
use crate::map::{GameData, Map};
use crate::objects::Objects;

/// The game's tables of its sounds (`UI\SoundInfo`): what `GameData`
/// reads a sound's label from. Their names are the game's files', not
/// data in them.
const SOUND_TABLES: &[&str] = &[
    "AbilitySounds.slk",
    "AmbienceSounds.slk",
    "AnimSounds.slk",
    "DialogSounds.slk",
    "EnvironmentSounds.slk",
    "MIDISounds.slk",
    "UISounds.slk",
    "UnitAckSounds.slk",
    "UnitCombatSounds.slk",
];

/// What a whole script is made of.
pub struct Input<'a> {
    /// A file by its name in the map or the game (`war3map.w3i`,
    /// `Units\UnitBalance.slk`), as the lookup finds it.
    pub read: &'a dyn Fn(&str) -> Option<Vec<u8>>,
    /// An editor's file of text with the project's patches on it
    /// (`UI\WorldEditData.txt`).
    pub read_patched: &'a dyn Fn(&str) -> Option<String>,
    /// The triggers' variables (`wtg_rs::jass::map_variable`).
    pub variables: Vec<wtg_rs::jass::MapVariable>,
    /// The triggers run at map initialization, by their names in the
    /// script (`wtg_rs::jass::initialization_triggers`).
    pub initialization: Vec<String>,
    /// The code, in its order: the triggers' JASS, the map's custom
    /// script, the project's code.
    pub code: Vec<Code>,
    /// Shorter names ([`crate::uglify`]).
    pub uglify: bool,
    /// One-line functions' calls inlined ([`crate::inline`]).
    pub inline: bool,
    /// What nothing reachable uses left out ([`crate::dead_code`]).
    pub dead_code: bool,
    /// `StringHash` of a literal worked out ([`crate::string_hash`]).
    pub string_hash: bool,
    /// The language written ([`crate::jass::Script`]).
    pub script: crate::jass::Script,
    /// Where JassHelper's `//! import "path"` in a file of the code leads
    /// ([`crate::preprocess::Import`]).
    pub import: &'a crate::preprocess::Import<'a>,
    /// The program for wc3-run's VM made too ([`crate::bytecode`]: a
    /// map's `[jass] vm=1`).
    pub program: bool,
    /// The elements of one of the game's arrays
    /// ([`crate::jass::Options::array_size`]).
    pub array_size: i64,
    /// Its author's AngelScript, one script with what's made
    /// ([`crate::jass::Options::beside`]).
    pub beside: crate::jass::Beside,
}

/// A piece of code: its name (a `.zn` one is Zinc), its text, and the
/// dialect its settings give (its project's, its header's over them).
#[derive(Debug, Clone, PartialEq)]
pub struct Code {
    pub name: String,
    pub text: String,
    pub dialect: jass_rs::Dialect,
}

/// What a whole build made.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Script {
    /// `war3map.j`.
    pub text: String,
    /// What it says about the build (names left long, and why).
    pub notes: Vec<String>,
    /// What's wrong with the script, which is made all the same
    /// ([`crate::jass::Built::problems`]).
    pub problems: Vec<Error>,
    /// JassHelper's `//! external`s, to run on the map once it's written.
    pub externals: Vec<crate::ir::External>,
    /// The program for wc3-run's VM ([`crate::bytecode::FILE`]), when
    /// asked for and made.
    pub program: Option<Vec<u8>>,
    /// Why the program asked for isn't made (the script is all the same).
    pub program_problems: Vec<Error>,
}

/// The map's whole script, or why it can't be made.
pub fn script(input: &Input) -> Result<Script, Vec<Error>> {
    let (start, code, end) = parts(input)?;
    let externals = code.externals.clone();
    let mut whole = start;
    whole.append(code);
    whole.append(end);
    let read = input.read;
    let text = |name: &str| read(name).map(|b| String::from_utf8_lossy(&b).into_owned());
    // The game's natives and functions, for hooks of them.
    let (common_j, blizzard_j) = (text("Scripts\\common.j").unwrap_or_default(), text("Scripts\\Blizzard.j").unwrap_or_default());
    let game: Vec<crate::ir::Signature> = [&common_j, &blizzard_j].iter().flat_map(|t| crate::from_jass::signatures(t)).collect();
    let game_types = crate::from_jass::types(&common_j);
    // common.ai's natives: the code calls them as the game's, the script
    // declares those it calls (the program's too).
    let ai_natives: Vec<crate::ir::Signature> = text("Scripts\\common.ai").map(|t| crate::from_jass::native_signatures(&t)).unwrap_or_default();
    crate::jass::declare_ai_natives(&mut whole, &ai_natives, &game);
    let jvm = input.script == crate::jass::Script::Jvm;
    let (program, program_problems) = match (input.program || jvm).then(|| crate::bytecode::of(&whole, &game, &common_j, &blizzard_j, input.array_size)) {
        Some(Ok(p)) => (Some(p), Vec::new()),
        Some(Err(e)) => (None, e),
        None => (None, Vec::new()),
    };
    // AngelScript's: common.j's names in Jass::, what's used of Blizzard.j.
    let scripts = input.script == crate::jass::Script::AngelScript;
    let (common_j, blizzard_j) = if scripts { (common_j, blizzard_j) } else { Default::default() };
    let built = crate::jass::build_with(&whole, &crate::jass::Options { uglify: input.uglify, inline: input.inline, dead_code: input.dead_code, string_hash: input.string_hash, game, script: input.script, common_j, blizzard_j, game_types, ai_natives, array_size: input.array_size, beside: input.beside.clone() })?;
    // The program alone in the map: the game's script its declarations.
    let (program, program_problems) = match program {
        Some(p) if jvm => match crate::bytecode::with_script(&p, built.script.as_bytes()) {
            Ok(p) => (Some(p), program_problems),
            Err(e) => (None, vec![Error { origin: Origin::file("the build"), message: e }]),
        },
        other => (other, program_problems),
    };
    Ok(Script { text: built.script, notes: built.notes, problems: built.problems, externals, program, program_problems })
}

/// What the build makes of the map's files alone, around the code
/// ([`crate::map::start`] and [`crate::map::end`]): `config`, `main`'s two
/// parts, `InitCustomTeams` ... as their functions, in that order. A
/// function of the code of one of these names would be a second (but
/// `main` and `config`, whose parts merge).
pub fn map_part(input: &Input) -> Result<Module, Vec<Error>> {
    let (mut start, _, end) = parts(input)?;
    start.append(end);
    Ok(start)
}

/// The map's part before the code, the code, the map's part after it.
fn parts(input: &Input) -> Result<(Module, Module, Module), Vec<Error>> {
    let read = input.read;
    let error = |file: &str, message: String| vec![Error { origin: Origin::file(file), message }];
    let text = |name: &str| read(name).map(|b| String::from_utf8_lossy(&b).into_owned());

    let Some(info_bytes) = read("war3map.w3i") else {
        return Err(error("war3map.w3i", "the map has no war3map.w3i".into()));
    };
    let info = w3i_rs::parse(&info_bytes).map_err(|e| error("war3map.w3i", format!("{e}")))?;

    // What the game's files say: its margins, lights, sounds' labels.
    let mut game = GameData::read(&text("UI\\MiscData.txt").unwrap_or_default(), &(input.read_patched)("UI\\WorldEditData.txt").unwrap_or_default());
    for t in SOUND_TABLES {
        if let Some(s) = text(&format!("UI\\SoundInfo\\{t}")) {
            game.add_sound_info(&s);
        }
    }

    // What the types are: the game's tables, then the map's object data.
    let mut objects = Objects::of_game(&text);
    for (name, kind) in [("war3map.w3u", w3abdhqtu_rs::Kind::Unit), ("war3map.w3t", w3abdhqtu_rs::Kind::Item), ("war3map.w3a", w3abdhqtu_rs::Kind::Ability)] {
        if let Some(b) = read(name) {
            objects.add_object_data(&w3abdhqtu_rs::parse(&b, kind).map_err(|e| error(name, format!("{e}")))?);
        }
    }

    let regions = read("war3map.w3r").map(|b| w3r_rs::parse(&b).map_err(|e| error("war3map.w3r", format!("{e}")))).transpose()?;
    let cameras = read("war3map.w3c").map(|b| w3c_rs::parse(&b, w3c_rs::Layout::from_w3i_version(info.version)).map_err(|e| error("war3map.w3c", format!("{e}")))).transpose()?;
    let sounds = read("war3map.w3s").map(|b| w3s_rs::parse(&b).map_err(|e| error("war3map.w3s", format!("{e}")))).transpose()?;
    let doodads = read("war3map.doo").map(|b| doo_rs::parse_doodads_any(&b).map_err(|e| error("war3map.doo", format!("{e}")))).transpose()?;
    let terrain = read("war3map.w3e").and_then(|b| w3e_rs::parse(&b).ok());
    let units = read("war3mapUnits.doo").map(|b| doo_rs::parse_units_any(&b).map_err(|e| error("war3mapUnits.doo", format!("{e}")))).transpose()?;

    // The code first: what it uses names the placed things it needs.
    // All of it at once: JassHelper's textmacros run across files.
    let sources: Vec<(Source, jass_rs::Dialect)> = input.code.iter().map(|c| (Source { name: &c.name, text: &c.text }, c.dialect)).collect();
    // The game's declarations: an overload's arguments' types by them.
    let game_declared: Vec<jass_rs::names::Declarations> = ["Scripts\\common.j", "Scripts\\Blizzard.j"]
        .iter()
        .filter_map(|n| read(n))
        .filter_map(|b| jass_rs::parse(&String::from_utf8_lossy(&b)).ok())
        .map(|p| jass_rs::names::Declarations::of(&p))
        .collect();
    let env: Vec<&jass_rs::names::Declarations> = game_declared.iter().collect();
    let code = crate::from_jass::module_with_env(&sources, input.import, &env)?;
    let mut used: HashSet<String> = crate::map::used_names(&code);
    used.extend(input.beside.uses.iter().cloned());
    // The sound's file as the game finds it (`.flac` before `.wav`).
    let duration = |f: &str| crate::resource::find(f, crate::resource::Kind::Sound, |n| read(n)).and_then(|(_, b)| crate::audio::duration_ms(&b));

    let map = Map {
        info: &info,
        variables: &input.variables,
        initialization: &input.initialization,
        regions: regions.as_ref(),
        cameras: cameras.as_ref(),
        sounds: sounds.as_ref(),
        duration: &duration,
        doodads: doodads.as_ref(),
        units: units.as_ref(),
        objects: &objects,
        used: &used,
        terrain: terrain.as_ref(),
    };
    Ok((crate::map::start(&map, &game)?, code, crate::map::end(&map)))
}

#[cfg(test)]
#[path = "whole.test.rs"]
mod tests;
