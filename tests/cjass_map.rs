//! A map's code written in cJass (`CJASS_FILE`: its custom script as one
//! file), through cJass's preprocessor, JassHelper's, and read as vJASS:
//! what's wrong, each where it's written.

#[test]
#[ignore]
fn a_cjass_map_reads_clean() {
    let path = std::env::var("CJASS_FILE").expect("CJASS_FILE");
    let text = String::from_utf8_lossy(&std::fs::read(&path).unwrap()).replace('\0', "");
    let include = |_: &str, p: &str| wc3_build::cjass_lib::file(p);
    let o = wc3_build::cjass::Options { feature: &|_| true, include: &include, debug: false, date: String::new(), time: String::new() };
    let made = wc3_build::cjass::preprocess("map.j", &text, &o);
    for (at, m) in made.errors.iter().take(10) {
        println!("cjass {}:{}: {m}", at.line, at.col);
    }
    let (out, errors) = wc3_build::preprocess::expand_lenient(&[("map.j", &made.map.text)], &|_, _| None);
    for e in errors.iter().take(10) {
        println!("vjass {}: {}", e.origin.line, e.message);
    }
    let made_text = &out[0].text;
    match jass_rs::parse_with(made_text, jass_rs::Dialect::VJass) {
        Ok(_) => println!("parsed"),
        Err(e) => {
            let line = out[0].map.origin(e.line, e.col.max(1)).map(|(s, _)| s.line).unwrap_or(0);
            let made_line = made.map.origin(line, 1).map(|(s, _)| s.line).unwrap_or(0);
            println!("parse error at written line {made_line}: {}\n  {}", e.message, made_text.lines().nth(e.line - 1).unwrap_or(""));
        }
    }
}
