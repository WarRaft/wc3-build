//! How the game finds a resource (a texture, a model, a sound) by a path:
//! its extension dropped (or none written: `Textures\Some` names
//! `Textures\Some.blp` too), the kind's extensions tried in their order,
//! the **first** found the file:
//!
//! - a texture: `.dds`, `.tga`, `.blp`;
//! - a model: `.mdx`, `.mdl`;
//! - a sound: `.ogg`, `.flac`, `.wav`. (The user's rule had `.flac`,
//!   `.wav`; where `.ogg` goes no source says: Reforged 3.0's own sounds
//!   are `.ogg` (64013 of them in 3.0.1), `.flac` (6610), `.wav` (14),
//!   and that order, by how many, is taken.)
//!
//! Unlike the layers (the last found wins: a root's file over the game's),
//! among the extensions the first found wins, whatever layer each is in:
//! for each extension in order the layers are asked for that name (where
//! their own rule picks one), and the first the layers have is the file.
//! A path whose extension is none of its kind's (a sound's `.mp3`) is
//! read as written, before its kind's.

/// A kind of resource, and the extensions the game tries for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Texture,
    Model,
    Sound,
}

impl Kind {
    /// Its extensions, in the order the game tries them.
    pub fn extensions(self) -> &'static [&'static str] {
        match self {
            Kind::Texture => &[".dds", ".tga", ".blp"],
            Kind::Model => &[".mdx", ".mdl"],
            Kind::Sound => &[".ogg", ".flac", ".wav"],
        }
    }

    /// The kind `path`'s extension says (`.blp` a texture ...); `None` for
    /// another or none.
    pub fn of(path: &str) -> Option<Kind> {
        let ext = extension(path)?;
        [Kind::Texture, Kind::Model, Kind::Sound].into_iter().find(|k| k.extensions().iter().any(|e| e.eq_ignore_ascii_case(ext)))
    }
}

/// The extension of `path`'s file (`.blp`), dot included.
fn extension(path: &str) -> Option<&str> {
    let file = path.rfind(['\\', '/']).map_or(0, |i| i + 1);
    path[file..].rfind('.').map(|dot| &path[file + dot..])
}

/// `path` without its file's extension.
pub fn stem(path: &str) -> &str {
    match extension(path) {
        Some(e) => &path[..path.len() - e.len()],
        None => path,
    }
}

/// The names the game tries for `path` as a `kind`, in its order: a path
/// of another extension (a sound's `.mp3`) as written first, then the
/// stem with each of the kind's extensions.
pub fn candidates(path: &str, kind: Kind) -> Vec<String> {
    let mut out = Vec::new();
    if extension(path).is_some() && Kind::of(path) != Some(kind) {
        out.push(path.to_string());
    }
    let stem = stem(path);
    out.extend(kind.extensions().iter().map(|e| format!("{stem}{e}")));
    out
}

/// The file the game takes for `path` as a `kind`, `read` asking the
/// layers for one name: the first of [`candidates`] they have, its name
/// and what `read` gave.
pub fn find<T>(path: &str, kind: Kind, read: impl Fn(&str) -> Option<T>) -> Option<(String, T)> {
    candidates(path, kind).into_iter().find_map(|name| read(&name).map(|t| (name, t)))
}

#[cfg(test)]
#[path = "resource.test.rs"]
mod tests;
