use std::{env, fmt::Write as _, fs, io, path::Path};

const GITHUB: &str = "https://github.com/casonadams/mpx";
const SOURCE: &str = "https://github.com/casonadams/mpx/blob/main/docs";

fn main() -> io::Result<()> {
    let destination = env::args_os().nth(1).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "usage: site <output-directory>",
        )
    })?;
    let site = Path::new(&destination);
    fs::create_dir_all(site.join("css"))?;
    fs::write(site.join(".nojekyll"), "")?;
    fs::write(
        site.join("css/site.css"),
        include_str!("../../css/site.css"),
    )?;
    fs::write(site.join("favicon.svg"), include_str!("../../favicon.svg"))?;
    for (file, page, body) in [
        ("index.html", Page::Home, home()),
        ("docs.html", Page::Docs, docs()),
    ] {
        fs::write(site.join(file), render(page, &body))?;
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Home,
    Docs,
}

impl Page {
    fn title(self) -> &'static str {
        match self {
            Self::Home => "mpx | Terminal multiplexer",
            Self::Docs => "Documentation | mpx",
        }
    }

    fn description(self) -> &'static str {
        match self {
            Self::Home => "Use tmux keys and share mpx sessions with Rex over SSH.",
            Self::Docs => {
                "Installation, keyboard shortcuts, configuration, and CLI reference for mpx."
            }
        }
    }
}

fn render(page: Page, body: &str) -> String {
    let mut navigation = String::new();
    for (entry, label, route) in [
        (Page::Home, "Home", ""),
        (Page::Docs, "Documentation", "docs.html"),
    ] {
        let current = if entry == page {
            r#" aria-current="page""#
        } else {
            ""
        };
        write!(navigation, r#"<a href="./{route}"{current}>{label}</a>"#).unwrap();
    }
    format!(
        r#"<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <meta name="description" content="{description}">
  <title>{title}</title>
  <link rel="icon" type="image/svg+xml" href="./favicon.svg?v=2">
  <link rel="stylesheet" href="./css/site.css?v=3">
</head>
<body>
  <header class="site-header">
    <a class="brand" href="./"><img src="./favicon.svg?v=2" alt="">mpx</a>
    <nav aria-label="Main navigation">{navigation}<a href="{GITHUB}">GitHub</a></nav>
  </header>
  <main>{body}</main>
  <footer>mpx / Open source under Apache-2.0</footer>
</body>
</html>
"#,
        title = page.title(),
        description = page.description()
    )
}

fn home() -> String {
    format!(
        r##"
    <section>
      <p class="eyebrow">RUST / TERMINAL / SSH</p>
      <h1>One workspace for your terminal and Rex.</h1>
      <p class="lede">Use tmux keys in the terminal, keep jobs running on your machine, and reach the same sessions from Rex over SSH.</p>
      <div class="actions">
        <a class="button primary" href="#install">Install mpx</a>
        <a class="button" href="{SOURCE}/REX.md">Connect with Rex</a>
        <a class="button" href="docs.html">Read the docs</a>
      </div>
    </section>
    <section id="features" class="section">
      <h2>Pick up where you left off</h2>
      <div class="cards">
        <article class="card">
          <h3>Terminal</h3>
          <p>Press <kbd>Ctrl-b</kbd> then <kbd>%</kbd> to split a pane. Use <kbd>Ctrl-Space</kbd> or <code>:palette</code> to search sessions and commands.</p>
          <a href="{SOURCE}/KEYBINDINGS.md">Learn the keys</a>
        </article>
        <article class="card">
          <h3>Server tray</h3>
          <p>Start, stop and restart the local server, copy its address, or enable Start at Login from the tray.</p>
          <a href="{SOURCE}/DESKTOP.md">Manage the server</a>
        </article>
        <article class="card">
          <h3>SSH and Rex</h3>
          <p>On macOS and Linux, open <code>mpx</code>, press <kbd>Ctrl-b</kbd>, <kbd>s</kbd>, then <kbd>Ctrl-g</kbd>, and add the full SSH address from <code>mpx server status</code> on the host. Use the same address in Rex on iOS.</p>
          <a href="{SOURCE}/REX.md#connect-the-rex-mobile-app-over-ssh">Set up Rex mobile</a>
        </article>
      </div>
    </section>
    <section id="install" class="section card">
      <h2>Install mpx</h2>
      <p>Install the CLI on macOS or Linux with Homebrew. The workspace archive adds the server tray: open <code>mpx.app</code> on Mac or <code>mpx-gui</code> on Linux and Windows. The tray requires GTK 4.14+ on Linux.</p>
      <pre class="quick-install"><code>brew install casonadams/tap/mpx
mpx</code></pre>
      <p>Press <kbd>Ctrl-b</kbd> then <kbd>d</kbd> to detach. Choose the server archive for an SSH host that needs the optional <code>rex</code> command.</p>
      <div class="actions">
        <a class="button primary" href="{SOURCE}/INSTALL.md">Installation guide</a>
        <a class="button" href="{GITHUB}/releases/latest">Download a release</a>
      </div>
    </section>
"##
    )
}

fn docs() -> String {
    let mut body = String::from(
        r#"<p class="eyebrow">REFERENCE</p>
<h1>mpx documentation</h1>
<p class="lede">Install mpx, learn the keys, and look up options in the reference kept with the source.</p>
<div class="cards section">"#,
    );
    for (anchor, title, file, summary) in [
        (
            "install",
            "Installation",
            "INSTALL.md",
            "Install mpx on macOS, Linux, or Windows.",
        ),
        (
            "rex",
            "Tray, terminal and SSH",
            "REX.md",
            "Build the tray, connect Rex over SSH, manage hosts, follow pane events and set up agent guides.",
        ),
        (
            "shortcuts",
            "Keyboard shortcuts",
            "KEYBINDINGS.md",
            "Resize and move panes, search scrollback and use the command palette. In a server picker, Enter submits your choice and Esc cancels.",
        ),
        (
            "config",
            "Configuration",
            "CONFIG.md",
            "Configure keys and rendering, declare Rex hosts, choose which programs can resume and share Lua actions and prompts between both clients.",
        ),
        (
            "restore",
            "Session restore",
            "CLI.md#session-restore",
            "Recover a session and restart supported tools after a crash or reboot.",
        ),
        (
            "cli",
            "CLI reference",
            "CLI.md",
            "Commands, automation, and differences from tmux.",
        ),
        (
            "benchmarks",
            "Performance",
            "BENCHMARKS.md",
            "Compare startup, typing latency, log rendering, memory use and PTY throughput with tmux.",
        ),
        (
            "architecture",
            "Architecture",
            "ARCHITECTURE.md",
            "How the daemon manages panes, streams, recovery and local rendering.",
        ),
    ] {
        write!(body, r#"<section class="card" id="{anchor}"><h2><a href="{SOURCE}/{file}">{title}</a></h2><p>{summary}</p></section>"#).unwrap();
    }
    body.push_str("</div>");
    body
}
