use super::Endpoint;
use std::net::IpAddr;

pub struct ConnectionAddress {
    pub label: &'static str,
    pub uri: String,
}

impl Endpoint {
    pub fn connection_addresses(&self, login: &str, tailnet: &[IpAddr]) -> Vec<ConnectionAddress> {
        if !matches!(self, Self::Local(_)) {
            return Vec::new();
        }
        let mut addresses = vec![ConnectionAddress {
            label: "This device only",
            uri: self.uri(),
        }];
        let mut add_ssh = |label, login: &str| {
            if let Ok(uri) = self.phone_address(login)
                && !addresses.iter().any(|address| address.uri == uri)
            {
                addresses.push(ConnectionAddress { label, uri });
            }
        };
        add_ssh("Local network (SSH)", login);
        let user = login.split_once('@').map_or("", |(user, _)| user);
        for (ipv4, label) in [
            (true, "Tailscale IPv4 (SSH)"),
            (false, "Tailscale IPv6 (SSH)"),
        ] {
            let Some(ip) = tailnet.iter().find(|ip| ip.is_ipv4() == ipv4) else {
                continue;
            };
            let host = match ip {
                IpAddr::V4(ip) => ip.to_string(),
                IpAddr::V6(ip) => format!("[{ip}]"),
            };
            let authority = if user.is_empty() {
                host
            } else {
                format!("{user}@{host}")
            };
            add_ssh(label, &authority);
        }
        addresses
    }
}

#[cfg(unix)]
pub async fn tailscale_ips() -> Vec<IpAddr> {
    use std::{io::ErrorKind, process::Stdio, time::Duration};
    use tokio::{process::Command, time::timeout};

    let command = |program: &str| {
        let mut cmd = Command::new(program);
        cmd.arg("ip")
            .env("TAILSCALE_BE_CLI", "1")
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        cmd
    };
    let result = timeout(Duration::from_millis(750), async {
        match command("tailscale").output().await {
            Err(e) if cfg!(target_os = "macos") && e.kind() == ErrorKind::NotFound => {
                command("/Applications/Tailscale.app/Contents/MacOS/Tailscale")
                    .output()
                    .await
            }
            result => result,
        }
    })
    .await;
    match result {
        Ok(Ok(output)) if output.status.success() => String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter_map(|line| line.trim().parse().ok())
            .collect(),
        _ => Vec::new(),
    }
}
