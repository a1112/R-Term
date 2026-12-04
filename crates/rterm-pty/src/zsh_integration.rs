//! Opt-in shell integration for local interactive zsh PTYs.

use std::{fs, io, os::unix::fs::PermissionsExt, path::Path};

use portable_pty::CommandBuilder;

use crate::PtyCommand;

const ASSETS: &[(&str, &[u8])] = &[
    (
        ".version",
        include_bytes!("../vendor/zsh-syntax-highlighting/.version"),
    ),
    (
        ".revision-hash",
        include_bytes!("../vendor/zsh-syntax-highlighting/.revision-hash"),
    ),
    (
        "zsh-syntax-highlighting.zsh",
        include_bytes!("../vendor/zsh-syntax-highlighting/zsh-syntax-highlighting.zsh"),
    ),
    (
        "highlighters/brackets/brackets-highlighter.zsh",
        include_bytes!(
            "../vendor/zsh-syntax-highlighting/highlighters/brackets/brackets-highlighter.zsh"
        ),
    ),
    (
        "highlighters/cursor/cursor-highlighter.zsh",
        include_bytes!(
            "../vendor/zsh-syntax-highlighting/highlighters/cursor/cursor-highlighter.zsh"
        ),
    ),
    (
        "highlighters/line/line-highlighter.zsh",
        include_bytes!("../vendor/zsh-syntax-highlighting/highlighters/line/line-highlighter.zsh"),
    ),
    (
        "highlighters/main/main-highlighter.zsh",
        include_bytes!("../vendor/zsh-syntax-highlighting/highlighters/main/main-highlighter.zsh"),
    ),
    (
        "highlighters/pattern/pattern-highlighter.zsh",
        include_bytes!(
            "../vendor/zsh-syntax-highlighting/highlighters/pattern/pattern-highlighter.zsh"
        ),
    ),
    (
        "highlighters/regexp/regexp-highlighter.zsh",
        include_bytes!(
            "../vendor/zsh-syntax-highlighting/highlighters/regexp/regexp-highlighter.zsh"
        ),
    ),
    (
        "highlighters/root/root-highlighter.zsh",
        include_bytes!("../vendor/zsh-syntax-highlighting/highlighters/root/root-highlighter.zsh"),
    ),
];

/// Build the ordinary command first, then try the optional integration. Any
/// filesystem failure leaves the builder unchanged and the user's shell usable.
pub(super) fn prepare(command: &PtyCommand) -> (CommandBuilder, Option<tempfile::TempDir>) {
    let mut builder = command.to_builder();
    if !eligible(command) || builder.get_env("RTERM_ZSH_SYNTAX_HIGHLIGHT") == Some("0".as_ref()) {
        return (builder, None);
    }
    let Ok(dir) = make_private_assets() else {
        return (builder, None);
    };
    let original_zdotdir = builder.get_env("ZDOTDIR").map(std::ffi::OsStr::to_owned);
    if let Some(original_zdotdir) = original_zdotdir {
        builder.env("_RTERM_ZSH_PREVIOUS_ZDOTDIR_SET", "1");
        builder.env("_RTERM_ZSH_PREVIOUS_ZDOTDIR", original_zdotdir);
    } else {
        builder.env("_RTERM_ZSH_PREVIOUS_ZDOTDIR_SET", "0");
        builder.env_remove("_RTERM_ZSH_PREVIOUS_ZDOTDIR");
    }
    builder.env(
        "_RTERM_ZSH_HIGHLIGHTER",
        dir.path().join("zsh-syntax-highlighting.zsh"),
    );
    builder.env("ZDOTDIR", dir.path());
    (builder, Some(dir))
}

fn eligible(command: &PtyCommand) -> bool {
    command.zsh_syntax_highlighting
        && Path::new(command.program())
            .file_name()
            .is_some_and(|name| name == "zsh")
        && command.args().iter().all(|arg| {
            matches!(
                arg.as_str(),
                "-i" | "--interactive" | "-l" | "--login" | "-il" | "-li"
            )
        })
}

fn make_private_assets() -> io::Result<tempfile::TempDir> {
    let dir = tempfile::Builder::new()
        .prefix("rterm-zsh-")
        .permissions(fs::Permissions::from_mode(0o700))
        .tempdir()?;
    fs::write(
        dir.path().join(".zshenv"),
        include_bytes!("zsh_integration.zsh"),
    )?;
    for (name, content) in ASSETS {
        let destination = dir.path().join(name);
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(destination, content)?;
    }
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::{eligible, prepare};
    use crate::{PtyCommand, PtySession, PtySize};
    use std::{ffi::OsStr, os::unix::fs::PermissionsExt, time::Duration};

    #[test]
    fn selects_only_opted_in_interactive_zsh_arguments() {
        for args in [
            &[][..],
            &["-i"][..],
            &["-l"][..],
            &["-il"][..],
            &["-i", "-l"][..],
        ] {
            assert!(eligible(
                &PtyCommand::new("/bin/zsh")
                    .with_args(args.iter().copied())
                    .with_zsh_syntax_highlighting()
            ));
        }
        for args in [
            &["-f"][..],
            &["-c", "echo hello"][..],
            &["script.zsh"][..],
            &["-i", "-f"][..],
        ] {
            assert!(!eligible(
                &PtyCommand::new("/bin/zsh")
                    .with_args(args.iter().copied())
                    .with_zsh_syntax_highlighting()
            ));
        }
        assert!(!eligible(&PtyCommand::new("/bin/zsh")));
        assert!(!eligible(
            &PtyCommand::new("/bin/bash").with_zsh_syntax_highlighting()
        ));
        assert!(!eligible(
            &PtyCommand::new("ssh").with_zsh_syntax_highlighting()
        ));
    }

    #[test]
    fn bridge_is_private_retained_and_preserves_explicit_zdotdir() {
        let command = PtyCommand::new("/bin/zsh")
            .with_env("ZDOTDIR", "/tmp/custom zsh settings")
            .with_env("RTERM_ZSH_SYNTAX_HIGHLIGHT", "1")
            .with_zsh_syntax_highlighting();
        let (builder, integration) = prepare(&command);
        let integration = integration.expect("private shell assets");
        let path = integration.path().to_owned();
        assert_eq!(builder.get_env("ZDOTDIR"), Some(path.as_os_str()));
        assert_eq!(
            builder.get_env("_RTERM_ZSH_PREVIOUS_ZDOTDIR_SET"),
            Some(OsStr::new("1"))
        );
        assert_eq!(
            builder.get_env("_RTERM_ZSH_PREVIOUS_ZDOTDIR"),
            Some(OsStr::new("/tmp/custom zsh settings"))
        );
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert!(path.join(".zshenv").is_file());
        assert!(
            path.join("highlighters/main/main-highlighter.zsh")
                .is_file()
        );
        drop(integration);
        assert!(!path.exists());
    }

    #[test]
    fn explicit_opt_out_never_changes_the_child_environment() {
        let command = PtyCommand::new("/bin/zsh")
            .with_env("RTERM_ZSH_SYNTAX_HIGHLIGHT", "0")
            .with_env("ZDOTDIR", "/tmp/keep")
            .with_zsh_syntax_highlighting();
        let (builder, integration) = prepare(&command);
        assert!(integration.is_none());
        assert_eq!(builder.get_env("ZDOTDIR"), Some(OsStr::new("/tmp/keep")));
        assert!(builder.get_env("_RTERM_ZSH_HIGHLIGHTER").is_none());
    }

    #[test]
    fn interactive_shell_preserves_user_zdotdir_and_later_precmd_hooks() {
        if !std::path::Path::new("/bin/zsh").is_file() {
            return;
        }
        let home = tempfile::tempdir().unwrap();
        let home_path = home.path().to_string_lossy().into_owned();
        std::fs::write(
            home.path().join(".zshenv"),
            "export RTERM_TEST_ZDOTDIR_SEEN=$ZDOTDIR\nalias add-zsh-hook=false\n",
        )
        .unwrap();
        std::fs::write(
            home.path().join(".zshrc"),
            "typeset -gA ZSH_HIGHLIGHT_STYLES\nZSH_HIGHLIGHT_STYLES[double-hyphen-option]=none\n\
             function rterm_test_precmd() { print -r -- __LATE_STATUS__$?; }\n\
             precmd_functions+=(rterm_test_precmd)\nPROMPT='RTERM_TEST> '\nfalse\n",
        )
        .unwrap();
        let command = PtyCommand::new("/bin/zsh")
            .with_arg("-i")
            .with_env("HOME", &home_path)
            .with_env("ZDOTDIR", &home_path)
            .with_env("RTERM_ZSH_SYNTAX_HIGHLIGHT", "1")
            .with_zsh_syntax_highlighting();
        let output = PtySession::capture_with_input(
            &command,
            "print -r -- __PLUGIN__${ZSH_HIGHLIGHT_VERSION:-missing}\r\
             print -r -- __DOTDIR__$RTERM_TEST_ZDOTDIR_SEEN\r\
             print -r -- __STYLE__${ZSH_HIGHLIGHT_STYLES[double-hyphen-option]}\r\
             exit\r",
            PtySize::try_new(80, 24).unwrap(),
            Duration::from_secs(8),
        )
        .unwrap();
        let output = String::from_utf8_lossy(&output);
        assert!(output.contains("__LATE_STATUS__1"), "{output:?}");
        assert!(output.contains("__PLUGIN__0.8.0"), "{output:?}");
        assert!(output.contains("__STYLE__none"), "{output:?}");
        assert!(
            output.contains(&format!("__DOTDIR__{home_path}")),
            "{output:?}"
        );
    }
}
