//! Node requests: spawning, listing, input, screen, sizing, cwd, respawn and status of panes.

use super::Placement;
use super::answer::{connection_only, node_reply, reply, unit};
use super::{ResizePin, Session};
use crate::keys::{KeyPolicy, TermModes, encode_key_names, wrap_paste};
use crate::node::pane::{InputBuild, TermView};
use crate::protocol::{NodeRequest, ResizeSource, Response};
use crate::vt::capture::CaptureSpec;

impl Session {
    /// The client may have been detached, or switched focus, while the
    /// renderer was waiting for input. Check the current attachment and
    /// pane identity together before delivering any of these bytes.
    #[cfg(unix)]
    pub(super) async fn direct_keys(&mut self, keys: crate::daemon::direct_render::Keys) -> bool {
        let Some(window) = self.workspace.active_window() else {
            return false;
        };
        let Some(name) = window.focused.clone() else {
            return false;
        };
        let writable = match keys.created_ms {
            Some(created) => self.filters.iter().any(|sub| {
                sub.client.as_ref().is_some_and(|client| {
                    client.name == keys.client && client.created_ms == created && !client.readonly
                }) && !sub.sink.is_closed()
            }),
            None => self.shared_restore.is_some(),
        };
        if !writable
            || window.synchronized
            || !self
                .nodes
                .get(&name)
                .is_some_and(|entry| entry.handle.id() == keys.pane)
        {
            return false;
        }
        if keys.touch && keys.created_ms.is_some() {
            self.client_request(crate::protocol::ClientRequest::Activity { name: keys.client });
        }
        // Input to a disabled pane is deliberately discarded by send().
        // Once dispatched, even a failed write must never be retried.
        let _ = self
            .send(
                &name,
                Box::new(move |view| {
                    if view.modes.kitty_keys == 0 {
                        return keys.bytes;
                    }
                    keys.bytes
                        .into_iter()
                        .filter_map(crate::keys::KeyEvent::printable)
                        .flat_map(|key| crate::keys::encode_key(&key, &view.modes, keys.policy))
                        .collect()
                }),
            )
            .await;
        true
    }

    pub(super) async fn node_request(&mut self, req: NodeRequest) -> Response {
        match req {
            NodeRequest::Spawn(opts) => node_reply(self.add_node(opts, Placement::Spawn).await),
            NodeRequest::List => Response::NodeList(self.list().await),
            NodeRequest::Status { name } => node_reply(self.status(&name).await),
            NodeRequest::Send { name, data } => unit(
                self.send(&name, Box::new(move |_: &TermView| data.into_bytes()))
                    .await,
            ),
            NodeRequest::SendBytes { name, data } => {
                unit(self.send(&name, Box::new(move |_: &TermView| data)).await)
            }
            NodeRequest::SendPhysical { name, event } => unit(
                self.send(
                    &name,
                    Box::new(move |view: &TermView| event.encode(&view.modes)),
                )
                .await,
            ),
            NodeRequest::SendKeys {
                name,
                keys,
                literal,
            } => {
                let policy = KeyPolicy::of(&self.config);
                unit(
                    self.send(
                        &name,
                        Box::new(move |view: &TermView| key_bytes(&keys, literal, view, policy)),
                    )
                    .await,
                )
            }
            NodeRequest::Paste { name, text, submit } => unit(
                self.send(
                    &name,
                    Box::new(move |view: &TermView| paste_bytes(&text, submit, view)),
                )
                .await,
            ),
            NodeRequest::Screen { name } => reply(self.screen(&name).await, Response::Screen),
            NodeRequest::Terminal { name, op } => match self.handle_of(&name) {
                Ok(handle) => handle.terminal(op).await,
                Err(e) => Response::Error(e),
            },
            NodeRequest::TerminalSnapshot { name, cell } => {
                let handle = match self.handle_of(&name) {
                    Ok(h) => h,
                    Err(e) => return Response::Error(e),
                };
                reply(handle.terminal_snapshot(cell).await, |(data, position)| {
                    Response::TerminalSnapshot { data, position }
                })
            }
            NodeRequest::Keyframe { name } => {
                reply(self.keyframe(&name).await, |(data, next, size)| {
                    Response::Keyframe { data, next, size }
                })
            }
            NodeRequest::Capture { name, spec } => {
                reply(self.capture(&name, spec).await, Response::Capture)
            }
            NodeRequest::Resize {
                name,
                cols,
                rows,
                source,
            } => unit(self.resize(&name, cols, rows, source).await),
            NodeRequest::Cwd { name } => reply(self.cwd(&name).await, Response::Cwd),
            NodeRequest::Respawn {
                name,
                kill,
                cwd,
                command,
            } => self.respawn(&name, kill, cwd, command),
            NodeRequest::Logs { .. } | NodeRequest::Kill { .. } | NodeRequest::Wait { .. } => {
                connection_only()
            }
        }
    }

    async fn screen(&self, name: &str) -> Result<String, String> {
        self.handle_of(name)?.screen().await
    }

    async fn keyframe(&self, name: &str) -> Result<(String, u64, (u16, u16)), String> {
        self.handle_of(name)?.keyframe().await
    }

    async fn capture(&self, name: &str, spec: CaptureSpec) -> Result<String, String> {
        self.handle_of(name)?.capture(spec).await
    }

    /// Writes input built from the pane's terminal state to pane `name`; nothing is written while
    /// the pane's input is off.
    pub(super) async fn send(&self, name: &str, build: InputBuild) -> Result<(), String> {
        if self.workspace.input_off(name) {
            return Ok(());
        }
        self.handle_of(name)?.input(build).await
    }

    pub(super) async fn cwd(&self, name: &str) -> Result<Option<String>, String> {
        self.handle_of(name)?.cwd().await
    }

    async fn resize(
        &mut self,
        name: &str,
        cols: u16,
        rows: u16,
        source: Option<ResizeSource>,
    ) -> Result<(), String> {
        if let Some(bad) = [cols, rows]
            .into_iter()
            .find(|v| !(1..=MAX_PANE_SIZE).contains(v))
        {
            return Err(format!("size {bad} out of range (1 to {MAX_PANE_SIZE})"));
        }
        if source
            .as_ref()
            .is_some_and(|s| matches!(s.cell, (0, _) | (_, 0)))
        {
            return Err("cell dimensions must be positive".into());
        }
        if self.shared_restore.is_some() {
            let name = self.target_name(name)?;
            if let Some(pane) = self.nodes.get_mut(&name) {
                if let Some(viewer) = source.as_ref() {
                    let pin = viewer.owner.as_ref().map(|owner| ResizePin {
                        owner: owner.clone(),
                        size: (cols, rows),
                        cell: viewer.cell,
                    });
                    pane.handle.resize(cols, rows, source).await?;
                    pane.resize_pin = pin;
                    return Ok(());
                }
                pane.native_size = Some((cols, rows));
                if pane.resize_pin.is_some() {
                    return Ok(());
                }
                return pane.handle.resize(cols, rows, None).await;
            }
        }
        self.handle_of(name)?.resize(cols, rows, source).await
    }

    pub(super) async fn pin_resize(
        &mut self,
        target: &str,
        pin: ResizePin,
    ) -> Result<bool, String> {
        let name = self.target_name(target)?;
        let Some(pane) = self.nodes.get_mut(&name) else {
            return Ok(false);
        };
        // Compare and pin in the same daemon turn so a native resize cannot slip between them.
        if pane.handle.info(false).await?.size != Some(pin.size) {
            return Ok(false);
        }
        pane.resize_pin = Some(pin);
        Ok(true)
    }

    pub(super) async fn release_resize(
        &mut self,
        target: &str,
        owner: &str,
    ) -> Result<Option<(u16, u16)>, String> {
        let Some(pane) = self
            .target_name(target)
            .ok()
            .and_then(|name| self.nodes.get_mut(&name))
        else {
            return Ok(None);
        };
        if pane
            .resize_pin
            .as_ref()
            .is_none_or(|pin| pin.owner != owner)
        {
            return Ok(None);
        }
        pane.resize_pin = None;
        if let Some(size @ (cols, rows)) = pane.native_size
            && pane.handle.info(false).await?.size != Some(size)
        {
            pane.handle.resize(cols, rows, None).await?;
            return Ok(Some(size));
        }
        Ok(None)
    }
}

/// Largest size a pane's terminal may be resized to: every cell of its grid is kept in memory.
const MAX_PANE_SIZE: u16 = 1_000;

/// The bytes `send-keys` writes: the names encoded for the pane's terminal modes, or the keys
/// verbatim with `literal`.
fn key_bytes(keys: &[String], literal: bool, view: &TermView, policy: KeyPolicy) -> Vec<u8> {
    if literal {
        keys.concat().into_bytes()
    } else {
        encode_key_names(keys, &view.modes, policy)
    }
}

/// The bytes `send-paste` writes: the text, bracketed when the pane takes it, then a newline when
/// `submit` is set.
fn paste_bytes(text: &str, submit: bool, view: &TermView) -> Vec<u8> {
    let modes: TermModes = view.modes;
    let mut bytes = if view.pty {
        wrap_paste(text, &modes)
    } else {
        text.as_bytes().to_vec()
    };
    if submit {
        bytes.push(if view.pty { b'\r' } else { b'\n' });
    }
    bytes
}
