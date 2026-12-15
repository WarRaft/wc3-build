use super::*;
use w3i_rs::{ItemTable, Player, Tech, UnitTable, Upgrade};

/// The JASS built, each line trimmed.
fn built(m: &Module) -> String {
    crate::jass::build(m).unwrap().lines().map(str::trim).collect::<Vec<_>>().join("\n")
}

fn text(fs: &[Function]) -> String {
    built(&Module { functions: fs.to_vec(), ..Default::default() })
}

fn info() -> Info {
    let r = |s: &[u8; 4]| Rawcode(*s);
    let mut info = Info { version: 25, ..Default::default() };
    for n in [0, 3] {
        info.players.push(Player { number: n, ..Default::default() });
    }
    let up = |players, id, level, availability| Upgrade { players, id: r(id), level, availability };
    info.upgrades = vec![
        up(0b1001, b"Rhst", 0, 2),
        up(0b1001, b"Rhst", 1, 2),
        up(0b0001, b"Rhpm", 1, 0),
        up(0b0001, b"Rhpm", 2, 0),
        up(0b0001, b"Rhar", 0, 1),
        // Player 1 isn't the map's.
        up(0b0010, b"Remg", 0, 2),
    ];
    info.techs = vec![Tech { players: 0b1000, id: r(b"hkni") }];
    info.unit_tables = vec![UnitTable {
        number: 2,
        name: "Creeps".into(),
        columns: vec![0, 0],
        rows: vec![(60, vec![r(b"nfrl"), Rawcode::NONE]), (40, vec![r(b"nwlt")])],
    }];
    info.item_tables = vec![ItemTable { number: 7, name: "Drop".into(), sets: vec![vec![(50, r(b"YYI3"))], vec![]] }];
    info
}

#[test]
fn upgrades_and_tech_tree() {
    let info = info();
    let t = text(&upgrades(&info));
    assert!(t.contains("function InitUpgrades_Player0 takes nothing returns nothing\ncall SetPlayerTechResearched(Player(0), 'Rhst', 2)\ncall SetPlayerTechMaxAllowed(Player(0), 'Rhpm', 1)\nendfunction"), "{t}");
    assert!(t.contains("function InitUpgrades_Player3 takes nothing returns nothing\ncall SetPlayerTechResearched(Player(3), 'Rhst', 2)\nendfunction"), "{t}");
    assert!(!t.contains("Remg") && !t.contains("Rhar"), "{t}");
    assert!(t.contains("function InitUpgrades takes nothing returns nothing\ncall InitUpgrades_Player0()\ncall InitUpgrades_Player3()\nendfunction"), "{t}");
    let t = text(&tech_tree(&info, &Default::default()));
    assert!(t.contains("call SetPlayerTechMaxAllowed(Player(3), 'hkni', 0)") && !t.contains("Player0"), "{t}");
    assert!(upgrades(&Info::default()).is_empty());
}

#[test]
fn random_groups_and_item_tables() {
    let info = info();
    let (f, globals) = random_groups(&info).unwrap();
    assert_eq!(globals[0].name, "gg_rg_000");
    assert!(globals[0].array);
    let m = Module { functions: vec![f], globals, ..Default::default() };
    let t = built(&m);
    assert!(t.contains("integer array gg_rg_000"), "{t}");
    assert!(t.contains("call RandomDistAddItem(0, 60)\ncall RandomDistAddItem(1, 40)\nset curset = RandomDistChoose()"), "{t}");
    assert!(t.contains("if curset == 0 then\nset gg_rg_000[0] = 'nfrl'\nset gg_rg_000[1] = -1\nelseif curset == 1 then\nset gg_rg_000[0] = 'nwlt'\nset gg_rg_000[1] = -1\nelse\nset gg_rg_000[0] = -1\nset gg_rg_000[1] = -1\nendif"), "{t}");
    let t = text(&item_tables(&info));
    assert!(t.contains("function ItemTable000007_DropItems"), "{t}");
    assert!(t.contains("call RandomDistAddItem(ChooseRandomItem(3), 50)\ncall RandomDistAddItem(-1, 50)"), "{t}");
}

#[test]
fn types_to_choose_from() {
    use crate::placed::{choose, one_of};
    let mut info = info();
    let one = |info: &Info, id: &[u8; 4]| crate::compare::expr(&one_of(info, Rawcode(*id)));
    assert_eq!(one(&info, b"hfoo"), "'hfoo'");
    assert_eq!(one(&info, &[0; 4]), "-1");
    // A level past 9, any level; the items' class only when the map has them.
    assert_eq!(one(&info, b"YYI:"), "ChooseRandomItem(10)");
    assert_eq!(one(&info, b"YkI/"), "ChooseRandomItem(-1)");
    info.flags |= 0x8000;
    assert_eq!(one(&info, b"YkI3"), "ChooseRandomItemEx(ITEM_TYPE_POWERUP, 3)");
    assert_eq!(one(&info, b"YYI3"), "ChooseRandomItemEx(ITEM_TYPE_ANY, 3)");
    assert_eq!(one(&info, b"YYU5"), "ChooseRandomCreep(5)");
    assert_eq!(one(&info, b"YYB0"), "ChooseRandomNPBuilding()");
    // A column of a random group, none of one the map hasn't.
    let number = info.unit_tables[0].number as u8;
    assert_eq!(one(&info, &[1, number, 0, b'Q']), "gg_rg_000[1]");
    assert_eq!(one(&info, &[1, 9, 9, b'Q']), "-1");
    // An item whose id ends so (World Editor loses it).
    assert_eq!(one(&info, b"I00Q"), "'I00Q'");
    // What the chances don't make of a hundred is none.
    assert_eq!(choose([(Expr::int(0), 60)], "x").len(), 4);
    assert_eq!(choose([(Expr::int(0), 100)], "x").len(), 3);
}

#[test]
fn an_upgrade_both_shut_and_researched() {
    let mut info = info();
    let up = |level, availability| Upgrade { players: 1, id: Rawcode(*b"Resw"), level, availability };
    info.upgrades = vec![up(0, 2), up(1, 2), up(2, 0)];
    let t = text(&upgrades(&info));
    assert!(t.contains("call SetPlayerTechMaxAllowed(Player(0), 'Resw', 2)\ncall SetPlayerTechResearched(Player(0), 'Resw', 2)"), "{t}");
}

#[test]
fn abilities_a_player_cant_use() {
    let mut objects = crate::objects::Objects::default();
    let table = "ID;PWXL;N;E\nC;Y1;X1;K\"alias\"\nC;X2;K\"code\"\nC;Y2;X1;K\"hkni\"\nC;X2;K\"hkni\"\nE\n";
    objects.add_table(table);
    let t = text(&tech_tree(&info(), &objects));
    assert!(t.contains("call SetPlayerAbilityAvailable(Player(3), 'hkni', false)"), "{t}");
}
