//! Explicit client ownership determines the PTY size and theme. Ownership never
//! gates ordinary terminal input.
use super::host::Host;
use super::session::Session;
use super::{Error, Result};
use crate::protocol::{ResizeSource, ViewerResize};
use serde_json::{Value, json};
use std::sync::Arc;

#[derive(Clone, Copy, Debug)]
pub(super) struct SizeRequest {
    pub cols: u16,
    pub rows: u16,
    pub cell: (u16, u16),
    pub updated_at: time::OffsetDateTime,
}

/// A client may supply either preference before taking ownership. Keep
/// both for the duration of its claim, including transport resumption.
#[derive(Clone, Debug, Default)]
pub(super) struct Preferences {
    pub size: Option<SizeRequest>,
    pub theme: Option<Arc<Value>>,
}

#[derive(Debug, Copy, Clone, PartialEq, Eq)]
pub enum Action {
    Take,
    Request,
    Disown,
    Lost,
    Restore,
    Disconnect,
}

impl Action {
    pub(super) fn claim(p: &Value) -> Result<Self> {
        match p["mode"].as_str().unwrap_or("take") {
            "take" => Ok(Self::Take),
            "request" => Ok(Self::Request),
            _ => Err(Error::bad("invalid ownership mode")),
        }
    }

    fn reason(self) -> &'static str {
        match self {
            Self::Take => "take",
            Self::Request => "request",
            Self::Disown => "disown",
            Self::Lost => "lost",
            Self::Restore => "restore",
            Self::Disconnect => "disconnect",
        }
    }
}

#[derive(Clone, Debug)]
struct Claim {
    id: String,
    strong: bool,
    lost: bool,
}

/// Claims stay in their original order across a brief disconnection.
/// The last owner to lose its connection may reclaim the block until a
/// subsequent ownership change, including another owner's loss.
#[derive(Default, Clone, Debug)]
pub struct Claims {
    queue: Vec<Claim>,
    current: Option<String>,
    restore: Option<String>,
}

impl Claims {
    pub fn owner(&self) -> Option<&str> {
        self.current.as_deref()
    }

    pub fn change(&mut self, client: &str, action: Action) {
        use Action::*;
        match action {
            Lost | Restore => {
                let Some(entry) = self.queue.iter_mut().find(|q| q.id == client) else {
                    return;
                };
                entry.lost = action == Lost;
            }
            _ => {
                self.queue.retain(|q| q.id != client);
                if self.restore.as_deref() == Some(client) {
                    self.restore = None;
                }
                if matches!(action, Take | Request) {
                    self.queue.push(Claim {
                        id: client.into(),
                        strong: action == Take,
                        lost: false,
                    });
                }
            }
        }
        let next = match action {
            Take => Some(client.into()),
            Request if self.current.is_none() => Some(client.into()),
            Restore if self.current.is_none() || self.restore.as_deref() == Some(client) => {
                Some(client.into())
            }
            Lost | Disconnect | Disown if self.owner() == Some(client) => self
                .queue
                .iter()
                .filter(|q| !q.lost)
                .max_by_key(|q| q.strong)
                .map(|q| q.id.clone()),
            _ => return,
        };
        if next != self.current {
            self.restore = if action == Lost {
                self.current.take()
            } else {
                None
            };
            self.current = next;
        }
    }
}

impl Host {
    pub async fn ownership(
        &self,
        s: &mut Session,
        client: &str,
        p: &Value,
        action: Action,
    ) -> Result<Value> {
        let mut blocks = Vec::new();
        if !p["block_ids"].is_null() {
            for item in p["block_ids"]
                .as_array()
                .ok_or_else(|| Error::bad("expected block_ids array"))?
            {
                let id = item
                    .as_str()
                    .ok_or_else(|| Error::bad("invalid block id"))?;
                let b = s.block(id).map_err(|_| Error::bad("unknown block"))?;
                if !blocks.contains(&b.id) {
                    blocks.push(b.id.clone());
                }
            }
        }
        if blocks.is_empty() {
            blocks.extend(s.ids.blocks.values().map(|b| b.id.clone()));
            blocks.sort_unstable();
        }
        let mut changed = false;
        let mut result = Vec::new();
        for id in blocks {
            let b = s.block_mut(&id)?;
            let previous = b.claims.current.clone();
            b.claims.change(client, action);
            if action == Action::Disconnect {
                b.desired.remove(client);
            }
            let owner = b.claims.owner();
            result.push(json!({"block_id":id,"owner":owner}));
            if previous.as_deref() != owner {
                let reason = action.reason();
                let pref = owner.and_then(|c| b.desired.get(c));
                let size = pref.and_then(|p| p.size);
                let theme = pref
                    .and_then(|p| p.theme.clone())
                    .filter(|v| b.theme.as_ref() != Some(v));
                let mut payload = json!({"block_id":id,"reason":reason});
                if let Some(previous) = &previous {
                    payload["previous"] = json!(previous);
                }
                if let Some(owner) = owner {
                    payload["owner"] = json!(owner);
                }
                self.event(&s.ids.id, "block_owner_changed", payload);
                changed |= s.window_id(s.block(&id)?).is_some();
                if let Some(size) = size {
                    self.apply_size(s, &id, size, None).await?;
                } else if let Some(previous) = previous
                    && s.tree.viewer_resize
                    && let Some((cols, rows)) = s
                        .client
                        .resize_viewer(s.block(&id)?.target(), previous, ViewerResize::Release)
                        .await?
                {
                    let block = s.block(&id)?;
                    let (w, h) = block.cell.unwrap_or(super::DEFAULT_CELL);
                    self.block_event(
                        &s.ids.id,
                        &id,
                        "size_changed",
                        json!({
                            "columns":cols,"rows":rows,"cell_width_px":w,"cell_height_px":h,
                            "owner":block.claims.owner()
                        }),
                    );
                }
                if let Some(theme) = theme {
                    self.apply_theme(s, &id, theme).await?;
                }
            }
        }
        if changed {
            s.ids.revision += 1;
            self.event(
                &s.ids.id,
                "session_view_changed",
                json!({"revision":s.ids.revision}),
            );
        }
        Ok(json!({"blocks":result}))
    }

    /// Explicit requests always receive a stream acknowledgement.
    pub(super) async fn apply_size(
        &self,
        s: &mut Session,
        id: &str,
        size: SizeRequest,
        caller: Option<&str>,
    ) -> Result<()> {
        let b = s.block(id)?;
        let target = b.target();
        let source = ResizeSource {
            cell: size.cell,
            owner: b.claims.owner().map(str::to_owned),
        };
        let SizeRequest {
            cols,
            rows,
            cell: (w, h),
            ..
        } = size;
        let acknowledge = caller.is_some() || b.cell.unwrap_or(super::DEFAULT_CELL) != size.cell;
        if s.tree.viewer_resize
            && let Some(owner) = source.owner
        {
            let changed = s
                .client
                .resize_viewer(
                    target,
                    owner,
                    ViewerResize::Apply {
                        size: (cols, rows),
                        cell: size.cell,
                        acknowledge,
                    },
                )
                .await?;
            if changed.is_none() {
                return Ok(());
            }
        } else {
            if !acknowledge && s.client.terminal_position(&target).await?.size == (cols, rows) {
                return Ok(());
            }
            s.client
                .resize_from(&target, cols, rows, Some(source))
                .await?;
        }
        let b = s.block_mut(id)?;
        b.cell = Some(size.cell);
        let mut payload = json!({"columns":cols,"rows":rows,"cell_width_px":w,"cell_height_px":h,
            "owner":caller.or(b.claims.owner())});
        if let Some(id) = caller
            && let Ok(peer) = self.clients.lock().await.find(id)
        {
            payload["principal"] = peer.principal.clone();
        }
        self.block_event(&s.ids.id, id, "size_changed", payload);
        Ok(())
    }
}
