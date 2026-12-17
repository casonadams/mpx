//! Capture a layout operation when its dialog opens. Validate against the
//! client view on submission and the server view before changing anything.
//! The latter matters when another viewer split a tab during confirmation.
use super::{Board, Command, Error, Identity, Item, Location, Result, Worker, json};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LayoutAction {
    CloseOtherPanes,
    CloseOtherTabs,
    MovePane,
    MoveTab,
    MoveTabToWindow,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayoutSelection {
    action: LayoutAction,
    identity: Identity,
    client: String,
    tab: String,
    source: Item,
    targets: Vec<Item>,
    contents: Vec<Location>,
}

fn changed() -> Error {
    Error::conflict("The layout changed. Choose the action again.")
}

impl Board {
    /// Count siblings hidden by zoom or minimization as well.
    pub fn has_siblings(&self) -> bool {
        self.focused().is_some_and(|focused| {
            !self.active.is_empty()
                && self
                    .locations
                    .iter()
                    .any(|p| p.window == self.active && p.item.id != focused.item.id)
        })
    }
}

impl LayoutAction {
    /// Menu visibility should never require cloning every pane in a session.
    pub fn available(self, board: &Board) -> bool {
        if board.active.is_empty() {
            return false;
        }
        match self {
            Self::CloseOtherPanes => board.has_siblings(),
            Self::CloseOtherTabs => board.windows.len() > 1,
            Self::MoveTabToWindow => !board.identity.session.is_empty(),
            Self::MovePane => {
                board.focused().is_some()
                    && board.locations.iter().any(|p| p.window != board.active)
            }
            Self::MoveTab => board
                .sessions
                .iter()
                .any(|s| s.id != board.identity.session),
        }
    }

    pub fn bind(self, board: &Board) -> Result<LayoutSelection> {
        use LayoutAction::*;
        let tab = board
            .windows
            .iter()
            .find(|t| t.id == board.active)
            .ok_or_else(|| Error::missing("Select a tab first."))?;
        let source = match self {
            MovePane | CloseOtherPanes => {
                &board
                    .focused()
                    .ok_or_else(|| Error::missing("Focus a pane first."))?
                    .item
            }
            MoveTab | MoveTabToWindow | CloseOtherTabs => tab,
        };
        let mut contents = board.locations.clone();
        let targets: Vec<_> = match self {
            CloseOtherPanes => {
                // Include minimized layers and siblings hidden by zoom.
                contents.retain(|p| p.window == tab.id);
                contents
                    .iter()
                    .filter(|p| p.item.id != source.id)
                    .map(|p| p.item.clone())
                    .collect()
            }
            CloseOtherTabs | MovePane => {
                let populated: std::collections::HashSet<_> =
                    contents.iter().map(|p| &p.window).collect();
                board
                    .windows
                    .iter()
                    .filter(|w| w.id != tab.id)
                    .filter(|w| self == CloseOtherTabs || populated.contains(&w.id))
                    .cloned()
                    .collect()
            }
            MoveTabToWindow => {
                contents.retain(|p| p.window == tab.id);
                Vec::new()
            }
            MoveTab => {
                contents.retain(|p| p.window == tab.id);
                board
                    .sessions
                    .iter()
                    .filter(|s| s.id != board.identity.session)
                    .cloned()
                    .collect()
            }
        };
        if targets.is_empty() && self != MoveTabToWindow {
            return Err(Error::missing(match self {
                CloseOtherPanes => "There are no other panes in this tab.",
                MoveTab => "Open another session on this host first.",
                _ => "Open another tab first.",
            }));
        }
        Ok(LayoutSelection {
            action: self,
            identity: board.identity.clone(),
            client: board.client.clone(),
            tab: tab.id.clone(),
            source: source.clone(),
            targets,
            contents,
        })
    }
}

impl LayoutSelection {
    pub fn source(&self) -> &Item {
        &self.source
    }

    pub fn targets(&self) -> &[Item] {
        &self.targets
    }

    fn validate(&self, board: &Board, destination: &str) -> Result<()> {
        if self.action.bind(board).as_ref().ok() != Some(self) {
            return Err(changed());
        }
        let valid = match self.action {
            LayoutAction::MovePane | LayoutAction::MoveTab => {
                self.targets.iter().any(|t| t.id == destination)
            }
            _ => destination.is_empty(),
        };
        if !valid {
            return Err(Error::bad("Choose a destination from the list."));
        }
        Ok(())
    }

    pub fn submit(&self, board: &Board, destination: &str) -> Result<Command> {
        self.validate(board, destination)?;
        Ok(Command::Layout {
            selection: Box::new(self.clone()),
            destination: destination.into(),
            undo: super::UndoTime::default(),
        })
    }
}

impl Worker {
    pub(super) async fn organize(
        &mut self,
        mut selection: LayoutSelection,
        to: &str,
        undo: super::UndoTime,
    ) -> Result<bool> {
        use LayoutAction::*;
        let sid = &selection.identity.session;
        if selection.action == MoveTabToWindow {
            // Only the newly opened viewer performs this move. Revalidate the
            // original server, session, selected tab and contents there.
            selection.client.clone_from(&self.board.client);
        }
        if self.board.identity != selection.identity || self.board.client != selection.client {
            return Err(changed());
        }
        loop {
            let view = self
                .control
                .call("session.view", json!({"session_id":sid}))
                .await?;
            selection.validate(&self.board.with_view(&view)?, to)?;
            match selection.action {
                MovePane => {
                    let anchor = selection
                        .contents
                        .iter()
                        .find(|p| p.window == to)
                        .ok_or_else(changed)?;
                    self.control
                        .call(
                            "session.move_block",
                            json!({
                                "session_id":sid, "block_id":selection.source.id,
                                "anchor_block_id":anchor.item.id, "direction":"horizontal",
                                "side":"after", "ratio":0.5
                            }),
                        )
                        .await?;
                    return Ok(false);
                }
                MoveTab => return self.transfer_tab(sid, &selection.tab, to).await,
                MoveTabToWindow => {
                    // An empty destination needs no placeholder shell. If
                    // transfer fails, never destroy a session another client
                    // may already have found and started using.
                    let created = self
                        .control
                        .call("session.create", json!({"initial_windows":[]}))
                        .await?;
                    let to = super::required(&created, "session_id")?;
                    self.refresh().await?;
                    return self.transfer_tab(sid, &selection.tab, to).await;
                }
                // An existing undo entry is created for each close. Recheck
                // the remaining targets between calls and stop on any error.
                CloseOtherPanes | CloseOtherTabs => {
                    let next = selection.targets.pop().ok_or_else(changed)?;
                    let (method, mut args) = if selection.action == CloseOtherPanes {
                        selection.contents.retain(|p| p.item.id != next.id);
                        (
                            "block.close",
                            json!({"session_id":sid, "block_id":next.id,
                            "keep_last":true, "undoable":true}),
                        )
                    } else {
                        selection.contents.retain(|p| p.window != next.id);
                        (
                            "session.close_window",
                            json!({"session_id":sid, "window_id":next.id,
                            "undoable":true}),
                        )
                    };
                    undo.apply(&mut args);
                    self.control.call(method, args).await?;
                    if selection.targets.is_empty() {
                        return Ok(false);
                    }
                }
            }
        }
    }

    async fn transfer_tab(&mut self, from: &str, tab: &str, to: &str) -> Result<bool> {
        let destination = json!({"session_id":to});
        self.control
            .call("session.attach", destination.clone())
            .await?;
        let moved = self
            .control
            .call(
                "session.transfer_window",
                json!({
                    "session_id":from, "window_id":tab, "to_session_id":to, "focus":true
                }),
            )
            .await;
        if let Err(error) = moved {
            let _ = self.control.call("session.detach", destination).await;
            return Err(error);
        }
        let view = self.control.call("session.view", destination).await?;
        self.attached_view(to, &view).await
    }
}
