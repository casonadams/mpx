//! Fields returned by completed RPCs. A question mark denotes an optional
//! field, a star a value that may be null even when the field is present.
mod nested;
use serde_json::{Value, json};

fn fields(method: &str) -> &'static str {
    match method {
        "block.close" => "block_id revision",
        "block_creator.list" => "creators*",
        "client.action" => "result? client_actions* ordered_after?",
        "client.inspect" => "client actions?*",
        "client.key" => "handled",
        "client.keymap" => "bindings* diagnostics* actions?* modes?* config",
        "client.list" | "session.list_clients" => "clients*",
        "client.perform" => "result? performed_by",
        "client.set_script" => "bindings?* all_keys? diagnostics?*",
        "client.undo_close" => "session_id? window_id? block_id?",
        "data.connect" | "upload_begin" => "ticket expires_in_ms",
        "focus_history.reverse" => "reversed cursor? session_id? window_id? block_id?",
        "hosts.list" => "hosts* hash diagnostics?*",
        "hosts.put" => "host hash",
        "hosts.remove" => "removed hash",
        "server.apple.grant_file_access" => "files*",
        "server.apple.privacy_status" => "services* responsible_path?",
        "server.config_reload" => "generation diagnostics*",
        "server.status" => {
            "pid instance_id host_id? started_at exit_empty session_count tailscale? pairing? api_revision? api_min_revision? config listeners?*"
        }
        "server.version" if crate::rex::rpc::version().get("dirty").is_some() => {
            "rex_version platform commit? built_at?* dirty api_revision? api_min_revision?"
        }
        "server.version" => {
            "rex_version platform commit? built_at?* dirty? api_revision? api_min_revision?"
        }
        "server.whoami" => "principal account?",
        "session.attach" => "client_id view",
        "session.attach_all" | "session.list" => "sessions*",
        "session.bootstrap" => {
            "client_id server_status attach_all selected_session* attached_sessions?* data_tickets?*"
        }
        "session.close_layer"
        | "session.close_window"
        | "session.detach_block"
        | "session.focus_block"
        | "session.focus_direction"
        | "session.focus_next_pane"
        | "session.focus_next_window"
        | "session.focus_previous_pane"
        | "session.focus_previous_window"
        | "session.focus_window"
        | "session.lower_layer"
        | "session.move_window"
        | "session.raise_layer"
        | "session.resize_layer"
        | "session.resize_pane"
        | "session.set_block_label"
        | "session.set_label"
        | "session.set_layer_state"
        | "session.set_window_label"
        | "session.swap_blocks" => "revision",
        "session.create" => "session_id initial_windows?*",
        "session.describe_block" => "block api?",
        "session.disown_block" | "session.list_blocks" | "session.own_block" => "blocks*",
        "session.float_block" => "layer_id* revision",
        "session.move_block" => "created_split_id* removed_split_id?* revision",
        "session.mpx_break_pane" => "window_id* revision",
        "session.new_block" => "block_id* revision",
        "session.new_layer" => "layer_id* block_ids* revision",
        "session.new_split" => "anchor_id* block_ids* split_ids* revision",
        "session.new_window" => "window_id* block_ids* revision",
        "session.transfer_window" => "revision to_revision",
        "session.view" => {
            "revision session_id* label? active_window_id?* windows?* mpx_balanced_splits?"
        }
        "session.zoom_block" => "block_id* zoomed revision",
        "target.complete" => "completions*",
        "target.resolve" => "results*",
        "blob_read" | "clipboard_read" => "id data total eof",
        "download_begin" => {
            "ticket? expires_in_ms? not_modified? path name size modified_at version?"
        }
        "format" => "content id? total? eof?",
        "input_mode" => "echo canonical signals",
        "list_dir" => "path home status entries* truncated",
        "modes" => "screen modes*",
        "ports" | "ports_changed" => "status ports processes truncated? id?",
        "process" => "last_exit* child?* foreground?* ancestors?* home?",
        "process_changed" => "generation foreground* ancestors?*",
        "program_resume_records" => "records",
        "program_status" => "records status_revision?",
        "pwd" => "pwd? owner?*",
        "size" => "columns rows cell_width_px cell_height_px owner* desired",
        "title" | "title_changed" => "title owner?*",
        "pwd_changed" => "pwd owner?*",
        // The live event carries a client ID (or null), like the size RPC.
        "size_changed" => "columns rows cell_width_px cell_height_px owner* principal?",
        "child_exited" => "exit_code error?",
        "clipboard_written" | "selection_copied" => "text? id? bytes?",
        "url_clicked" => "url",
        "desktop_notification" => "title body",
        "progress_report" => "state progress?*",
        "program_resume_changed" => "records reason",
        "program_status_changed" => "id record reason status_revision?",
        "program_status_removed" => "ids reason status_revision?",
        "write" => "bytes_written",
        "fs.download_begin" => "ticket expires_in_ms roots entries size",
        "fs.upload_begin" => "ticket expires_in_ms path",
        _ => "",
    }
}

fn scalar(method: &str, key: &str) -> Value {
    match key {
        "result" | "args" | "options_schema" | "input_schema" | "output_schema" => json!({}),
        "id" if matches!(
            method,
            "host" | "device" | "progress" | "program_status_changed"
        ) =>
        {
            json!({"type":"string"})
        }
        "revision" | "to_revision" | "generation" | "status_revision" | "cursor" | "id" => {
            json!({"type":"integer","minimum":0})
        }
        "api_revision" | "api_min_revision" | "columns" | "rows" | "cell_width_px"
        | "cell_height_px" | "expires_in_ms" => {
            json!({"type":"integer","minimum":0,"maximum":u32::MAX})
        }
        "port" | "number" => json!({"type":"integer","minimum":0,"maximum":u16::MAX}),
        "progress" => json!({"type":"integer","minimum":0,"maximum":u8::MAX}),
        "user_id" if method == "principal" => json!({"type":"string"}),
        "exit_code" | "bytes" | "pid" | "uid" | "gid" | "user_id" | "ordinal" | "session_count"
        | "roots" | "entries" | "size" | "total" | "bytes_written" => json!({"type":"integer"}),
        "handled"
        | "all_keys"
        | "reversed"
        | "removed"
        | "exit_empty"
        | "dirty"
        | "zoomed"
        | "eof"
        | "not_modified"
        | "echo"
        | "canonical"
        | "signals"
        | "truncated"
        | "mpx_balanced_splits"
        | "exists"
        | "exclusive"
        | "repeats"
        | "primary"
        | "connected"
        | "allow_tailnet_members"
        | "symlink"
        | "file"
        | "ansi"
        | "set"
        | "default"
        | "chosen"
        | "trusted" => json!({"type":"boolean"}),
        "updated_at" if method == "host" => json!({"type":"string"}),
        "first_seen_at" | "reported_at" | "updated_at" => {
            json!({"type":"string","format":"date-time"})
        }
        _ => json!({"type":"string"}),
    }
}

fn object(method: &str, fields: &str) -> Value {
    let mut properties = json!({});
    let mut required = Vec::new();
    for spec in fields.split_whitespace() {
        let key = spec.trim_end_matches(['?', '*']);
        if !spec.contains('?') {
            required.push(key);
        }
        let mut field = nested::property(method, key).unwrap_or_else(|| scalar(method, key));
        if spec.ends_with('*') {
            let ty = field["type"].take();
            field["type"] = json!([ty, "null"]);
        }
        properties[key] = field;
    }
    let mut object = json!({"type":"object","additionalProperties":false});
    if !fields.is_empty() {
        object["properties"] = properties;
    }
    if !required.is_empty() {
        object["required"] = json!(required);
    }
    object
}

pub(in crate::rex) fn schema(method: &str) -> Value {
    if matches!(method, "block.method" | "session.help") {
        return json!({"type":"object"});
    }
    object(method, fields(method))
}
