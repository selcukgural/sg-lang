//! The SG extension for Zed: how the editor starts `sg lsp`, the language server inside `sg`.
//!
//! The program is the `sg` on the `PATH` of the project. Nothing is downloaded: SG is installed
//! by the person who writes it. Another `sg` is named in the settings of Zed,
//!
//! ```json
//! "lsp": { "sg": { "binary": { "path": "/path/to/sg", "arguments": ["lsp"] } } }
//! ```
//!
//! and with a `path` there Zed starts that program itself, with the arguments written beside
//! it and none of its own, without asking this extension: so `"arguments": ["lsp"]` is part of
//! the setting. This code is asked when no path is set, and then takes the arguments and the
//! environment of the settings if they are there.
//!
//! It is also a locator (choice 2583): the run buttons of a program and of one test can be
//! debugged. Zed asks it to turn the task of such a button into a debug scenario: `sg build`
//! as the build step, into a folder of the extension's own, and the program it writes started
//! in CodeLLDB, with the formatters of `sg` loaded. `sg` knows nothing of Zed: the steps are the
//! commands a person types. Zed gives a locator no worktree, so what the settings say is kept
//! when Zed asks for the options of the server, which it asks also when it starts a `path` of
//! the settings itself.

use zed_extension_api::{
    self as zed, serde_json, settings::LspSettings, BuildTaskDefinition, BuildTaskDefinitionTemplatePayload, DebugRequest, DebugScenario, LanguageServerId, Result,
    TaskTemplate,
};

/// What `sg` is started with when the settings name no arguments.
const ARGUMENTS: &[&str] = &["lsp"];

/// What the settings of the language server say, kept for the locator, which Zed gives no
/// worktree: the `sg` they name or the one found on the `PATH`, and the folder of formatters.
#[derive(Default)]
struct SgExtension {
    sg: Option<String>,
    formatters: Option<String>,
}

impl zed::Extension for SgExtension {
    fn new() -> Self {
        SgExtension::default()
    }

    fn language_server_command(&mut self, language_server_id: &LanguageServerId, worktree: &zed::Worktree) -> Result<zed::Command> {
        self.remember(language_server_id, worktree);
        let settings = LspSettings::for_worktree(language_server_id.as_ref(), worktree).ok();
        let binary = settings.and_then(|settings| settings.binary);
        let (path, arguments, env) = match binary {
            Some(binary) => (binary.path, binary.arguments, binary.env),
            None => (None, None, None),
        };
        let command = match path.filter(|path| !path.trim().is_empty()) {
            Some(path) => path,
            None => worktree.which("sg").ok_or_else(|| {
                "`sg` was not found on the PATH of this project. Install SG, or name the program in \
                 settings.json: \"lsp\": { \"sg\": { \"binary\": { \"path\": \"/path/to/sg\", \"arguments\": [\"lsp\"] } } }"
                    .to_string()
            })?,
        };
        // A list of arguments that is empty is one nobody wrote, and `sg` alone is not the
        // language server.
        let arguments = arguments.filter(|arguments| !arguments.is_empty());
        Ok(zed::Command {
            command,
            args: arguments.unwrap_or_else(|| ARGUMENTS.iter().map(|word| word.to_string()).collect()),
            env: env.map(|env| env.into_iter().collect()).unwrap_or_else(|| worktree.shell_env()),
        })
    }

    /// Asked of every language server Zed starts, also of one whose `path` the settings name.
    fn language_server_initialization_options(&mut self, language_server_id: &LanguageServerId, worktree: &zed::Worktree) -> Result<Option<serde_json::Value>> {
        self.remember(language_server_id, worktree);
        Ok(None)
    }

    /// The task of a run button of `tasks.json` as a debug scenario: `sg '$ZED_FILE'` (or the
    /// folder) is built with `sg build`, and `sg test ... --only 'name'` with `sg build --test
    /// --only`, whose program runs that test alone with `--only 0` (choice 2581). The tasks that
    /// run every test are not debugged: their program runs each test in a process of its own.
    fn dap_locator_create_scenario(&mut self, _locator_name: String, build_task: TaskTemplate, resolved_label: String, debug_adapter_name: String) -> Option<DebugScenario> {
        if build_task.command != "sg" {
            return None;
        }
        let (program, test) = match build_task.args.as_slice() {
            [program] if !program.starts_with('-') => (unquoted(program), None),
            [test, program, only, name] if test == "test" && only == "--only" => (unquoted(program), Some(unquoted(name))),
            _ => return None,
        };
        // The folder of the extension's own (`work/sg` among Zed's extensions), where `sg build`
        // writes the program: never beside the files of the project.
        std::fs::create_dir_all("debug").ok()?;
        let folder = std::env::current_dir().ok()?.join("debug");
        let out = folder.join(if test.is_some() { "$ZED_STEM-tests" } else { "$ZED_STEM" }).to_string_lossy().into_owned();
        // The task of a run button gives its words to the shell as they are, so `tasks.json` puts
        // each value in single quotes (choice 2574); the build of a debug scenario has Zed quote
        // them itself, so they are given without.
        let mut args = vec!["build".to_string(), program, "-o".to_string(), out.clone()];
        if let Some(name) = test.clone() {
            args.extend(["--test".to_string(), "--only".to_string(), name]);
        }
        // Built by the `sg` of the settings, which may not be on the PATH, or else the one the
        // run buttons run; the formatters are that one's too.
        let command = self.sg.clone().unwrap_or_else(|| "sg".to_string());
        let build = TaskTemplate { label: format!("sg build for {resolved_label}"), command, args, env: build_task.env.clone(), cwd: build_task.cwd.clone() };
        let mut config = serde_json::json!({
            "request": "launch",
            "program": out,
            "args": if test.is_some() { vec!["--only", "0"] } else { Vec::new() },
        });
        if let Some(cwd) = &build_task.cwd {
            config["cwd"] = serde_json::Value::String(cwd.clone());
        }
        if debug_adapter_name == "CodeLLDB" {
            config["initCommands"] = serde_json::json!([self.formatters_command()]);
        }
        Some(DebugScenario {
            label: resolved_label,
            adapter: debug_adapter_name,
            build: Some(BuildTaskDefinition::Template(BuildTaskDefinitionTemplatePayload { locator_name: None, template: build })),
            config: config.to_string(),
            tcp_connection: None,
        })
    }

    fn run_dap_locator(&mut self, _locator_name: String, _build_task: TaskTemplate) -> Result<DebugRequest, String> {
        Err("the scenarios of SG name their program; no locator is run after the build".to_string())
    }
}

impl SgExtension {
    /// Keeps what the settings say of `sg` and of the formatters.
    fn remember(&mut self, language_server_id: &LanguageServerId, worktree: &zed::Worktree) {
        let settings = LspSettings::for_worktree(language_server_id.as_ref(), worktree).ok();
        self.formatters = settings
            .as_ref()
            .and_then(|settings| settings.settings.as_ref()?.get("debugFormatters")?.as_str().map(str::to_string))
            .filter(|folder| !folder.trim().is_empty());
        let named = settings.and_then(|settings| settings.binary?.path).filter(|path| !path.trim().is_empty());
        self.sg = named.or_else(|| worktree.which("sg"));
    }

    /// The command of lldb that loads `sg_lldb.py`: from the folder the settings name, else from
    /// `interpreter/src/debug` of the repository whose `target/release/sg` is the `sg` that builds
    /// the program, its links followed. An extension cannot look at the files of the system, so
    /// lldb's Python looks when the debugger starts, and says it in the console when the file is
    /// not there; the values are then shown as the C has them.
    fn formatters_command(&self) -> String {
        let quoted = |text: &Option<String>| text.as_ref().map_or("None".to_string(), |text| serde_json::Value::String(text.clone()).to_string());
        let lines = [
            "import os, shutil".to_string(),
            format!("folder, sg = {}, {}", quoted(&self.formatters), quoted(&self.sg)),
            "sg = shutil.which(sg or 'sg')".to_string(),
            "folder = folder or (sg and os.path.join(os.path.dirname(os.path.realpath(sg)), '..', '..', 'src', 'debug'))".to_string(),
            "file = folder and os.path.join(folder, 'sg_lldb.py')".to_string(),
            "lldb.debugger.HandleCommand('command script import \"%s\"' % file) if file and os.path.isfile(file) else print('SG: sg_lldb.py was not found (%s), so the values are shown as the C has them; \"lsp\": { \"sg\": { \"settings\": { \"debugFormatters\": ... } } } names the folder that holds it.' % (file or 'no sg on the PATH'))".to_string(),
        ];
        // One line of Python, in a function of its own so that its names stay out of lldb's.
        let body = lines.join("; ");
        format!("script exec({})", serde_json::Value::String(format!("def _sg_formatters():\n    {body}\n_sg_formatters()")))
    }
}

/// A word of `tasks.json` without the single quotes the shell of a run button takes off.
fn unquoted(word: &str) -> String {
    match word.strip_prefix('\'').and_then(|word| word.strip_suffix('\'')) {
        Some(inner) => inner.to_string(),
        None => word.to_string(),
    }
}

zed::register_extension!(SgExtension);

#[cfg(test)]
mod tests {
    use super::*;
    use zed::Extension;

    /// The tasks of `languages/sg/tasks.json`, its comments left out.
    fn tasks() -> Vec<TaskTemplate> {
        let text = include_str!("../languages/sg/tasks.json");
        let json: String = text.lines().filter(|line| !line.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n");
        let all: serde_json::Value = serde_json::from_str(&json).unwrap();
        let words = |value: &serde_json::Value| value.as_array().unwrap().iter().map(|word| word.as_str().unwrap().to_string()).collect::<Vec<_>>();
        all.as_array()
            .unwrap()
            .iter()
            .map(|task| TaskTemplate {
                label: task["label"].as_str().unwrap().to_string(),
                command: task["command"].as_str().unwrap().to_string(),
                args: words(&task["args"]),
                env: Vec::new(),
                cwd: task["cwd"].as_str().map(str::to_string),
            })
            .collect()
    }

    #[test]
    fn debugs_the_buttons_of_a_program_and_of_one_test() {
        // The locator makes its folder `debug` in the folder it runs in, Zed's for the extension.
        let work = std::env::temp_dir().join(format!("sg-zed-locator-{}", std::process::id()));
        std::fs::create_dir_all(&work).unwrap();
        std::env::set_current_dir(&work).unwrap();
        let mut extension = SgExtension { sg: Some("/home/ada/sg-lang/interpreter/target/release/sg".to_string()), formatters: None };
        let mut debugged = Vec::new();
        for task in tasks() {
            let label = task.label.clone();
            let Some(scenario) = extension.dap_locator_create_scenario("sg".to_string(), task.clone(), label.clone(), "CodeLLDB".to_string()) else { continue };
            debugged.push(label.clone());
            let Some(BuildTaskDefinition::Template(BuildTaskDefinitionTemplatePayload { locator_name: None, template })) = scenario.build else { panic!("{label}: no build of its own") };
            let config: serde_json::Value = serde_json::from_str(&scenario.config).unwrap();
            let program = config["program"].as_str().unwrap().to_string();
            assert!(program.ends_with("/debug/$ZED_STEM") || program.ends_with("/debug/$ZED_STEM-tests"), "{program}");
            // The words of the task without the quotes of its shell, which Zed puts on the words of
            // a build itself, and the path of the program.
            assert_eq!(template.command, "/home/ada/sg-lang/interpreter/target/release/sg");
            let path = if task.args[0] == "test" { &task.args[1] } else { &task.args[0] };
            assert!(path == "'$ZED_FILE'" || path == "'$ZED_DIRNAME'", "{label}: {path}");
            assert_eq!(template.args[..4], ["build", path.trim_matches('\''), "-o", program.as_str()], "{label}");
            assert_eq!(template.cwd.as_deref(), Some("$ZED_DIRNAME"));
            assert_eq!(config["cwd"], "$ZED_DIRNAME");
            match task.args[0].as_str() {
                "test" => {
                    assert_eq!(template.args[4..], ["--test", "--only", "$ZED_CUSTOM_sg_test"], "{label}");
                    assert_eq!(config["args"], serde_json::json!(["--only", "0"]));
                }
                _ => {
                    assert_eq!(template.args.len(), 4, "{label}");
                    assert_eq!(config["args"], serde_json::json!([]));
                }
            }
            assert_eq!(config["initCommands"], serde_json::json!([extension.formatters_command()]));
        }
        // Every test of a file or a folder is run in processes a debugger does not follow.
        assert_eq!(debugged, ["sg: run this file", "sg: run the folder", "sg: test \"$ZED_CUSTOM_sg_test\" of this file", "sg: test \"$ZED_CUSTOM_sg_test\" of the folder"]);
        // Another adapter is not given the formatters of lldb.
        let task = tasks().remove(0);
        let config = |adapter: &str| -> serde_json::Value { serde_json::from_str(&extension.clone_scenario(&task, adapter).config).unwrap() };
        assert!(config("GDB").get("initCommands").is_none());
        // A task of another command, or of other words, is not this locator's.
        for args in [vec!["build", "x.sg"], vec!["--help"], vec![]] {
            let other = TaskTemplate { args: args.iter().map(|word| word.to_string()).collect(), ..task.clone() };
            assert!(extension.dap_locator_create_scenario("sg".into(), other, "x".into(), "CodeLLDB".into()).is_none(), "{args:?}");
        }
        // A word that the shell was not to take quotes off is kept as it is.
        assert_eq!(unquoted("'it''s'"), "it''s");
        assert_eq!(unquoted("main.sg"), "main.sg");
        assert_eq!(unquoted("'"), "'");
        let cargo = TaskTemplate { command: "cargo".to_string(), ..task.clone() };
        assert!(extension.dap_locator_create_scenario("sg".into(), cargo, "x".into(), "CodeLLDB".into()).is_none());
        // Before the language server has started, `sg` of the PATH.
        let fresh = SgExtension::default().clone_scenario(&task, "CodeLLDB");
        let Some(BuildTaskDefinition::Template(BuildTaskDefinitionTemplatePayload { template, .. })) = fresh.build else { panic!("no build") };
        assert_eq!(template.command, "sg");
        assert!(work.join("debug").is_dir());
        std::fs::remove_dir_all(&work).ok();
    }

    /// What lldb is told by the command of the formatters, its Python run by `python3` with an
    /// `lldb` that writes down the commands it is given.
    #[cfg(unix)]
    fn told(extension: &SgExtension, path: &str) -> String {
        let command = extension.formatters_command();
        let python = command.strip_prefix("script ").unwrap();
        let stub = "class _D:\n    def HandleCommand(self, c): print('lldb:', c)\nclass lldb: debugger = _D()\n";
        // Found on the PATH of the test, then run with the PATH of the case.
        let python3 = std::env::split_paths(&std::env::var_os("PATH").unwrap()).map(|folder| folder.join("python3")).find(|file| file.is_file()).expect("python3 on the PATH");
        let out = std::process::Command::new(python3).arg("-c").arg(format!("{stub}{python}")).env("PATH", path).output().expect("python3");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    }

    #[test]
    #[cfg(unix)]
    fn finds_the_formatters_where_the_debugger_runs() {
        // A repository whose `target/release/sg` is linked from a folder on the PATH.
        let work = std::env::temp_dir().join(format!("sg-zed-formatters-{}", std::process::id()));
        let release = work.join("repo/interpreter/target/release");
        let debug = work.join("repo/interpreter/src/debug");
        let bin = work.join("bin");
        for folder in [&release, &debug, &bin] {
            std::fs::create_dir_all(folder).unwrap();
        }
        std::fs::write(release.join("sg"), "").unwrap();
        std::fs::set_permissions(release.join("sg"), std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        std::fs::write(debug.join("sg_lldb.py"), "").unwrap();
        std::os::unix::fs::symlink(release.join("sg"), bin.join("sg")).unwrap();
        let path = bin.to_string_lossy().into_owned();
        let real = std::fs::canonicalize(&release).unwrap().join("../../src/debug/sg_lldb.py").to_string_lossy().into_owned();
        // The `sg` of the PATH, before the settings are read, and the one the settings name.
        for sg in [None, Some(bin.join("sg").to_string_lossy().into_owned())] {
            let extension = SgExtension { sg, formatters: None };
            assert_eq!(told(&extension, &path), format!("lldb: command script import \"{real}\""));
        }
        // The folder the settings name, as it is.
        let extension = SgExtension { sg: None, formatters: Some(debug.to_string_lossy().into_owned()) };
        assert_eq!(told(&extension, "/nowhere"), format!("lldb: command script import \"{}\"", debug.join("sg_lldb.py").to_string_lossy()));
        // Not found: said, and nothing imported.
        let said = told(&SgExtension::default(), "/nowhere");
        assert!(said.starts_with("SG: sg_lldb.py was not found (no sg on the PATH)"), "{said}");
        let extension = SgExtension { sg: None, formatters: Some(work.join("none").to_string_lossy().into_owned()) };
        assert!(told(&extension, &path).starts_with("SG: sg_lldb.py was not found ("), "a folder of the settings without it");
        std::fs::remove_dir_all(&work).ok();
    }

    impl SgExtension {
        fn clone_scenario(&self, task: &TaskTemplate, adapter: &str) -> DebugScenario {
            let mut copy = SgExtension { sg: self.sg.clone(), formatters: self.formatters.clone() };
            copy.dap_locator_create_scenario("sg".into(), task.clone(), task.label.clone(), adapter.to_string()).unwrap()
        }
    }
}
