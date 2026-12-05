use super::*;

#[test]
fn the_order_the_game_tries() {
    assert_eq!(candidates("Textures\\Some.blp", Kind::Texture), ["Textures\\Some.dds", "Textures\\Some.tga", "Textures\\Some.blp"]);
    assert_eq!(candidates("Textures\\Some", Kind::Texture), ["Textures\\Some.dds", "Textures\\Some.tga", "Textures\\Some.blp"]);
    assert_eq!(candidates("Units\\Footman.mdl", Kind::Model), ["Units\\Footman.mdx", "Units\\Footman.mdl"]);
    assert_eq!(candidates("Sound\\A.wav", Kind::Sound), ["Sound\\A.ogg", "Sound\\A.flac", "Sound\\A.wav"]);
    // Another extension of its kind's: as written first.
    assert_eq!(candidates("Music\\Theme.mp3", Kind::Sound), ["Music\\Theme.mp3", "Music\\Theme.ogg", "Music\\Theme.flac", "Music\\Theme.wav"]);
    // A dot in a folder's name isn't the file's.
    assert_eq!(candidates("a.b\\Some", Kind::Model), ["a.b\\Some.mdx", "a.b\\Some.mdl"]);
    assert_eq!(Kind::of("x.BLP"), Some(Kind::Texture));
}

/// The first found wins: a `.dds` over a `.blp`, whatever is asked.
#[test]
fn the_first_found_wins() {
    let have = ["T\\Some.blp", "T\\Some.dds", "S\\A.wav"];
    let read = |n: &str| have.contains(&n).then_some(n.len());
    assert_eq!(find("T\\Some.blp", Kind::Texture, read).map(|(n, _)| n), Some("T\\Some.dds".to_string()));
    assert_eq!(find("S\\A.flac", Kind::Sound, read).map(|(n, _)| n), Some("S\\A.wav".to_string()));
    assert_eq!(find("S\\B.wav", Kind::Sound, read), None);
}
