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
            Self::Home => "Use tmux keys or the native desktop app to share mpx sessions over SSH.",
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
      <p class="eyebrow">RUST / NATIVE SHELL / SSH</p>
      <h1>One workspace for your terminal and desktop.</h1>
      <p class="lede">Use tmux keys in the terminal or open the same panes in the native NSH app. Keep jobs running on your machine and reach remote workspaces over SSH.</p>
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
          <p>Press <kbd>Ctrl-b</kbd> then <kbd>%</kbd> to split the pane. Default splits balance rows and columns without moving manually sized dividers. Use <kbd>Ctrl-Space</kbd> or <code>:palette</code> in <code>mpx tui</code> to search by session, window or command.</p>
          <a href="{SOURCE}/KEYBINDINGS.md#shared-workspace-controls">Learn the keys</a>
        </article>
        <article class="card">
          <h3>Desktop</h3>
          <p>Click a pane to focus it. On Mac, <kbd>Cmd-Return</kbd> splits the pane and puts the cursor in the new terminal. <kbd>Cmd-K</kbd> switches sessions, <kbd>Cmd-P</kbd> jumps to a tab or pane and <kbd>Cmd-Shift-P</kbd> opens the command palette. Use <kbd>Ctrl-Shift-P</kbd> on Linux and Windows. Open <a href="{SOURCE}/DESKTOP.md#work-in-two-windows">another window</a> with <kbd>Cmd-Shift-N</kbd> on Mac or preview a link with <kbd>Cmd-Y</kbd>.</p>
          <p>Use <kbd>Cmd-.</kbd> on Mac or <kbd>Ctrl-Shift-.</kbd> on Linux and Windows to filter reports in the Activity popover without resizing your terminals. On macOS and Linux, mpx can use the host account's login shell even when <code>$SHELL</code> is unset.</p>
          <p>Tabs open at the top by default. Choose a left or right sidebar in Settings to browse grouped sessions. Run <a href="{SOURCE}/DESKTOP.md#choose-a-theme">Change theme</a> to preview the built-in walh-shell palettes or your own themes in open panes. Press <kbd>Return</kbd> to save or <kbd>Esc</kbd> to cancel.</p>
          <p>Use <a href="{SOURCE}/DESKTOP.md#themes-and-panes">Settings</a> to assign shortcuts for panes and tabs, choose fonts and cursor timing, <a href="{SOURCE}/DESKTOP.md#edit-a-theme">edit or import themes</a>, <a href="{SOURCE}/DESKTOP.md#window-materials-and-motion">adjust motion and Mac window materials</a>, <a href="{SOURCE}/DESKTOP.md#manage-the-server">manage the local server</a> and <a href="{SOURCE}/REX.md#local-agents">review coding agent setup</a>. On macOS and Linux you can also <a href="{SOURCE}/DESKTOP.md#local-terminals-and-ssh-agents">set the local shell and SSH agent</a>. Move a pane to a new tab or <a href="{SOURCE}/DESKTOP.md#insert-files-from-this-device">drop files or paste a clipboard image</a> to review an upload. Splits balance across devices and respect dividers you drag. Use the <a href="{SOURCE}/DESKTOP.md#start-at-login">tray</a> to manage startup or open a <a href="{SOURCE}/DESKTOP.md#quick-terminal">Quick Terminal</a> on a saved host. Mac users can opt in to <a href="{SOURCE}/DESKTOP.md#background-alerts">local notifications</a> for jobs that need attention.</p>
          <a href="{SOURCE}/REX.md#build-from-source">Build the desktop app</a> · <a href="{SOURCE}/KEYBINDINGS.md#native-desktop">Shortcuts</a> · <a href="{SOURCE}/desktop.png">Preview</a>
        </article>
        <article class="card">
          <h3>SSH</h3>
          <p>On macOS and Linux, plain <code>mpx</code> can open another mpx host without leaving the native terminal interface. Press <kbd>Ctrl-b</kbd>, <kbd>s</kbd>, then <kbd>Ctrl-g</kbd>. Press <kbd>a</kbd> and paste a full SSH address from <code>mpx server status</code> on the host. No remote <code>rex</code> binary is needed.</p>
          <p>Plain <code>mpx</code> starts or reuses the same server as Rex. Use <code>mpx kill-session</code> to end one session or <code>mpx server stop</code> to stop the server and its sessions. For Rex on iOS, run <code>mpx server status</code> on the host and copy a <strong>Local network</strong> or <strong>Tailscale</strong> SSH address into <strong>Add Remote Host</strong>. Keep the socket path; the same-device Unix socket does not work on a phone.</p>
          <a href="{SOURCE}/REX.md#connect-the-rex-mobile-app-over-ssh">Set up Rex mobile and check compatibility</a>
        </article>
      </div>
    </section>
    <section id="install" class="section card">
      <h2>Install mpx</h2>
      <p>Install the CLI on macOS or Linux with Homebrew. Choose the server archive for an SSH host that needs the <code>rex</code> command. The workspace archive adds a server tray with Start at Login: open <code>mpx.app</code> on Mac or <code>mpx-gui</code> on Linux and Windows. Use <code>mpx gui</code> to open the graphical workspace. The portable archive combines the CLI, server and graphical workspace in one executable. Both desktop builds require GTK 4.14+ on Linux.</p>
      <pre class="quick-install"><code>brew install casonadams/tap/mpx</code></pre>
      <p>With the workspace build, create a session and open it in the terminal. Press <kbd>Ctrl-b</kbd> then <kbd>d</kbd> to detach before running the last command.</p>
      <pre class="quick-install"><code>mpx rex new dev --window Shell
mpx block ls -s dev -w Shell -q
mpx tui -s dev
mpx gui -s dev</code></pre>
      <p>Search saved hosts without joining sessions. Open a Rex account host with <code>mpx rex tui -S build</code> or <code>mpx rex gui -S build</code>. Both honor <code>REX_SERVER</code> when you omit <code>-S</code>.</p>
      <p>For one focused local pane, <code>mpx tui</code> can let the same mpx binary on macOS or Linux handle drawing and plain typing in the server. Use <code>MPX_DAEMON_RENDER=0</code> to keep both in the client. See <a href="{SOURCE}/BENCHMARKS.md">measurements against tmux</a>.</p>
      <p>Use <code>mpx send-key -s dev -b BLOCK ctrl+l</code> to send a shortcut to one pane. Replace <code>BLOCK</code> with an ID from the listing. See <a href="{SOURCE}/REX.md#terminal-settings-and-events">key names and modifiers</a>.</p>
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
            "Desktop, TUI and SSH",
            "REX.md",
            "Build the Native Shell app, connect Rex over SSH, manage hosts, follow pane events and set up agent guides.",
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
