//! Request routing for one connection. Requests that wait (timed waits, pipe reads, log reads,
//! kill and shutdown) run here so the session actor never blocks on them.
use std::sync::Arc;
use std::time::Duration;

use super::hooks;
use super::idempotency::Claim;
use super::session::{HookMsg, Origin, SessionMsg, reply};
use super::{DaemonState, KILL_GRACE, shell};
use crate::node::pane::LogQuery;
use crate::protocol::{NodeRequest, Request, Response, ScriptRequest, WindowRequest};

pub(super) async fn dispatch(state: &Arc<DaemonState>, req: Request) -> Response {
    match req {
        Request::Idempotent { key, request } => idempotent(state, key, *request).await,
        req => execute(state, req).await,
    }
}

async fn idempotent(state: &Arc<DaemonState>, key: String, req: Request) -> Response {
    if matches!(req, Request::Idempotent { .. } | Request::Subscribe { .. }) {
        return Response::Error("Idempotent requests cannot nest or stream".to_string());
    }
    if matches!(req, Request::ResizeViewer { .. }) {
        return Response::Error("Viewer resizing belongs to the active connection".into());
    }
    if key.len() > MAX_KEY_LEN {
        return Response::Error(format!(
            "idempotency key is longer than {MAX_KEY_LEN} bytes"
        ));
    }
    match state.idem_begin(&key).await {
        Ok(Claim::Cached(resp)) => resp,
        Ok(Claim::Wait(rx)) => match rx.await {
            Ok(Some(resp)) => resp,
            _ => Response::Error(format!("idempotent request '{key}' did not complete")),
        },
        Ok(Claim::Busy) => Response::Error("too many idempotent requests are running".to_string()),
        Ok(Claim::Run) => {
            let ticket = IdemTicket {
                state: Arc::clone(state),
                key,
                done: false,
            };
            let resp = execute(state, req).await;
            ticket.finish(resp.clone());
            resp
        }
        Err(e) => Response::Error(e),
    }
}

/// The longest idempotency key accepted: keys are kept for the TTL, so they are bounded.
const MAX_KEY_LEN: usize = 256;

/// Owns the claim on an idempotency key. Dropped unfinished, it releases the key with no response.
struct IdemTicket {
    state: Arc<DaemonState>,
    key: String,
    done: bool,
}

impl IdemTicket {
    fn finish(mut self, value: Response) {
        self.done = true;
        self.state.idem_finish(&self.key, value);
    }
}

impl Drop for IdemTicket {
    fn drop(&mut self) {
        if !self.done {
            self.state.idem_abandon(&self.key);
        }
    }
}

/// Runs one request that is not an idempotent wrapper.
pub(super) async fn execute(state: &Arc<DaemonState>, req: Request) -> Response {
    match req {
        Request::Shutdown => shutdown(state).await,
        Request::ResizeViewer {
            name,
            owner,
            change,
        } => state.resize_viewer(name, owner, change, None).await,
        Request::Node(NodeRequest::Kill { name }) => kill(state, &name).await,
        Request::Window(WindowRequest::Kill { index }) => kill_window(state, index).await,
        Request::Script(ScriptRequest::RunShell {
            command,
            target,
            background,
            delay_ms,
        }) => run_shell(state, command, target, background, delay_ms).await,
        Request::Script(ScriptRequest::RunCommand { line }) => run_line(state, &line).await,
        Request::Script(ScriptRequest::WaitFor { channel, op }) => {
            match state
                .ask(|reply| SessionMsg::Hook(HookMsg::Channel { channel, op, reply }))
                .await
            {
                Ok(Ok(())) => Response::Ok,
                Ok(Err(e)) | Err(e) => Response::Error(e),
            }
        }
        Request::Node(NodeRequest::Wait {
            name,
            condition,
            timeout_ms,
        }) => wait(state, &name, condition, timeout_ms).await,
        Request::Node(NodeRequest::Logs {
            name,
            tail,
            plain,
            since,
            until,
        }) => {
            let query = LogQuery {
                tail,
                plain,
                since,
                until,
            };
            logs(state, &name, query).await
        }
        req => state.session_req(req).await,
    }
}

/// `run-shell`: runs the job on the shell path and answers with its result.
async fn run_shell(
    state: &Arc<DaemonState>,
    command: String,
    target: Option<String>,
    background: bool,
    delay_ms: Option<u64>,
) -> Response {
    let job = shell::Job {
        command,
        target,
        background,
        delay: delay_ms.map(Duration::from_millis),
    };
    match shell::run(state.session_tx(), job).await {
        Ok(resp) => resp,
        Err(e) => Response::Error(e),
    }
}

/// Waits for the given exits, bounded by the kill grace period.
async fn await_exits(exits: Vec<tokio::sync::oneshot::Receiver<()>>) {
    let _ = tokio::time::timeout(KILL_GRACE, async {
        for exit in exits {
            let _ = exit.await;
        }
    })
    .await;
}

/// Waits for the exits of the stopped panes, then reports success.
async fn exits_then_ok(exits: Result<Vec<tokio::sync::oneshot::Receiver<()>>, String>) -> Response {
    match exits {
        Ok(exits) => {
            await_exits(exits).await;
            Response::Ok
        }
        Err(e) => Response::Error(e),
    }
}

async fn shutdown(state: &Arc<DaemonState>) -> Response {
    // Hooks can themselves ask for session state. Await them here on the
    // caller task, before closing the actor that answers those requests.
    if let Ok(Some(mut task)) = state
        .ask(|reply| SessionMsg::Hook(HookMsg::Closing { reply }))
        .await
        && tokio::time::timeout(KILL_GRACE, &mut task).await.is_err()
    {
        task.abort();
    }
    exits_then_ok(state.ask(|reply| SessionMsg::Shutdown { reply }).await).await
}

async fn kill(state: &Arc<DaemonState>, name: &str) -> Response {
    let target = name.to_string();
    match state
        .ask(|reply| SessionMsg::Kill {
            target,
            origin: Origin::Client,
            reply,
        })
        .await
    {
        Ok(Ok(Some(exit))) => {
            await_exits(vec![exit]).await;
            Response::Ok
        }
        Ok(Ok(None)) => Response::Ok,
        Ok(Err(e)) | Err(e) => Response::Error(e),
    }
}

async fn kill_window(state: &Arc<DaemonState>, index: Option<usize>) -> Response {
    exits_then_ok(
        state
            .ask(|reply| SessionMsg::KillWindow { index, reply })
            .await
            .and_then(|exits| exits),
    )
    .await
}

/// Asked of the pane directly: a full plain read takes milliseconds, and the session must not
/// wait on it, as every pane's output queues behind the session while it waits, out of pacing's
/// sight, and would then reach an attached terminal in one burst that overflows it.
async fn logs(state: &Arc<DaemonState>, name: &str, query: LogQuery) -> Response {
    let read = async { state.lookup(name).await?.logs(query).await };
    reply(read.await, |(data, next)| Response::LogChunk { data, next })
}

async fn wait(
    state: &Arc<DaemonState>,
    name: &str,
    condition: crate::protocol::WaitCondition,
    timeout_ms: Option<u64>,
) -> Response {
    let timeout = timeout_ms.map(Duration::from_millis);
    let waited = async { state.lookup(name).await?.wait(condition, timeout).await };
    reply(waited.await, Response::WaitResult)
}

/// `RunCommand`: parses `line` with the session's aliases and runs it as a hook's command would.
async fn run_line(state: &Arc<DaemonState>, line: &str) -> Response {
    let parsed = state
        .ask(|reply| {
            SessionMsg::Hook(HookMsg::Parse {
                line: line.to_string(),
                reply,
            })
        })
        .await;
    let outcome = match parsed {
        Ok(Ok((command, ctx))) => hooks::run_now(state.session_tx().clone(), ctx, command).await,
        Ok(Err(e)) | Err(e) => Err(e),
    };
    match outcome {
        Ok(()) => Response::Ok,
        Err(e) => Response::Error(e),
    }
}
