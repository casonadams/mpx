# Installation Guide

`mpx` is distributed as precompiled native binaries for macOS (Apple Silicon & Intel), Linux (x86_64 & aarch64), and Windows (x86_64), as well as via package managers and Cargo.

---

## Native desktop and SSH server

The [source build guide](REX.md#build-from-source) covers the NSH desktop app, the headless server and the optional `rex` command for SSH logins. The package manager commands below install the published CLI. New features in this checkout may be ahead of those packages.

Choose an archive from a release that includes the shared workspace. Verify its checksum against `SHA256SUMS` and unpack it into a separate directory.

| Archive | Contents | Platforms |
| --- | --- | --- |
| `mpx-<version>-<target>` | `mpx` for the CLI, TUI and server | macOS, Linux, Windows |
| `mpx-server-<version>-<target>` | `mpx` and the `rex` command used by SSH clients | macOS, Linux |
| `mpx-workspace-<version>-<target>` | `mpx`, `rex` and the NSH desktop app `mpx-gui` | macOS, Linux, Windows |
| `mpx-portable-<version>-<target>` | A single `mpx` with the desktop, CLI, TUI and server | macOS, Linux, Windows |

Use `.tar.gz` on macOS and Linux or `.zip` on Windows. Keep the workspace archive's `mpx` and `mpx-gui` together. The portable build runs `mpx gui` directly. On Linux, GTK 4.14 or newer is required for `mpx-gui` and for every invocation of the portable build. The CLI and server archives work on headless systems.

For the [server tray and Start at Login](DESKTOP.md#start-at-login), use the workspace archive. Open `mpx.app` on macOS or `mpx-gui` on Linux and Windows without arguments. Keep the app with the archive's `mpx-gui` link or move it to `/Applications`, where `mpx gui` can find it to open a graphical workspace. The portable executable starts in command-line mode when invoked without arguments. It does not install a separate `rex` command for SSH.

On Linux, check `uname -m` on the host to choose `aarch64` or `x86_64`. Both GNU/Linux builds use glibc.

For [Rex on iOS](REX.md#connect-the-rex-mobile-app-over-ssh), start mpx and copy the full SSH address from `mpx server status` or **Connect phone**. The socket path selects the running server. Only put the bundled `rex` command on the SSH login's PATH if you want connections without a socket path to find mpx by default. Keep any existing Rex installation intact.

## Package Managers

### macOS & Linux (Homebrew)

```bash
brew install casonadams/tap/mpx
```

### Ubuntu & Debian (APT Repository)

```bash
# Add repository and trusted keyring
echo "deb [trusted=yes] https://casonadams.github.io/homebrew-tap/apt stable main" | sudo tee /etc/apt/sources.list.d/casonadams.list
sudo apt update
sudo apt install mpx
```

### Fedora, RHEL & CentOS (DNF / RPM Repository)

```bash
curl -fsSL https://casonadams.github.io/homebrew-tap/rpm/casonadams.repo | sudo tee /etc/yum.repos.d/casonadams.repo
sudo dnf install mpx
```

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

Find your target in the table, then choose an [archive](#native-desktop-and-ssh-server) from the [GitHub release](https://github.com/casonadams/mpx/releases). The filename uses the version number without the tag’s leading `v`. For example, the Linux x86-64 server archive is named `mpx-server-<version>-x86_64-unknown-linux-gnu.tar.gz`.

| Platform | Target | File formats |
| --- | --- | --- |
| macOS (Apple Silicon) | `aarch64-apple-darwin` | `.tar.gz` |
| macOS (Intel) | `x86_64-apple-darwin` | `.tar.gz` |
| Linux (x86-64) | `x86_64-unknown-linux-gnu` | `.tar.gz`, CLI packages in `.deb` and `.rpm` |
| Linux (ARM64) | `aarch64-unknown-linux-gnu` | `.tar.gz`, CLI packages in `.deb` and `.rpm` |
| Windows (x64) | `x86_64-pc-windows-msvc` | `.zip` |

---

## Building Locally from Git

The CLI and server require Rust 1.95 or later (`cargo` and `rustc`). For the [NSH desktop](REX.md#build-from-source), use Rust 1.97 or later.

```bash
git clone https://github.com/casonadams/mpx.git
cd mpx
cargo build --release
./target/release/mpx --version
```
