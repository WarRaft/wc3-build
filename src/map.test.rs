use super::*;

#[test]
fn game_data_from_its_files() {
    let g = GameData::read(
        "[CameraMargins]\n// cells\nleft=4\nright=4\ntop=2\nbottom=2\n",
        "[TerrainLights]\nL=Environment\\DNC\\L.mdl\n//#LINENOBETA\nY=Environment\\DNC\\Y.mdl\n[DayAmbience]\nY=CityScapeDay\n[Other]\nY=x\n",
    );
    assert_eq!(g.margins, [4.0, 4.0, 2.0, 2.0]);
    assert_eq!(g.terrain_lights.get(&'Y').map(String::as_str), Some("Environment\\DNC\\Y.mdl"));
    assert_eq!(g.day.get(&'Y').map(String::as_str), Some("CityScapeDay"));
    assert!(g.night.is_empty());
}

#[test]
fn the_end_runs_the_initialization_triggers() {
    let info = Info::default();
    let init = ["gg_trg_A".to_string(), "gg_trg_B".to_string()];
    let map = Map { info: &info, variables: &[], initialization: &init, regions: None, cameras: None, sounds: None, duration: &|_| None, doodads: None, units: None, objects: &Default::default(), used: &Default::default(), terrain: None };
    let out = crate::jass::build(&end(&map)).unwrap();
    assert!(out.contains("function RunInitializationTriggers takes nothing returns nothing\n    call ConditionalTriggerExecute(gg_trg_A)\n    call ConditionalTriggerExecute(gg_trg_B)\nendfunction\n"), "{out}");
    assert!(out.ends_with("function main takes nothing returns nothing\n    call RunInitializationTriggers()\nendfunction\n"), "{out}");
}

#[test]
fn regions_and_cameras() {
    let info = Info::default();
    let region = |name: &str, l: f32, b: f32, r: f32, t: f32| w3r_rs::Region::new(name, l, b, r, t, 0);
    let mut rain = region("REG Rain", -64.0, 0.0, 64.0, 128.0);
    rain.weather = w3i_rs::Rawcode::from(b"RAhr");
    let mut water = region("Water", 0.0, 0.0, 768.0, 640.0);
    water.sound = "gg_snd_Water".into();
    let regions = w3r_rs::Regions { version: 5, regions: vec![rain, water] };
    let cam = w3c_rs::Camera::new("Cam 1", 10.25, 0.0);
    let cameras = w3c_rs::Cameras { version: 0, layout: w3c_rs::Layout::Classic, cameras: vec![cam] };
    let map = Map { info: &info, variables: &[], initialization: &[], regions: Some(&regions), cameras: Some(&cameras), sounds: None, duration: &|_| None, doodads: None, units: None, objects: &Default::default(), used: &Default::default(), terrain: None };
    let out = crate::jass::build(&start(&map, &GameData::default()).unwrap()).unwrap();
    for part in [
        "    rect gg_rct_REG_Rain = null\n    rect gg_rct_Water = null\n    camerasetup gg_cam_Cam_1 = null\n",
        "function CreateRegions takes nothing returns nothing\n    local weathereffect we\n    set gg_rct_REG_Rain = Rect(-64.0, 0.0, 64.0, 128.0)\n    set we = AddWeatherEffect(gg_rct_REG_Rain, 'RAhr')\n    call EnableWeatherEffect(we, true)\n    set gg_rct_Water = Rect(0.0, 0.0, 768.0, 640.0)\n    call SetSoundPosition(gg_snd_Water, 384.0, 320.0, 384.0)\n    call RegisterStackedSound(gg_snd_Water, true, 768.0, 640.0)\nendfunction\n",
        "    set gg_cam_Cam_1 = CreateCameraSetup()\n    call CameraSetupSetField(gg_cam_Cam_1, CAMERA_FIELD_ZOFFSET, 0.0, 0.0)\n    call CameraSetupSetField(gg_cam_Cam_1, CAMERA_FIELD_ROTATION, 90.0, 0.0)\n",
        "    call CameraSetupSetField(gg_cam_Cam_1, CAMERA_FIELD_FIELD_OF_VIEW, 70.0, 0.0)\n",
        "    call CameraSetupSetDestPosition(gg_cam_Cam_1, 10.2, 0.0, 0.0)\n",
        "    call CreateRegions()\n    call CreateCameras()\n    call InitBlizzard()\n",
    ] {
        assert!(out.contains(part), "{part}\n---\n{out}");
    }
}

#[test]
fn sounds_as_world_editor_makes_them() {
    use w3s_rs::{DEFAULT_INT, DEFAULT_REAL, MUSIC, SOUND_3D};
    let mut game = GameData::default();
    game.add_sound_info("ID;PWXL;N;E\nC;Y1;X1;K\"SoundName\"\nC;X2;K\"FileNames\"\nC;X3;K\"DirectoryBase\"\nC;Y2;X1;K\"Click\"\nC;X2;K\"Click1.wav,Click2.wav\"\nC;X3;K\"Sound\\Interface\\\"\nE\n");
    assert_eq!(game.sound_labels.get("sound\\interface\\click2.wav").map(String::as_str), Some("Click"));
    let sound = |name: &str, file: &str, flags: u32| {
        let mut s = w3s_rs::Sound::new(name, file);
        s.flags = flags;
        s
    };
    let music = sound("gg_snd_Theme", "war3mapImported\\Theme.mp3", MUSIC);
    let mut click = sound("gg_snd_Click", "Sound\\Interface\\Click2.wav", SOUND_3D);
    click.eax = "DefaultEAXON".into();
    for v in [&mut click.channel, &mut click.volume, &mut click.cone_outside_volume] {
        *v = DEFAULT_INT;
    }
    for v in [&mut click.pitch, &mut click.min_distance, &mut click.max_distance, &mut click.distance_cutoff, &mut click.cone_inside, &mut click.cone_outside, &mut click.cone_x, &mut click.cone_y, &mut click.cone_z] {
        *v = DEFAULT_REAL;
    }
    let mut voice = sound("gg_snd_Voice", "war3mapImported\\Voice.mp3", 0);
    voice.eax = String::new();
    voice.channel = 0;
    voice.volume = 127;
    voice.pitch = 1.0;
    let sounds = w3s_rs::Sounds { version: 1, sounds: vec![music, click, voice] };
    let info = Info::default();
    let duration = |f: &str| f.ends_with("Voice.mp3").then_some(5010).or(f.ends_with("Click2.wav").then_some(476));
    let map = Map { info: &info, variables: &[], initialization: &[], regions: None, cameras: None, sounds: Some(&sounds), duration: &duration, doodads: None, units: None, objects: &Default::default(), used: &Default::default(), terrain: None };
    let out = crate::jass::build(&start(&map, &game).unwrap()).unwrap();
    for part in [
        "    string gg_snd_Theme\n    sound gg_snd_Click = null\n    sound gg_snd_Voice = null\n",
        "function InitSounds takes nothing returns nothing\n    set gg_snd_Theme = \"war3mapImported\\\\Theme.mp3\"\n    set gg_snd_Click = CreateSound(\"Sound\\\\Interface\\\\Click2.wav\", false, true, false, 10, 10, \"DefaultEAXON\")\n    call SetSoundParamsFromLabel(gg_snd_Click, \"Click\")\n    call SetSoundDuration(gg_snd_Click, 476)\n",
        "    set gg_snd_Voice = CreateSound(\"war3mapImported\\\\Voice.mp3\", false, false, false, 10, 10, \"\")\n    call SetSoundDuration(gg_snd_Voice, 5010)\n    call SetSoundChannel(gg_snd_Voice, 0)\n    call SetSoundVolume(gg_snd_Voice, 127)\n    call SetSoundPitch(gg_snd_Voice, 1.0)\nendfunction\n",
        "    call InitSounds()\n    call InitBlizzard()\n",
    ] {
        assert!(out.contains(part), "{part}\n---\n{out}");
    }
}

#[test]
fn the_names_the_maps_files_declare() {
    let regions = w3r_rs::Regions { version: 5, regions: vec![w3r_rs::Region::new("Spawn Zone", 0.0, 0.0, 1.0, 1.0, 0)] };
    let cameras = w3c_rs::Cameras { version: 0, layout: w3c_rs::Layout::Classic, cameras: vec![w3c_rs::Camera::new("Intro", 0.0, 0.0)] };
    let names = declared_names(Some(&regions), Some(&cameras), None, None, None, None);
    assert_eq!(names, vec![("gg_rct_Spawn_Zone".to_string(), "rect"), ("gg_cam_Intro".to_string(), "camerasetup")]);
}

#[test]
fn a_placed_thing_is_a_unit_or_an_item() {
    use doo_rs::Unit;
    let r = |b: &[u8; 4]| parser_rs::Rawcode(*b);
    let mut footman = Unit::new(r(b"hfoo"), 0.0, 0.0, 0);
    footman.number = 1;
    let mut claws = Unit::new(r(b"ratc"), 0.0, 0.0, 15);
    claws.number = 2;
    let mut random = Unit::new(r(b"iDNR"), 0.0, 0.0, 15);
    random.number = 3;
    let start = Unit::new(r(b"sloc"), 0.0, 0.0, 0);
    let units = doo_rs::Units { version: 8, subversion: 11, layout: doo_rs::Layout::Classic, units: vec![footman, claws, random, start] };
    let mut objects = crate::objects::Objects::default();
    objects.add_table("ID;PWXL;N;E\nC;X1;Y1;K\"itemID\"\nC;X1;Y2;K\"ratc\"\nE\n");
    let names = |o| declared_names(None, None, None, None, Some(&units), o).into_iter().map(|(n, _)| n).collect::<Vec<_>>();
    // Told apart by the game's tables; a random item an item; no start location.
    assert_eq!(names(Some(&objects)), ["gg_unit_hfoo_0001", "gg_item_ratc_0002", "gg_item_iDNR_0003"]);
    // Without them: both, for each.
    assert_eq!(names(None).len(), 6);
}

/// A placed thing named in a struct's method only, or a field's default:
/// used (its `gg_` global made).
#[test]
fn names_used_in_struct_methods() {
    let m = crate::from_jass::module(&[crate::from_jass::Source {
        name: "s.j",
        text: "// vJASS\nstruct S\n    unit u = gg_unit_hfoo_0001\n    static method go takes nothing returns nothing\n        call KillUnit(gg_unit_hpea_0002)\n    endmethod\nendstruct\n",
    }])
    .unwrap();
    let used = used_names(&m);
    assert!(used.contains("gg_unit_hfoo_0001") && used.contains("gg_unit_hpea_0002"), "{used:?}");
}

/// A Reforged sound file's own label (version 3): its parameters from it,
/// the game's tables not having its file (`.flac`).
#[test]
fn a_sound_s_own_label() {
    let game = GameData::default();
    let mut s = w3s_rs::Sound::new("gg_snd_Pact", "Abilities/Spells/Undead/DeathPact/DeathPactTargetBirth1.flac");
    s.eax = "SpellsEAX".into();
    s.reforged = Some(w3s_rs::Reforged { label: "DeathPactTarget".into(), ..Default::default() });
    let sounds = w3s_rs::Sounds { version: 3, sounds: vec![s] };
    let info = Info::default();
    let duration = |_: &str| None;
    let map = Map { info: &info, variables: &[], initialization: &[], regions: None, cameras: None, sounds: Some(&sounds), duration: &duration, doodads: None, units: None, objects: &Default::default(), used: &Default::default(), terrain: None };
    let out = crate::jass::build(&start(&map, &game).unwrap()).unwrap();
    assert!(out.contains("call SetSoundParamsFromLabel(gg_snd_Pact, \"DeathPactTarget\")"), "{out}");
}

/// Cursed War's: two forces not allied, six users: teams together; one
/// user among computers: the map's settings, its forces allied or not.
#[test]
fn the_placement_by_how_many_users() {
    let of = |kinds: &[i32], flags: u32, force: u32| {
        let players = kinds.iter().enumerate().map(|(n, k)| w3i_rs::Player { number: n as i32, kind: *k, ..Default::default() }).collect();
        let forces = vec![w3i_rs::Force { flags: force, players: !0, ..Default::default() }];
        let info = Info { flags, players, forces, ..Default::default() };
        let out = crate::jass::build(&crate::ir::Module { functions: vec![config(&info)], ..Default::default() }).unwrap();
        out.contains("SetGamePlacement(MAP_PLACEMENT_USE_MAP_SETTINGS)")
    };
    assert!(!of(&[1, 1, 1, 1, 1, 1], CUSTOM_FORCES, 0));
    assert!(!of(&[1, 1, 2], CUSTOM_FORCES, ALLIED));
    assert!(of(&[1, 2, 2], CUSTOM_FORCES, ALLIED));
    assert!(of(&[1], 0, 0));
    assert!(of(&[2, 2], 0, 0));
    assert!(of(&[], 0, 0));
}

#[test]
fn a_players_fixed_start_and_race() {
    let mut info = Info::default();
    let player = |number: i32, fixed_start: i32| w3i_rs::Player { number, kind: 1, race: 1, fixed_start, ..Default::default() };
    info.players = vec![player(0, 0), player(1, 1), player(2, 2), player(3, 3)];
    let calls = |info: &Info, f: &str| crate::compare::statements(&player_slots(info)).into_iter().filter(|s| s.starts_with(f)).collect::<Vec<_>>();
    assert_eq!(calls(&info, "ForcePlayerStartLocation"), ["ForcePlayerStartLocation(Player(1), 1)", "ForcePlayerStartLocation(Player(3), 3)"]);
    let selectable = |info: &Info| calls(info, "SetPlayerRaceSelectable").iter().map(|s| s.ends_with(", true)")).collect::<Vec<_>>();
    assert_eq!(selectable(&info), [true; 4]);
    info.flags |= FIXED_PLAYER_SETTINGS;
    assert_eq!(selectable(&info), [false, false, true, true]);
}

#[test]
fn rescued_players_forces_and_places_preferred() {
    let mut info = Info::default();
    let player = |number: i32, kind: i32| w3i_rs::Player { number, kind, ..Default::default() };
    info.players = vec![player(0, 1), player(3, 4), player(5, 1)];
    let of = |f: &Function, name: &str| crate::compare::statements(f).into_iter().filter(|s| s.starts_with(name)).collect::<Vec<_>>();
    assert_eq!(
        of(&player_slots(&info), "SetPlayerAlliance("),
        ["SetPlayerAlliance(Player(3), Player(0), ALLIANCE_RESCUABLE, true)", "SetPlayerAlliance(Player(3), Player(5), ALLIANCE_RESCUABLE, true)"]
    );
    // A force of no players isn't counted.
    let force = |players: u32| w3i_rs::Force { players, ..Default::default() };
    info.forces = vec![force(0b1), force(0), force(0b1000)];
    assert_eq!(of(&teams(&info), "SetPlayerTeam"), ["SetPlayerTeam(Player(0), 0)", "SetPlayerTeam(Player(3), 1)"]);
    // Itself counted, not written; by the players' numbers.
    info.players[1].ally_high = 0b101001;
    assert_eq!(
        of(&ally_priorities(&info), "SetStartLocPrio"),
        ["SetStartLocPrioCount(1, 3)", "SetStartLocPrio(1, 0, 0, MAP_LOC_PRIO_HIGH)", "SetStartLocPrio(1, 1, 2, MAP_LOC_PRIO_HIGH)"]
    );
}

#[test]
fn a_sounds_distances_one_its_labels() {
    use w3s_rs::SOUND_3D;
    let mut game = GameData::default();
    let cells = [["SoundName", "Hum"], ["FileNames", "Hum.wav"], ["DirectoryBase", "Sound\\"], ["MinDistance", "600"], ["MaxDistance", "10000"], ["DistanceCutoff", "3000"]];
    let mut slk = String::from("ID;PWXL;N;E\n");
    for (y, x) in (0..2).flat_map(|y| (0..cells.len()).map(move |x| (y, x))) {
        slk += &format!("C;Y{};X{};K\"{}\"\n", y + 1, x + 1, cells[x][y]);
    }
    game.add_sound_info(&(slk + "E\n"));
    let mut hum = w3s_rs::Sound::new("gg_snd_Hum", "Sound\\Hum.wav");
    hum.flags = SOUND_3D;
    hum.min_distance = 2000.0;
    hum.distance_cutoff = 3000.0;
    let sounds_ = w3s_rs::Sounds { version: 1, sounds: vec![hum] };
    let calls = crate::compare::statements(&sounds(&sounds_, &game, &|_| None).0);
    assert!(calls.contains(&"SetSoundDistances(gg_snd_Hum, 2000, 10000)".to_string()), "{calls:?}");
    assert!(!calls.iter().any(|c| c.contains("Cutoff") || c.contains("Cone")), "{calls:?}");
}
