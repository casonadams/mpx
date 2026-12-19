# Installation Guide

`mpx` is distributed as precompiled native binaries for macOS (Apple Silicon & Intel), Linux (x86_64 & aarch64), and Windows (x86_64), as well as via package managers and Cargo.

---

<a name="native-desktop-and-ssh-server"></a>

## Choose a release archive

[Package managers](#package-managers) install the CLI. To add the tray or the optional `rex` command, download the appropriate [release asset](https://github.com/casonadams/mpx/releases) or [build from source](REX.md#build-from-source). Published builds may lag this checkout.

Verify the download against the release's `SHA256SUMS` and unpack the archive into a separate directory.

| Archive | Contents | Platforms |
| --- | --- | --- |
| `mpx-<version>-<target>` | `mpx` for the CLI, terminal and server | macOS, Linux, Windows |
| `mpx-server-<version>-<target>` | `mpx` and the `rex` command used by SSH clients | macOS, Linux |
| `mpx-workspace-<version>-<target>` | `mpx`, `rex` and the server tray (`mpx.app` on macOS, `mpx-gui` on Linux and Windows) | macOS, Linux, Windows |

Use `.tar.gz` on macOS and Linux or `.zip` on Windows. The CLI and server archives work on headless systems. On Linux, GTK 4.14 or newer is required for the tray.

For the [server tray and Start at Login](DESKTOP.md#start-at-login), use the workspace archive. Open `mpx.app` on macOS or `mpx-gui` on Linux and Windows. The tray can start its server without a separate `mpx` on PATH.

On Linux, check `uname -m` on the host to choose `aarch64` or `x86_64`. Both GNU/Linux builds use glibc.

For [Rex on iOS](REX.md#connect-the-rex-mobile-app-over-ssh), start mpx and copy the full SSH address from `mpx server status`. The socket path selects the running server. Only put the bundled `rex` command on the SSH login's PATH if you want connections without a socket path to find mpx by default. Keep any existing Rex installation intact.

## Package Managers

### macOS & Linux (Homebrew)

```bash
brew install casonadams/tap/mpx
```

### Debian, Ubuntu, Fedora and RHEL

Download the matching `.deb` or `.rpm` from the [GitHub release](https://github.com/casonadams/mpx/releases) and verify it against `SHA256SUMS`. Install the downloaded file with `sudo apt install ./<filename>.deb` or `sudo dnf install ./<filename>.rpm`.

---

## Rust / Cargo

### Prebuilt Binary via `cargo-binstall`

```bash
cargo binstall mpx
```

### Build from Source via `cargo install`

```bash
cargo install mpx
```

---

## GitHub Releases (Direct Downloads)

Find your target in the table, then [choose an archive](#choose-a-release-archive). The filename uses the version number without the tag's leading `v`. For example, the Linux x86-64 server archive is named `mpx-server-<version>-x86_64-unknown-linux-gnu.tar.gz`.

| Platform | Target | File formats |
| --- | --- | --- |
| macOS (Apple Silicon) | `aarch64-apple-darwin` | `.tar.gz` |
| macOS (Intel) | `x86_64-apple-darwin` | `.tar.gz` |
| Linux (x86-64) | `x86_64-unknown-linux-gnu` | `.tar.gz`, CLI packages in `.deb` and `.rpm` |
| Linux (ARM64) | `aarch64-unknown-linux-gnu` | `.tar.gz`, CLI packages in `.deb` and `.rpm` |
| Windows (x64) | `x86_64-pc-windows-msvc` | `.zip` |

---

## Building Locally from Git

The CLI and server require Rust 1.95 or later (`cargo` and `rustc`). For the [tray](REX.md#build-from-source), use Rust 1.97 or later.

```bash
git clone https://github.com/casonadams/mpx.git
cd mpx
cargo build --release
./target/release/mpx --version
```
