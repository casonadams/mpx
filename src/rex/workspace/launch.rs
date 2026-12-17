//! Shared target selection before either UI opens its first stream.
use super::{Endpoint, Result, cli};
use crate::rex::hosts::{Profile, Profiles};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    pub local: Endpoint,
    pub host: String,
    pub session: Option<String>,
    pub autostart: bool,
}

impl Launch {
    pub fn from_args(args: &cli::Args, profiles: &mut Profiles) -> Result<Self> {
        let mut launch = Self::new(
            args,
            cli::default_endpoint(&crate::ipc::socket_dir()),
            args.server_override().as_deref(),
            std::env::var("REX_AUTOSTART").as_deref() != Ok("0"),
        )?;
        launch.use_account(profiles, args)?;
        Ok(launch)
    }

    /// Keep a named account route for this launch only. The slash
    /// distinguishes it from any editable device label, even after a save.
    pub fn use_account(&mut self, profiles: &mut Profiles, args: &cli::Args) -> Result<()> {
        let endpoints = &args.account;
        if endpoints.is_empty() || self.resolve(profiles, &self.host).is_ok() {
            return Ok(());
        }
        if endpoints.len() > 32
            || self.host.trim().is_empty()
            || self.host.chars().count() > 64
            || self.host.contains(char::is_control)
            || Endpoint::direct(&self.host)?.is_some()
        {
            return Err(super::Error::bad("invalid account host"));
        }
        self.host = format!("Rex / {}", self.host);
        profiles.account = Some(Profile {
            label: self.host.clone(),
            endpoints: endpoints.iter().map(Endpoint::uri).collect(),
            icon: String::new(),
        });
        Ok(())
    }

    /// A local socket override can stand in for the local server. A remote
    /// override is an initial selection, never a replacement for Local.
    pub fn new(
        args: &cli::Args,
        mut local: Endpoint,
        fallback: Option<&str>,
        start: bool,
    ) -> Result<Self> {
        let mut host = args.get("server").unwrap_or("Local");
        if args.get("server").is_none()
            && let Some(s) = fallback
        {
            if let Some(ep @ Endpoint::Local(_)) = Endpoint::direct(s)? {
                local = ep;
            } else {
                host = s;
            }
        }
        let session = args
            .get("session")
            .map(str::to_owned)
            .or_else(|| args.words.get(1).cloned());
        let autostart = args.get("autostart").map_or(start, |v| v != "false");
        Ok(Self {
            local,
            host: host.into(),
            session,
            autostart,
        })
    }

    /// Resolve names without probing any endpoint. Always use the saved
    /// spelling for subsequent selection and identity checks.
    pub fn resolve(&self, profiles: &Profiles, host: &str) -> Result<(String, Vec<Endpoint>)> {
        if host.eq_ignore_ascii_case("local") {
            return Ok(("Local".into(), vec![self.local.clone()]));
        }
        if let Some(ep) = Endpoint::direct(host)? {
            return Ok((ep.uri(), vec![ep]));
        }
        let name = profiles.get(host)?.label.clone();
        Ok((name, profiles.endpoints(host)?))
    }
}

/// A read-only lookup. There is no attachment, data ticket or input queue.
#[derive(Clone, Debug, PartialEq)]
pub struct Listing {
    pub host: String,
    pub result: std::result::Result<super::Board, String>,
}

impl Launch {
    /// Explicitly search Local and saved hosts. Keep the current view
    /// immediately available. Dropping the receiver cancels open probes.
    pub fn discover(
        &self,
        profiles: Profiles,
        current: Option<(String, super::Board)>,
    ) -> tokio::sync::mpsc::Receiver<Listing> {
        self.discover_with_agent(profiles, current, None)
    }

    pub fn discover_with_agent(
        &self,
        profiles: Profiles,
        current: Option<(String, super::Board)>,
        agent: Option<crate::rex::remote::AgentSocket>,
    ) -> tokio::sync::mpsc::Receiver<Listing> {
        use futures_util::{StreamExt, stream};
        let launch = self.clone();
        let (send, recv) = tokio::sync::mpsc::channel(4);
        tokio::spawn(async move {
            let mut targets = vec!["Local".to_owned()];
            targets.extend(profiles.available().map(|p| p.label.clone()));
            if let Some((host, board)) = current {
                targets.retain(|name| name != &host);
                if send
                    .send(Listing {
                        host,
                        result: Ok(board),
                    })
                    .await
                    .is_err()
                {
                    return;
                }
            }
            let mut checks = stream::iter(targets)
                .map(|host| {
                    let endpoints = launch.resolve(&profiles, &host).map(|(_, mut endpoints)| {
                        if let Some(agent) = &agent {
                            agent.apply(&mut endpoints);
                        }
                        endpoints
                    });
                    Listing::check(host, endpoints)
                })
                .buffer_unordered(4);
            loop {
                tokio::select! {
                    biased;
                    _ = send.closed() => break,
                    result = checks.next() => {
                        let Some(list) = result else {break};
                        if send.send(list).await.is_err() {
                            break;
                        }
                    }
                }
            }
        });
        recv
    }
}

impl Listing {
    pub(in crate::rex) async fn check(host: String, endpoints: Result<Vec<Endpoint>>) -> Self {
        let result = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            Self::list_host(endpoints),
        )
        .await
        .map_err(|_| "connection timed out".to_owned())
        .and_then(|r| r.map_err(|e| super::diagnostic(&e)));
        Self { host, result }
    }

    async fn list_host(endpoints: Result<Vec<Endpoint>>) -> Result<super::Board> {
        let endpoints = endpoints?;
        let (mut control, _) = cli::open(&cli::Args::default(), &endpoints, "cli", false).await?;
        let listing = async {
            let status = control.call("server.status", serde_json::json!({})).await?;
            let sessions = control.call("session.list", serde_json::json!({})).await?;
            super::Board::listing(&status, &sessions)
        }
        .await;
        control.close().await;
        listing
    }
}
