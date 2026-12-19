//! Discovery for clients using help.all or GET /api/help.
mod input;
mod reply;

pub(super) use input::schema;

use super::{CREATOR, SHELL, onboarding};
pub(super) use reply::schema as output;
use serde_json::{Value, json};

const METHODS: &[(&str, &str, &str)] = &[
    (
        "client.action",
        "action args? origin? session_id? block_id? servers? server?",
        "Run a server action or a block method.",
    ),
    (
        "client.perform",
        "client_id action args? origin? session_id? block_id? timeout_ms?",
        "Request an action from another client and await its reply.",
    ),
    (
        "client.reply",
        "call_id result? error?",
        "Answer a pending request on this connection.",
    ),
    (
        "focus_history.reverse",
        "session_id? not_session_id? window_id? not_window_id? cursor?",
        "Return to an earlier focus location.",
    ),
    (
        "hosts.list",
        "",
        "List hosts known to this server without connecting to them.",
    ),
    ("hosts.put", "host", "Save a host by its stable ID."),
    ("hosts.remove", "id", "Forget a host by ID."),
    (
        "server.apple.grant_file_access",
        "files",
        "Check which dropped files the server can already open.",
    ),
    (
        "server.apple.privacy_status",
        "",
        "List available macOS privacy decisions. Empty when unknown.",
    ),
    (
        "server.status",
        "",
        "Show the server identity, listeners and session count.",
    ),
    (
        "server.version",
        "",
        "Show the server build and protocol revision.",
    ),
    (
        "server.stop",
        "if_idle?",
        "Shut down the server and its managed sessions.",
    ),
    (
        "server.whoami",
        "",
        "Identify the local account for this connection.",
    ),
    (
        "target.resolve",
        "kinds queries context? scope?",
        "Resolve names, positions or ID suffixes within a scope.",
    ),
    (
        "target.complete",
        "kinds prefix context? scope?",
        "Complete targets by prefix.",
    ),
    (
        "session.attach",
        "session_id",
        "Join a session and read the current view.",
    ),
    (
        "session.attach_all",
        "event_scope",
        "Watch session changes without joining each session.",
    ),
    (
        "session.bootstrap",
        "event_scope preferred_session_id? attach_session_ids? data_tickets?",
        "Watch, select and join sessions with initial terminal tickets.",
    ),
    (
        "session.create",
        "label? initial_windows? idempotency_key?",
        "Start an empty session or create its initial windows.",
    ),
    (
        "session.destroy",
        "session_id undoable? mpx_undo_ms?",
        "End the session and its processes.",
    ),
    (
        "session.detach",
        "session_id",
        "Leave a session while keeping it alive.",
    ),
    (
        "session.view",
        "session_id",
        "Read windows, layers, layout and block ownership.",
    ),
    (
        "session.help",
        "session_id",
        "Discover server and block methods.",
    ),
    (
        "session.list",
        "",
        "List sessions in their shared display order.",
    ),
    (
        "session.move",
        "session_id before_session_id?",
        "Reorder a session before another or last.",
    ),
    (
        "session.list_blocks",
        "session_id",
        "List running, detached and retained blocks.",
    ),
    (
        "session.list_clients",
        "session_id",
        "List clients joined to this session.",
    ),
    (
        "session.describe_block",
        "session_id block_id",
        "Describe one block and its API.",
    ),
    (
        "session.set_label",
        "session_id label?",
        "Rename a session.",
    ),
    (
        "session.new_layer",
        "session_id window_id? bounds layout focus? idempotency_key?",
        "Open a floating layout in a window.",
    ),
    (
        "session.float_block",
        "session_id block_id bounds",
        "Move a tiled pane to a floating layer.",
    ),
    (
        "session.resize_layer",
        "session_id layer_id bounds",
        "Set a floating layer's position and size.",
    ),
    (
        "session.set_layer_state",
        "session_id layer_id state focus?",
        "Minimize or restore a layer.",
    ),
    (
        "session.raise_layer",
        "session_id layer_id relative_layer_id?",
        "Raise a floating layer.",
    ),
    (
        "session.lower_layer",
        "session_id layer_id relative_layer_id?",
        "Lower a floating layer.",
    ),
    (
        "session.close_layer",
        "session_id layer_id",
        "Close a floating layer and its panes.",
    ),
    (
        "session.set_window_label",
        "session_id window_id label?",
        "Rename a window.",
    ),
    (
        "session.set_block_label",
        "session_id block_id? label?",
        "Rename a block.",
    ),
    (
        "session.new_window",
        "session_id window_label? layout? focus? idempotency_key?",
        "Start the given tree in a new window.",
    ),
    (
        "session.new_block",
        "session_id flavor options? label? idempotency_key?",
        "Start an unplaced block.",
    ),
    (
        "session.new_split",
        "session_id anchor_id? window_id? direction side ratio? layout focus? idempotency_key?",
        "Place a tree next to a block or split. Omit ratio to balance affected dividers that were already even.",
    ),
    (
        "session.mpx_break_pane",
        "session_id window_id block_id",
        "Move a running block from this window into a new focused window (mpx extension).",
    ),
    (
        "session.mpx_close_last",
        "session_id window_id revision block_id? undoable? mpx_undo_ms?",
        "Close the session only if it still contains exactly the reviewed final window or block (mpx extension).",
    ),
    (
        "session.detach_block",
        "session_id block_id",
        "Remove a running block from its layout.",
    ),
    (
        "session.transfer_window",
        "session_id window_id to_session_id before_window_id? focus?",
        "Move a live window between sessions.",
    ),
    (
        "client.undo_close",
        "",
        "Reopen the most recent recoverable close on this client.",
    ),
    (
        "session.close_window",
        "session_id window_id? undoable? mpx_undo_ms?",
        "Close a window and its blocks.",
    ),
    (
        "session.focus_window",
        "session_id window_id",
        "Activate a window.",
    ),
    (
        "session.focus_block",
        "session_id block_id",
        "Focus a block and its window.",
    ),
    (
        "session.focus_next_pane",
        "session_id wrap?",
        "Focus the next pane.",
    ),
    (
        "session.focus_previous_pane",
        "session_id wrap?",
        "Focus the preceding pane.",
    ),
    (
        "session.focus_next_window",
        "session_id wrap?",
        "Activate the next window.",
    ),
    (
        "session.focus_previous_window",
        "session_id wrap?",
        "Activate the preceding window.",
    ),
    (
        "session.focus_direction",
        "session_id direction wrap?",
        "Select an adjacent pane.",
    ),
    (
        "session.move_window",
        "session_id window_id before_window_id?",
        "Reorder one window before another or last.",
    ),
    (
        "session.move_block",
        "session_id block_id anchor_block_id direction? side? ratio?",
        "Move a pane beside another.",
    ),
    (
        "session.swap_blocks",
        "session_id block_id other_block_id",
        "Swap two panes.",
    ),
    (
        "session.zoom_block",
        "session_id block_id? window_id? zoom?",
        "Toggle or set zoom for a pane.",
    ),
    (
        "session.resize_pane",
        "session_id before_block_id after_block_id direction ratio",
        "Change a split ratio.",
    ),
    (
        "session.own_block",
        "session_id block_ids? mode?",
        "Take or request control of terminal sizing.",
    ),
    (
        "session.disown_block",
        "session_id block_ids?",
        "Release terminal ownership.",
    ),
    (
        "block.close",
        "session_id block_id? window_id? keep_last? undoable? mpx_undo_ms?",
        "Close a block.",
    ),
    (
        "block.method",
        "session_id block_id method args?",
        "Invoke a block method with args.",
    ),
    (
        "block.event",
        "session_id block_id event",
        "Send keyboard, mouse, paste or focus input.",
    ),
    (
        "block_creator.list",
        "",
        "List supported block creators and flavors.",
    ),
    (
        "client.key",
        "session_id key block_id? prefix?",
        "Send a key to the target or focused terminal.",
    ),
    (
        "client.set_script",
        "scripts",
        "Load Lua bindings for this client.",
    ),
    (
        "server.config_reload",
        "",
        "Reload the configured Lua file.",
    ),
    (
        "client.keymap",
        "actions? server_actions? defaults? overrides?",
        "Read application key bindings.",
    ),
    (
        "client.list",
        "session_id? kinds?",
        "List connected clients.",
    ),
    ("client.inspect", "client_id", "Inspect a connected client."),
    ("client.set_label", "label", "Name a client."),
    (
        "data.connect",
        "session_id block_id data_ref_id subprotocol?",
        "Issue a one-use terminal data ticket.",
    ),
    ("help.all", "", "List supported methods."),
];

const BLOCK: &[(&str, &str, &str)] = &[
    (
        "format",
        "format? trim? unwrap? extra_charsets? extra_cursor? extra_hyperlink? extra_keyboard? extra_kitty_keyboard? extra_modes? extra_palette? extra_protection? extra_pwd? extra_scrolling_region? extra_style? extra_tabstops? max_bytes?",
        "Capture text, VT or HTML with optional trimming and pagination.",
    ),
    (
        "blob_read",
        "id? offset? max_bytes?",
        "Read more of a previous capture.",
    ),
    (
        "clipboard_read",
        "id? offset? max_bytes?",
        "Read the latest copy from this terminal program.",
    ),
    (
        "program_status",
        "",
        "Read the status of programs on this terminal.",
    ),
    (
        "program_resume_records",
        "",
        "Inspect resume hints registered by programs.",
    ),
    ("modes", "", "Read active screen and terminal modes."),
    ("process", "", "Read process identity and exit status."),
    (
        "ports",
        "",
        "Report TCP listeners belonging to programs in this terminal.",
    ),
    ("size", "", "Read PTY dimensions and client proposals."),
    ("title", "", "Read the current terminal title."),
    ("pwd", "", "Read the working directory."),
    (
        "resize",
        "columns rows cell_width_px? cell_height_px?",
        "Request a new terminal size.",
    ),
    ("write", "data", "Send text or escape sequences to the PTY."),
    (
        "set_theme",
        "foreground? background? cursor? palette? scheme?",
        "Set terminal colors.",
    ),
    ("input_mode", "", "Inspect terminal input flags."),
    (
        "list_dir",
        "path? prefix? limit? files?",
        "List files or directories relative to the terminal.",
    ),
    ("clear", "", "Clear the visible terminal."),
    ("reset", "", "Reset the terminal emulator."),
];

pub fn keymap(files: bool) -> Value {
    let mut actions=BLOCK.iter().map(|&(name,keys,description)|{
        let mut item=json!({"name":format!("{CREATOR}.{name}"),"description":description,"kind":"block"});
        if matches!(name,"clear"|"reset"){
            item["title"]=json!(if name=="clear"{"Clear terminal"}else{"Reset terminal"});
            item["category"]=json!("Terminal");
        }else{item["args"]=schema(name,keys)}
        item
    }).collect::<Vec<_>>();
    let mut extra = onboarding::definitions();
    if files {
        extra.extend([false, true].into_iter().flat_map(super::copy::definitions));
    }
    for method in extra {
        actions.push(json!({"name":method["invoke"]["method"],"kind":"block",
            "description":method["description"],"args":method["args_schema"]}));
    }
    actions.sort_unstable_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    json!({"bindings":[],"diagnostics":[],"actions":actions,"config":{"generation":1,"hash":""}})
}

pub fn block_api() -> Value {
    let mut methods = json!({});
    for &(name, keys, description) in BLOCK {
        methods[name] = json!({"description":description,"input_schema":schema(name,keys),"output_schema":output(name)});
    }
    let mut events = json!({});
    for name in [
        "bell",
        "child_exited",
        "clipboard_written",
        "desktop_notification",
        "ports_changed",
        "process_changed",
        "program_resume_changed",
        "program_status_changed",
        "program_status_removed",
        "progress_report",
        "pwd_changed",
        "selection_copied",
        "size_changed",
        "title_changed",
        "url_clicked",
    ] {
        events[name] = output(name);
    }
    json!({"methods":methods,"events":events})
}

fn shell_options() -> Value {
    let mut options = schema("shell", "shell? cwd? initial_input?");
    let fields = &mut options["properties"];
    for key in ["command", "args", "path_prepend"] {
        fields[key] = json!({"type":["null","array"],"items":{"type":"string"}});
    }
    fields["login"] = json!({"type":["null","boolean"]});
    fields["interactive"] = json!({"type":"boolean"});
    fields["env"] = json!({"type":"object","additionalProperties":{"anyOf":[{"type":["string","number","null"]},{"const":false}]}});
    let mut size = schema("resize", "columns rows cell_width_px? cell_height_px?");
    size["type"] = json!(["null", "object"]);
    for key in ["columns", "rows"] {
        size["properties"][key]["minimum"] = json!(1);
        size["properties"][key]["maximum"] = json!(1000);
    }
    fields["size"] = size;
    fields["theme"] = schema(
        "set_theme",
        "foreground? background? cursor? palette? scheme?",
    );
    fields["exit"] = json!({"type":["null","object"],"properties":{
        "on_completion":{"type":["null","boolean"]},
        "quick_exit_threshold_ms":{"type":["null","integer"],"minimum":0,"maximum":u32::MAX}}});
    options
}

pub fn creators(host: &str) -> Value {
    json!({"creators":[{"name":CREATOR,"title":"Terminal","description":"Interactive terminal on this host.",
        "host_id":host,"flavors":[{"name":"shell","flavor":SHELL,"title":"Shell",
            "description":"PTY with a shell or explicit command.","options_schema":shell_options()}]}]})
}

pub(crate) fn http() -> Value {
    json!({"control_path":"/api/control","data_path":"/api/data","help_path":"/api/help",
        "llms_txt_path":"/llms.txt","llms_html_path":"/llms.html"})
}

pub fn document() -> Value {
    let methods: Vec<_> = METHODS
        .iter()
        .map(|(name, keys, description)| {
            let mut entry = json!({"name":name,"description":description,"invoke":{"method":name}});
            if name.starts_with("server.apple.") || matches!(*name, "server.stop" | "server.config_reload") {
                entry["local"] = json!(true);
            }
            if *name == "help.all" {
                entry["validation_notes"]=json!(["The methods and block_types lists reflect this server's capabilities. GET /api/help also returns HTTP routes."]);
            } else {
                entry["input_schema"]=schema(name,keys);
                entry["output_schema"]=output(name);
            }
            entry
        })
        .collect();
    let block:Vec<_>=BLOCK.iter().map(|(name,keys,description)|json!({
        "name":name,"description":description,"invoke":{"method":format!("{CREATOR}.{name}")},
        "args_schema":schema(name,keys),"output_schema":output(name)
    })).collect();
    json!({"methods":methods,"block_types":[{"creator":CREATOR,"flavors":[SHELL],"methods":block}]})
}

pub fn manual() -> String {
    let mut text = String::from(
        "# mpx Rex server API\n\nConnect to /api/control with rex.control.v1 and send a hello. Use session.bootstrap with event_scope set to all to get a starting view. Pass session_id and block_id to terminal methods, with parameters under args.\n\n",
    );
    for (prefix, methods) in [("", METHODS), ("com.superlogical.terminal.", BLOCK)] {
        for &(name, keys, description) in methods {
            text.push_str(&format!("* {prefix}{name} {keys} — {description}\n"));
        }
    }
    text
}

impl super::host::Host {
    pub fn help(&self) -> Value {
        let mut result = document();
        if self.opts.no_fs {
            result["methods"]
                .as_array_mut()
                .unwrap()
                .retain(|m| m["name"] != "server.apple.grant_file_access");
        } else {
            result["block_types"][0]["methods"]
                .as_array_mut()
                .unwrap()
                .extend(super::copy::definitions(true));
            result["block_types"]
                .as_array_mut()
                .unwrap()
                .push(json!({"creator":super::copy::CREATOR,
                "flavors":[super::copy::FLAVOR],"methods":super::copy::definitions(false)}))
        }
        let kinds = result["block_types"].as_array_mut().unwrap();
        kinds.push(json!({"creator":onboarding::CREATOR,"flavors":[onboarding::FLAVOR],"methods":onboarding::definitions()}));
        kinds.sort_unstable_by(|a, b| a["creator"].as_str().cmp(&b["creator"].as_str()));
        result
    }

    pub fn terminal_api(&self) -> Value {
        let mut api = block_api();
        if !self.opts.no_fs {
            super::copy::describe(&mut api, true);
        }
        api
    }

    pub fn creators(&self) -> Value {
        let mut result = creators(&self.host_id);
        let list = result["creators"].as_array_mut().unwrap();
        list[0]["api"] = self.terminal_api();
        list.push(onboarding::creator(&self.host_id));
        if !self.opts.no_fs {
            let mut api = json!({"methods":{}});
            super::copy::describe(&mut api, false);
            list.push(json!({"name":super::copy::CREATOR,"title":"Files","api":api,
                "description":"Transfer files on this host.","host_id":self.host_id,
                "flavors":[{"name":"fs","flavor":super::copy::FLAVOR,"title":"File transfer","description":"Browse and copy files in a working directory.",
                    "options_schema":{"type":"object","properties":{"working_dir":{"type":"string"}}}}]}))
        }
        list.sort_unstable_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
        result
    }
}
