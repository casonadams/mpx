use futures_util::{SinkExt, StreamExt};
use tokio_util::codec::{Framed, LinesCodec};

use crate::daemon::DaemonState;
use crate::wire;
use std::sync::Arc;

use crate::ipc::{IpcStream, connect_stream};
use crate::layout::{Divider, Rect, WindowTab};
use crate::protocol::{Request, Response, StreamEvent};

/// Sends a request and yields the payload of the response variant `$variant` picks out; any other
/// response is an error for `$op`.
macro_rules! request {
    ($self:ident, $op:expr, $req:expr, $variant:pat => $value:expr) => {
        match $self.call($req).await? {
            $variant => Ok($value),
            other => Err($crate::client::unexpected($op, other)),
        }
    };
}

mod attach;
mod buffer;
mod connection;
mod node;
mod pane;
mod session;
mod stream;
mod window;

pub use connection::Handshake;
pub use session::ShellOutput;

pub type LayoutTuple = (Vec<(String, Rect, bool)>, Vec<Divider>, Vec<WindowTab>);

enum Transport {
    Socket(Framed<IpcStream, LinesCodec>),
    // Only constructed by the server for daemons it started itself.
    Local(Arc<DaemonState>),
}

pub struct Client {
    transport: Transport,
    /// Idempotency key applied to the next request only.
    pending_key: Option<String>,
}

fn unexpected(op: &str, resp: Response) -> String {
    match resp {
        // A daemon from an older mpx does not know the request.
        Response::Error(e) if e.contains("unknown variant") => format!(
            "{op} needs a newer daemon: restart this session (mpx kill-server, then mpx restore)"
        ),
        Response::Error(e) => e,
        other => format!("Invalid response to {}: {:?}", op, other),
    }
}

impl Client {
    pub async fn connect(endpoint: &str) -> Result<Self, String> {
        let stream = connect_stream(endpoint)
            .await
            .map_err(|e| format!("Failed to connect to daemon at '{}': {}", endpoint, e))?;
        Ok(Self {
            transport: Transport::Socket(Framed::with_capacity(
                stream,
                wire::line_codec(),
                wire::INITIAL_CAPACITY,
            )),
            pending_key: None,
        })
    }

    pub(crate) fn local(state: Arc<DaemonState>) -> Self {
        Self {
            transport: Transport::Local(state),
            pending_key: None,
        }
    }

    pub(crate) fn daemon(&self) -> Option<&Arc<DaemonState>> {
        match &self.transport {
            Transport::Local(state) => Some(state),
            Transport::Socket(_) => None,
        }
    }

    /// Makes the next request idempotent under `key`: the daemon runs it at most once per key and
    /// returns the first response to repeats, so retries are safe.
    pub fn idempotency_key(&mut self, key: impl Into<String>) -> &mut Self {
        self.pending_key = Some(key.into());
        self
    }

    pub async fn call(&mut self, req: Request) -> Result<Response, String> {
        let req = match self.pending_key.take() {
            Some(key) => Request::Idempotent {
                key,
                request: Box::new(req),
            },
            None => req,
        };
        let framed = match &mut self.transport {
            Transport::Local(state) => return Ok(Box::pin(state.request(req)).await),
            Transport::Socket(framed) => framed,
        };
        let req_str = serde_json::to_string(&req).map_err(|e| e.to_string())?;
        framed.send(req_str).await.map_err(|e| e.to_string())?;
        Self::response(framed).await
    }

    async fn response(framed: &mut Framed<IpcStream, LinesCodec>) -> Result<Response, String> {
        let line = framed
            .next()
            .await
            .ok_or_else(|| "Connection closed by daemon".to_string())?
            .map_err(|e| e.to_string())?;
        // The socket is in request-response mode. Decode directly to avoid
        // buffering a second copy of a large pane list or terminal snapshot
        // for the untagged response/event union.
        serde_json::from_str(&line).map_err(|e| {
            if serde_json::from_str::<StreamEvent>(&line).is_ok() {
                "Unexpected stream event in request-response".to_string()
            } else {
                format!("Failed to parse response: {e}")
            }
        })
    }

    pub async fn call_ok(&mut self, op: &str, req: Request) -> Result<(), String> {
        request!(self, op, req, Response::Ok => ())
    }

    /// Sends `req` and takes the payload of its response with `take`; another response is an error.
    async fn call_as<T>(
        &mut self,
        op: &str,
        req: Request,
        take: fn(Response) -> Option<T>,
    ) -> Result<T, String> {
        let response = self.call(req).await?;
        if let Response::Error(_) = response {
            return Err(unexpected(op, response));
        }
        take(response).ok_or_else(|| format!("unexpected response to {op}"))
    }
}
