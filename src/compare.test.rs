use super::*;
use crate::from_jass::{Source, module};

fn script(text: &str) -> Module {
    module(&[Source { name: "war3map.j", text }]).unwrap()
}

#[test]
fn the_same_made_otherwise() {
    // Ours sets the triggers up in main, gives the nulls back and writes
    // numbers its own way.
    let ours = script(
        "globals\ntrigger gg_trg_A=CreateTrigger()\nendglobals\n\
         function CreateUnitsForPlayer0 takes nothing returns nothing\nlocal unit u=CreateUnit(Player(0),'hfoo',1.0,-2.0,90.001)\nset u=null\nendfunction\n\
         function Trig_A_Actions takes nothing returns nothing\ncall DoNothing()\nendfunction\n\
         function main takes nothing returns nothing\ncall TriggerAddAction(gg_trg_A,function Trig_A_Actions)\nendfunction\n",
    );
    let theirs = script(
        "globals\ntrigger gg_trg_A=null\nendglobals\n\
         function CreateUnitsForPlayer0 takes nothing returns nothing\nlocal unit u=CreateUnit(Player(0),'hfoo',1,-2,90.000)\nendfunction\n\
         function Trig_A_Actions takes nothing returns nothing\ncall DoNothing()\nendfunction\n\
         function InitTrig_A takes nothing returns nothing\nset gg_trg_A=CreateTrigger()\ncall TriggerAddAction(gg_trg_A,function Trig_A_Actions)\nendfunction\n\
         function InitCustomTriggers takes nothing returns nothing\ncall InitTrig_A()\nendfunction\n\
         function main takes nothing returns nothing\ncall InitCustomTriggers()\nendfunction\n",
    );
    let c = modules(&ours, &theirs, false);
    assert!(c.same(), "{c:?}");
    assert_eq!((c.alike, c.near), (3, 1));
}

#[test]
fn where_they_part() {
    let with = |call: &str, more: &str| script(&format!("function config takes nothing returns nothing\ncall SetPlayers(2)\n{call}\nendfunction\n{more}"));
    let ours = with("call SetGamePlacement(MAP_PLACEMENT_TEAMS_TOGETHER)", "function Mine takes nothing returns nothing\nendfunction\n");
    let theirs = with("call SetGamePlacement(MAP_PLACEMENT_USE_MAP_SETTINGS)", "");
    let c = modules(&ours, &theirs, false);
    assert_eq!(c.only_ours, ["Mine"]);
    let d = &c.differ[0];
    assert_eq!((d.name.as_str(), d.at), ("config", 2));
    assert_eq!((d.ours[0].as_str(), d.theirs[0].as_str()), ("SetGamePlacement(MAP_PLACEMENT_TEAMS_TOGETHER)", "SetGamePlacement(MAP_PLACEMENT_USE_MAP_SETTINGS)"));
    // Code for a preprocessor: World Editor's own part alone.
    let c = modules(&ours, &theirs, true);
    assert_eq!((c.only_ours.len(), c.differ.len()), (0, 1));
}

#[test]
fn numbers_one_off_in_their_last_digit() {
    assert!(near("CreateUnit(p, 'hfoo', 1, 2, 90.001)", "CreateUnit(p, 'hfoo', 1, 2, 90.002)"));
    assert!(!near("CreateUnit(p, 'hfoo', 1, 2, 90.001)", "CreateUnit(p, 'hfoo', 1, 2, 90.003)"));
    assert!(!near("CreateUnit(p, 'hfoo')", "CreateUnit(p, 'hkni')"));
}

#[test]
fn a_thing_named_and_not_there() {
    let ours = script("function config takes nothing returns nothing\nendfunction\n");
    let theirs = |more: &str| script(&format!("globals\nunit gg_unit_hfoo_0001=null\nendglobals\nfunction config takes nothing returns nothing\n{more}endfunction\n"));
    assert!(modules(&ours, &theirs(""), false).same());
    assert_eq!(modules(&ours, &theirs("call KillUnit(gg_unit_hfoo_0001)\n"), false).globals_theirs, ["unit gg_unit_hfoo_0001"]);
}
