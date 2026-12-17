//! A map's assets (`assets.bni`; website-rs README "Asset store"): the
//! models and textures it uses beside the game's, read the same by the
//! editor, the build and wc3-run: what's here.
//!
//! ```text
//! [model]                          // the game's: not downloaded, read
//! name=Jaina in blue               // with these textures
//! ingame=Units\Human\Jaina\Jaina.mdx
//! textures=e41b…,,
//!
//! [model]                          // the store's: downloaded
//! name=Knight Paul
//! hash=3f9a…
//! textures=e41b…,,77aa…            // a model's textures, in its order
//! portrait=51c0…                   // (or a path of the game's)
//! portrait_textures=e41b…
//!
//! [texture]
//! name=Paul's icon
//! hash=5d20…
//! ```
//!
//! - **`ingame` or `hash`** is where the model is from: the player's own
//!   game, or the store's file of that key (64 hex digits). A hash of one
//!   of the game's files ([`game_path`]) is the game's too: nothing of the
//!   game's is ever downloaded.
//! - **`textures=`** by the model's places, in its order; an empty one is
//!   as the model has it (a store's model has none: a team's colour, one
//!   missing). `emitters=` the same for its emitters' models: a hash, or
//!   `bundle:…` of another section.
//! - **The map names an asset `bundle:<hash>`** ([`Asset::reference`]):
//!   the SHA-256 of all it says but its `name`. So the same thing is there
//!   once, on every computer called the same, and may be renamed freely;
//!   changed, it's another thing. A model's is written with `.mdx`
//!   ([`Asset::path`]): the game's effects open none without it.
//! - **The game's own portrait** of a model of the game's follows it
//!   without a word: what's replaced in the model is in the portrait.
//! - **Without `name`, `ingame` is read so wherever it's used**: the
//!   game's own Jaina in other textures. A `[texture]` with `ingame` and
//!   `hash`: that texture of the game's, for every model.
//! - **In the game** ([`Catalog`]) a model is at `bundle:<hash>.mdx`, its
//!   portrait at `bundle:<hash>_Portrait.mdx`, a texture at
//!   `bundle:<hash>.<ext>`; the store's textures models name at
//!   `<key>.<ext>`. wc3-run puts them over the game's files; a
//!   `compatible=1` build puts them in the map.
//! - **A store's icon has its disabled button** ([`DISBTN`]): a texture
//!   of 64×64 (a classic button's) is made one where the game asks for it
//!   (`ReplaceableTextures\CommandButtonsDisabled\DIS` and its path's
//!   last part, Game.dll 0x6F320846's `%sDIS%s`): `DISbundle:<hash>`, an
//!   `ingame=` one's `DISBTN….blp`. Half its colour and the classic
//!   disabled frame over it, as wc3-rs's `classic` icon set makes them
//!   (checked against the game's own). A section of that path is read
//!   instead.
//! - **A file is checked against its key** as it's kept ([`Kept::put`]):
//!   a model's bytes' SHA-256, a texture's first mip (blp-rs `key`).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

/// Its name in the map.
pub const FILE: &str = "assets.bni";
/// What an asset's name in the map's data starts with.
pub const REFERENCE: &str = "bundle:";

/// Every texture and model of 1.26a: its key, its path (made by
/// website-rs examples/game_files).
pub const GAME_FILES: &str = include_str!("game-files.tsv");

static GAME_PATHS: LazyLock<HashMap<&'static str, &'static str>> = LazyLock::new(|| {
    let mut out = HashMap::new();
    for (key, path) in GAME_FILES.lines().filter_map(|l| l.split_once('\t')) {
        out.entry(key).or_insert(path);
    }
    out
});

/// The path in the game of the file with this key, if it's the game's.
pub fn game_path(key: &str) -> Option<&'static str> {
    GAME_PATHS.get(key).copied()
}

/// A key: 64 hex digits.
pub fn is_key(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// A file's source.
#[derive(Debug, Clone, PartialEq, Eq)]
enum From {
    Key(String),
    Game(String),
}

impl From {
    fn of_key(k: &str) -> From {
        match game_path(k) {
            Some(p) => From::Game(p.into()),
            None => From::Key(k.into()),
        }
    }
}

/// A section.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Asset {
    pub line: usize,
    /// A `[model]`, else a `[texture]`.
    pub model: bool,
    pub name: Option<String>,
    pub ingame: Option<String>,
    pub hash: Option<String>,
    /// (Empty: as the model has it.)
    pub textures: Vec<String>,
    pub emitters: Vec<String>,
    /// A key, or a path of the game's.
    pub portrait: Option<String>,
    pub portrait_textures: Vec<String>,
}

impl Asset {
    /// What the map's data names it by: `bundle:<hash>`, the hash of all
    /// it says but its name, as lines in this order, what's empty left out.
    pub fn reference(&self) -> String {
        let mut said = String::from(if self.model { "model\n" } else { "texture\n" });
        let list = |l: &[String]| l.join(",").trim_end_matches(',').to_string();
        for (k, v) in [
            ("ingame", self.ingame.as_deref().unwrap_or("").to_ascii_lowercase()),
            ("hash", self.hash.clone().unwrap_or_default()),
            ("textures", list(&self.textures)),
            ("emitters", list(&self.emitters)),
            ("portrait", self.portrait.as_deref().unwrap_or("").to_ascii_lowercase()),
            ("portrait_textures", list(&self.portrait_textures)),
        ] {
            if !v.is_empty() {
                said += &format!("{k}={v}\n");
            }
        }
        format!("{REFERENCE}{}", sha_hex(said.as_bytes()))
    }

    /// [`reference`](Self::reference) as a field of the map's data takes
    /// it: a model's with `.mdx`, the game opens none without it but a
    /// unit's (AddSpecialEffect, a missile ...); a texture's as it is.
    pub fn path(&self) -> String {
        self.reference() + if self.model { ".mdx" } else { "" }
    }

    /// The game's path it's read at in place of the game's file, if it is.
    pub fn in_place(&self) -> Option<&str> {
        self.ingame.as_deref().filter(|_| self.name.is_none() || !self.model)
    }

    /// As it's written.
    pub fn text(&self) -> String {
        let mut out = String::from(if self.model { "[model]\n" } else { "[texture]\n" });
        for (k, v) in [
            ("name", self.name.clone()),
            ("ingame", self.ingame.clone()),
            ("hash", self.hash.clone()),
            ("textures", Some(self.textures.join(","))),
            ("emitters", Some(self.emitters.join(","))),
            ("portrait", self.portrait.clone()),
            ("portrait_textures", Some(self.portrait_textures.join(","))),
        ] {
            if let Some(v) = v.filter(|v| v.contains(|c| c != ',')) {
                out += &format!("{k}={v}\n");
            }
        }
        out
    }
}

/// `assets.bni` read, and what's wrong in it (a line, why): a section
/// with something wrong is left out.
pub fn parse(text: &str) -> (Vec<Asset>, Vec<(usize, String)>) {
    let mut out: Vec<Asset> = Vec::new();
    let mut issues = Vec::new();
    for s in &bni_rs::parse_text(text).sections {
        match section(s) {
            Ok(a) => match out.iter().find(|o| o.reference() == a.reference()) {
                Some(o) => issues.push((s.line, format!("the same as {} (line {})", label(o), o.line))),
                None => out.push(a),
            },
            Err(e) => issues.push(e),
        }
    }
    (out, issues)
}

/// What it's called in a list.
pub fn label(a: &Asset) -> String {
    a.name.clone().or(a.ingame.clone()).or(a.hash.as_ref().map(|h| h[..8].to_string())).unwrap_or_default()
}

fn section(s: &bni_rs::ast::Section) -> Result<Asset, (usize, String)> {
    let kind = s.name.text.trim();
    if kind != "model" && kind != "texture" {
        return Err((s.line, format!("[{kind}]: a section is [model] or [texture]")));
    }
    let mut a = Asset { line: s.line, model: kind == "model", ..Default::default() };
    for item in &s.items {
        let Some(key) = item.key.as_ref().map(|k| k.text.trim().to_string()) else { continue };
        let value = item.value_text().trim().to_string();
        let bad = |why: &str| Err((item.line, format!("{key}={value}: {why}")));
        let hash = |v: &str| is_key(v).then(|| v.to_ascii_lowercase());
        let path = |v: &str| v.replace('/', "\\");
        let textures = || -> Option<Vec<String>> { value.split(',').map(str::trim).map(|v| if v.is_empty() { Some(String::new()) } else { hash(v) }).collect() };
        match key.as_str() {
            "name" => a.name = Some(value).filter(|v| !v.is_empty()),
            "ingame" => {
                let e = ext_of(&value);
                if if a.model { e != "mdx" } else { !matches!(e.as_str(), "blp" | "tga") } {
                    return bad(if a.model { "a path of the game's with .mdx" } else { "a path of the game's with .blp or .tga" });
                }
                a.ingame = Some(path(&value));
            }
            "hash" => match hash(&value) {
                Some(h) => a.hash = Some(h),
                None => return bad("a file's hash: 64 hex digits"),
            },
            "textures" | "portrait_textures" if a.model => match textures() {
                Some(l) if key == "textures" => a.textures = l,
                Some(l) => a.portrait_textures = l,
                None => return bad("hashes by commas, in the model's order; an empty one is as the model has it"),
            },
            "emitters" if a.model => {
                let l: Option<Vec<String>> = value.split(',').map(str::trim).map(|v| if v.is_empty() || v.strip_prefix(REFERENCE).is_some_and(is_key) { Some(v.to_string()) } else { hash(v) }).collect();
                match l {
                    Some(l) => a.emitters = l,
                    None => return bad("hashes (or bundle:…) by commas, by the model's emitters"),
                }
            }
            "portrait" if a.model => match hash(&value) {
                Some(h) => a.portrait = Some(h),
                None if ext_of(&value) == "mdx" => a.portrait = Some(path(&value)),
                None => return bad("a file's hash, or a path of the game's with .mdx"),
            },
            _ => return bad(if a.model { "not name, ingame, hash, textures, emitters, portrait or portrait_textures" } else { "not name, ingame or hash" }),
        }
    }
    let wrong = match (a.model, &a.ingame, &a.hash) {
        (true, None, None) => "a model is the game's (ingame=) or a downloaded one (hash=)",
        (true, Some(_), Some(_)) => "ingame= or hash=, not both: a model is from one place",
        (false, _, None) => "a texture has its hash=",
        _ => return Ok(a),
    };
    Err((s.line, wrong.into()))
}

fn ext_of(path: &str) -> String {
    path.rsplit_once('.').map_or(String::new(), |(_, e)| e.to_ascii_lowercase())
}

/// `new` put in `text` (the rest as it is): a thing there already left
/// so; one read in place of a file of the game's (`in_place`) over the
/// one there was. The text, and the sections as they are in it now.
pub fn put(text: &str, new: &[Asset]) -> (String, Vec<Asset>) {
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    let mut out = Vec::new();
    for n in new {
        let (there, _) = parse(&lines.join("\n"));
        if let Some(o) = there.iter().find(|o| o.reference() == n.reference()) {
            out.push(o.clone());
            continue;
        }
        let same = |o: &&Asset| o.model == n.model && o.in_place().zip(n.in_place()).is_some_and(|(a, b)| a.eq_ignore_ascii_case(b));
        if let Some(o) = there.iter().find(same) {
            let from = o.line - 1;
            let head = |l: &String| l.trim_start().starts_with('[');
            let mut to = (from + 1..lines.len()).find(|&i| head(&lines[i])).unwrap_or(lines.len());
            // What's said over the next section is the next one's.
            while to > from + 1 && (lines[to - 1].trim().is_empty() || lines[to - 1].trim_start().starts_with("//")) {
                to -= 1;
            }
            lines.splice(from..to, n.text().lines().map(String::from));
        } else {
            if lines.last().is_some_and(|l| !l.trim().is_empty()) {
                lines.push(String::new());
            }
            lines.extend(n.text().lines().map(String::from));
        }
        out.push(n.clone());
    }
    (lines.join("\n") + "\n", out)
}

/// The assets `text` (a file of the map's data, its script) names:
/// `bundle:<hash>`, each once.
pub fn references(text: &[u8]) -> BTreeSet<String> {
    let start = REFERENCE.as_bytes();
    let mut out = BTreeSet::new();
    for i in 0..text.len().saturating_sub(start.len() + 63) {
        if text[i] == start[0]
            && text[i..].starts_with(start)
            && let Ok(key) = std::str::from_utf8(&text[i + start.len()..i + start.len() + 64])
            && is_key(key)
        {
            out.insert(format!("{REFERENCE}{}", key.to_ascii_lowercase()));
        }
    }
    out
}

/// The classic disabled button's frame (64×64): over the icon at half
/// its colour it darkens the rest to about half, as the game's are.
/// wc3-rs's `classic` icon set draws its `DISBTN` with it too.
pub const DISBTN: &[u8] = include_bytes!("disbtn.png");

/// Where the game asks for the disabled button of the icon at `path`.
pub fn disabled_of(path: &str) -> String {
    let file = path.rsplit(['\\', '/']).next().unwrap_or(path);
    format!("ReplaceableTextures\\CommandButtonsDisabled\\DIS{file}")
}

/// `bytes` (a texture, `ext` its kind) as the disabled button: none if
/// it isn't a classic button's 64×64; written as `ext` says.
pub fn disabled_button(bytes: &[u8], ext: &str) -> Option<Result<Vec<u8>, String>> {
    let img = if ext == "tga" { image::load_from_memory_with_format(bytes, image::ImageFormat::Tga).map(|i| i.into_rgba8()).ok()? } else { blp::AnyImage::from_buffer(bytes).ok()?.decode_frame(0).ok()? };
    if img.dimensions() != (64, 64) {
        return None;
    }
    let mut out = img;
    for p in out.pixels_mut() {
        let l = 0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32;
        for c in &mut p.0[..3] {
            *c = (*c as f32 + (l - *c as f32) * 0.5).round().clamp(0.0, 255.0) as u8;
        }
    }
    let frame = image::load_from_memory_with_format(DISBTN, image::ImageFormat::Png).expect("the frame").into_rgba8();
    image::imageops::overlay(&mut out, &frame, 0, 0);
    Some(match ext {
        "tga" => {
            let mut b = Vec::new();
            image::codecs::tga::TgaEncoder::new(&mut b).encode(out.as_raw(), 64, 64, image::ExtendedColorType::Rgba8).map(|_| b).map_err(|e| e.to_string())
        }
        _ => blp::AnyImage::from_rgba(out.into_raw(), 64, 64).and_then(|i| i.encode(&blp::EncodeOptions::Blp { quality: 90, mip_options: None, raw: None })).map_err(|e| format!("{e:?}")),
    })
}

/// How a file is made.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Recipe {
    /// A texture as it is.
    Texture(String),
    /// A texture's disabled button ([`disabled_button`]).
    Disabled(String),
    /// A model, with these of its textures and emitters' models.
    Model { from: From, textures: Vec<String>, emitters: Vec<String> },
    /// The game's own portrait (the first path) of the game's model (the
    /// second) in other textures: those of them it names too.
    Portrait { of: String, model: String, textures: Vec<String> },
}

/// What a map's assets are in the game: each file's name, how it's made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Catalog {
    /// By its name in lowercase, a texture at `bundle:` without its
    /// extension (its file's: known once it's here).
    files: BTreeMap<String, (String, Recipe)>,
    /// The store's textures and models named by those.
    named: BTreeSet<String>,
    kept: Kept,
}

impl Catalog {
    pub fn new(assets: &[Asset], kept: Kept) -> Catalog {
        let mut out = Catalog { files: BTreeMap::new(), named: BTreeSet::new(), kept };
        for a in assets {
            let at = a.reference();
            if !a.model {
                let hash = a.hash.clone().unwrap_or_default();
                if let Some(p) = &a.ingame {
                    out.add(p, Recipe::Texture(hash.clone()));
                }
                out.add(&at, Recipe::Texture(hash));
                continue;
            }
            let from = match (&a.ingame, &a.hash) {
                (Some(p), _) => From::Game(p.clone()),
                (None, Some(h)) => From::of_key(h),
                (None, None) => continue,
            };
            let model = Recipe::Model { from: from.clone(), textures: a.textures.clone(), emitters: a.emitters.clone() };
            // Its own, else the game's of the game's model.
            let said = |from| Some(Recipe::Model { from, textures: a.portrait_textures.clone(), emitters: Vec::new() });
            let portrait = match (&a.portrait, &from) {
                (Some(p), _) if is_key(p) => said(From::of_key(p)),
                (Some(p), _) => said(From::Game(p.clone())),
                (None, From::Game(p)) if !a.portrait_textures.is_empty() => said(From::Game(portrait_of(p))),
                (None, From::Game(p)) => Some(Recipe::Portrait { of: portrait_of(p), model: p.clone(), textures: a.textures.clone() }),
                (None, From::Key(_)) => None,
            };
            let in_place = a.in_place().map(String::from);
            for at in in_place.into_iter().chain([format!("{at}.mdx")]) {
                out.add(&at, model.clone());
                if let Some(p) = &portrait {
                    out.add(&portrait_of(&at), p.clone());
                }
            }
            for k in a.textures.iter().chain(&a.emitters).chain(&a.portrait_textures).filter(|k| is_key(k) && game_path(k).is_none()) {
                out.named.insert(k.clone());
            }
        }
        // The textures' disabled buttons, after all: a section of that
        // path is read instead.
        for a in assets.iter().filter(|a| !a.model) {
            let hash = a.hash.clone().unwrap_or_default();
            for at in a.ingame.iter().cloned().chain([a.reference()]) {
                out.add(&disabled_of(&at), Recipe::Disabled(hash.clone()));
            }
        }
        out
    }

    fn add(&mut self, name: &str, r: Recipe) {
        self.files.entry(lower(name)).or_insert_with(|| (name.to_string(), r));
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// Every file's name (the store's not here left out: what they're
    /// called isn't known yet).
    pub fn names(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for (name, r) in self.files.values() {
            match r {
                Recipe::Texture(k) if name.starts_with(REFERENCE) => out.extend(self.ext(k).map(|e| format!("{name}.{e}"))),
                Recipe::Disabled(k) if !name.contains('.') => out.extend(self.ext(k).map(|e| format!("{name}.{e}"))),
                _ => out.push(name.clone()),
            }
        }
        out.extend(self.named.iter().filter_map(|k| self.kept.name(k)));
        out
    }

    /// A texture's extension: its file's.
    fn ext(&self, key: &str) -> Option<String> {
        match game_path(key) {
            Some(p) => Some(ext_of(p)),
            None => self.kept.name(key).map(|n| ext_of(&n)),
        }
    }

    /// The store's files it's made of, by their keys, each once.
    pub fn keys(&self) -> Vec<String> {
        let mut out = self.named.clone();
        for (_, r) in self.files.values() {
            match r {
                Recipe::Texture(k) if game_path(k).is_none() => out.insert(k.clone()),
                Recipe::Model { from: From::Key(k), .. } => out.insert(k.clone()),
                _ => false,
            };
        }
        out.into_iter().collect()
    }

    /// Those of them not on this computer.
    pub fn lacks(&self) -> Vec<String> {
        self.keys().into_iter().filter(|k| self.kept.name(k).is_none()).collect()
    }

    /// The game's files whose bytes it's made of, by their paths, each once.
    pub fn of_game(&self) -> Vec<String> {
        let all: BTreeSet<String> = self
            .files
            .values()
            .flat_map(|(_, r)| match r {
                Recipe::Texture(k) => game_path(k).map(String::from).into_iter().collect(),
                Recipe::Model { from: From::Game(p), .. } => vec![p.clone()],
                Recipe::Portrait { of, model, .. } => vec![of.clone(), model.clone()],
                _ => Vec::new(),
            })
            .collect();
        all.into_iter().collect()
    }

    /// The file `name` made, the game's files by `game`. None: not one of
    /// these (a portrait the game hasn't: not one either); an error: what
    /// it lacks.
    pub fn make(&self, name: &str, game: impl Fn(&str) -> Option<Vec<u8>>) -> Option<Result<Vec<u8>, String>> {
        let name = lower(name);
        let (stem, ext) = name.rsplit_once('.')?;
        if self.named.contains(stem) {
            return (self.kept.name(stem)? == name).then(|| self.kept.read(stem).ok_or_else(|| format!("{stem} isn't downloaded")));
        }
        let r = match self.files.get(&name) {
            Some((_, r)) => r,
            None => match self.files.get(stem) {
                Some((_, r @ (Recipe::Texture(k) | Recipe::Disabled(k)))) if self.ext(k).as_deref() == Some(ext) => r,
                _ => return None,
            },
        };
        let read = |from: &From| match from {
            From::Key(k) => self.kept.read(k).ok_or_else(|| format!("{k} isn't downloaded")),
            From::Game(p) => game(p).ok_or_else(|| format!("{p} isn't in the game")),
        };
        Some(match r {
            Recipe::Texture(k) => read(&From::of_key(k)),
            Recipe::Disabled(k) => match read(&From::of_key(k)) {
                Ok(b) => return disabled_button(&b, &self.ext(k).filter(|_| self.files.get(&name).is_none()).unwrap_or_else(|| ext.to_string())),
                Err(e) => Err(e),
            },
            Recipe::Portrait { of, model, textures } => {
                let bytes = game(of)?;
                let named = |b: &[u8]| mdx_rs::parse(b).map(|m| mdx_rs::parts::files(&m)).unwrap_or_default();
                let by: HashMap<String, &String> = named(&game(model).unwrap_or_default())
                    .into_iter()
                    .filter_map(|(at, p)| match at {
                        mdx_rs::parts::Named::Texture(i) => Some((mdx_rs::parts::game_path(&p), textures.get(i).filter(|t| !t.is_empty())?)),
                        _ => None,
                    })
                    .collect();
                let to: HashMap<_, _> = named(&bytes).into_iter().filter_map(|(at, p)| Some((format!("{at:?}"), self.at(by.get(&mdx_rs::parts::game_path(&p))?)?))).collect();
                dress(&bytes, |at| to.get(&format!("{at:?}")).cloned())
            }
            Recipe::Model { from, textures, emitters } => match read(from) {
                Err(_) if matches!(from, From::Game(_)) && stem.ends_with("_portrait") => return None,
                Err(e) => Err(e),
                Ok(b) => dress(&b, |at| match at {
                    mdx_rs::parts::Named::Texture(i) => self.at(textures.get(i)?),
                    mdx_rs::parts::Named::EmitterModel(i) => self.at(emitters.get(i)?),
                }),
            },
        })
    }

    /// The path a model names `what` by: the game's, the store's
    /// `<key>.<ext>`, another section's.
    fn at(&self, what: &str) -> Option<String> {
        if what.is_empty() {
            return None;
        }
        if what.starts_with(REFERENCE) {
            return Some(format!("{what}.mdx"));
        }
        Some(match game_path(what) {
            Some(p) => p.into(),
            None => self.kept.name(what).unwrap_or_else(|| format!("{what}.blp")),
        })
    }
}

fn lower(name: &str) -> String {
    name.replace('/', "\\").to_ascii_lowercase()
}

/// A model's portrait's path, as the game makes it.
pub fn portrait_of(path: &str) -> String {
    format!("{}_Portrait.mdx", path.rsplit_once('.').map_or(path, |(s, _)| s))
}

/// A model with a path in each place said.
fn dress(bytes: &[u8], to: impl Fn(mdx_rs::parts::Named) -> Option<String>) -> Result<Vec<u8>, String> {
    let mut m = mdx_rs::parse(bytes).map_err(|e| format!("not read as a model: {e}"))?;
    mdx_rs::parts::dress(&mut m, to);
    m.to_bytes().map_err(|e| format!("not written as a model: {e}"))
}

/// The SHA-256 of `bytes`, in hex.
pub fn sha_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// What kind of file it is, by its bytes: its extension.
fn kind(bytes: &[u8]) -> &'static str {
    match bytes.get(..4) {
        Some(b"MDLX") => "mdx",
        Some(b"BLP0" | b"BLP1" | b"BLP2") => "blp",
        Some(b"DDS ") => "dds",
        _ => "tga",
    }
}

/// The key a file is known by: a model's (without paths) its bytes', a
/// texture's its first mip's.
pub fn key_of(bytes: &[u8]) -> Result<String, String> {
    match kind(bytes) {
        "mdx" => Ok(sha_hex(bytes)),
        _ => blp::key::texture_key(bytes).map_err(|e| format!("not read as a texture: {e:?}")),
    }
}

/// The store's files on this computer, one folder for every map and
/// program of ours: `aa/bb/<key>.<ext>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept(pub PathBuf);

impl Kept {
    /// The user's: `assets` in [`settings_folder`]; `WC3_ASSETS`: another.
    pub fn user() -> Kept {
        match std::env::var_os("WC3_ASSETS").filter(|v| !v.is_empty()) {
            Some(f) => Kept(f.into()),
            None => Kept(settings_folder().unwrap_or_else(std::env::temp_dir).join("assets")),
        }
    }

    fn folder(&self, key: &str) -> Option<PathBuf> {
        is_key(key).then(|| self.0.join(&key[..2]).join(&key[2..4]))
    }

    /// `<key>.<ext>`, if it's here.
    pub fn name(&self, key: &str) -> Option<String> {
        let dir = self.folder(key)?;
        ["blp", "mdx", "tga", "dds"].iter().map(|e| format!("{key}.{e}")).find(|n| dir.join(n).is_file())
    }

    pub fn read(&self, key: &str) -> Option<Vec<u8>> {
        std::fs::read(self.folder(key)?.join(self.name(key)?)).ok()
    }

    /// `bytes` kept as the file `key`, if that's what they are.
    pub fn put(&self, key: &str, bytes: &[u8]) -> Result<(), String> {
        let dir = self.folder(key).ok_or_else(|| format!("{key}: not a file's hash"))?;
        let is = key_of(bytes).map_err(|e| format!("{key}: {e}"))?;
        if is != key {
            return Err(format!("{key}: another file was given ({is}): not taken"));
        }
        let said = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
        std::fs::create_dir_all(&dir).map_err(|e| said(&dir, e))?;
        // Whole or not at all, whoever else writes it.
        let to = dir.join(format!("{key}.{}", kind(bytes)));
        let part = dir.join(format!("{key}.{}.part", std::process::id()));
        std::fs::write(&part, bytes).map_err(|e| said(&part, e))?;
        std::fs::rename(&part, &to).map_err(|e| said(&to, e))
    }
}

/// Our programs' folder of the user's: `~/Library/Application Support/wc3`,
/// `%APPDATA%\wc3`, `$XDG_CONFIG_HOME/wc3` (`~/.config/wc3`).
pub fn settings_folder() -> Option<PathBuf> {
    let var = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from);
    if cfg!(target_os = "macos") {
        var("HOME").map(|h| h.join("Library/Application Support/wc3"))
    } else if cfg!(windows) {
        var("APPDATA").map(|a| a.join("wc3"))
    } else {
        var("XDG_CONFIG_HOME").or_else(|| var("HOME").map(|h| h.join(".config"))).map(|c| c.join("wc3"))
    }
}

#[cfg(test)]
#[path = "assets.test.rs"]
mod tests;
