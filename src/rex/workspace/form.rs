//! Capture the displayed target before opening a form. A later change of
//! focus, client or host cannot redirect a rename or a close.
use super::{Board, Command, Edit, Error, Identity, Item, Result, Target};
use serde_json::{Value, json};

/// The standard one-minute policy is sent unchanged to any Rex host.
/// Shorter limits are an mpx extension. Off uses a normal permanent close.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UndoTime {
    Off,
    #[serde(rename = "15s")]
    Fifteen,
    #[serde(rename = "30s")]
    Thirty,
    #[default]
    Minute,
}

impl UndoTime {
    pub(super) fn apply(self, p: &mut Value) {
        p["undoable"] = json!(self != Self::Off);
        match self {
            Self::Off | Self::Minute => (),
            Self::Fifteen => p["mpx_undo_ms"] = json!(15_000),
            Self::Thirty => p["mpx_undo_ms"] = json!(30_000),
        }
    }
}

impl Command {
    /// Set the undo policy captured by the confirmation dialog. Closing the
    /// last tab uses a separate checked request so old hosts fail safely.
    pub fn closing(mut self, undo_time: UndoTime, last_tab: Option<(&str, u64)>) -> Self {
        match &mut self {
            Self::Request {
                method, payload, ..
            } if matches!(
                *method,
                "block.close" | "session.close_window" | "session.destroy"
            ) =>
            {
                undo_time.apply(payload);
                if let Some((tab, revision)) = last_tab
                    && *method != "session.destroy"
                {
                    *method = "session.mpx_close_last";
                    payload["window_id"] = json!(tab);
                    payload["revision"] = json!(revision);
                }
            }
            Self::Layout { undo, .. } => *undo = undo_time,
            _ => (),
        }
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dialog {
    NewSession,
    NewWindow,
    RenameSession,
    RenameWindow,
    RenamePane,
    ClosePane,
    CloseWindow,
    EndSession,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Form {
    pub dialog: Dialog,
    pub name: String,
    identity: Identity,
    client: String,
    target: String,
    /// Inactive tabs can be managed without changing the attachment.
    /// Remember the selection too, to detect a concurrent switch.
    active_window: Option<String>,
}

impl Dialog {
    pub fn title(self) -> &'static str {
        use Dialog::*;
        match self {
            NewSession => "New session",
            NewWindow => "New window",
            RenameSession => "Rename session",
            RenameWindow => "Rename window",
            RenamePane => "Rename pane",
            ClosePane => "Close pane",
            CloseWindow => "Close window",
            EndSession => "End session",
        }
    }

    pub fn confirm(self) -> bool {
        matches!(self, Self::ClosePane | Self::CloseWindow | Self::EndSession)
    }

    fn item(self, board: &Board) -> Option<&Item> {
        use Dialog::*;
        match self {
            NewSession => None,
            NewWindow | RenameSession | EndSession => board.selected(),
            RenameWindow | CloseWindow => board.windows.iter().find(|w| w.id == board.active),
            RenamePane | ClosePane => board.focused().map(|p| &p.item),
        }
    }

    pub fn bind(self, board: &Board) -> Result<Form> {
        self.capture(board, self.item(board))
    }

    /// Bind a window context menu to its own target, including when the
    /// window is inactive. Only these two dialogs operate on a window ID.
    pub fn bind_window(self, board: &Board, window: &str) -> Result<Form> {
        if !matches!(self, Self::CloseWindow | Self::RenameWindow) {
            return Err(Error::bad("Expected a window action."));
        }
        let mut form = self.capture(board, board.windows.iter().find(|w| w.id == window))?;
        form.active_window = Some(board.active.clone());
        Ok(form)
    }

    fn capture(self, board: &Board, item: Option<&Item>) -> Result<Form> {
        if item.is_none() && self != Self::NewSession {
            return Err(Error::missing("No active target"));
        }
        Ok(Form {
            dialog: self,
            name: item
                .filter(|_| self != Self::NewWindow)
                .map(|i| i.label.clone())
                .unwrap_or_default(),
            target: item.map(|i| i.id.clone()).unwrap_or_default(),
            identity: board.identity.clone(),
            client: board.client.clone(),
            active_window: None,
        })
    }
}

impl Form {
    fn matches(&self, board: &Board) -> bool {
        if let Some(active) = &self.active_window {
            return active == &board.active && board.windows.iter().any(|w| w.id == self.target);
        }
        self.dialog.item(board).map_or("", |item| &item.id) == self.target
    }

    /// Call only after local confirmation for a destructive dialog.
    pub fn submit(&self, board: &Board, text: &str) -> Result<Command> {
        use Dialog::*;
        let id = self.target.as_str();
        if board.identity != self.identity || board.client != self.client || !self.matches(board) {
            return Err(Error::conflict(
                "The selection changed. Open this dialog again.",
            ));
        }
        let name = text.trim();
        if name.is_empty() && matches!(self.dialog, RenameSession | RenameWindow | RenamePane) {
            return Err(Error::bad("Enter a name."));
        }
        let edit = match self.dialog {
            NewSession => return Ok(Command::New(name.into())),
            NewWindow => Edit::NewWindow(name),
            RenameSession => Edit::Rename(Target::Session, name),
            RenameWindow => Edit::Rename(Target::Window(id), name),
            RenamePane => Edit::Rename(Target::Pane(id), name),
            ClosePane => Edit::Close(Target::Pane(id)),
            CloseWindow => Edit::Close(Target::Window(id)),
            EndSession => Edit::Close(Target::Session),
        };
        Ok(edit.command(&self.identity.session))
    }
}
