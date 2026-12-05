//! `sg fmt` (choices 2432, 2452-2467): each file of `tests/fmt` laid out with the `sg.format`
//! beside it (`name.format`, the defaults where there is none) gives `name.out`, which gives
//! itself again; and every file of SG in the repository that parses, laid out with several
//! settings, keeps its tokens, its line ends and its comments, and gives itself again.
//! `UPDATE_GOLDEN=1` writes the `.out` files anew.

use std::path::{Path, PathBuf};

use sg::fmt::{format, keeps_rule, misnamed, named_as, parse_settings, Settings};

fn cases() -> Vec<PathBuf> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join("fmt");
    let mut found: Vec<PathBuf> = std::fs::read_dir(&dir).unwrap().map(|entry| entry.unwrap().path()).filter(|path| path.extension().is_some_and(|ext| ext == "sg")).collect();
    found.sort();
    found
}

#[test]
fn lays_out_each_case_as_its_settings_say() {
    let update = std::env::var_os("UPDATE_GOLDEN").is_some();
    let mut wrong = Vec::new();
    let cases = cases();
    assert!(cases.len() >= 10);
    for case in cases {
        let src = std::fs::read_to_string(&case).unwrap();
        let settings = match std::fs::read_to_string(case.with_extension("format")) {
            Ok(text) => {
                let (settings, warnings) = parse_settings(&text);
                assert!(warnings.is_empty(), "{}: {warnings:?}", case.display());
                settings
            }
            Err(_) => Settings::default(),
        };
        let out = format(&src, &settings, &[]).unwrap_or_else(|diag| panic!("{}: {}", case.display(), diag.msg));
        assert_eq!(format(&out, &settings, &[]).unwrap(), out, "{}: laid out again, it changes", case.display());
        let expected = case.with_extension("out");
        if update {
            std::fs::write(&expected, &out).unwrap();
            continue;
        }
        match std::fs::read_to_string(&expected) {
            Ok(text) if text == out => {}
            Ok(text) => wrong.push(format!("{}:\n--- expected\n{text}\n--- got\n{out}", case.display())),
            Err(_) => wrong.push(format!("{}: no .out file (UPDATE_GOLDEN=1 writes it)", case.display())),
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The files of SG of the repository: the language's own, the packages, the trials, the
/// examples and the tests.
fn every_file() -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().to_path_buf();
    let mut found = Vec::new();
    let mut folders = vec![root];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name().to_string_lossy().into_owned();
            let kind = entry.file_type().unwrap();
            if kind.is_dir() && !name.starts_with('.') && name != "target" && name != "node_modules" && name != "zig-out" {
                folders.push(entry.path());
            } else if kind.is_file() && name.ends_with(".sg") {
                found.push(entry.path());
            }
        }
    }
    found.sort();
    found
}

#[test]
fn keeps_every_file_of_the_repository_as_it_was_meant() {
    let mixes: Vec<Settings> = [
        "",
        "indent 2\ncontinuationIndent 2\nspaceAroundOperators no\nspaceInBraces no\nalignComments no\n",
        "indent tabs\nblankLines 0\nspaceInParens yes\nspaceInBrackets yes\nlineEnd crlf\ncommentGap 1\nsortUses no\n",
        "indent 8\nblankLines 5\nblankAfterOpen yes\ncontinuationIndent 0\n",
    ]
    .iter()
    .map(|text| parse_settings(text).0)
    .collect();
    let files = every_file();
    assert!(files.len() > 2000, "{}", files.len());
    let parts: Vec<&[PathBuf]> = files.chunks(files.len().div_ceil(8)).collect();
    let wrong: Vec<String> = std::thread::scope(|scope| {
        let workers: Vec<_> = parts
            .iter()
            .map(|part| {
                let mixes = &mixes;
                std::thread::Builder::new()
                    .stack_size(64 << 20)
                    .spawn_scoped(scope, move || {
                        let mut wrong = Vec::new();
                        for file in part.iter() {
                            let Ok(src) = std::fs::read_to_string(file) else { continue };
                            for settings in mixes {
                                match format(&src, settings, &[]) {
                                    Ok(out) => match format(&out, settings, &[]) {
                                        Ok(again) if again == out => {}
                                        Ok(_) => wrong.push(format!("{}: laid out again, it changes ({settings:?})", file.display())),
                                        Err(diag) => wrong.push(format!("{}: laid out again: {} ({settings:?})", file.display(), diag.msg)),
                                    },
                                    // A file that does not parse is a test of an error, and left alone.
                                    Err(diag) if diag.msg.contains("mistake in sg fmt") => wrong.push(format!("{}: {} ({settings:?})", file.display(), diag.msg)),
                                    Err(_) => break,
                                }
                            }
                        }
                        wrong
                    })
                    .unwrap()
            })
            .collect();
        workers.into_iter().flat_map(|worker| worker.join().unwrap()).collect()
    });
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// The naming rule (2470-2474): what is named in camelCase and what in PascalCase, the name the
/// rule writes in place of one against it, and the words in capitals it leaves alone. The names
/// of the items of a tuple are those of fields (2755).
#[test]
fn tells_of_each_name_against_the_rule() {
    for (name, pascal, wanted) in [
        ("read_line", false, "readLine"),
        ("MAX_SIZE", true, "MaxSize"),
        ("MAX_SIZE", false, "maxSize"),
        ("point", true, "Point"),
        ("Point", false, "point"),
        ("IOError", false, "ioError"),
        ("URL", false, "url"),
        ("_x", false, "x"),
        ("vec_2", false, "vec2"),
        ("__", false, ""),
    ] {
        assert!(!keeps_rule(name, pascal), "{name}");
        assert_eq!(named_as(name, pascal), wanted, "{name}");
    }
    // A word in capitals is not looked at (2474), and `_` alone is a name.
    for (name, pascal) in [("CULong", true), ("NaN", true), ("pointXYZ", false), ("_", false), ("x", false), ("N", true)] {
        assert!(keeps_rule(name, pascal), "{name}");
    }
    let src = "extern {\n    struct sqlite_db\n    int c_call(int c_arg)\n}\n\nconst int max_size = 1\nstatic int seed_value = 1\nalias node_ref = int\ndistinct user_id = long\n\nstruct point {\n    int x_pos\n    uint _ : 4\n\n    int Length(int by_how_much) {\n        return by_how_much\n    }\n}\n\nunion shape {\n    circle(int Radius)\n    Square\n}\n\nflags enum file_mode : uint {\n    read_only\n}\n\nexport void called_by_c(int c_value) {\n}\n\n(int first_one, int Second) pair() {\n    return (1, 2)\n}\n\nvoid main() {\n    var (the_first, _) = pair()\n    print(the_first)\n    for each_one in 0..2 {\n    }\n    shape s = shape.Square\n    match s {\n        circle(the_r) => {}\n        Square => {}\n    }\n    if s is circle(Radius) {\n    }\n}\n";
    let found: Vec<(String, &str, String)> = misnamed(src).unwrap().into_iter().map(|name| (name.written, name.named.word(), name.wanted)).collect();
    let wanted: Vec<(String, &str, String)> = [
        ("max_size", "const", "MaxSize"),
        ("seed_value", "static", "SeedValue"),
        ("node_ref", "alias", "NodeRef"),
        ("user_id", "distinct type", "UserId"),
        ("point", "struct", "Point"),
        ("x_pos", "field", "xPos"),
        ("Length", "method", "length"),
        ("by_how_much", "parameter", "byHowMuch"),
        ("shape", "union", "Shape"),
        ("circle", "variant", "Circle"),
        ("Radius", "field", "radius"),
        ("file_mode", "enum", "FileMode"),
        ("read_only", "variant", "ReadOnly"),
        ("c_value", "parameter", "cValue"),
        ("first_one", "field", "firstOne"),
        ("Second", "field", "second"),
        ("the_first", "variable", "theFirst"),
        ("each_one", "variable", "eachOne"),
        ("the_r", "variable", "theR"),
    ]
    .into_iter()
    .map(|(written, what, wanted)| (written.to_string(), what, wanted.to_string()))
    .collect();
    assert_eq!(found, wanted);
    assert!(misnamed("void main() {\n    print(\n}\n").is_err());
    // An interface is named with `I` and PascalCase (choice 2905), and its methods as methods.
    let found: Vec<(String, &str, String)> = misnamed("interface shape_thing {\n    int Count_Of(read this, int how_many)\n}\n\ninterface i_reader {\n}\n\ninterface IWriter {\n}\n\nvoid main() {\n}\n").unwrap().into_iter().map(|name| (name.written, name.named.word(), name.wanted)).collect();
    let wanted: Vec<(String, &str, String)> = [("shape_thing", "interface", "IShapeThing"), ("Count_Of", "method", "countOf"), ("how_many", "parameter", "howMany"), ("i_reader", "interface", "IReader")].into_iter().map(|(written, what, wanted)| (written.to_string(), what, wanted.to_string())).collect();
    assert_eq!(found, wanted);
}
