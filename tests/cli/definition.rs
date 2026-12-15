use clap::{CommandFactory, Parser};
use mpx::cli::{Cli, Commands, WindowCommands};

fn parse(args: &[&str]) -> Cli {
    Cli::try_parse_from(std::iter::once("mpx").chain(args.iter().copied())).expect("parses")
}

#[test]
fn every_subcommand_definition_is_valid() {
    Cli::command().debug_assert();
}

#[test]
fn split_dash_h_means_side_by_side_like_tmux() {
    let cli = parse(&["split", "-h", "-d", "--", "htop"]);
    match cli.command {
        Some(Commands::Split {
            horizontal,
            detach,
            argv,
            ..
        }) => {
            assert!(horizontal);
            assert!(detach);
            assert_eq!(argv, ["htop"]);
        }
        other => panic!("unexpected parse: {other:?}"),
    }
}

/// The `cwd` and `argv` of a parsed `new-window`.
fn new_window_of(args: &[&str]) -> (Option<String>, Vec<String>) {
    match parse(args).command {
        Some(Commands::Window(WindowCommands::NewWindow { cwd, argv, .. })) => (cwd, argv),
        other => panic!("unexpected parse: {other:?}"),
    }
}

#[test]
fn options_after_the_command_belong_to_the_command() {
    let (cwd, argv) = new_window_of(&["new-window", "sh", "-c", "echo hi"]);
    assert_eq!(cwd, None);
    assert_eq!(argv, ["sh", "-c", "echo hi"]);
}

#[test]
fn options_after_the_command_are_not_split_options() {
    let cli = parse(&["split", "-h", "sh", "-d", "-c", "x"]);
    match cli.command {
        Some(Commands::Split { detach, argv, .. }) => {
            assert!(!detach);
            assert_eq!(argv, ["sh", "-d", "-c", "x"]);
        }
        other => panic!("unexpected parse: {other:?}"),
    }
}

#[test]
fn options_before_the_command_still_apply() {
    let cli = parse(&["run", "-n", "job", "--pty", "sh", "-c", "x"]);
    match cli.command {
        Some(Commands::Run {
            name, pty, argv, ..
        }) => {
            assert_eq!(name.as_deref(), Some("job"));
            assert!(pty);
            assert_eq!(argv, ["sh", "-c", "x"]);
        }
        other => panic!("unexpected parse: {other:?}"),
    }
    let (cwd, argv) = new_window_of(&["new-window", "-c", "/tmp", "sh", "-c", "x"]);
    assert_eq!(cwd.as_deref(), Some("/tmp"));
    assert_eq!(argv, ["sh", "-c", "x"]);
}

#[test]
fn double_dash_still_ends_the_options() {
    let (_, argv) = new_window_of(&["new-window", "--", "sh", "-c", "x"]);
    assert_eq!(argv, ["sh", "-c", "x"]);
}

#[test]
fn run_and_split_require_a_command_but_new_window_does_not() {
    assert!(Cli::try_parse_from(["mpx", "run", "-n", "x"]).is_err());
    assert!(Cli::try_parse_from(["mpx", "split", "-h"]).is_err());
    assert!(Cli::try_parse_from(["mpx", "new-window"]).is_ok());
}

#[test]
fn process_parser_keeps_session_targets_and_command_arguments_unambiguous() {
    use mpx::cli::SessionCommands;
    let process = |args: &[&str]| {
        Cli::parse_process(
            std::iter::once("mpx")
                .chain(args.iter().copied())
                .map(str::to_owned)
                .collect(),
        )
    };
    let a = process(&[
        "-s",
        "dev",
        "new-window",
        "-d",
        "-n",
        "shell",
        "--",
        "sh",
        "-c",
        "echo ok",
    ])
    .unwrap();
    assert_eq!(a.session.as_deref(), Some("dev"));
    let Some(Commands::Window(WindowCommands::NewWindow {
        name, detach, argv, ..
    })) = a.command
    else {
        panic!("window")
    };
    assert_eq!(name.as_deref(), Some("shell"));
    assert!(detach);
    assert_eq!(argv, ["sh", "-c", "echo ok"]);
    let a = process(&["--session", "new-window", "ls", "--json"]).unwrap();
    assert_eq!(a.session.as_deref(), Some("new-window"));
    assert!(matches!(
        a.command,
        Some(Commands::Session(SessionCommands::ListSessions {
            json: true
        }))
    ));
    let a = process(&["-s", "daemon", "split", "-h", "-d", "--", "ls"]).unwrap();
    assert!(matches!(
        a.command,
        Some(Commands::Split {
            horizontal: true,
            detach: true,
            ..
        })
    ));
    let a = process(&["-s", "main", "--no-restore"]).unwrap();
    assert!(a.no_restore && a.command.is_none());
    let help = process(&["--help"]).unwrap_err().to_string();
    assert!(help.contains("new-window") && help.contains("split") && help.contains("list-panes"));
    assert!(process(&["new-window", "-n"]).is_err());
}
