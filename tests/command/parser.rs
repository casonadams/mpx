use std::collections::BTreeMap;

use mpx::command::PromptKind;
use mpx::command::Table;
use mpx::command::{BufferCommand, EnvCommand};
use mpx::command::{
    COMMAND_NAMES, ClientCommand, Command, CopyModeOpts, JoinOpts, PaneCommand, PromptSpec,
    SessionCommand, WindowCommand, parse, parse_scoped, split_words,
};
use mpx::layout::LinkPlace;
use mpx::protocol::{LayoutPreset, LinkOpts, ResizeOpts, Side, UnlinkOpts, WindowFit};

fn ok(line: &str) -> Command {
    parse(line).unwrap_or_else(|e| panic!("`{line}` should parse: {e}"))
}

fn err(line: &str) -> String {
    parse(line).expect_err("should fail")
}

#[test]
fn split_window_default_is_stacked_and_vsplit_is_side_by_side() {
    assert!(matches!(
        ok("split-window"),
        Command::Pane(PaneCommand::SplitWindow {
            side_by_side: false,
            ..
        })
    ));
    assert!(matches!(
        ok("split-window -h"),
        Command::Pane(PaneCommand::SplitWindow {
            side_by_side: true,
            ..
        })
    ));
    assert!(matches!(
        ok("split"),
        Command::Pane(PaneCommand::SplitWindow {
            side_by_side: false,
            ..
        })
    ));
    assert!(matches!(
        ok("sp"),
        Command::Pane(PaneCommand::SplitWindow {
            side_by_side: false,
            ..
        })
    ));
    assert!(matches!(
        ok("vsplit"),
        Command::Pane(PaneCommand::SplitWindow {
            side_by_side: true,
            ..
        })
    ));
    assert!(matches!(
        ok("vs"),
        Command::Pane(PaneCommand::SplitWindow {
            side_by_side: true,
            ..
        })
    ));
}

#[test]
fn split_window_takes_cwd_detach_and_command() {
    let cmd = ok("split-window -d -c /tmp/x htop -d");
    assert_eq!(
        cmd,
        Command::Pane(PaneCommand::SplitWindow {
            side_by_side: false,
            argv: vec!["htop".into(), "-d".into()],
            cwd: Some("/tmp/x".into()),
            detach: true,
            keep_zoom: false,
        })
    );
}

#[test]
fn new_window_and_aliases() {
    assert_eq!(
        ok("new-window -n editor -c /w vim a.txt"),
        Command::Window(WindowCommand::NewWindow {
            name: Some("editor".into()),
            argv: vec!["vim".into(), "a.txt".into()],
            cwd: Some("/w".into()),
        })
    );
    for alias in ["new", "tabnew"] {
        assert!(
            matches!(
                ok(alias),
                Command::Window(WindowCommand::NewWindow { name: None, .. })
            ),
            "{alias}"
        );
    }
}

/// `next-window` (`forward`) or `previous-window`, with `alert` for the `-a` form.
fn step(forward: bool, alert: bool) -> Command {
    Command::Window(WindowCommand::StepWindow { forward, alert })
}

#[test]
fn window_navigation_names_and_aliases() {
    let next = step(true, false);
    let prev = step(false, false);
    assert_eq!(ok("next-window"), next);
    assert_eq!(ok("tabnext"), next);
    assert_eq!(ok("tabn"), next);
    assert_eq!(ok("previous-window"), prev);
    assert_eq!(ok("tabprevious"), prev);
    assert_eq!(ok("tabp"), prev);
    assert_eq!(
        ok("last-window"),
        Command::Window(WindowCommand::LastWindow)
    );
    assert_eq!(
        ok("select-window -t 3"),
        Command::Window(WindowCommand::SelectWindow { index: 3 })
    );
    assert_eq!(
        ok("select-window -t :2"),
        Command::Window(WindowCommand::SelectWindow { index: 2 })
    );
}

#[test]
fn kill_commands_take_optional_targets() {
    assert_eq!(
        ok("kill-pane"),
        Command::Pane(PaneCommand::KillPane { target: None })
    );
    assert_eq!(
        ok("kill-pane -t api"),
        Command::Pane(PaneCommand::KillPane {
            target: Some("api".into())
        })
    );
    assert_eq!(
        ok("kill-window"),
        Command::Window(WindowCommand::KillWindow { index: None })
    );
    assert_eq!(
        ok("kill-window -t 1"),
        Command::Window(WindowCommand::KillWindow { index: Some(1) })
    );
}

#[test]
fn kill_session_is_wrapped_in_confirm() {
    match ok("qa") {
        Command::Confirm { then, .. } => assert_eq!(*then, Command::KillSession),
        other => panic!("expected Confirm, got {other:?}"),
    }
    assert!(matches!(ok("kill-session"), Command::Confirm { .. }));
}

#[test]
fn rename_window_joins_words() {
    assert_eq!(
        ok("rename-window api server"),
        Command::Window(WindowCommand::RenameWindow {
            name: "api server".into()
        })
    );
    assert!(err("rename-window   ").contains("missing name"));
}

#[test]
fn select_pane_by_target_or_direction() {
    assert_eq!(
        ok("select-pane -t build"),
        Command::Pane(PaneCommand::SelectPane {
            target: "build".into(),
            keep_zoom: false,
        })
    );
    assert_eq!(
        ok("select-pane -L"),
        Command::Pane(PaneCommand::SelectPaneDir {
            side: Side::Left,
            keep_zoom: false
        })
    );
    assert_eq!(
        ok("select-pane -R"),
        Command::Pane(PaneCommand::SelectPaneDir {
            side: Side::Right,
            keep_zoom: false
        })
    );
    assert_eq!(
        ok("select-pane -U"),
        Command::Pane(PaneCommand::SelectPaneDir {
            side: Side::Up,
            keep_zoom: false
        })
    );
    assert_eq!(
        ok("select-pane -D"),
        Command::Pane(PaneCommand::SelectPaneDir {
            side: Side::Down,
            keep_zoom: false
        })
    );
}

#[test]
fn select_pane_marks_and_toggles_input() {
    assert_eq!(
        ok("select-pane -m"),
        Command::Pane(PaneCommand::MarkPane { target: None })
    );
    assert_eq!(
        ok("select-pane -t build -m"),
        Command::Pane(PaneCommand::MarkPane {
            target: Some("build".into())
        })
    );
    assert_eq!(ok("select-pane -M"), Command::Pane(PaneCommand::ClearMark));
    assert_eq!(
        ok("select-pane -d"),
        Command::Pane(PaneCommand::InputOff {
            target: None,
            off: true
        })
    );
    assert_eq!(
        ok("select-pane -e -t x"),
        Command::Pane(PaneCommand::InputOff {
            target: Some("x".into()),
            off: false
        })
    );
    assert_eq!(
        ok("mark-pane"),
        Command::Pane(PaneCommand::MarkPane { target: None })
    );
    assert!(err("select-pane").contains("need -t"));
}

#[test]
fn resize_pane_defaults_to_five_cells_and_supports_zoom() {
    assert_eq!(
        ok("resize-pane -L"),
        Command::Pane(PaneCommand::ResizePane {
            side: Side::Left,
            cells: 5
        })
    );
    assert_eq!(
        ok("resize-pane -D 12"),
        Command::Pane(PaneCommand::ResizePane {
            side: Side::Down,
            cells: 12
        })
    );
    assert_eq!(ok("resize-pane -Z"), Command::Zoom);
    assert!(err("resize-pane").contains("need -L/-R/-U/-D or -Z"));
    assert!(err("resize-pane -L many").contains("invalid cell count"));
    assert!(err("resize-pane -L 0").contains("invalid cell count"));
    assert!(err("resize-pane -L 1 -t work").contains("active pane"));
    assert!(err("resize-pane -U -D").contains("one direction"));
    assert!(err("resize-pane -L 2 3").contains("optional cell count"));
    assert!(err("resize-pane -Z -R").contains("direction or size"));
    assert!(err("resize-pane -Z 2").contains("direction or size"));
}

#[test]
fn swap_pane_directions_and_marked() {
    assert_eq!(
        ok("swap-pane -U"),
        Command::Pane(PaneCommand::SwapPane {
            next: false,
            keep_zoom: false
        })
    );
    assert_eq!(
        ok("swap-pane -D"),
        Command::Pane(PaneCommand::SwapPane {
            next: true,
            keep_zoom: false
        })
    );
    assert_eq!(
        ok("swap-pane"),
        Command::Pane(PaneCommand::SwapPaneMarked {
            source: None,
            target: None,
            keep_zoom: false,
        })
    );
    assert_eq!(
        ok("swap-pane -s a -t b"),
        Command::Pane(PaneCommand::SwapPaneMarked {
            source: Some("a".into()),
            target: Some("b".into()),
            keep_zoom: false,
        })
    );
}

#[test]
fn layouts_by_name_or_cycle() {
    assert_eq!(
        ok("select-layout tiled"),
        Command::Pane(PaneCommand::SelectLayout {
            preset: Some(LayoutPreset::Tiled)
        })
    );
    assert_eq!(
        ok("select-layout"),
        Command::Pane(PaneCommand::SelectLayout { preset: None })
    );
    assert_eq!(
        ok("next-layout"),
        Command::Pane(PaneCommand::SelectLayout { preset: None })
    );
    assert!(err("select-layout diagonal").contains("unknown layout 'diagonal'"));
}

#[test]
fn sessions_and_aliases() {
    assert_eq!(
        ok("switch-client -t work"),
        Command::Session(SessionCommand::SwitchSession {
            name: "work".into()
        })
    );
    assert_eq!(
        ok("session work"),
        Command::Session(SessionCommand::SwitchSession {
            name: "work".into()
        })
    );
    assert_eq!(
        ok("next-session"),
        Command::Session(SessionCommand::NextSession)
    );
    assert_eq!(
        ok("prev-session"),
        Command::Session(SessionCommand::PrevSession)
    );
    assert!(err("switch-client").contains("need -t <session>"));
}

#[test]
fn send_keys_and_paste() {
    assert_eq!(
        ok("send-keys -t web Enter C-c"),
        Command::SendKeys {
            target: Some("web".into()),
            keys: vec!["Enter".into(), "C-c".into()]
        }
    );
    assert_eq!(
        ok("paste --submit 'two words'"),
        Command::Paste {
            target: None,
            text: "two words".into(),
            submit: true
        }
    );
    assert!(err("send-keys").contains("no keys"));
    assert_eq!(
        ok("paste"),
        Command::Paste {
            target: None,
            text: String::new(),
            submit: false,
        }
    );
}

#[test]
fn detach_quit_and_prompts() {
    for name in ["detach-client", "detach", "q", "quit"] {
        assert_eq!(ok(name), Command::Detach, "{name}");
    }
    assert_eq!(ok("copy-mode"), Command::CopyMode(CopyModeOpts::default()));
    assert_eq!(
        ok("command-prompt -I 'rename-window '"),
        Command::CommandPrompt(PromptSpec {
            initial: vec!["rename-window ".into()],
            ..PromptSpec::default()
        })
    );
    assert_eq!(ok("list-keys"), Command::OpenHelp);
    assert_eq!(ok("choose-tree"), Command::OpenTree);
    assert_eq!(
        ok("rename-session new-name"),
        Command::Session(SessionCommand::RenameSession {
            name: "new-name".into()
        })
    );
}

#[test]
fn command_prompt_reads_its_prompts_initial_texts_template_and_flags() {
    assert_eq!(
        ok(
            "command-prompt -1 -N -F -T window-target -p index,name -I 2,x \"select-window -t ':%%'\""
        ),
        Command::CommandPrompt(PromptSpec {
            prompts: vec!["index".into(), "name".into()],
            initial: vec!["2".into(), "x".into()],
            template: Some("select-window -t ':%%'".into()),
            kind: PromptKind::WindowTarget,
            single_key: true,
            numeric: true,
            expand: true,
        })
    );
    assert_eq!(
        ok("command-prompt -k 'kill-pane'"),
        Command::CommandPrompt(PromptSpec {
            template: Some("kill-pane".into()),
            single_key: true,
            ..PromptSpec::default()
        })
    );
    assert!(err("command-prompt -T nonsense").contains("unknown prompt type"));
}

#[test]
fn confirm_before_asks_then_runs_the_command() {
    assert_eq!(
        ok("confirm-before -p 'really?' \"kill-window\""),
        Command::Confirm {
            prompt: "really?".into(),
            then: Box::new(Command::Window(WindowCommand::KillWindow { index: None })),
        }
    );
    assert_eq!(
        ok("confirm-before kill-window"),
        Command::Confirm {
            prompt: "Confirm 'kill-window'? (y/n)".into(),
            then: Box::new(Command::Window(WindowCommand::KillWindow { index: None })),
        }
    );
    assert_eq!(
        ok("confirm-before -y kill-window"),
        Command::Window(WindowCommand::KillWindow { index: None })
    );
    assert!(err("confirm-before -p x").contains("need a command"));
}

#[test]
fn zoom_flags_keep_the_window_zoomed_on_pane_and_window_commands() {
    assert_eq!(ok("resize-pane -Z"), Command::Zoom);
    assert!(err("resize-pane -Z -t work").contains("-Z does not take -t"));
    assert_eq!(
        ok("select-pane -Z -t x"),
        Command::Pane(PaneCommand::SelectPane {
            target: "x".into(),
            keep_zoom: true
        })
    );
    assert_eq!(
        ok("select-pane -Z -L"),
        Command::Pane(PaneCommand::SelectPaneDir {
            side: Side::Left,
            keep_zoom: true
        })
    );
    assert_eq!(
        ok("last-pane -Z"),
        Command::Pane(PaneCommand::LastPane { keep_zoom: true })
    );
    assert_eq!(
        ok("last-pane"),
        Command::Pane(PaneCommand::LastPane { keep_zoom: false })
    );
    assert_eq!(
        ok("swap-pane -Z -s a -t b"),
        Command::Pane(PaneCommand::SwapPaneMarked {
            source: Some("a".into()),
            target: Some("b".into()),
            keep_zoom: true,
        })
    );
    assert_eq!(
        ok("rotate-window -Z -D"),
        Command::Window(WindowCommand::RotateWindow {
            down: true,
            keep_zoom: true
        })
    );
    assert!(matches!(
        ok("split-window -Z"),
        Command::Pane(PaneCommand::SplitWindow {
            keep_zoom: true,
            ..
        })
    ));
}

#[test]
fn rename_window_accepts_the_end_of_options_marker() {
    assert_eq!(
        ok("rename-window -- -dash"),
        Command::Window(WindowCommand::RenameWindow {
            name: "-dash".into()
        })
    );
}

#[test]
fn select_window_by_name_resolves_against_the_window_tabs() {
    assert_eq!(
        ok("select-window -t ':logs'"),
        Command::Window(WindowCommand::SelectWindowNamed {
            name: "logs".into()
        })
    );
    assert_eq!(
        ok("select-window -t logs"),
        Command::Window(WindowCommand::SelectWindowNamed {
            name: "logs".into()
        })
    );
}

#[test]
fn next_and_previous_window_with_a_step_to_an_alert() {
    assert_eq!(ok("next-window -a"), step(true, true));
    assert_eq!(ok("previous-window -a"), step(false, true));
}

#[test]
fn unknown_command_and_unknown_option_are_reported() {
    assert_eq!(err("frobnicate"), "unknown command: frobnicate");
    assert!(err("split-window -x").contains("unknown option -x"));
    assert!(err("kill-pane extra").contains("unexpected argument 'extra'"));
    assert!(err("   ").contains("empty command"));
    assert!(err("link-window -s a -t 2").contains("invalid window index 'a'"));
    assert!(err("link-window -s other:1 -t 2").contains("another session"));
    assert!(err("resize-window -a -A").contains("cannot be given together"));
}

#[test]
fn link_unlink_and_resize_window_parse_their_flags() {
    assert_eq!(
        ok("unlink-window -k -t 2"),
        Command::Window(WindowCommand::UnlinkWindow(UnlinkOpts {
            index: Some(2),
            kill: true,
        }))
    );
    assert_eq!(
        ok("link-window -s 1 -t 4 -a -k"),
        Command::Window(WindowCommand::LinkWindow(LinkOpts {
            src: Some(1),
            dst: Some(4),
            place: LinkPlace {
                after: true,
                before: false,
                kill: true,
                detached: false,
            },
        }))
    );
    assert!(matches!(
        ok("resize-window -A -x 90 -y 30"),
        Command::Window(WindowCommand::ResizeWindow(ResizeOpts { index: None, resize }))
            if resize.width == Some(90)
                && resize.height == Some(30)
                && resize.fit == Some(WindowFit::Largest)
    ));
    assert!(matches!(
        ok("resize-window -R 5"),
        Command::Window(WindowCommand::ResizeWindow(ResizeOpts { resize, .. }))
            if resize.side == Some(Side::Right) && resize.cells == Some(5)
    ));
}

#[test]
fn link_window_takes_this_sessions_name_and_refuses_others() {
    let aliases = BTreeMap::new();
    let linked = parse_scoped("link-window -s work:1 -t 2", &aliases, "work").unwrap();
    assert_eq!(
        linked,
        Command::Window(WindowCommand::LinkWindow(LinkOpts {
            src: Some(1),
            dst: Some(2),
            place: LinkPlace::default(),
        }))
    );
    let refused = parse_scoped("link-window -s other:1", &aliases, "work").unwrap_err();
    assert!(refused.contains("another session"), "{refused}");
}

#[test]
fn select_window_refuses_another_session_and_names_windows_of_its_own() {
    let aliases = BTreeMap::new();
    assert_eq!(
        parse_scoped("select-window -t work:2", &aliases, "work").unwrap(),
        Command::Window(WindowCommand::SelectWindow { index: 2 })
    );
    assert_eq!(
        parse_scoped("select-window -t work:logs", &aliases, "work").unwrap(),
        Command::Window(WindowCommand::SelectWindowNamed {
            name: "logs".into()
        })
    );
    let refused = parse_scoped("select-window -t other:1", &aliases, "work").unwrap_err();
    assert!(refused.contains("another session"), "{refused}");
    let refused = parse_scoped("select-window -t other:logs", &aliases, "work").unwrap_err();
    assert!(refused.contains("another session"), "{refused}");
}

#[test]
fn split_words_honours_quotes_and_escapes() {
    assert_eq!(
        split_words("a 'b c' \"d e\"").unwrap(),
        vec!["a", "b c", "d e"]
    );
    assert_eq!(
        split_words(r#""say \"hi\"" x"#).unwrap(),
        vec![r#"say "hi""#, "x"]
    );
    assert_eq!(split_words(r#""e\$f""#).unwrap(), vec!["e$f"]);
    assert_eq!(split_words(r"a\ b").unwrap(), vec!["a b"]);
    assert_eq!(split_words("''").unwrap(), vec![""]);
    assert_eq!(
        split_words("'keep \\ slash'").unwrap(),
        vec!["keep \\ slash"]
    );
    assert_eq!(
        split_words(r"C:\Users\x\in.txt").unwrap(),
        vec![r"C:\Users\x\in.txt"]
    );
}

#[test]
fn unterminated_quote_is_an_error() {
    assert_eq!(split_words("echo 'oops").unwrap_err(), "unterminated quote");
    assert_eq!(err("paste \"open"), "unterminated quote");
}

#[test]
fn select_layout_e_spreads_the_panes() {
    assert_eq!(
        ok("select-layout -E"),
        Command::Pane(PaneCommand::SpreadLayout)
    );
}

#[test]
fn semicolons_chain_commands_and_escaped_ones_are_literal() {
    match ok("split-window -h ; select-layout tiled") {
        Command::Sequence(parts) => {
            assert_eq!(parts.len(), 2);
            assert!(matches!(
                parts[0],
                Command::Pane(PaneCommand::SplitWindow {
                    side_by_side: true,
                    ..
                })
            ));
            assert!(matches!(
                parts[1],
                Command::Pane(PaneCommand::SelectLayout { .. })
            ));
        }
        other => panic!("{other:?}"),
    }
    assert!(
        matches!(
            ok("kill-pane;"),
            Command::Pane(PaneCommand::KillPane { .. })
        ),
        "a trailing ; adds nothing"
    );
    assert!(err("split-window ; nosuchcommand").contains("unknown command"));
    assert!(matches!(
        ok("rename-window 'a;b'"),
        Command::Window(WindowCommand::RenameWindow { name }) if name == "a;b"
    ));
}

#[test]
fn every_name_parse_dispatches_on_is_listed_for_completion() {
    const DISPATCHED: &str = "bind bind-key break-pane capture-pane capturep choose-buffer \
        choose-client choose-tree clock-mode command-palette command-prompt confirm confirm-before \
        copy-mode delete-buffer deleteb detach detach-client display display-menu display-message \
        display-panes display-popup displayp find-window findw help if-shell join-pane joinp \
        kill-pane kill-session kill-window last-pane last-window link-window linkw list-buffers \
        list-clients list-keys load-buffer loadb lsb lsc mark-pane menu move-pane move-window movep \
        movew new new-window next-layout next-pane next-session next-window palette paste \
        paste-buffer pasteb popup prev-session prev-window previous-window q qa quit refresh \
        refresh-client reload-config rename rename-session rename-window resize-pane resize-window \
        resizew respawn-pane respawn-window respawnp respawnw rotate-window rotatew run-shell \
        save-buffer saveb select-layout select-pane select-window send-keys send-prefix session set \
        set-buffer set-environment set-hook set-option set-window-option setb setenv setw show \
        show-buffer show-environment show-hooks show-messages show-options show-window-options showb \
        showenv showmsgs showw source-file sp split split-window suspend-client suspendc swap-pane \
        swap-window swapw switch-client tabn tabnew tabnext tabp tabprevious unbind unbind-key \
        unlink-window unlinkw vs vsplit wait-for";
    for name in DISPATCHED.split_whitespace() {
        assert!(
            COMMAND_NAMES.contains(&name),
            "{name} is accepted but missing from COMMAND_NAMES"
        );
    }
}

#[test]
fn unbind_all_is_refused_rather_than_unbinding_only_one_key() {
    assert!(err("unbind-key -a").contains("-a is not supported"));
    assert!(err("unbind-key -a C-x").contains("-a is not supported"));
}

#[test]
fn bind_and_unbind_name_the_table_and_the_command_line() {
    assert_eq!(
        ok("bind-key x kill-pane"),
        Command::Bind {
            table: Table::Prefix,
            key: "x".into(),
            line: "kill-pane".into()
        }
    );
    assert_eq!(
        ok("bind -n M-h select-pane -L"),
        Command::Bind {
            table: Table::Root,
            key: "M-h".into(),
            line: "select-pane -L".into()
        }
    );
    assert_eq!(
        ok("bind -T root F5 split-window -h \\; select-pane -R"),
        Command::Bind {
            table: Table::Root,
            key: "F5".into(),
            line: "split-window -h ; select-pane -R".into()
        }
    );
    assert_eq!(
        ok("unbind-key -n M-h"),
        Command::Bind {
            table: Table::Root,
            key: "M-h".into(),
            line: String::new()
        }
    );
    assert_eq!(
        ok("bind -T copy-mode-vi v send-keys -X begin-selection"),
        Command::Bind {
            table: Table::CopyVi,
            key: "v".into(),
            line: "send-keys -X begin-selection".into(),
        }
    );
    assert!(err("bind-key -T copy-mode-vi v send -X begin-selection").contains("send-keys -X"));
    assert!(err("bind-key x").contains("need a command"));
}

#[test]
fn source_file_without_a_file_reloads_the_config_and_display_message_formats() {
    assert_eq!(
        ok("source-file"),
        Command::ReloadConfig,
        "without a file it reloads the config"
    );
    assert_eq!(
        ok("display-message -p hello world"),
        Command::DisplayMessage {
            format: Some("hello world".into())
        }
    );
    assert_eq!(
        ok("display-message"),
        Command::DisplayMessage { format: None }
    );
}

#[test]
fn display_panes_takes_an_optional_duration() {
    assert!(matches!(
        ok("display-panes"),
        Command::DisplayPanes { duration_ms: None }
    ));
    assert!(matches!(
        ok("display-panes -d 500"),
        Command::DisplayPanes {
            duration_ms: Some(500)
        }
    ));
    assert!(matches!(
        ok("displayp -d 0"),
        Command::DisplayPanes {
            duration_ms: Some(0)
        }
    ));
    assert!(err("display-panes -d soon").contains("bad duration"));
    assert!(err("display-panes extra").contains("unexpected argument"));
}

#[test]
fn clock_mode_takes_an_optional_target() {
    assert!(matches!(
        ok("clock-mode"),
        Command::ClockMode { target: None }
    ));
    assert!(matches!(
        ok("clock-mode -t work"),
        Command::ClockMode { target: Some(t) } if t == "work"
    ));
}

#[test]
fn buffer_and_message_commands_parse_bare() {
    assert!(matches!(ok("show-messages"), Command::ShowMessages));
    assert!(matches!(ok("showmsgs"), Command::ShowMessages));
    assert!(matches!(ok("choose-buffer"), Command::ChooseBuffer));
    assert!(matches!(
        ok("list-buffers"),
        Command::Buffer(BufferCommand::ListBuffers { format: None })
    ));
    assert!(matches!(
        ok("lsb"),
        Command::Buffer(BufferCommand::ListBuffers { format: None })
    ));
    assert!(matches!(
        ok("suspend-client"),
        Command::Client(ClientCommand::Suspend)
    ));
    assert!(matches!(
        ok("suspendc"),
        Command::Client(ClientCommand::Suspend)
    ));
}

#[test]
fn list_buffers_takes_a_format_and_nothing_else() {
    assert!(matches!(
        buffer_of("list-buffers -F #{buffer_name}"),
        BufferCommand::ListBuffers { format: Some(f) } if f == "#{buffer_name}"
    ));
    assert!(err("list-buffers extra").contains("unexpected argument"));
}

#[test]
fn joined_words_parse_back_to_the_same_words() {
    let words: Vec<String> = ["send-keys", "a b", "it's", "x;y", ";", "", "plain"]
        .iter()
        .map(|w| w.to_string())
        .collect();
    let line = mpx::cmdline::join_words(&words);
    let back = mpx::cmdline::split_commands(&line).unwrap();
    assert_eq!(
        back,
        [vec!["send-keys", "a b", "it's", "x;y"], vec!["", "plain"],]
    );
}

#[test]
fn set_option_takes_flags_a_name_and_a_value() {
    assert_eq!(
        ok("set -g mouse off"),
        Command::SetOption {
            name: "mouse".into(),
            value: Some("off".into()),
            unset: false,
            quiet: false
        }
    );
    assert_eq!(
        ok("setw -gq status-left -- -x"),
        Command::SetOption {
            name: "status-left".into(),
            value: Some("-x".into()),
            unset: false,
            quiet: true
        }
    );
    assert_eq!(
        ok("set-option -u mouse"),
        Command::SetOption {
            name: "mouse".into(),
            value: None,
            unset: true,
            quiet: false
        }
    );
    assert!(err("set -g mouse").contains("need a value"));
    assert!(err("set -u mouse off").contains("too many"));
    assert!(err("set -g").contains("need an option"));
}

#[test]
fn show_options_takes_an_optional_name() {
    assert_eq!(
        ok("show-options"),
        Command::ShowOptions {
            name: None,
            value_only: false,
            quiet: false
        }
    );
    assert_eq!(
        ok("show -gv mouse"),
        Command::ShowOptions {
            name: Some("mouse".into()),
            value_only: true,
            quiet: false
        }
    );
    assert!(err("show a b").contains("too many"));
}

/// The `join-pane` command with the given source, destination and flags.
fn joined(src: Option<&str>, dst: Option<&str>, side_by_side: bool, detach: bool) -> Command {
    Command::Pane(PaneCommand::JoinPane(JoinOpts {
        src: src.map(Into::into),
        dst: dst.map(Into::into),
        side_by_side,
        detach,
    }))
}

#[test]
fn pane_and_window_moves_parse_their_flags() {
    assert_eq!(
        ok("join-pane -h -s a -t b"),
        joined(Some("a"), Some("b"), true, false)
    );
    assert_eq!(ok("joinp"), joined(None, None, false, false));
    assert_eq!(ok("movep -d"), joined(None, None, false, true));
    assert!(err("join-pane -b").contains("unknown option -b"));
    assert_eq!(
        ok("swap-window -t 2"),
        Command::Window(WindowCommand::SwapWindow { src: None, dst: 2 })
    );
    assert_eq!(
        ok("swapw -s 1 -t 3"),
        Command::Window(WindowCommand::SwapWindow {
            src: Some(1),
            dst: 3
        })
    );
    assert!(err("swap-window").contains("need -t"));
    assert!(err("swap-window -t x").contains("invalid window index"));
    let hi = vec!["sh".into(), "-c".into(), "echo hi".into()];
    assert_eq!(
        ok("respawn-pane -k -c /tmp -t p sh -c 'echo hi'"),
        Command::Pane(PaneCommand::RespawnPane {
            target: Some("p".into()),
            kill: true,
            cwd: Some("/tmp".into()),
            command: hi.clone(),
        })
    );
    assert_eq!(
        ok("respawn-window -k -c /tmp -t 2 sh -c 'echo hi'"),
        Command::Window(WindowCommand::RespawnWindow {
            target: Some(2),
            kill: true,
            cwd: Some("/tmp".into()),
            command: hi,
        })
    );
    assert_eq!(
        ok("respawnw"),
        Command::Window(WindowCommand::RespawnWindow {
            target: None,
            kill: false,
            cwd: None,
            command: vec![],
        })
    );
    assert!(err("respawn-window -t x").contains("invalid window index"));
    assert_eq!(
        ok("find-window -i vim"),
        Command::Window(WindowCommand::FindWindow {
            pattern: "vim".into()
        })
    );
    assert!(err("find-window").contains("need a pattern"));
}

#[test]
fn every_completion_name_is_a_command_the_parser_knows() {
    for name in mpx::command::COMMAND_NAMES {
        if let Err(e) = parse(name) {
            assert!(!e.contains("unknown command"), "{name}: {e}");
        }
    }
}

#[test]
fn completion_offers_the_commands_reached_through_aliases_in_the_default_keys() {
    for name in ["display-message", "move-window", "rotate-window"] {
        assert!(mpx::command::COMMAND_NAMES.contains(&name), "{name}");
    }
}

fn buffer_of(line: &str) -> BufferCommand {
    match ok(line) {
        Command::Buffer(cmd) => cmd,
        other => panic!("{other:?}"),
    }
}

fn env_of(line: &str) -> EnvCommand {
    match ok(line) {
        Command::Environment(cmd) => cmd,
        other => panic!("{other:?}"),
    }
}

#[test]
fn set_buffer_takes_flags_then_data_or_a_rename() {
    assert!(matches!(
        buffer_of("set-buffer -b keep -a one two"),
        BufferCommand::SetBuffer { name: Some(n), append: true, rename: None, data: Some(d) }
            if n == "keep" && d == "one two"
    ));
    assert!(matches!(
        buffer_of("set-buffer -b old -n new"),
        BufferCommand::SetBuffer { name: Some(n), rename: Some(r), data: None, .. }
            if n == "old" && r == "new"
    ));
    assert!(err("set-buffer").contains("no data given"));
    assert!(err("set-buffer -n new data").contains("-n takes no data"));
}

#[test]
fn buffer_file_and_paste_commands_parse_their_operands() {
    assert!(matches!(
        buffer_of("load-buffer /tmp/x"),
        BufferCommand::LoadBuffer { name: None, path } if path == "/tmp/x"
    ));
    assert!(err("load-buffer").contains("need a path"));
    assert!(matches!(
        buffer_of("save-buffer -a -b k out.txt"),
        BufferCommand::SaveBuffer { name: Some(n), append: true, path } if n == "k" && path == "out.txt"
    ));
    assert!(matches!(
        buffer_of("showb -b x"),
        BufferCommand::ShowBuffer { name: Some(n) } if n == "x"
    ));
    assert!(matches!(
        buffer_of("deleteb"),
        BufferCommand::DeleteBuffer { name: None }
    ));
    match buffer_of("paste-buffer -d -p -r -s , -b k -t %1") {
        BufferCommand::PasteBuffer { opts } => assert_eq!(
            opts,
            mpx::protocol::PasteBufferOpts {
                name: Some("k".into()),
                pane: "%1".into(),
                delete: true,
                bracketed: true,
                raw: true,
                separator: Some(",".into()),
            }
        ),
        other => panic!("{other:?}"),
    }
}

#[test]
fn capture_pane_and_environment_commands_parse() {
    match buffer_of("capture-pane -p -e -S -2 -E -") {
        BufferCommand::CapturePane {
            target: None,
            print: true,
            buffer: None,
            spec,
        } => assert_eq!(
            spec,
            mpx::vt::capture::CaptureSpec {
                start: Some(mpx::vt::capture::CaptureLine::Line(-2)),
                end: Some(mpx::vt::capture::CaptureLine::Last),
                escapes: true,
                join: false,
            }
        ),
        other => panic!("{other:?}"),
    }
    assert!(err("capture-pane -S x").contains("invalid line"));
    assert!(matches!(
        env_of("setenv FOO bar baz"),
        EnvCommand::SetEnvironment { name, change: mpx::protocol::EnvChange::Set(v) }
            if name == "FOO" && v == "bar baz"
    ));
    assert!(matches!(
        env_of("set-environment -u FOO"),
        EnvCommand::SetEnvironment {
            change: mpx::protocol::EnvChange::Unset,
            ..
        }
    ));
    assert!(matches!(
        env_of("set-environment -r FOO"),
        EnvCommand::SetEnvironment {
            change: mpx::protocol::EnvChange::Remove,
            ..
        }
    ));
    assert!(err("set-environment -u FOO bar").contains("take no value"));
    assert!(err("set-environment FOO").contains("no value given for FOO"));
    assert!(err("set-environment -t other FOO x").contains("not supported at the prompt"));
    assert!(matches!(
        env_of("showenv"),
        EnvCommand::ShowEnvironment { name: None }
    ));
    assert!(matches!(
        env_of("show-environment FOO"),
        EnvCommand::ShowEnvironment { name: Some(n) } if n == "FOO"
    ));
}
