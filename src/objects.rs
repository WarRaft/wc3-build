//! What the map's part of the script needs to know of the types of what's
//! placed, as World Editor finds it: whether a unit type is a building
//! (they're made first), whether a type is an item's, a type's team
//! color, which abilities are a hero's, and the orders that turn an
//! ability's autocast on and off. The game's tables go in first
//! ([`Objects::add_table`], [`Objects::add_ability_func`], each layer's
//! over the one below), then the map's object data
//! ([`Objects::add_object_data`]), whose custom objects take what their
//! standard one has.

use std::collections::{HashMap, HashSet};

use parser_rs::Rawcode;
use w3abdhqtu_rs::{Kind, ObjectData, Value};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Objects {
    buildings: HashSet<Rawcode>,
    items: HashSet<Rawcode>,
    team_colors: HashMap<Rawcode, i32>,
    /// Unit types a placed one of which can't have a color of its own
    /// (`customTeamColor` 0).
    own_colors: HashSet<Rawcode>,
    hero_abilities: HashSet<Rawcode>,
    /// The unit types' abilities.
    abilities: HashMap<Rawcode, Vec<Rawcode>>,
    /// What each ability is of (`code`): all the game's and the map's.
    codes: HashMap<Rawcode, Rawcode>,
    /// The game's abilities' orders: on, off.
    orders: HashMap<Rawcode, (String, String)>,
    /// The map's custom abilities, by their standard ones: World Editor
    /// writes a custom one's order whatever it is, `""` when its standard
    /// one has none.
    custom_abilities: HashMap<Rawcode, Rawcode>,
}

/// What a placed thing's type is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placed {
    Unit,
    Building,
    Item,
}

/// A list of abilities (`abilList`).
fn abilities(list: &str) -> Vec<Rawcode> {
    list.split(',').filter_map(|a| Rawcode::parse(a.trim())).collect()
}

/// A gold mine, as World Editor tells them: by an ability's code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mine {
    Plain,
    /// The Undead's: made by `CreateBlightedGoldmine`.
    Blighted,
    Entangled,
}

/// The game's tables of the types [`Objects::add_table`] reads (`Units\`).
pub const TYPE_TABLES: &[&str] = &["UnitBalance.slk", "UnitUI.slk", "UnitAbilities.slk", "ItemData.slk", "AbilityData.slk"];

/// The game's abilities' texts [`Objects::add_ability_func`] reads
/// (`Units\`): their orders.
pub const ABILITY_FUNCS: &[&str] =
    &["HumanAbilityFunc.txt", "OrcAbilityFunc.txt", "UndeadAbilityFunc.txt", "NightElfAbilityFunc.txt", "NeutralAbilityFunc.txt", "CommonAbilityFunc.txt", "ItemAbilityFunc.txt", "CampaignAbilityFunc.txt"];

/// A random unit, building and item placed (`war3mapUnits.doo`).
pub const RANDOM_UNIT: Rawcode = Rawcode(*b"uDNR");
pub const RANDOM_BUILDING: Rawcode = Rawcode(*b"bDNR");
pub const RANDOM_ITEM: Rawcode = Rawcode(*b"iDNR");

impl Objects {
    /// What the game's files say (`text` reads one, `Units\UnitBalance.slk`):
    /// [`TYPE_TABLES`], [`ABILITY_FUNCS`]. The map's object data goes over
    /// it ([`Objects::add_object_data`]).
    pub fn of_game(text: &dyn Fn(&str) -> Option<String>) -> Objects {
        let mut objects = Objects::default();
        for t in TYPE_TABLES {
            if let Some(s) = text(&format!("Units\\{t}")) {
                objects.add_table(&s);
            }
        }
        for t in ABILITY_FUNCS {
            if let Some(s) = text(&format!("Units\\{t}")) {
                objects.add_ability_func(&s);
            }
        }
        objects
    }

    /// A table of the game's (`.slk`): `Units\UnitBalance.slk` (`isbldg`),
    /// `Units\unitUI.slk` (`teamColor`, `customTeamColor`), `Units\ItemData.slk` (its ids are
    /// items'), `Units\UnitAbilities.slk` (`abilList`: gold mines),
    /// `Units\AbilityData.slk` (`hero`); any other is left alone.
    /// Each row is its first column's id.
    pub fn add_table(&mut self, slk: &str) {
        let doc = slk_rs::parse(slk);
        let table = slk_rs::Table::new(&doc);
        let head = |c: u32| table.text(1, c);
        let column = |name: &str| (1..=table.cols()).find(|&c| head(c).eq_ignore_ascii_case(name));
        let first = head(1);
        let rows = || (2..=table.rows()).filter_map(|r| Rawcode::parse(&table.text(r, 1)).map(|id| (r, id)));
        let truth = |v: String| v.trim() == "1";
        if first.eq_ignore_ascii_case("itemID") {
            self.items.extend(rows().map(|(_, id)| id));
            return;
        }
        if first.eq_ignore_ascii_case("unitAbilID") {
            if let Some(c) = column("abilList") {
                for (r, id) in rows() {
                    self.abilities.insert(id, abilities(&table.text(r, c)));
                }
            }
            return;
        }
        if first.eq_ignore_ascii_case("alias") {
            if let Some(c) = column("code") {
                for (r, id) in rows() {
                    if let Some(code) = Rawcode::parse(table.text(r, c).trim()) {
                        self.codes.insert(id, code);
                    }
                }
            }
            if let Some(c) = column("hero") {
                for (r, id) in rows() {
                    if truth(table.text(r, c)) {
                        self.hero_abilities.insert(id);
                    } else {
                        self.hero_abilities.remove(&id);
                    }
                }
            }
            return;
        }
        if let Some(c) = column("isbldg") {
            for (r, id) in rows() {
                if truth(table.text(r, c)) {
                    self.buildings.insert(id);
                } else {
                    self.buildings.remove(&id);
                }
            }
        }
        if let Some(c) = column("customTeamColor") {
            for (r, id) in rows() {
                if truth(table.text(r, c)) {
                    self.own_colors.remove(&id);
                } else {
                    self.own_colors.insert(id);
                }
            }
        }
        if let Some(c) = column("teamColor") {
            for (r, id) in rows() {
                match table.text(r, c).trim().parse::<i32>() {
                    Ok(v) => self.team_colors.insert(id, v),
                    Err(_) => self.team_colors.remove(&id),
                };
            }
        }
    }

    /// A text of the game's abilities (`Units\*AbilityFunc.txt`): each
    /// section's `Orderon` and `Orderoff`.
    pub fn add_ability_func(&mut self, text: &str) {
        let mut current: Option<Rawcode> = None;
        for line in parser_rs::lines::lines(text) {
            let line = line.trim();
            if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
                current = Rawcode::parse(name);
                continue;
            }
            let (Some(id), Some((k, v))) = (current, line.split_once('=')) else { continue };
            let v = v.trim().trim_matches('"').to_string();
            let entry = self.orders.entry(id).or_default();
            if k.trim().eq_ignore_ascii_case("Orderon") {
                entry.0 = v;
            } else if k.trim().eq_ignore_ascii_case("Orderoff") {
                entry.1 = v;
            }
        }
    }

    /// A map's object data (`war3map.w3u`, `.w3t`, `.w3a`): a custom
    /// object is what its standard one is, but for the fields it changes
    /// (`ubdg` building, `utco` team color, `utcc` whether a
    /// placed one can have its own, `aher` hero ability). In a
    /// Reign of Chaos map, `war3map.w3u` has the items too: a custom
    /// object whose standard one is an item is one.
    pub fn add_object_data(&mut self, data: &ObjectData) {
        let field = |o: &w3abdhqtu_rs::Object, name: &[u8; 4]| {
            o.sets.first().and_then(|s| s.mods.iter().rev().find(|m| m.field == Rawcode(*name))).map(|m| m.value.clone())
        };
        let int = |v: Option<Value>| match v {
            Some(Value::Int(i)) => Some(i),
            _ => None,
        };
        for (o, custom) in data.originals.iter().map(|o| (o, false)).chain(data.customs.iter().map(|o| (o, true))) {
            let id = if custom { o.id } else { o.base };
            match data.kind {
                Kind::Unit | Kind::Item => {
                    if custom {
                        if self.buildings.contains(&o.base) {
                            self.buildings.insert(id);
                        }
                        if self.items.contains(&o.base) || data.kind == Kind::Item {
                            self.items.insert(id);
                        }
                        if let Some(&c) = self.team_colors.get(&o.base) {
                            self.team_colors.insert(id, c);
                        }
                        if self.own_colors.contains(&o.base) {
                            self.own_colors.insert(id);
                        }
                        if let Some(list) = self.abilities.get(&o.base).cloned() {
                            self.abilities.insert(id, list);
                        }
                    }
                    if let Some(Value::Str(list)) = field(o, b"uabi") {
                        self.abilities.insert(id, abilities(&list));
                    }
                    if let Some(b) = int(field(o, b"ubdg")) {
                        if b != 0 {
                            self.buildings.insert(id);
                        } else {
                            self.buildings.remove(&id);
                        }
                    }
                    if let Some(c) = int(field(o, b"utco")) {
                        self.team_colors.insert(id, c);
                    }
                    match int(field(o, b"utcc")) {
                        Some(0) => drop(self.own_colors.insert(id)),
                        Some(_) => drop(self.own_colors.remove(&id)),
                        None => {}
                    }
                }
                Kind::Ability => {
                    if custom {
                        self.custom_abilities.insert(id, o.base);
                        self.codes.insert(id, self.codes.get(&o.base).copied().unwrap_or(o.base));
                        if self.hero_abilities.contains(&o.base) {
                            self.hero_abilities.insert(id);
                        }
                    }
                    if let Some(h) = int(field(o, b"aher")) {
                        if h != 0 {
                            self.hero_abilities.insert(id);
                        } else {
                            self.hero_abilities.remove(&id);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    /// What a type placed is: an item's, a building's, else a unit's; a
    /// random one's what it's random of.
    pub fn placed(&self, id: Rawcode) -> Placed {
        if id == RANDOM_ITEM {
            Placed::Item
        } else if id == RANDOM_BUILDING {
            Placed::Building
        } else if id == RANDOM_UNIT {
            Placed::Unit
        } else if self.items.contains(&id) {
            Placed::Item
        } else if self.buildings.contains(&id) {
            Placed::Building
        } else {
            Placed::Unit
        }
    }

    /// The team color a unit type has of its own: none when it's -1 or
    /// unknown.
    pub fn team_color(&self, unit: Rawcode) -> Option<i32> {
        self.team_colors.get(&unit).copied().filter(|&c| c >= 0)
    }

    /// Whether a placed unit of the type can have a color of its own.
    pub fn colored(&self, unit: Rawcode) -> bool {
        !self.own_colors.contains(&unit)
    }

    /// The gold mine a unit type is, if it is one: World Editor sets its
    /// gold (worldedit.exe 0x4EE700).
    pub fn mine(&self, unit: Rawcode) -> Option<Mine> {
        [(b"Abgm", Mine::Blighted), (b"Agld", Mine::Plain), (b"Aegm", Mine::Entangled)]
            .into_iter()
            .find(|(code, _)| self.has_ability(unit, code))
            .map(|(_, m)| m)
    }

    /// Whether a unit type is a way gate (worldedit.exe 0x4EE2D0).
    pub fn is_waygate(&self, unit: Rawcode) -> bool {
        self.has_ability(unit, b"Awrp")
    }

    /// Whether a unit type has an ability made as `code`.
    fn has_ability(&self, unit: Rawcode, code: &[u8; 4]) -> bool {
        self.abilities.get(&unit).is_some_and(|list| list.iter().any(|a| self.codes.get(a).unwrap_or(a).0 == *code))
    }

    /// Whether the id is an ability's, the game's or the map's.
    pub fn is_ability(&self, id: Rawcode) -> bool {
        self.codes.contains_key(&id)
    }

    pub fn is_hero_ability(&self, ability: Rawcode) -> bool {
        self.hero_abilities.contains(&ability)
    }

    /// The order that turns an ability's autocast on (`on`) or off, as
    /// World Editor writes it: a standard ability's own, `None` when it has
    /// none; a custom ability's standard one's, `""` when that has none.
    pub fn order(&self, ability: Rawcode, on: bool) -> Option<String> {
        let get = |id: &Rawcode| self.orders.get(id).map(|(a, b)| if on { a.clone() } else { b.clone() }).unwrap_or_default();
        match self.custom_abilities.get(&ability) {
            Some(base) => Some(get(base)),
            None => Some(get(&ability)).filter(|o| !o.is_empty()),
        }
    }
}
