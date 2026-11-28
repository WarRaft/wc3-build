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
    if let Ok(p) = std::env::var("CJASS_OUT") {
        std::fs::write(p, made_text).unwrap();
    }
    match jass_rs::parse_with(made_text, jass_rs::Dialect::VJass) {
        Ok(_) => println!("parsed"),
        Err(e) => {
            let line = out[0].map.origin(e.line, e.col.max(1)).map(|(s, _)| s.line).unwrap_or(0);
            let made_line = made.map.origin(line, 1).map(|(s, _)| s.line).unwrap_or(0);
            println!("parse error at written line {made_line}: {}\n  {}", e.message, made_text.lines().nth(e.line - 1).unwrap_or(""));
        }
    }
}

/// What [`a_cjass_map_reads_clean`] made (`CJASS_MADE`), built as vJASS:
/// what's wrong, each with its line.
#[test]
#[ignore]
fn a_cjass_map_builds() {
    let path = std::env::var("CJASS_MADE").expect("CJASS_MADE");
    let text = std::fs::read_to_string(&path).unwrap();
    let src = wc3_build::from_jass::Source { name: "made.j", text: &text };
    let m = match wc3_build::from_jass::module_with(&[(src, jass_rs::Dialect::VJass)], &|_, _| None) {
        Ok(m) => m,
        Err(e) => {
            for e in e.iter().take(20) {
                println!("module {}: {}", e.origin.line, e.message);
            }
            return;
        }
    };
    match wc3_build::jass::build(&m) {
        Ok(_) => println!("built"),
        Err(e) => {
            for e in e.iter().take(20) {
                println!("build {}: {}", e.origin.line, e.message);
            }
        }
    }
}
