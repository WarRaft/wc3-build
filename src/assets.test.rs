use super::*;

const BOX: &str = "Version {\n\tFormatVersion 800,\n}\nModel \"Box\" {\n\tBlendTime 150,\n}\nTextures 2 {\n\tBitmap {\n\t\tImage \"a.blp\",\n\t}\n\tBitmap {\n\t\tImage \"b.blp\",\n\t}\n}\n";

fn paths(bytes: &[u8]) -> Vec<String> {
    mdx_rs::parts::files(&mdx_rs::parse(bytes).unwrap()).into_iter().map(|(_, p)| p).collect()
}

/// A TGA of one pixel.
fn pixel(c: u8) -> Vec<u8> {
    let mut t = vec![0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 1, 0, 32, 8];
    t.extend([c, c, c, 255]);
    t
}

/// One model at two paths in two textures; the game's own dressed as it
/// is but for the place said; what's missing said.
#[test]
fn one_model_two_looks() {
    let dir = std::env::temp_dir().join(format!("wc3-assets-{}", std::process::id()));
    let kept = Kept(dir.clone());
    let boxed = mdx_rs::mdl::parse(BOX.as_bytes()).unwrap();
    let dressed = boxed.to_bytes().unwrap();
    let mut bare = boxed.clone();
    mdx_rs::parts::undress(&mut bare);
    let bare = bare.to_bytes().unwrap();
    let model = format!("{}.mdx", sha_hex(&bare));
    let skin = |c| format!("{}.tga", blp::key::texture_key(&pixel(c)).unwrap());
    let (x, y) = (skin(1), skin(2));
    let text = format!(
        "// Two blademasters\n[Units\\A.mdx]\npost = 6b22\nmodel = {model}\n0 = {x}\n1 = Textures\\Clouds8x8.blp\n\n[Units/B.mdx]\nmodel = {model}\n0 = {y}\n1 = ?gone.blp\nportrait = {model}\nportrait.0 = {x}\nportrait.1 = {y}\n\n[Units\\C.mdx]\nmodel = Units\\Box.mdx\n1 = {y}\n\n[UI\\D.tga]\ntexture = {x}\n"
    );
    let (assets, issues) = parse(&text);
    assert_eq!(issues, vec![]);
    assert_eq!((assets.len(), assets[0].post.as_deref()), (4, Some("6b22")));
    let c = Catalog::new(&assets);
    assert_eq!(c.kept().len(), 3);
    assert_eq!(c.of_game(), vec!["Units\\Box.mdx"]);
    let game = |n: &str| (n == "Units\\Box.mdx").then(|| dressed.clone());
    assert!(c.make("units\\a.mdx", &kept, game).unwrap().unwrap_err().contains("isn't downloaded"));

    // Only what it's called is kept.
    assert!(kept.put(&model, &dressed).is_err());
    assert!(kept.put(&x, &pixel(2)).is_err());
    assert!(kept.put("../../x.tga", &pixel(1)).is_err());
    kept.put(&model, &bare).unwrap();
    kept.put(&x, &pixel(1)).unwrap();
    kept.put(&y, &pixel(2)).unwrap();

    let made = |n: &str| c.make(n, &kept, game).unwrap().unwrap();
    assert_eq!(paths(&made("Units\\A.mdx")), vec![x.clone(), "Textures\\Clouds8x8.blp".into()]);
    assert_eq!(paths(&made("Units\\B.mdx")), vec![y.clone(), "gone.blp".into()]);
    assert_eq!(paths(&made("units/b_portrait.mdx")), vec![x.clone(), y.clone()]);
    assert_eq!(paths(&made("Units\\C.mdx")), vec!["a.blp".to_string(), y.clone()]);
    assert_eq!(made("UI\\D.tga"), pixel(1));
    assert_eq!(made(&x), pixel(1));
    assert!(c.make("Units\\E.mdx", &kept, game).is_none());
    std::fs::remove_dir_all(dir).unwrap();
}

/// An emitter's model dressed is another file than it dressed otherwise.
#[test]
fn emitters() {
    let (m, e, x, y) = ("1".repeat(64), "2".repeat(64), "3".repeat(64), "4".repeat(64));
    let text = format!("[A.mdx]\nmodel = {m}.mdx\ne0 = {e}.mdx\ne0.0 = {x}.blp\ne1 = {e}.mdx\ne1.0 = {y}.blp\ne2 = {e}.mdx\n");
    let c = Catalog::new(&parse(&text).0);
    let Some((_, Recipe::Dressed(_, worn))) = c.files.get("a.mdx") else { panic!() };
    assert!(worn[0].1 != worn[1].1 && worn[2].1 == format!("{e}.mdx"));
    assert!(worn.iter().all(|(_, n)| c.has(n)));
    assert_eq!(c.kept().len(), 4);
}

#[test]
fn wrong() {
    let k = "a".repeat(64);
    let said = |t: &str| parse(t).1.into_iter().map(|(l, w)| format!("{l}: {w}")).collect::<Vec<_>>().join("|");
    assert!(said("[A.wav]\nmodel = x.mdx\n").starts_with("1: "));
    assert!(said("[A.mdx]\n0 = x.blp\n").contains("no model="));
    assert!(said(&format!("[A.blp]\ntexture = {k}.tga\n")).starts_with("2: "));
    assert!(said(&format!("[A.mdx]\nmodel = {k}.mdx\nskin = x.blp\n")).starts_with("3: "));
    assert!(said(&format!("[A.mdx]\nmodel = {k}.mdx\n[a.mdx]\nmodel = {k}.mdx\n")).contains("twice"));
}

/// A section written over its path's; the rest as it was.
#[test]
fn written() {
    let text = "// Mine\n[A.mdx]\nmodel = old.mdx\n0 = x.blp\n\n// The second\n[B.mdx]\nmodel = b.mdx\n";
    let new = put(text, "[a.mdx]\nmodel = new.mdx\n\n[C.mdx]\nmodel = c.mdx\n");
    assert_eq!(new, "// Mine\n[a.mdx]\nmodel = new.mdx\n\n// The second\n[B.mdx]\nmodel = b.mdx\n\n[C.mdx]\nmodel = c.mdx\n");
    assert_eq!(put("", "[A.mdx]\nmodel = a.mdx"), "[A.mdx]\nmodel = a.mdx\n");
}
