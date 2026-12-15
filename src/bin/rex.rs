//! Opt-in executable for SSH hosts that require the command name `rex`.
fn main() {
    std::process::exit(mpx::cli::main_entry(std::env::args().collect()));
}
