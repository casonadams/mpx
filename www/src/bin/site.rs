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
    fs::create_dir_all(site.join("demo"))?;
    fs::write(site.join(".nojekyll"), "")?;
    fs::write(
        site.join("css/site.css"),
        include_str!("../../css/site.css"),
    )?;
    fs::write(site.join("favicon.svg"), include_str!("../../favicon.svg"))?;
    for (file, page, body) in [
        ("index.html", Page::Home, home()),
        ("docs.html", Page::Docs, docs()),
        ("demo/index.html", Page::Demo, demo().to_owned()),
    ] {
        fs::write(site.join(file), render(page, &body))?;
    }
    Ok(())
}

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Home,
    Docs,
    Demo,
}

impl Page {
    fn title(self) -> &'static str {
        match self {
            Self::Home => "mpx | Terminal multiplexer",
            Self::Docs => "Documentation | mpx",
            Self::Demo => "Interactive demo | mpx",
        }
    }

    fn description(self) -> &'static str {
        match self {
            Self::Home => "mpx is a terminal multiplexer for panes and background tasks.",
            Self::Docs => {
                "Installation, keyboard shortcuts, configuration, and CLI reference for mpx."
            }
            Self::Demo => "Try the mpx quick start for terminal panes and background tasks.",
        }
    }
}

fn render(page: Page, body: &str) -> String {
    let base = if page == Page::Demo { "../" } else { "./" };
    let mut navigation = String::new();
    for (entry, label, route) in [
        (Page::Home, "Home", ""),
        (Page::Docs, "Documentation", "docs.html"),
        (Page::Demo, "Demo", "demo/"),
    ] {
        let current = if entry == page {
            r#" aria-current="page""#
        } else {
            ""
        };
        write!(
            navigation,
            r#"<a href="{base}{route}"{current}>{label}</a>"#
        )
        .unwrap();
    }
    format!(
        r#"<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <meta name="description" content="{description}">
  <title>{title}</title>
  <link rel="icon" type="image/svg+xml" href="{base}favicon.svg?v=2">
  <link rel="stylesheet" href="{base}css/site.css?v=2">
</head>
<body>
  <header class="site-header">
    <a class="brand" href="{base}"><img src="{base}favicon.svg?v=2" alt="">mpx</a>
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
      <p class="eyebrow">RUST / LOCAL IPC / APACHE-2.0</p>
      <h1>A terminal multiplexer for panes and background tasks.</h1>
      <p class="lede">Split your terminal with familiar tmux keys. Run builds, watchers, and other jobs in the background, and stream their output from scripts.</p>
      <div class="actions">
        <a class="button primary" href="#install">Install mpx</a>
        <a class="button" href="docs.html">Read the docs</a>
        <a class="button" href="demo/">Try the interactive demo</a>
      </div>
    </section>
    <section id="features" class="section">
      <h2>Inside an mpx session</h2>
      <div class="cards">
        <article class="card"><h3>Familiar controls</h3><p>Use a tmux-style prefix to split, zoom, or detach. Search scrollback in vi copy mode, or find commands with Ctrl-Space.</p></article>
        <article class="card"><h3>Scriptable processes</h3><p>Run a command in a PTY or with piped I/O. Send input, follow logs, or wait for exit, quiet output, or a text match.</p></article>
        <article class="card"><h3>Session recovery</h3><p>Restore windows, splits, working directories, and recent pane output. Resume rules can restart supported tools; original processes do not survive a reboot.</p></article>
      </div>
    </section>
    <section id="install" class="section card">
      <h2>Install mpx</h2>
      <p>Available on macOS, Linux, and Windows. The daemon and clients communicate locally over Unix sockets or Windows named pipes.</p>
      <pre class="quick-install"><code>brew install casonadams/tap/mpx</code></pre>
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
            "shortcuts",
            "Keyboard shortcuts",
            "KEYBINDINGS.md",
            "Key bindings, mouse controls, copy mode, and the command palette.",
        ),
        (
            "config",
            "Configuration",
            "CONFIG.md",
            "Settings for <code>config.toml</code>, including key bindings and resume rules.",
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
            "architecture",
            "Architecture",
            "ARCHITECTURE.md",
            "How the daemon manages panes, streams, and recovery.",
        ),
    ] {
        write!(body, r#"<section class="card" id="{anchor}"><h2><a href="{SOURCE}/{file}">{title}</a></h2><p>{summary}</p></section>"#).unwrap();
    }
    body.push_str("</div>");
    body
}

fn demo() -> &'static str {
    r#"<p class="eyebrow">QUICK START</p>
<h1>Try mpx</h1>
<p class="lede">Switch between a tmux-style pane session and a batch of background-task commands.</p>
<noscript><p>The interactive terminal requires JavaScript. Read the <a href="../docs.html">documentation</a> for commands and key bindings.</p></noscript>
<iframe class="terminal-frame" src="terminal/" title="mpx interactive quick start" loading="lazy"></iframe>"#
}
