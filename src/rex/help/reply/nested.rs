//! Reusable object types in the response catalog. A property such as
//! 'owner' can be a client ID in a view and a process in a title report.
use super::{object, schema};
use serde_json::{Value, json};

fn list(items: Value) -> Value {
    let mut array = json!({"type":"array"});
    array["items"] = items;
    array
}

fn strings() -> Value {
    list(json!({"type":"string"}))
}

fn principal() -> Value {
    object(
        "principal",
        "kind transport display remote_addr? uid?* gid?* pid?* sid? user_id? login_name? node? tags?* path?*",
    )
}

fn process() -> Value {
    object(
        "process_info",
        "pid user_id user? name path? invoked_path? argv0? script? cwd?",
    )
}

fn host() -> Value {
    object(
        "host",
        "id? label endpoints* icon? host_id? added_from? updated_at? source?",
    )
}

fn client() -> Value {
    object(
        "client",
        "client_id info? principal connected_at connection_state? connection_lost_at?* session_ids?*",
    )
}

fn target() -> Value {
    object(
        "target",
        "kind session_id? window_id? block_id? client_id? label ordinal? where?",
    )
}

fn block() -> Value {
    object(
        "block",
        "block_id* label creator_name? flavor? host_id? placement window_id?* owner?*",
    )
}

fn ticket() -> Value {
    object(
        "ticket",
        "session_id block_id data_ref_id subprotocol? ticket expires_in_ms",
    )
}

fn status() -> Value {
    object(
        "progress",
        "id? state kind? progress?* app? effective_app? title? msg? updated_at owner?*",
    )
}

fn api() -> Value {
    let method = object(
        "method",
        "description? input_schema? output_schema? actions?*",
    );
    let mut api = json!({"type":"object","additionalProperties":false,"properties":{
        "methods":{"type":"object"},"events":{"type":"object","additionalProperties":true}
    }});
    api["properties"]["methods"]["additionalProperties"] = method;
    api
}

fn layout() -> Value {
    let mut node = json!({"type":"object","$anchor":"view-layout-node","required":["rect"],"properties":{
        "block_id":{"type":["string","null"]},
        "split":{"type":["object","null"],"properties":{
            "split_id":{"type":["string","null"]},
            "direction":{"type":"string","enum":["horizontal","vertical"]},
            "ratio":{"type":"number"},
            "before":{"$ref":"#view-layout-node"},"after":{"$ref":"#view-layout-node"}
        },"required":["split_id","direction","ratio","before","after"]}
    }});
    node["properties"]["rect"] = rectangle();
    node
}

fn rectangle() -> Value {
    json!({"type":"array","items":{"type":"number"},"minItems":4,"maxItems":4})
}

fn session() -> Value {
    object("summary", "session_id label mpx_native_socket?")
}

fn attachment() -> Value {
    object("attachment", "session view")
}

fn resume(details: bool) -> Value {
    let mut fields = String::from(
        "owner program cwd? reported_at source? chosen? trusted? rule? untrusted_reason?",
    );
    if details {
        fields.push_str(" command reported_command? env?");
    }
    object("resume", &fields)
}

pub(super) fn property(method: &str, key: &str) -> Option<Value> {
    Some(match key {
        "files" if method == "server.apple.grant_file_access" => {
            list(object("access", "path access message?"))
        }
        "services" => list(object("privacy", "service status")),
        "creators" => list(object(
            "creator",
            "name title description host_id? flavors* api features?*",
        )),
        "flavors" => list(object(
            "flavor",
            "name flavor title description options_schema?",
        )),
        "api" => api(),
        "client_actions" => list(object("pending_action", "action args?")),
        "client" => client(),
        "clients" if method == "session.list_clients" => list(object(
            "session_client",
            "client_id* principal info? connected_at connection_state? connection_lost_at?*",
        )),
        "clients" => list(client()),
        "info" => object("info", "kind? platform? name? version? label?"),
        "principal" => principal(),
        "actions" if method == "method" => list(object(
            "method_action",
            "name title description? category? keywords? args? repeats?",
        )),
        "actions" => list(object(
            "action",
            "name kind? title? description? category? keywords? args? repeats? source?",
        )),
        "bindings" if method == "client.set_script" => strings(),
        "bindings" => list(object("binding", "keys* action args? source? mode?")),
        "diagnostics" => list(object(
            "diagnostic",
            "severity source? message action? key? mode?",
        )),
        "modes" if method == "client.keymap" => {
            list(object("key_mode", "name exclusive blocked?*"))
        }
        "blocked" => list(json!({"type":["array","null"],"items":{"type":"string"}})),
        "config" if method == "client.keymap" => {
            object("key_config", "path exists generation instance_id hash")
        }
        "config" => object("config", "generation hash"),
        "host" => host(),
        "hosts" => list(host()),
        "tailscale" => object(
            "tailscale",
            "error? state dns_name? auth_url? account? tailnet_name? allow_tailnet_members tags?* https? control_url?",
        ),
        "account" if method == "tailscale" => object("account", "login_name"),
        "https" => object("https", "state url?"),
        "pairing" => object("pairing", "state error? open_until? request? devices?*"),
        "request" => object("request", "device_id name? code requested_at"),
        "devices" => list(object("device", "id name? paired_at? connected?")),
        "listeners" => list(object(
            "listener",
            "endpoint addresses?* transport admission? primary?",
        )),
        "session" => session(),
        "sessions" => list(session()),
        "view" => schema("session.view"),
        "server_status" => schema("server.status"),
        "attach_all" => schema("session.attach_all"),
        "selected_session" => attachment(),
        "attached_sessions" => {
            let mut entry = attachment();
            // A bootstrap contains both selected and attached views. Define
            // the recursive layout anchor only once in this schema resource.
            if let Some(layout) = entry.pointer_mut(
                "/properties/view/properties/windows/items/properties/layers/items/properties/layout"
            ).and_then(Value::as_object_mut) {
                layout.remove("$anchor");
            }
            list(entry)
        }
        "data_tickets" => list(ticket()),
        "initial_windows" => list(object("initial_window", "window_id block_ids* revision")),
        "windows" => list(object(
            "window",
            "window_id* label? focused_block_id?* zoomed_block_id?* tiled_zoomed_block_id?* layers*",
        )),
        "layers" => list(object(
            "layer",
            "layer_id* kind bounds state? layout* blocks*",
        )),
        "bounds" => rectangle(),
        "layout" => layout(),
        "block" => block(),
        "blocks" if method == "layer" => list(object(
            "view_block",
            "block_id* label? creator_name? flavor? host_id? owner?*",
        )),
        "blocks" if method == "session.list_blocks" => list(block()),
        "blocks" => list(object("ownership", "block_id* owner?*")),
        "target" => target(),
        "candidates" => list(target()),
        "results" => list(object(
            "match",
            "query status target?* reason? candidates?*",
        )),
        "completions" => list(object("completion", "value form target")),
        "entries" if method == "list_dir" => list(object("file", "name symlink? file?")),
        "modes" => list(object("mode", "name number ansi? set default?")),
        "ports" => list(object("port", "port address protocol first_seen_at pid?")),
        "last_exit" => object("exit", "exit_code error?"),
        "child" | "foreground" => process(),
        "ancestors" | "processes" => list(process()),
        "records" if method == "program_status" => list(status()),
        "records" => list(resume(method == "program_resume_records")),
        "owner"
            if matches!(
                method,
                "title" | "title_changed" | "pwd" | "pwd_changed" | "resume" | "progress"
            ) =>
        {
            object("owner", "pid name")
        }
        "record" => status(),
        "desired" => list(object("desired", "client_id* columns rows updated_at")),
        "path" if method == "principal" => strings(),
        "block_ids" if method == "initial_window" => strings(),
        "block_ids" | "split_ids" => list(json!({"type":["string","null"]})),
        "ids" | "features" | "tags" | "session_ids" | "keys" | "endpoints" | "addresses"
        | "command" | "reported_command" | "env" => strings(),
        _ => return None,
    })
}
