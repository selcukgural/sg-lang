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

use zed_extension_api::{self as zed, settings::LspSettings, LanguageServerId, Result};

/// What `sg` is started with when the settings name no arguments.
const ARGUMENTS: &[&str] = &["lsp"];

struct SgExtension;

impl zed::Extension for SgExtension {
    fn new() -> Self {
        SgExtension
    }

    fn language_server_command(&mut self, language_server_id: &LanguageServerId, worktree: &zed::Worktree) -> Result<zed::Command> {
        let binary = LspSettings::for_worktree(language_server_id.as_ref(), worktree).ok().and_then(|settings| settings.binary);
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
}

zed::register_extension!(SgExtension);
