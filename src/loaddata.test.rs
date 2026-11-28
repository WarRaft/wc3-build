use super::*;

fn structs_of(code: &str) -> HashMap<String, Struct> {
    let p = jass_rs::parse_with(code, jass_rs::Dialect::VJass).unwrap();
    structs([&p])
}

const CODE: &str = "struct T\n    integer id\n    boolean flag\n    string name\n    real r\n    static integer count\n    static method getFromKey takes integer k returns thistype\n        return 0\n    endmethod\nendstruct\n";

/// Each value as its field's type takes it; a `-` cell none; the key as
/// getFromKey's argument.
#[test]
fn values_as_their_fields_take_them() {
    let slk = "ID;PWXL;N;E\nB;Y4;X5;D0\nC;Y1;X1;K\"T\"\nC;X2;K\"id\"\nC;X3;K\"flag\"\nC;X4;K\"name\"\nC;X5;K\"r\"\nC;Y2;X1;K\"A\"\nC;X2;K\"hfoo\"\nC;X3;K1\nC;X4;K\"Footman\"\nC;X5;K1.5\nC;Y3;X1;K12\nC;X2;K42\nC;X3;K0\nC;X4;K\"-\"\nC;X5;K\"x\"\nC;Y4;X1;K\"key\"\nC;X2;K\"ab\"\n";
    let made = function("f", "t.slk", slk, &structs_of(CODE)).unwrap();
    let lines: Vec<&str> = made.lines().collect();
    assert_eq!(
        lines,
        [
            "function f takes nothing returns nothing",
            "local T wcb__loaddata_s",
            "set wcb__loaddata_s = T.getFromKey('A')",
            "set wcb__loaddata_s.id = 'hfoo'",
            "set wcb__loaddata_s.flag = true",
            "set wcb__loaddata_s.name = \"Footman\"",
            "set wcb__loaddata_s.r = 1.5",
            "set wcb__loaddata_s = T.getFromKey(12)",
            "set wcb__loaddata_s.id = 42",
            "set wcb__loaddata_s.flag = false",
            "set wcb__loaddata_s.r = x",
            "set wcb__loaddata_s = T.getFromKey(key)",
            "set wcb__loaddata_s.id = ab",
            "endfunction",
        ]
    );
}

#[test]
fn what_jasshelper_says_of_a_table() {
    let header = |cells: &str| format!("ID;PWXL;N;E\nB;Y2;X2;D0\nC;Y1;X1;K\"T\"\n{cells}C;Y2;X1;K1\n");
    let s = structs_of(CODE);
    assert_eq!(function("f", "t.slk", &header("C;X2;K\"nope\"\n"), &s).unwrap_err(), "(row 1, column 1) nope is not a member of T");
    assert_eq!(function("f", "t.slk", &header("C;X2;K\"count\"\n"), &s).unwrap_err(), "count is not an instance variable of T");
    assert_eq!(function("f", "t.slk", &header("C;X2;K\"getFromKey\"\n"), &s).unwrap_err(), "getFromKey is not an instance variable of T");
    let none = structs_of("struct T\n    integer id\nendstruct\n");
    assert_eq!(function("f", "t.slk", &header("C;X2;K\"id\"\n"), &none).unwrap_err(), "(row 1, column 1) Struct T does not have a getFromKey static method");
    let not_static = structs_of("struct T\n    integer id\n    method getFromKey takes integer k returns thistype\n        return this\n    endmethod\nendstruct\n");
    assert_eq!(function("f", "t.slk", &header("C;X2;K\"id\"\n"), &not_static).unwrap_err(), "getFromKey must be a static method");
    assert_eq!(function("f", "t.slk", "ID;PWXL;N;E\nB;Y2;X2;D0\nC;Y1;X1;K\"U\"\nC;X2;K\"id\"\n", &s).unwrap_err(), "(row 1, column 1) Undeclared struct type: U");
}
