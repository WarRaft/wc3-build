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

/// The game's model in place and beside it, a downloaded one, a texture.
#[test]
fn made() {
    let dir = std::env::temp_dir().join(format!("wc3-assets-{}", std::process::id()));
    let kept = Kept(dir.clone());
    let boxed = mdx_rs::mdl::parse(BOX.as_bytes()).unwrap();
    let dressed = boxed.to_bytes().unwrap();
    let mut bare = boxed.clone();
    mdx_rs::parts::undress(&mut bare);
    let bare = bare.to_bytes().unwrap();
    let key = |b: &[u8]| key_of(b).unwrap();
    let (model, x, y) = (key(&bare), key(&pixel(1)), key(&pixel(2)));
    let clouds = GAME_FILES.lines().find(|l| l.to_lowercase().ends_with("\\clouds8x8.blp")).unwrap().split_once('\t').unwrap();
    let text = format!(
        "[model]\ningame=Units/Box.mdx\ntextures={x}\n\n[model]\nname=Синий\ningame=Units\\Box.mdx\ntextures=,{y}\n\n[model]\nname=Рыцарь Павел\nhash={model}\ntextures={x},{}\nportrait={model}\nportrait_textures={y}\n\n[texture]\nname=Icon\nhash={x}\n\n[texture]\ningame=UI\\D.tga\nhash={y}\n",
        clouds.0
    );
    let (a, issues) = parse(&text);
    assert_eq!((a.len(), issues), (5, vec![]));
    let c = Catalog::new(&a, kept.clone());
    assert_eq!(c.lacks().len(), 3);
    let game = |n: &str| (n == "Units\\Box.mdx").then(|| dressed.clone());
    let at = |i: usize, end: &str| format!("{}{end}", a[i].reference());
    assert!(c.make(&at(2, ".mdx"), game).unwrap().unwrap_err().contains("isn't downloaded"));
    // Only what it is is kept.
    assert!(kept.put(&model, &dressed).is_err() && kept.put(&x, &pixel(2)).is_err() && kept.put("../x", &pixel(1)).is_err());
    kept.put(&model, &bare).unwrap();
    kept.put(&x, &pixel(1)).unwrap();
    kept.put(&y, &pixel(2)).unwrap();
    assert_eq!(c.lacks(), Vec::<String>::new());

    let made = |n: &str| c.make(n, game).unwrap().unwrap();
    let file = |k: &str| format!("{k}.tga");
    assert_eq!(paths(&made("units\\box.mdx")), [file(&x), "b.blp".into()]);
    assert_eq!(paths(&made(&at(1, ".mdx"))), ["a.blp".to_string(), file(&y)]);
    assert_eq!(paths(&made(&at(2, ".mdx"))), [file(&x), clouds.1.to_string()]);
    assert_eq!(paths(&made(&at(2, "_Portrait.mdx"))), [file(&y)]);
    assert!(c.make(&at(1, "_Portrait.mdx"), game).is_none(), "the game has no portrait of it");
    // With one: what it has of the model's, replaced as in the model.
    let portrait = mdx_rs::mdl::parse(BOX.replace("a.blp", "c.blp").as_bytes()).unwrap().to_bytes().unwrap();
    let p = c.make(&at(1, "_Portrait.mdx"), |n| if n == "Units\\Box_Portrait.mdx" { Some(portrait.clone()) } else { game(n) }).unwrap().unwrap();
    assert_eq!(paths(&p), ["c.blp".to_string(), file(&y)]);
    assert_eq!(made(&at(3, ".tga")), pixel(1));
    assert!(c.make(&at(3, ".blp"), game).is_none());
    assert_eq!((made("UI/D.tga"), made(&file(&x))), (pixel(2), pixel(1)));
    assert!(c.names().contains(&file(&y)) && c.names().contains(&at(3, ".tga")));
    std::fs::remove_dir_all(dir).unwrap();
}

/// What it's called doesn't change which it is; what it's made of does.
#[test]
fn which_it_is() {
    let (h, t) = ("a".repeat(64), "b".repeat(64));
    let one = |s: &str| parse(s).0.remove(0).reference();
    let a = one(&format!("[model]\nname=A\nhash={h}\ntextures={t},,\n"));
    assert_eq!(a, one(&format!("[model]\ntextures={t}\nhash={}\nname=B\n", h.to_uppercase())));
    assert_ne!(a, one(&format!("[model]\nhash={h}\ntextures=,{t}\n")));
    assert_ne!(a, one(&format!("[texture]\nhash={h}\n")));
    // For ever: the maps have it.
    assert_eq!(a, format!("{REFERENCE}{}", sha_hex(format!("model\nhash={h}\ntextures={t}\n").as_bytes())));
    assert!(parse(&format!("[texture]\nhash={h}\n[texture]\nname=X\nhash={h}\n")).1[0].1.contains("the same"));
    assert_eq!(references(format!("\0\0{a}.mdx\0bundle:12\0{}", a.to_uppercase()).as_bytes()).into_iter().collect::<Vec<_>>(), [a]);
}

#[test]
fn wrong() {
    let k = "a".repeat(64);
    let said = |t: &str| parse(t).1.into_iter().map(|(l, w)| format!("{l}: {w}")).collect::<Vec<_>>().join("|");
    assert!(said("[Units\\A.mdx]\n").starts_with("1: "));
    assert!(said("[model]\nname=x\n").contains("ingame="));
    assert!(said(&format!("[model]\ningame=a.mdx\nhash={k}\n")).contains("not both"));
    assert!(said("[model]\nhash=12\n").starts_with("2: "));
    assert!(said(&format!("[model]\nhash={k}\ntextures=x.blp\n")).starts_with("3: "));
    assert!(said(&format!("[texture]\nhash={k}\ntextures={k}\n")).starts_with("3: "));
}

/// Put once; what's read in place of the game's file over what was.
#[test]
fn written() {
    let (h, t) = ("a".repeat(64), "b".repeat(64));
    let of = |s: &str| parse(s).0;
    let text = format!("// Mine\n[model]\ningame=A.mdx\ntextures={h}\n\n// Second\n[model]\nname=Мой\nhash={h}\n");
    let (same, got) = put(&text, &of(&format!("[model]\nname=Other\nhash={h}\n")));
    assert_eq!((same, got[0].name.as_deref()), (text.clone(), Some("Мой")));
    let (new, _) = put(&text, &of(&format!("[model]\ningame=a.mdx\ntextures={t}\n[texture]\nhash={t}\n")));
    assert_eq!(new, format!("// Mine\n[model]\ningame=a.mdx\ntextures={t}\n\n// Second\n[model]\nname=Мой\nhash={h}\n\n[texture]\nhash={t}\n"));
}

/// A store icon of 64×64: its disabled button where the game asks for it,
/// half its colour under the classic frame, as its own file's kind; one
/// of another size has none; a section of that path is read instead.
#[test]
fn an_icons_disabled_button() {
    let dir = std::env::temp_dir().join(format!("wc3-assets-dis-{}", std::process::id()));
    let kept = Kept(dir.clone());
    let rgba: Vec<u8> = (0..64 * 64).flat_map(|i| [200, 40, (i % 64) as u8 * 4, 255]).collect();
    let mut tga = vec![0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 64, 0, 64, 0, 32, 8];
    tga.extend(rgba.chunks(4).flat_map(|p| [p[2], p[1], p[0], p[3]]));
    let blp = blp::AnyImage::from_rgba(rgba.clone(), 64, 64).unwrap().encode(&blp::EncodeOptions::Blp { quality: 90, mip_options: None, raw: None }).unwrap();
    let (t, b, small) = (key_of(&tga).unwrap(), key_of(&blp).unwrap(), key_of(&pixel(3)).unwrap());
    kept.put(&t, &tga).unwrap();
    kept.put(&b, &blp).unwrap();
    kept.put(&small, &pixel(3)).unwrap();
    let text = format!("[texture]\nhash={t}\n\n[texture]\nname=B\nhash={b}\n\n[texture]\nhash={small}\n\n[texture]\ningame=ReplaceableTextures\\CommandButtons\\BTNFootman.blp\nhash={b}\n\n[texture]\ningame=ReplaceableTextures\\CommandButtonsDisabled\\DISBTNFootman.blp\nhash={t}\n");
    let (a, issues) = parse(&text);
    assert_eq!(issues, vec![]);
    let c = Catalog::new(&a, kept);
    assert_eq!(disabled_of(&a[0].reference()), format!("ReplaceableTextures\\CommandButtonsDisabled\\DIS{}", a[0].reference()));
    let dis = |i: usize, ext: &str| format!("{}.{ext}", disabled_of(&a[i].reference()));
    assert!(c.names().contains(&dis(0, "tga")) && c.names().contains(&dis(1, "blp")));
    let made = |n: &str| c.make(n, |_| None);

    let img = image::load_from_memory_with_format(&made(&dis(0, "tga")).unwrap().unwrap(), image::ImageFormat::Tga).unwrap().into_rgba8();
    let (p, l) = (img.get_pixel(32, 32), |c: [u8; 3]| 0.299 * c[0] as f32 + 0.587 * c[1] as f32 + 0.114 * c[2] as f32);
    let sat = |c: &[u8]| *c[..3].iter().max().unwrap() as i32 - *c[..3].iter().min().unwrap() as i32;
    assert!(sat(&p.0) < sat(&rgba[(32 * 64 + 32) * 4..]) && l([p[0], p[1], p[2]]) < l([200, 40, 128]), "{p:?}");
    let blp_dis = made(&dis(1, "blp")).unwrap().unwrap();
    assert_eq!(blp::AnyImage::from_buffer(&blp_dis).unwrap().decode_frame(0).unwrap().dimensions(), (64, 64));
    assert!(made(&dis(2, "tga")).is_none(), "not a button's size");
    // Its own disabled one is the section's file.
    assert_eq!(made("ReplaceableTextures\\CommandButtonsDisabled\\DISBTNFootman.blp").unwrap().unwrap(), tga);
    std::fs::remove_dir_all(dir).unwrap();
}
