use super::Client;
use crate::protocol::{ClientInfo, ClientRequest, ClientTarget, Request, Response};

impl Client {
    /// Delegate unbound ASCII keys on an active local rendering connection.
    /// Stop reading the terminal until the returned stream has reached EOF.
    /// Its contents are the first unhandled bytes, in order. A refusal
    /// leaves the caller reading its original descriptor.
    #[cfg(unix)]
    pub async fn direct_keys(
        &mut self,
        input: &std::fs::File,
        created_ms: u64,
        allowed: String,
        policy: crate::keys::KeyPolicy,
    ) -> Result<Option<tokio::net::UnixStream>, String> {
        use crate::ipc::terminal;
        let request = Request::DirectKeys {
            created_ms,
            allowed,
            policy,
        };
        if !matches!(self.call(request).await?, Response::Ok) {
            return Ok(None);
        }
        let super::Transport::Socket(framed) = &mut self.transport else {
            return Ok(None);
        };
        // The first response ensures the codec has stopped reading JSON.
        // The second acknowledges descriptor validation and registration.
        tokio::time::timeout(terminal::TIMEOUT, async {
            let returned = terminal::lend(framed.get_ref(), input)
                .await
                .map_err(|e| e.to_string())?;
            Ok(matches!(Self::response(framed).await?, Response::Ok).then_some(returned))
        })
        .await
        .map_err(|e| e.to_string())?
    }

    /// The clients attached to this session.
    pub async fn list_clients(&mut self) -> Result<Vec<ClientInfo>, String> {
        request!(self, "ListClients", Request::Client(ClientRequest::List), Response::Clients(clients) => clients)
    }

    /// Detaches the clients `target` selects.
    pub async fn detach_clients(&mut self, target: ClientTarget) -> Result<(), String> {
        let req = Request::Client(ClientRequest::Detach { target });
        self.call_ok("DetachClients", req).await
    }

    /// Redraws client `name`, first giving it `size` (cols, rows) when one is asked for.
    pub async fn refresh_client(
        &mut self,
        name: &str,
        size: Option<(u16, u16)>,
    ) -> Result<(), String> {
        let req = Request::Client(ClientRequest::Refresh {
            name: name.to_string(),
            size,
        });
        self.call_ok("RefreshClient", req).await
    }

    /// Records that client `name` gave input.
    pub async fn client_activity(&mut self, name: &str) -> Result<(), String> {
        let req = Request::Client(ClientRequest::Activity {
            name: name.to_string(),
        });
        self.call_ok("ClientActivity", req).await
    }

    /// Records client `name`'s terminal size.
    pub async fn client_resized(
        &mut self,
        name: &str,
        width: u16,
        height: u16,
    ) -> Result<(), String> {
        let req = Request::Client(ClientRequest::Resized {
            name: name.to_string(),
            width,
            height,
        });
        self.call_ok("ClientResized", req).await
    }

    /// Sends the command line `line` to client `name` to run there.
    pub async fn client_command(&mut self, name: &str, line: &str) -> Result<(), String> {
        let req = Request::Client(ClientRequest::Command {
            name: name.to_string(),
            line: line.to_string(),
        });
        self.call_ok("ClientCommand", req).await
    }
}
