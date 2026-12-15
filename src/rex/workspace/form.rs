//! Capture the displayed target before opening a form. A later change of
//! focus, client or host cannot redirect a rename or a close.
use super::{Board, Command, Edit, Error, Identity, Item, Result, Target};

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
        let item = self.item(board);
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
        })
    }
}

impl Form {
    /// Call only after local confirmation for a destructive dialog.
    pub fn submit(&self, board: &Board, text: &str) -> Result<Command> {
        use Dialog::*;
        let id = self.target.as_str();
        if board.identity != self.identity
            || board.client != self.client
            || self.dialog.item(board).map_or("", |item| &item.id) != id
        {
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
