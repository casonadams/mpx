//! Rex desktop helper. Expose only a temporary, same-user Unix endpoint
//! backed by the same key-only SSH stdio transport as the workspace.
//! EOF from the parent application revokes every channel.
use super::{Args, Control, Error, Result, server};
use crate::ipc::IpcListener;
use crate::rex::remote::Endpoint;
use serde_json::{Value, json};
use std::io::Write;
use tokio::{io::copy_bidirectional, task::JoinSet, time::timeout};

fn print(frame: Value) -> Result<()> {
    let mut output = std::io::stdout().lock();
    writeln!(output, "{frame}")?;
    output.flush()?;
    Ok(())
}

pub(super) async fn run(a: &Args) -> i32 {
    let Ok(mut input) = server::relay_input() else {
        return 1;
    };
    let exit = tokio::select! {
        _=server::shutdown_signal()=>return 0,
        _=async {while let Some(Ok(_))=input.recv().await {}}=>return 0,
        outcome=serve(a)=>outcome,
    };
    let Err(e) = exit else { return 0 };
    // Never reflect a remote error, server path or SSH banner in a failure.
    let (kind, reason) = if e.message.starts_with("SSH key authentication failed") {
        ("auth", "SSH public key authentication failed")
    } else if e.message.starts_with("SSH host key") || e.message.starts_with("Unknown SSH host key")
    {
        ("host_key", "Verify the SSH host key with OpenSSH")
    } else if e.code == "bad_request" {
        ("address", "Expected one ssh:// endpoint")
    } else {
        ("connect", "The SSH connection to the Rex server failed")
    };
    let _ = print(json!({"type":"exit","reason":reason,"error_kind":kind}));
    1
}

async fn serve(a: &Args) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let Endpoint::Ssh(host) = Endpoint::parse(a.required(2)?)? else {
        return Err(Error::bad("expected SSH"));
    };
    if a.words.len() != 3 || !a.command.is_empty() {
        return Err(Error::bad("expected one address"));
    }
    let root = std::env::temp_dir();
    let ep = Endpoint::Ssh(host.clone());
    let limit = a.timeout()?;
    let mut connection = timeout(
        limit,
        Control::group(&ep, a.enabled("autostart"), limit, &root, "cli", None),
    )
    .await
    .map_err(|_| Error::internal("SSH timeout"))??;
    let status = connection.call("server.status", json!({})).await?;
    let remote = status["listeners"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v["endpoint"].as_str()?.strip_prefix("unix://"))
        .find(|v| v.starts_with('/') && v.len() <= 4096 && !v.contains(char::is_control))
        .ok_or_else(|| Error::internal("missing remote socket"))?;
    let dir = tempfile::Builder::new()
        .prefix("mpx-")
        .permissions(std::fs::Permissions::from_mode(0o700))
        .tempdir_in(root)?;
    let path = dir.path().join("app.sock");
    let socket = path
        .to_str()
        .ok_or_else(|| Error::internal("temporary path is not UTF-8"))?;
    let listener = IpcListener::bind(socket)?;
    print(
        json!({"type":"ready","version":1,"network":"unix","socket":socket,
        "mode":"forward","host":host,"remote_socket":remote}),
    )?;
    let mut channels = JoinSet::new();
    loop {
        tokio::select! {
            event=connection.next_event()=>{ event?; }
            Some(_)=channels.join_next(),if !channels.is_empty()=>(),
            local=listener.accept()=>{
                let mut local=local?;
                // SAFETY: getuid returns the real uid of this process.
                if channels.len()>=64 || local.peer_cred()?.uid()!=unsafe{libc::getuid()} {continue}
                let mut remote=connection.relay(&ep).await?;
                channels.spawn(async move{
                    let _=copy_bidirectional(&mut local,&mut remote.stream).await;
                    // Own the SSH child for the entire relay, even with
                    // Rust's field-level capture of remote.stream.
                    drop(remote);
                });
            }
        }
    }
}
