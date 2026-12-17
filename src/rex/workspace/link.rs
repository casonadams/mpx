//! URL requests require a positive response from a user on the receiving
//! device. No external application is started by the workspace worker.
mod file;
use super::{Board, Error, Result, Worker, required};
use crate::rex::copy::Transfer;
pub(super) use file::{decode, displayable};
use serde_json::json;
use std::net::{IpAddr, Ipv6Addr};
use std::path::PathBuf;
use tokio::sync::oneshot;
use tokio::time::{Duration, Instant, timeout_at};
use tokio_tungstenite::tungstenite::http::{Uri, uri::Authority};

fn invalid() -> Error {
    Error::bad("expected an HTTP or HTTPS URL without credentials, or a plain mailto address")
}

fn validate_host(authority: &Authority) -> Result<()> {
    let host = authority.host();
    let suffix = authority.as_str().strip_prefix(host).ok_or_else(invalid)?;
    if !suffix.is_empty()
        && (!suffix.starts_with(':') || suffix.contains('@') || authority.port_u16().is_none())
    {
        return Err(invalid());
    }
    let local = if let Some(literal) = host.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
        let ip = IpAddr::V6(literal.parse::<Ipv6Addr>().map_err(|_| invalid())?).to_canonical();
        ip.is_loopback() || ip.is_unspecified()
    } else {
        let name = host.strip_suffix('.').unwrap_or(host);
        if let Ok(ip) = name.parse::<std::net::Ipv4Addr>() {
            ip.is_loopback() || ip.is_unspecified()
        } else {
            // Browsers can interpret a numeric final label as the end of
            // an abbreviated, octal or hex IPv4 address. Accept IP literals
            // only in the unambiguous forms parsed above.
            let last = name.rsplit('.').next().unwrap_or_default();
            if last.bytes().all(|c| c.is_ascii_digit())
                || last
                    .strip_prefix("0x")
                    .or_else(|| last.strip_prefix("0X"))
                    .is_some_and(|s| s.bytes().all(|b| b.is_ascii_hexdigit()))
                || name.split('.').any(|part| {
                    part.is_empty()
                        || part.len() > 63
                        || !part
                            .bytes()
                            .all(|c| c.is_ascii_alphanumeric() || b"-_".contains(&c))
                })
            {
                return Err(invalid());
            }
            last.eq_ignore_ascii_case("localhost")
        }
    };
    if local {
        return Err(Error::bad(
            "loopback URL needs a client with port forwarding",
        ));
    }
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
pub struct Link {
    url: String,
    destination: String,
    file: Option<String>,
}

impl Link {
    /// The confirmation shows the actual ASCII authority. Reject URLs
    /// which browsers and URI parsers can interpret as different hosts.
    pub fn parse(url: &str) -> Result<Self> {
        if url.len() > 8192
            || !url
                .bytes()
                .all(|c| c.is_ascii_graphic() && !b"\\\"<>".contains(&c))
        {
            return Err(invalid());
        }
        let destination = if let Some(address) = url.strip_prefix("mailto:") {
            let Some((local, domain)) = address.split_once('@') else {
                return Err(invalid());
            };
            if local.is_empty()
                || domain.is_empty()
                || !local
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-+_.".contains(&b))
                || !domain
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-.".contains(&b))
            {
                return Err(invalid());
            }
            address.to_owned()
        } else {
            let base = url.split('#').next().unwrap_or("");
            let uri: Uri = base.parse().map_err(|_| invalid())?;
            let scheme = uri
                .scheme_str()
                .filter(|s| matches!(*s, "http" | "https"))
                .ok_or_else(invalid)?;
            let authority = uri.authority().ok_or_else(invalid)?;
            validate_host(authority)?;
            format!("{scheme}://{authority}")
        };
        if destination.len() > 256 {
            return Err(invalid());
        }
        Ok(Self {
            url: url.into(),
            destination,
            file: None,
        })
    }
    pub fn url(&self) -> &str {
        &self.url
    }
    pub fn destination(&self) -> &str {
        &self.destination
    }
}

impl super::TerminalView {
    /// OSC 8 destinations in display order for scrollback search. A run can
    /// cross a wrap or the history boundary, and different link ids can
    /// point to the same URL. Don't surface link text as a destination.
    pub fn link_history(&self) -> String {
        let mut ids = std::collections::HashSet::new();
        let mut urls = std::collections::HashSet::new();
        let mut recent: Vec<_> = self
            .screen()
            .grid()
            .link_ids()
            .rev()
            .filter(|id| ids.insert(*id))
            .filter_map(|id| {
                id.with_body(|body| {
                    let (_, url) = body.split_once(';')?;
                    if urls.contains(url) {
                        return None;
                    }
                    let link = Link::parse(url).ok()?;
                    urls.insert(link.url.clone());
                    Some(link.url)
                })
            })
            .take(512)
            .collect();
        recent.reverse();
        recent.join("\n")
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::rex) enum Links {
    Decline,
    Web,
    Files,
}

impl Links {
    pub(super) fn incoming(self, url: &str, board: &Board) -> Option<Link> {
        match self {
            Self::Decline => None,
            Self::Files if url.starts_with("file:") => {
                board.focused()?;
                Link::from_file_url(url).ok()
            }
            _ => Link::parse(url).ok(),
        }
    }
}

#[derive(Debug)]
pub(super) enum Decision {
    Complete(bool),
    Save {
        target: PathBuf,
        done: oneshot::Sender<Result<()>>,
    },
}

#[derive(Debug)]
pub struct OpenLink {
    pub link: Link,
    reply: Option<(oneshot::Sender<Decision>, Instant)>,
}

impl OpenLink {
    /// A local choice still requires confirmation. There is no RPC
    /// waiting for an answer and no third party to notify.
    pub fn selected(link: Link) -> Self {
        Self { link, reply: None }
    }

    pub fn active(&self) -> bool {
        self.reply
            .as_ref()
            .is_none_or(|(send, expires)| !send.is_closed() && Instant::now() < *expires)
    }
    pub fn respond(self, opened: bool) {
        if let Some((send, _)) = self.reply {
            let _ = send.send(Decision::Complete(opened && self.link.file.is_none()));
        }
    }

    /// Complete the RPC only after saving a new, private file. An ordinary
    /// hyperlink, a dismissed prompt or a stale connection cannot save.
    pub async fn save(self, target: PathBuf) -> Result<()> {
        let expired = || Error::conflict("file request expired");
        if !self.active() {
            return Err(expired());
        }
        if self.link.file.is_none() || !target.is_absolute() || target.file_name().is_none() {
            return Err(Error::bad("choose a new local file"));
        }
        let (send, _) = self.reply.ok_or_else(expired)?;
        let (done, wait) = oneshot::channel();
        send.send(Decision::Save { target, done })
            .map_err(|_| expired())?;
        wait.await.map_err(|_| expired())?
    }
}

struct Source {
    session: String,
    block: String,
    path: String,
}

pub(super) struct Pending {
    id: String,
    received: oneshot::Receiver<Decision>,
    expires: Instant,
    source: Option<Source>,
}

impl Pending {
    pub fn new(id: &str, link: Link, board: &Board) -> (Self, OpenLink) {
        let (send, received) = oneshot::channel();
        let expires = Instant::now() + Duration::from_secs(9);
        let source = link.file.as_ref().and_then(|path| {
            Some(Source {
                session: board.identity.session.clone(),
                block: board.focused()?.item.id.clone(),
                path: path.clone(),
            })
        });
        (
            Self {
                id: id.into(),
                received,
                expires,
                source,
            },
            OpenLink {
                link,
                reply: Some((send, expires)),
            },
        )
    }
    pub async fn decision(pending: &mut Option<Self>) -> Decision {
        let Some(p) = pending else {
            return std::future::pending().await;
        };
        timeout_at(p.expires, &mut p.received)
            .await
            .ok()
            .and_then(|r| r.ok())
            .unwrap_or(Decision::Complete(false))
    }
}

impl Worker {
    async fn download(&mut self, source: Option<Source>) -> Result<(String, u64)> {
        let source = source
            .filter(|s| {
                self.board.identity.session == s.session
                    && self.board.focused().is_some_and(|b| b.item.id == s.block)
            })
            .ok_or_else(|| Error::conflict("file request belongs to another pane"))?;
        let r = self
            .control
            .call(
                "com.superlogical.terminal.download_begin",
                json!({
                    "session_id":source.session,"block_id":source.block,
                    "args":{"ref":format!("download:{}", uuid::Uuid::new_v4()), "path":source.path},
                }),
            )
            .await?;
        let size = r["size"]
            .as_u64()
            .filter(|&n| n <= 64 * 1024 * 1024)
            .ok_or_else(|| Error::bad("file must be 64 MiB or smaller"))?;
        Ok((required(&r, "ticket")?.to_owned(), size))
    }

    pub(super) async fn answer(
        &mut self,
        opening: &mut Option<Pending>,
        decision: Decision,
    ) -> Result<bool> {
        let mut request = opening.take().expect("pending prompt");
        match decision {
            Decision::Complete(ok) => self.link_reply(&request.id, ok).await,
            Decision::Save { target, mut done } => {
                let (ticket, size) = match self.download(request.source.take()).await {
                    Ok(v) => v,
                    Err(error) => {
                        let _ = done.send(Err(error));
                        return self.link_reply(&request.id, false).await;
                    }
                };
                // Use a separate data stream so a large transfer cannot
                // delay input or terminal updates on the control socket.
                let route = self.control.terminal_route(&self.endpoint);
                let (send, received) = oneshot::channel();
                let expires = request.expires;
                request.received = received;
                *opening = Some(request);
                self.streams.spawn(async move {
                    let save = route.save(&ticket, Transfer::Store { target, size });
                    let result = tokio::select! {
                        _ = done.closed() => return None,
                        r = timeout_at(expires, save) => r.unwrap_or_else(|_| Err(Error::conflict("download timed out"))),
                    };
                    let ok = result.is_ok();
                    let _ = done.send(result);
                    let _ = send.send(Decision::Complete(ok));
                    None
                });
                Ok(false)
            }
        }
    }
}
