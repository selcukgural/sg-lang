//! What the fuzz targets share.

/// The path a fuzzed program is said to have: a folder that is not there, so that what it
/// takes in from beside it (`embed`, `extern "./x.c"`) is never found, and each input gives the
/// same on every run.
pub const PATH: &str = "/sg-fuzz-nowhere/fuzz.sg";

/// Runs `work` on a stack as large as the one `sg` runs the front end on (`sg::STACK_BYTES` is
/// not public; this is its size).
pub fn on_large_stack(work: impl FnOnce() + Send) {
    std::thread::scope(|scope| {
        std::thread::Builder::new().stack_size(1 << 30).spawn_scoped(scope, work).expect("could not start a thread").join().expect("the work panicked");
    });
}

/// Runs `program`, which writes `use <package>`, with the official package `package` taken from
/// `packages/` of this repository (choice 2275): the program is the file `main.sg` of a folder of
/// this process in the temporary folder, whose `sg.project` takes the package by a `local` line,
/// and is given as text, never written, with the official packages the package uses in turn
/// (`compression` uses `unicode`). Its other files are not there, as for `PATH`.
pub fn run_with_package(program: &str, package: &str) -> Result<(), sg::Stop> {
    let folder = std::env::temp_dir().join(format!("sg-fuzz-{package}-{}", std::process::id()));
    let project = folder.join("sg.project");
    if !project.exists() {
        let packages = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("the repository").join("packages");
        std::fs::create_dir_all(&folder).expect("a folder of the fuzzed program");
        let own = std::fs::read_to_string(packages.join(package).join("sg.project")).expect("the sg.project of the package");
        let used = own.lines().filter_map(|line| line.strip_prefix("require ")?.split_whitespace().next());
        let mut text = String::new();
        for name in std::iter::once(package).chain(used) {
            let local = sg::project::local_folder(&folder, &packages.join(name)).expect("the package written from the folder of the program");
            text.push_str(&format!("require {name} sg-lang.org/{name} 0.1.0\nlocal {name} {local}\n"));
        }
        std::fs::write(&project, text).expect("the sg.project of the fuzzed program");
    }
    let main = folder.join("main.sg");
    let open = std::collections::HashMap::from([(main.clone(), program.to_string())]);
    let sources = sg::load_over(&main, false, &open).map_err(sg::Stop::Failed)?;
    let mut err = std::io::sink();
    let world = sg::World { args: Vec::new(), input: Box::new(std::io::empty()), input_is_terminal: false, input_waits: false, err_colour: false, output_is_terminal: false, err_is_terminal: false, err: &mut err };
    let mut out = std::io::sink();
    match sg::run_sources_in(&sources, &mut out, world) {
        Err(sg::Stop::Diag(diag)) => panic!("{}", diag.render_in(&sources)),
        Err(sg::Stop::Errors(found)) => panic!("{}", found.render_in(&sources)),
        other => other,
    }
}
