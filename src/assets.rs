//! A map's assets (`assets.bni`; website-rs README "Asset store"): the
//! models and textures of the site's store the map uses, each at a path
//! of the map's, known by their keys. Read the same by the editor, the
//! build and the launcher: what's here.
//!
//! ```text
//! // The path the map names (object data, triggers) is the section's.
//! [Units\Orc\BladeMasterB.mdx]
//! post = 6b22…                   // where it was taken (its author, a newer one)
//! model = 3f9a….mdx              // the store's, by its key
//! 0 = e41b….blp                  // its places, as in a post's <bundle>
//! 1 = Textures\Clouds8x8.blp     // the game's own: by its path, the player's
//! 2 = ?gone.blp                  // missing: the name the model asks for
//! e0 = 77aa….mdx                 // an emitter's model,
//! e0.0 = e41b….blp               //   dressed too
//! portrait = 51c0….mdx           // Units\Orc\BladeMasterB_Portrait.mdx
//! portrait.0 = e41b….blp
//!
//! [ReplaceableTextures\CommandButtons\BTNBladeMasterB.blp]
//! texture = 5d20….blp
//! ```
//!
//! - **A value** is a file of the store's (`<key>.<ext>`, the key 64 hex
//!   digits), a path of the game's files, or `?name`. The game's files
//!   are never named by keys: nobody gives them out, each player has them.
//! - **A model of the game's** (`model = Units\…\X.mdx`) stays dressed as
//!   the game has it but for the places said; the store's has no paths in
//!   it: a place not said is empty.
//! - **In the game** a texture is at `<key>.<ext>`, from the root; an
//!   emitter's model at a key of what it is and wears: so one model under
//!   two sections is two to the game, its files once.
//! - **A file is checked against its key** as it's kept ([`Kept::put`]):
//!   a model's bytes' SHA-256, a texture's first mip (blp-rs `key`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Its name in the map.
pub const FILE: &str = "assets.bni";

/// Which file goes somewhere.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Which {
    /// The store's: `<key>.<ext>`.
    Kept(String),
    /// The game's, by its path.
    Game(String),
    /// None yet: the name asked for.
    Missing(String),
}

impl Which {
    fn parse(v: &str) -> Result<Which, &'static str> {
        if let Some(name) = v.strip_prefix('?') {
            return Ok(Which::Missing(name.trim().into()));
        }
        let Some((stem, ext)) = v.rsplit_once('.') else { return Err("a store's file (its key with .blp, .mdx ...), a path of the game's, or ?name") };
        if is_key(stem) {
            return Ok(Which::Kept(format!("{stem}.{ext}").to_ascii_lowercase()));
        }
        Ok(Which::Game(v.replace('/', "\\")))
    }

    /// The name a model has it by.
    fn name(&self) -> &str {
        match self {
            Which::Kept(n) | Which::Game(n) | Which::Missing(n) => n,
        }
    }
}

/// A key: 64 hex digits.
pub fn is_key(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// A section: what's at a path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asset {
    pub path: String,
    pub line: usize,
    pub post: Option<String>,
    /// Its model or its texture.
    pub file: Which,
    pub portrait: Option<Which>,
    /// The places, as written (`0`, `e0`, `e0.0`, `portrait.0`).
    pub slots: Vec<(String, Which)>,
}

/// `assets.bni` read, and what's wrong in it (a line, why): a section
/// with something wrong is left out.
pub fn parse(text: &str) -> (Vec<Asset>, Vec<(usize, String)>) {
    let mut out: Vec<Asset> = Vec::new();
    let mut issues = Vec::new();
    for s in &bni_rs::parse_text(text).sections {
        match section(s) {
            Ok(a) if out.iter().any(|o| o.path.eq_ignore_ascii_case(&a.path)) => issues.push((s.line, format!("[{}] is there twice: the first is taken", a.path))),
            Ok(a) => out.push(a),
            Err(e) => issues.push(e),
        }
    }
    (out, issues)
}

fn section(s: &bni_rs::ast::Section) -> Result<Asset, (usize, String)> {
    let path = s.name.text.trim().replace('/', "\\");
    let ext = ext_of(&path);
    let model = ext == "mdx";
    if !model && !matches!(ext.as_str(), "blp" | "tga" | "dds") {
        return Err((s.line, format!("[{path}]: a path of the map's: a model's (.mdx) or a texture's (.blp .tga .dds)")));
    }
    let (mut file, mut portrait, mut post, mut slots) = (None, None, None, Vec::<(String, Which)>::new());
    for item in &s.items {
        let Some(key) = item.key.as_ref().map(|k| k.text.trim().to_string()) else { continue };
        let value = item.value_text().trim().to_string();
        let bad = |why: &str| Err((item.line, format!("`{key} = {value}`: {why}")));
        if key == "post" {
            post = Some(value).filter(|v| !v.is_empty());
            continue;
        }
        let which = match Which::parse(&value) {
            Ok(w) => w,
            Err(e) => return bad(e),
        };
        match key.as_str() {
            "model" if model => file = Some(which),
            "texture" if !model => {
                if ext_of(which.name()) != ext {
                    return bad(&format!("not a .{ext}, as the path is: the game reads a file as its name says"));
                }
                file = Some(which);
            }
            "portrait" if model => portrait = Some(which),
            k if model && is_place(k) => {
                if slots.iter().any(|(p, _)| p == k) {
                    return bad("this place twice");
                }
                slots.push((key, which));
            }
            _ if model => return bad("not post, model, portrait or a place (0, e0, portrait.0)"),
            _ => return bad("not post or texture"),
        }
    }
    let Some(file) = file else { return Err((s.line, format!("[{path}] has no {}", if model { "model=" } else { "texture=" }))) };
    if portrait.is_none() && slots.iter().any(|(p, _)| p.starts_with("portrait.")) {
        return Err((s.line, format!("[{path}]: the portrait's places, but no portrait=")));
    }
    Ok(Asset { path, line: s.line, post, file, portrait, slots })
}

fn ext_of(path: &str) -> String {
    path.rsplit_once('.').map_or(String::new(), |(_, e)| e.to_ascii_lowercase())
}

/// Whether it's a place: `0`, `e0`, any after `portrait.`, `e0.`.
fn is_place(s: &str) -> bool {
    let n = |p: &str| !p.is_empty() && p.len() <= 5 && p.bytes().all(|b| b.is_ascii_digit());
    let inner = |p: &str| p.strip_prefix('e').is_some_and(n);
    let s = s.strip_prefix("portrait.").unwrap_or(s);
    let (before, last) = s.rsplit_once('.').map_or((None, s), |(b, l)| (Some(b), l));
    before.is_none_or(|b| b.split('.').all(inner)) && (n(last) || inner(last))
}

/// `text` with each section of `new` in the place of its path's, or after
/// the rest: the others, and what's written about them, as they are.
pub fn put(text: &str, new: &str) -> String {
    let head = |l: &str| -> Option<String> {
        let t = l.trim();
        Some(t.strip_prefix('[')?.split_once(']')?.0.trim().replace('/', "\\").to_ascii_lowercase())
    };
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    let new: Vec<&str> = new.lines().map(str::trim_end).collect();
    let starts: Vec<usize> = (0..new.len()).filter(|&i| head(new[i]).is_some()).collect();
    for (n, &from) in starts.iter().enumerate() {
        let to = starts.get(n + 1).copied().unwrap_or(new.len());
        let mut body: Vec<String> = new[from..to].iter().map(|l| l.to_string()).collect();
        while body.last().is_some_and(|l| l.is_empty()) {
            body.pop();
        }
        match lines.iter().position(|l| head(l).is_some() && head(l) == head(new[from])) {
            Some(at) => {
                let mut end = (at + 1..lines.len()).find(|&i| head(&lines[i]).is_some()).unwrap_or(lines.len());
                // What's said over the next section is the next one's.
                while end > at + 1 && (lines[end - 1].trim().is_empty() || lines[end - 1].trim_start().starts_with("//")) {
                    end -= 1;
                }
                lines.splice(at..end, body);
            }
            None => {
                if lines.last().is_some_and(|l| !l.trim().is_empty()) {
                    lines.push(String::new());
                }
                lines.extend(body);
            }
        }
    }
    lines.join("\n") + "\n"
}

/// How a file of the map's is made.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Recipe {
    /// As it is.
    File(Which),
    /// A model, a path in each place said.
    Dressed(Which, Vec<(String, String)>),
}

/// What a map's assets are in the game: each file's name, how it's made.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Catalog {
    /// By its name in lowercase.
    files: BTreeMap<String, (String, Recipe)>,
}

impl Catalog {
    pub fn new(assets: &[Asset]) -> Catalog {
        let mut out = Catalog::default();
        for a in assets {
            if ext_of(&a.path) != "mdx" {
                out.add(&a.path, Recipe::File(a.file.clone()));
                continue;
            }
            let worn = out.worn(&a.slots, "");
            out.add(&a.path, Recipe::Dressed(a.file.clone(), worn));
            if let Some(p) = &a.portrait {
                let worn = out.worn(&a.slots, "portrait.");
                out.add(&format!("{}_Portrait.mdx", &a.path[..a.path.len() - 4]), Recipe::Dressed(p.clone(), worn));
            }
        }
        out
    }

    fn add(&mut self, name: &str, r: Recipe) {
        self.files.entry(name.to_ascii_lowercase()).or_insert_with(|| (name.to_string(), r));
    }

    /// The paths in the places right under `part`, the files at them added.
    fn worn(&mut self, slots: &[(String, Which)], part: &str) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for (place, which) in slots {
            let Some(at) = place.strip_prefix(part).filter(|p| !p.contains('.')) else { continue };
            let inner = if at.starts_with('e') { self.worn(slots, &format!("{place}.")) } else { Vec::new() };
            let name = if inner.is_empty() {
                if let Which::Kept(n) = which {
                    self.add(n, Recipe::File(which.clone()));
                }
                which.name().to_string()
            } else {
                let name = format!("{}.mdx", sha_hex(format!("{}\n{inner:?}", which.name()).as_bytes()));
                self.add(&name, Recipe::Dressed(which.clone(), inner));
                name
            };
            out.push((at.to_string(), name));
        }
        out
    }

    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    pub fn has(&self, name: &str) -> bool {
        self.files.contains_key(&lower(name))
    }

    /// Every file's name.
    pub fn names(&self) -> Vec<String> {
        self.files.values().map(|(n, _)| n.clone()).collect()
    }

    /// The store's files it's made of (`<key>.<ext>`), each once.
    pub fn kept(&self) -> Vec<String> {
        self.sources(|w| if let Which::Kept(n) = w { Some(n) } else { None })
    }

    /// The game's files whose bytes it's made of, by their paths, each
    /// once (those models only name aren't).
    pub fn of_game(&self) -> Vec<String> {
        self.sources(|w| if let Which::Game(n) = w { Some(n) } else { None })
    }

    fn sources(&self, of: impl Fn(&Which) -> Option<&String>) -> Vec<String> {
        let all: std::collections::BTreeSet<String> = self.files.values().filter_map(|(_, Recipe::File(w) | Recipe::Dressed(w, _))| of(w).cloned()).collect();
        all.into_iter().collect()
    }

    /// The file `name` made, the store's files from `kept`, the game's by
    /// `game`. None: not one of these; an error: what it lacks.
    pub fn make(&self, name: &str, kept: &Kept, game: impl Fn(&str) -> Option<Vec<u8>>) -> Option<Result<Vec<u8>, String>> {
        let (_, r) = self.files.get(&lower(name))?;
        let read = |w: &Which| match w {
            Which::Kept(n) => kept.read(n).ok_or_else(|| format!("{n} isn't downloaded")),
            Which::Game(n) => game(n).ok_or_else(|| format!("{n} isn't in the game")),
            Which::Missing(n) => Err(format!("{n} is missing (?{n})")),
        };
        Some(match r {
            Recipe::File(w) => read(w),
            Recipe::Dressed(w, worn) => read(w).and_then(|b| dress(&b, worn)),
        })
    }
}

fn lower(name: &str) -> String {
    name.replace('/', "\\").to_ascii_lowercase()
}

/// A model with a path in each place said.
fn dress(bytes: &[u8], worn: &[(String, String)]) -> Result<Vec<u8>, String> {
    let mut m = mdx_rs::parse(bytes).map_err(|e| format!("not read as a model: {e}"))?;
    mdx_rs::parts::dress(&mut m, |at| {
        let at = match at {
            mdx_rs::parts::Named::Texture(i) => i.to_string(),
            mdx_rs::parts::Named::EmitterModel(i) => format!("e{i}"),
        };
        worn.iter().find(|(p, _)| *p == at).map(|(_, n)| n.clone())
    });
    m.to_bytes().map_err(|e| format!("not written as a model: {e}"))
}

fn sha_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// The key a file is known by: a model's (without paths) its bytes', a
/// texture's its first mip's.
pub fn key_of(ext: &str, bytes: &[u8]) -> Result<String, String> {
    match ext {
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

    /// Where `<key>.<ext>` is kept; none: not such a name.
    pub fn path(&self, name: &str) -> Option<PathBuf> {
        let (key, ext) = name.split_once('.')?;
        (is_key(key) && !ext.is_empty() && ext.bytes().all(|b| b.is_ascii_alphanumeric())).then(|| self.0.join(&key[..2]).join(&key[2..4]).join(name))
    }

    pub fn has(&self, name: &str) -> bool {
        self.path(name).is_some_and(|p| p.is_file())
    }

    pub fn read(&self, name: &str) -> Option<Vec<u8>> {
        std::fs::read(self.path(name)?).ok()
    }

    /// `bytes` kept as `<key>.<ext>`, if that's what they are.
    pub fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> {
        let to = self.path(name).ok_or_else(|| format!("{name}: not a file of the store's"))?;
        let key = key_of(&ext_of(name), bytes).map_err(|e| format!("{name}: {e}"))?;
        if !name.starts_with(&key) {
            return Err(format!("{name}: another file was given ({key}): not taken"));
        }
        let said = |p: &Path, e: std::io::Error| format!("{}: {e}", p.display());
        let dir = to.parent().unwrap_or(&self.0);
        std::fs::create_dir_all(dir).map_err(|e| said(dir, e))?;
        // Whole or not at all, whoever else writes it.
        let part = to.with_extension(format!("{}.part", std::process::id()));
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
