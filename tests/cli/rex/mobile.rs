//! Emulate two SSH exec channels over child stdio. Drive the wire protocol
//! directly so a matching bug in the mpx client cannot hide a server change.
use super::{Fixture, LIMIT, Stdio, Value, timeout};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use futures_util::{SinkExt, StreamExt};
use serde_json::json;
use tokio::process::{Child, ChildStdin, ChildStdout};
use tokio_tungstenite::{
    WebSocketStream, client_async,
    tungstenite::{Message, client::IntoClientRequest},
};

const DATA: &str = "rex.data.terminal.v1";

#[tokio::test]
async fn server_status_gives_the_phone_a_route_to_the_live_session_without_changing_ssh_json() {
    timeout(LIMIT, async {
        let fx = Fixture::start().await;
        let session = fx.create_session().await;
        let info = fx.json(&["__internal", "autostart-status"]).await;
        assert_eq!(info["endpoint"], fx.ep);
        assert!(info.get("connection_addresses").is_none());
        use std::{fs, os::unix::fs::PermissionsExt};
        let cli = fx.dir.path().join("tailscale");
        fs::write(
            &cli,
            "#!/bin/sh\n[ \"$1\" = ip ] && printf '%s\\n' 100.101.102.103 fd7a:115c:a1e0::1\n",
        )
        .unwrap();
        fs::set_permissions(&cli, fs::Permissions::from_mode(0o700)).unwrap();
        for verb in ["status", "start"] {
            let result = fx
                .command(&["server", verb])
                .env("PATH", format!("{}:/usr/bin:/bin", fx.dir.path().display()))
                .output()
                .await
                .unwrap();
            assert!(result.status.success(), "{:?}", result.stderr);
            let output = String::from_utf8(result.stdout).unwrap();
            assert!(output.contains(&format!("This device only: {}", fx.ep)));
            let address = output
                .lines()
                .find_map(|s| s.strip_prefix("  Local network (SSH): ssh://"))
                .expect("phone address");
            let (login, path) = address.split_once('/').unwrap();
            assert!(!login.is_empty());
            let socket = format!("unix:///{path}");
            assert_eq!(socket, fx.ep);
            for (family, host) in [("IPv4", "100.101.102.103"), ("IPv6", "[fd7a:115c:a1e0::1]")] {
                let address = output
                    .lines()
                    .find_map(|s| s.strip_prefix(&format!("  Tailscale {family} (SSH): ssh://")))
                    .expect("Tailscale address");
                let (_, path) = address.split_once('/').unwrap();
                assert_eq!(format!("unix:///{path}"), fx.ep);
                assert_eq!(
                    address.split_once('/').unwrap().0.rsplit('@').next(),
                    Some(host)
                );
            }
            assert_connection_addresses_json(&fx, verb, &output).await;
            let list = fx.json(&["-S", &socket, "ls", "--json"]).await;
            assert_eq!(list["sessions"][0]["session_id"], session["session_id"]);
        }
        let status = fx.json(&["server", "status", "--json"]).await;
        assert_eq!(status["instance_id"], info["instance_id"]);
        fx.close().await;
    })
    .await
    .unwrap();
}

async fn assert_connection_addresses_json(fx: &Fixture, verb: &str, text: &str) {
    let result = fx
        .command(&["server", verb, "--json"])
        .env("PATH", format!("{}:/usr/bin:/bin", fx.dir.path().display()))
        .output()
        .await
        .unwrap();
    assert!(result.status.success(), "{:?}", result.stderr);
    let json: Value = serde_json::from_slice(&result.stdout).unwrap();
    let addresses = json["connection_addresses"].as_array().unwrap();
    for label in [
        "This device only",
        "Local network (SSH)",
        "Tailscale IPv4 (SSH)",
        "Tailscale IPv6 (SSH)",
    ] {
        let uri = text
            .lines()
            .find_map(|line| line.strip_prefix(&format!("  {label}: ")))
            .unwrap();
        assert!(
            addresses
                .iter()
                .any(|entry| entry["label"] == label && entry["uri"] == uri)
        );
    }
}

struct Channel {
    child: Child,
    ws: WebSocketStream<tokio::io::Join<ChildStdout, ChildStdin>>,
}

impl Channel {
    async fn dial(fx: &Fixture, path: &str, protocol: &str) -> Self {
        let mut child = fx
            .command(&["__internal", "dial-stdio"])
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        let stream = tokio::io::join(child.stdout.take().unwrap(), child.stdin.take().unwrap());
        let mut request = format!("ws://localhost/api/{path}")
            .into_client_request()
            .unwrap();
        request
            .headers_mut()
            .insert("Sec-WebSocket-Protocol", protocol.parse().unwrap());
        let (ws, reply) = client_async(request, stream).await.unwrap();
        assert_eq!(reply.headers()["Sec-WebSocket-Protocol"], protocol);
        Self { child, ws }
    }

    async fn read(&mut self) -> Message {
        loop {
            match self.ws.next().await.unwrap().unwrap() {
                Message::Ping(_) => self.ws.flush().await.unwrap(),
                msg => return msg,
            }
        }
    }

    async fn json(&mut self, message: Value) -> Value {
        self.ws
            .send(Message::text(message.to_string()))
            .await
            .unwrap();
        loop {
            let event = self.read().await;
            let response: Value = serde_json::from_str(event.to_text().unwrap()).unwrap();
            if response["type"] != "event" {
                assert!(response.get("error").is_none(), "{response}");
                return response;
            }
        }
    }

    async fn call(&mut self, method: &str, payload: Value) -> Value {
        let mut reply = self
            .json(json!({"type":"request","id":"q","method":method,"payload":payload}))
            .await;
        assert_eq!(reply["type"], "response");
        assert_eq!(reply["id"], "q");
        reply["payload"].take()
    }

    async fn hello(fx: &Fixture, previous: Option<&Value>) -> (Self, Value) {
        let mut control = Self::dial(fx, "control", "rex.control.v1").await;
        let mut hello = json!({"type":"hello","api_revision":31,"client":{"kind":"app","name":"Phone","platform":"ios"}});
        if let Some(client) = previous {
            hello["reconnect_token"] = client["reconnect_token"].clone();
        }
        let mut reply = control.json(hello).await;
        assert_eq!(reply["type"], "welcome");
        assert_eq!(reply["api_revision"], 31);
        (control, reply["client"].take())
    }

    async fn data(fx: &Fixture, request: Vec<u8>) -> (Self, [u8; 32]) {
        let mut data = Self::dial(fx, "data", DATA).await;
        data.ws.send(Message::binary(request)).await.unwrap();
        let packet = data.read().await;
        assert!(packet.is_binary());
        let bytes: [u8; 32] = packet.into_data()[..].try_into().unwrap();
        assert_eq!(bytes[0], 0x81);
        (data, bytes)
    }

    async fn until(&mut self, text: &str) -> Vec<u8> {
        let mut data = Vec::new();
        while !data.windows(text.len()).any(|b| b == text.as_bytes()) {
            let msg = self.read().await;
            assert!(msg.is_binary());
            data.extend_from_slice(&msg.into_data());
            assert!(data.len() <= 2 * 1024 * 1024);
        }
        data
    }

    async fn disconnect(mut self) {
        // EOF without a WebSocket close frame simulates a dropped SSH channel.
        drop(self.ws);
        self.child.wait().await.unwrap();
    }
}

#[tokio::test]
async fn phone_rotates_and_resumes_both_channels_without_restarting_the_terminal() {
    timeout(LIMIT, exercise()).await.unwrap();
}

async fn exercise() {
    let fx = Fixture::start().await;
    let s = fx.create_session().await;
    let sid = &s["session_id"];
    let bid = &s["initial_windows"][0]["block_ids"][0];
    let (mut control, client) = Channel::hello(&fx, None).await;
    let boot=control.call("session.bootstrap",json!({"preferred_session_id":sid,"event_scope":"all",
            "data_tickets":[{"creator_name":"com.superlogical.terminal","data_ref_id":"terminal","subprotocol":DATA}]})).await;
    assert_eq!(&boot["selected_session"]["view"]["session_id"], sid);
    let ticket = &boot["data_tickets"][0];
    assert_eq!(&ticket["block_id"], bid);
    let mut request = vec![1];
    request.extend(
        URL_SAFE_NO_PAD
            .decode(ticket["ticket"].as_str().unwrap())
            .unwrap(),
    );
    let (mut data, original) = Channel::data(&fx, request).await;
    let mut bytes = data.until("\"type\":\"resize\"").await;
    let nonce = u64::from_le_bytes(original[24..].try_into().unwrap());
    assert!(bytes.starts_with(b"GHOSTSNP\x01\x00"));
    assert!(String::from_utf8_lossy(&bytes).contains(&format!("\x1b_rex1;{nonce};")));
    let claimed = control
        .call(
            "session.own_block",
            json!({"session_id":sid,"block_ids":[bid],"mode":"take"}),
        )
        .await;
    assert_eq!(claimed["blocks"][0]["owner"], client["id"]);
    let args = |a: Value| json!({"session_id":sid,"block_id":bid,"args":a});
    for (cols, rows, w, h, text) in [(39, 60, 11, 22, "portrait"), (83, 20, 10, 19, "landscape")] {
        control
            .call(
                "com.superlogical.terminal.resize",
                args(json!({
                "columns":cols,"rows":rows,"cell_width_px":w,"cell_height_px":h})),
            )
            .await;
        bytes.extend(data.until(&format!("\"cols\":{cols}")).await);
        let state = control
            .call("com.superlogical.terminal.size", args(json!({})))
            .await;
        assert_eq!(state["rows"], rows);
        assert_eq!(state["owner"], client["id"]);
        control
            .call(
                "com.superlogical.terminal.write",
                args(json!({"data":text})),
            )
            .await;
        bytes.extend(data.until(text).await);
    }
    data.disconnect().await;
    control.disconnect().await;
    let (mut control, resumed) = Channel::hello(&fx, Some(&client)).await;
    assert_eq!(resumed["resumed"], true);
    assert_eq!(resumed["id"], client["id"]);
    assert_ne!(resumed["reconnect_token"], client["reconnect_token"]);

    let mut resume = vec![2];
    resume.extend_from_slice(&original[1..17]);
    let delivered = bytes.len() - 5;
    resume.extend_from_slice(&(delivered as u64).to_le_bytes());
    let (mut data, replacement) = Channel::data(&fx, resume).await;
    assert_ne!(original[1..17], replacement[1..17]);
    assert_eq!(original[24..], replacement[24..]);
    let gap = data.read().await;
    assert!(gap.is_binary() && gap.into_data().starts_with(&bytes[delivered..]));
    // Complete the pending line. cat must receive both earlier writes
    // exactly once, including the characters typed before rotation.
    control
        .call(
            "com.superlogical.terminal.write",
            args(json!({"data":"-done\n"})),
        )
        .await;
    let rest = data.until("portraitlandscape-done\r\n").await;
    let text = String::from_utf8(rest).unwrap();
    assert!(!text.contains("GHOSTSNP"));
    assert_eq!(text.lines().last(), Some("portraitlandscape-done"));
    data.disconnect().await;
    control.disconnect().await;
    fx.close().await;
}
