//! Input schemas shared by HTTP discovery, block inspection, keymaps
//! and the command line. A trailing '?' permits an absent property.
//! Nullability is independent of whether the property may be omitted.
use serde_json::{Value, json};

pub(in crate::rex) fn schema(method: &str, keys: &str) -> Value {
    let mut object = json!({"type":"object","additionalProperties":false});
    let mut required = Vec::new();
    for field in keys.split_whitespace() {
        let key = field.strip_suffix('?').unwrap_or_else(|| {
            required.push(field);
            field
        });
        object["properties"][key] = property(method, key);
    }
    if !required.is_empty() {
        object["required"] = json!(required);
    }
    object
}

fn items(key: &str) -> Value {
    match key {
        "servers" => schema("server", "name id"),
        "scripts" => schema("script", "name? source"),
        "actions" => schema(
            "action",
            "name kind? title? description? category? keywords? args? repeats? source?",
        ),
        "defaults" | "overrides" => schema("bindings", "name bindings? removals?"),
        "bindings" => schema("binding", "keys action args? source? mode?"),
        "removals" => schema("removal", "keys action? mode?"),
        "data_tickets" => schema("ticket", "creator_name data_ref_id subprotocol?"),
        "initial_windows" => schema("window", "window_label? layout?"),
        "block_ids" => json!({"type":["string","null"]}),
        _ => json!({"type":"string"}),
    }
}

fn rectangle() -> Value {
    json!({"anyOf":[
        {"type":"array","items":{"type":"number"},"minItems":4,"maxItems":4},
        {"type":"object","properties":{"x":{"type":"number"},"y":{"type":"number"},
           "w":{"type":"number"},"h":{"type":"number"}},"required":["x","y","w","h"]}
    ]})
}

fn property(method: &str, key: &str) -> Value {
    match key {
        "mpx_undo_ms" => json!({"type":"integer","minimum":1,"maximum":60000}),
        "revision" if method == "session.mpx_close_last" => json!({"type":"integer","minimum":0}),
        "files" if method == "server.apple.grant_file_access" => {
            json!({"type":["null","array"],"items":schema("file_request","path token?")})
        }
        "bounds" => rectangle(),
        "key" if method == "stroke" => {
            json!({"type":"string","enum":crate::keys::physical_names()})
        }
        "key" if method == "client.key" => schema(
            "stroke",
            "key mods consumed_mods text unshifted_codepoint composing action",
        ),
        "action" if method == "stroke" => {
            json!({"type":"string","enum":["press","release","repeat"]})
        }
        "unshifted_codepoint" => json!({"type":"integer","minimum":i32::MIN,"maximum":i32::MAX}),
        "event" => {
            json!({"type":"object","properties":{"type":{"type":"string"},"payload":{}},"required":["type"]})
        }
        "host" => schema(
            "host",
            "id? label endpoints icon? host_id? added_from? updated_at? source?",
        ),
        "context" => optional_object("session_id? block_id? client_id?"),
        "scope" => optional_object("session? window?"),
        "error" => optional_object("code message"),
        "layout" => json!({"type":["null","object"]}),
        "args" | "result" | "options" => json!({}),
        "prefix" if method == "client.key" => {
            json!({"type":["null","array"],"items":{"type":"string"}})
        }
        "paths" | "scripts" | "kinds" | "queries" | "servers" | "actions" | "defaults"
        | "overrides" | "palette" | "block_ids" | "attach_session_ids" | "data_tickets"
        | "initial_windows" | "keys" | "bindings" | "removals" | "endpoints" => {
            json!({"type":["null","array"],"items":items(key)})
        }
        "columns" | "rows" => json!({"type":"integer","minimum":0,"maximum":u32::MAX}),
        "cell_width_px" | "cell_height_px" => {
            json!({"type":["null","integer"],"minimum":0,"maximum":u32::MAX})
        }
        "id" if matches!(method, "blob_read" | "clipboard_read") => {
            json!({"type":"integer","minimum":0})
        }
        "cursor" if method == "focus_history.reverse" => json!({"type":"integer","minimum":0}),
        "offset" | "entries" | "roots" | "size" | "max_bytes" | "limit" | "index" | "count"
        | "timeout_ms" => json!({"type":"integer"}),
        "ratio" => json!({"type":"number","exclusiveMinimum":0,"exclusiveMaximum":1}),
        "direction" if method == "session.focus_direction" => {
            json!({"type":"string","enum":["left","right","up","down"]})
        }
        "direction" | "side" => {
            let values = if key == "side" {
                ["before", "after"]
            } else {
                ["horizontal", "vertical"]
            };
            let ty = if method == "session.move_block" {
                json!(["null", "string"])
            } else {
                json!("string")
            };
            json!({"type":ty,"enum":values})
        }
        "format" => json!({"type":"string","enum":["text","vt","html"]}),
        "before_session_id" => json!({"type":["null","string"]}),
        "before_window_id" if method == "session.transfer_window" => {
            json!({"type":["null","string"]})
        }
        "window_id" if method == "session.transfer_window" => json!({"type":"string"}),
        "window_id" | "before_window_id" | "block_id" | "anchor_id" | "anchor_block_id"
        | "other_block_id" | "layer_id" | "relative_layer_id" | "before_block_id"
        | "after_block_id"
            if method.starts_with("session.") =>
        {
            json!({"type":["string","null"]})
        }
        "focus" if matches!(method, "session.new_window" | "session.transfer_window") => {
            json!({"type":["null","boolean"]})
        }
        "zoom" => json!({"type":["null","boolean"]}),
        k if k.starts_with("extra_") => json!({"type":"boolean"}),
        "recursive" | "focus" | "wrap" | "keep_last" | "undoable" | "files" | "repeats"
        | "composing" | "if_idle" | "trim" | "unwrap" => json!({"type":"boolean"}),
        _ => json!({"type":"string"}),
    }
}

fn optional_object(keys: &str) -> Value {
    let mut fields = schema("", keys);
    fields["type"] = json!(["null", "object"]);
    fields
}
