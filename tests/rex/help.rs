use mpx::rex::help;
use serde_json::json;

#[test]
fn clients_can_plan_a_bootstrap_and_a_terminal_read_from_the_advertised_schemas() {
    let doc = help::document();
    let methods = doc["methods"].as_array().unwrap();
    let reply = |name: &str| &methods.iter().find(|m| m["name"] == name).unwrap()["output_schema"];
    let bootstrap = reply("session.bootstrap");
    let selected = &bootstrap["properties"]["selected_session"];
    assert_eq!(selected["type"], json!(["object", "null"]));
    assert_eq!(selected["required"], json!(["session", "view"]));
    assert_eq!(
        selected["properties"]["view"]["properties"]["revision"]["type"],
        "integer"
    );
    assert_eq!(
        bootstrap["properties"]["server_status"]["properties"]["listeners"]["items"]["type"],
        "object"
    );
    assert_eq!(
        reply("session.new_split")["required"],
        json!(["anchor_id", "block_ids", "split_ids", "revision"])
    );
    assert_eq!(
        reply("session.new_split")["properties"]["block_ids"]["items"]["type"],
        json!(["string", "null"])
    );
    let api = help::block_api();
    let capture = &api["methods"]["format"]["output_schema"];
    assert_eq!(capture["required"], json!(["content"]));
    assert_eq!(capture["properties"]["id"]["type"], "integer");
    assert_eq!(
        api["methods"]["clipboard_read"]["output_schema"]["properties"]["eof"]["type"],
        "boolean"
    );
    assert_eq!(
        api["methods"]["size"]["output_schema"]["properties"]["owner"]["type"],
        json!(["string", "null"])
    );
}

#[test]
fn event_consumers_can_distinguish_status_ids_from_clipboard_handles() {
    let events = &help::block_api()["events"];
    assert_eq!(events["url_clicked"]["required"], json!(["url"]));
    assert_eq!(
        events["selection_copied"]["properties"]["bytes"]["type"],
        "integer"
    );
    assert_eq!(
        events["ports_changed"]["properties"],
        help::block_api()["methods"]["ports"]["output_schema"]["properties"]
    );
    assert_eq!(
        events["process_changed"]["required"],
        json!(["generation", "foreground"])
    );
    assert_eq!(
        events["program_status_changed"]["properties"]["id"]["type"],
        "string"
    );
    assert_eq!(
        events["program_status_removed"]["properties"]["ids"]["items"]["type"],
        "string"
    );
    assert_eq!(
        events["clipboard_written"]["properties"]["id"]["type"],
        "integer"
    );
    assert_eq!(events["progress_report"]["required"], json!(["state"]));
    assert_eq!(
        events["size_changed"]["properties"]["principal"]["type"],
        "object"
    );
    assert_eq!(events["title_changed"]["required"], json!(["title"]));
    assert_eq!(
        events["desktop_notification"]["required"],
        json!(["title", "body"])
    );
}

#[test]
fn files_are_only_offered_on_hosts_with_transfer_support() {
    for files in [true, false] {
        let list = help::keymap(files);
        let actions = list["actions"].as_array().unwrap();
        for creator in ["fs", "terminal"] {
            for method in ["download_begin", "upload_begin"] {
                assert_eq!(
                    actions.iter().any(|v| v["name"]
                        == format!("com.superlogical.{creator}.{method}")
                        && v["args"]["properties"]["ref"].is_object()),
                    files
                );
            }
        }
    }
}

#[test]
fn mobile_clients_can_discover_key_reports_tickets_and_layer_bounds() {
    let doc = help::document();
    let request = |name: &str| {
        &doc["methods"]
            .as_array()
            .unwrap()
            .iter()
            .find(|m| m["name"] == name)
            .unwrap()["input_schema"]
    };
    let bootstrap = request("session.bootstrap");
    assert_eq!(bootstrap["required"], json!(["event_scope"]));
    let tickets = &bootstrap["properties"]["data_tickets"];
    assert_eq!(tickets["type"], json!(["null", "array"]));
    assert_eq!(
        tickets["items"]["required"],
        json!(["creator_name", "data_ref_id"])
    );
    assert_eq!(tickets["items"]["additionalProperties"], false);
    let keyboard = &request("client.key")["properties"]["key"];
    let names = keyboard["properties"]["key"]["enum"].as_array().unwrap();
    assert!(
        names.contains(&json!("key_q"))
            && names.contains(&json!("numpad_begin"))
            && names.contains(&json!("f25"))
    );
    assert!(
        keyboard["properties"]["action"]["enum"]
            .as_array()
            .unwrap()
            .contains(&json!("release"))
    );
    assert_eq!(keyboard["properties"]["composing"]["type"], "boolean");
    let bounds = &request("session.resize_layer")["properties"]["bounds"]["anyOf"];
    assert_eq!(bounds[0]["minItems"], 4);
    assert_eq!(bounds[0]["maxItems"], 4);
    assert_eq!(bounds[1]["required"], json!(["x", "y", "w", "h"]));
}

#[test]
fn bootstrap_describes_phone_tickets_and_recursively_split_views() {
    let doc = help::document();
    let methods = doc["methods"].as_array().unwrap();
    let reply = |name: &str| &methods.iter().find(|m| m["name"] == name).unwrap()["output_schema"];
    let root = &reply("session.bootstrap")["properties"];
    let ticket = &root["data_tickets"]["items"];
    assert_eq!(
        ticket["required"],
        json!([
            "session_id",
            "block_id",
            "data_ref_id",
            "ticket",
            "expires_in_ms"
        ])
    );
    assert_eq!(ticket["properties"]["expires_in_ms"]["maximum"], u32::MAX);
    assert_eq!(
        root["selected_session"]["properties"]["session"]["required"],
        json!(["session_id", "label"])
    );
    let view = &root["selected_session"]["properties"]["view"];
    let layers =
        &view["properties"]["windows"]["items"]["properties"]["layers"]["items"]["properties"];
    assert_eq!(layers["bounds"]["minItems"], 4);
    assert_eq!(layers["bounds"]["maxItems"], 4);
    assert_eq!(
        layers["blocks"]["items"]["properties"]["owner"]["type"],
        json!(["string", "null"])
    );
    let layout = &layers["layout"];
    let split = &layout["properties"]["split"]["properties"];
    assert_eq!(layout["$anchor"], "view-layout-node");
    assert_eq!(
        split["direction"]["enum"],
        json!(["horizontal", "vertical"])
    );
    for side in ["before", "after"] {
        assert_eq!(split[side]["$ref"], "#view-layout-node");
    }
    assert_eq!(root.to_string().matches("\"$anchor\"").count(), 1);
    let client = &reply("client.keymap")["properties"];
    assert_eq!(
        client["modes"]["items"]["properties"]["blocked"]["items"]["type"],
        json!(["array", "null"])
    );
    assert_eq!(
        client["actions"]["items"]["properties"]["repeats"]["type"],
        "boolean"
    );
    assert_eq!(
        reply("session.list_clients")["properties"]["clients"]["items"]["properties"]["principal"]
            ["required"],
        json!(["kind", "transport", "display"])
    );
}

#[test]
fn terminal_inspection_advertises_process_owners_and_distinguishes_resume_events() {
    let api = help::block_api();
    let props = |name: &str| &api["methods"][name]["output_schema"]["properties"];
    let event = |name: &str| &api["events"][name]["properties"];
    assert_eq!(
        props("process")["foreground"]["properties"]["pid"]["type"],
        "integer"
    );
    assert_eq!(
        props("ports")["ports"]["items"]["properties"]["port"]["maximum"],
        65535
    );
    assert_eq!(
        props("program_status")["records"]["items"]["properties"]["owner"]["required"],
        json!(["pid", "name"])
    );
    assert_eq!(
        props("program_resume_records")["records"]["items"]["properties"]["command"]["items"]["type"],
        "string"
    );
    assert!(
        event("program_resume_changed")["records"]["items"]["properties"]
            .get("command")
            .is_none()
    );
    assert_eq!(
        event("size_changed")["owner"]["type"],
        json!(["string", "null"])
    );
}
