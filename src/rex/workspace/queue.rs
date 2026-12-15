//! Collapse adjacent updates already waiting behind a control call.
//! Never delay a key to build a batch, cross another action or change its target.
use super::{Command, INPUT_LIMIT};
use serde_json::Value;
use tokio::sync::mpsc;

pub(super) async fn receive(
    rx: &mut mpsc::Receiver<Command>,
    pending: &mut Option<Command>,
) -> Option<Command> {
    let mut command = match pending.take() {
        Some(saved) => saved,
        None => rx.recv().await?,
    };
    // Only consider entries that were already queued. Even a continuous
    // producer cannot starve the next network write or a server event.
    for _ in 0..rx.len() {
        let Ok(next) = rx.try_recv() else { break };
        if !command.merge(&next) {
            *pending = Some(next);
            break;
        }
    }
    Some(command)
}

impl Command {
    /// Apply a consecutive input or resize to the same session and pane.
    /// False leaves the first command unchanged and the caller must keep both.
    pub fn merge(&mut self, next: &Self) -> bool {
        let (
            Self::Request {
                session,
                method,
                payload,
            },
            Self::Request {
                session: other,
                method: op,
                payload: update,
            },
        ) = (self, next)
        else {
            return false;
        };
        if session != other || method != op {
            return false;
        }
        match *method {
            crate::rex::remote::WRITE if same_block(payload, update, 1) => {
                let (Some(Value::String(text)), Some(suffix)) = (
                    payload.get_mut("args").and_then(|a| a.get_mut("data")),
                    update["args"]["data"].as_str(),
                ) else {
                    return false;
                };
                if text.len() + suffix.len() > INPUT_LIMIT {
                    return false;
                }
                text.push_str(suffix);
                true
            }
            crate::rex::remote::RESIZE
                if (same_block(payload, update, 2)
                    || (same_block(payload, update, 4)
                        && [payload as &Value, update].iter().all(|p| {
                            p["args"]["cell_width_px"].is_u64()
                                && p["args"]["cell_height_px"].is_u64()
                        })))
                    && [payload as &Value, update]
                        .iter()
                        .all(|p| p["args"]["columns"].is_u64() && p["args"]["rows"].is_u64()) =>
            {
                payload.clone_from(update);
                true
            }
            "session.resize_pane"
                if [payload as &Value, update].iter().all(|p| {
                    p.as_object().is_some_and(|obj| obj.len() == 4) && p["ratio"].is_number()
                }) && ["before_block_id", "after_block_id", "direction"]
                    .iter()
                    .all(|&key| payload[key].is_string() && payload[key] == update[key]) =>
            {
                payload.clone_from(update);
                true
            }
            _ => false,
        }
    }
}

fn same_block(first: &Value, next: &Value, fields: usize) -> bool {
    first["block_id"].is_string()
        && first["block_id"] == next["block_id"]
        && [first, next].iter().all(|p| {
            p.as_object().is_some_and(|obj| obj.len() == 2)
                && p["args"].as_object().is_some_and(|obj| obj.len() == fields)
        })
}
