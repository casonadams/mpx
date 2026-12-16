//! Optional console entry point for the all-in-one desktop distribution.
mod native;

use nsh_core::element::{Root, provide_context};
use std::sync::Arc;

fn main() -> impl std::process::Termination {
    let mut desktop = None;
    let code = mpx::cli::main_entry_with_gui(std::env::args().collect(), |args| {
        desktop = Some(Arc::new(args));
        Ok(0)
    });
    let Some(args) = desktop else {
        std::process::exit(code);
    };
    // Root's factory runs on the NSH engine thread, before App mounts.
    // Keep account routes and positional session names out of the environment.
    let root = Root::new::<mpx_gui::App>(move || provide_context(args.clone()));
    // A login item starts an executable without arguments. It needs the
    // desktop launcher, since this executable defaults to the console.
    native::run(root, false)
}
