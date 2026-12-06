mod terminal;

use nsh_base::theme;
use nsh_core::prelude::*;

const MONO: &str = "ui-monospace, Menlo, Consolas, monospace";

#[native_module("mpx-www/app")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}

#[component]
pub fn App() -> impl IntoElement {
    scroll()
        .flex_1()
        .bg(move || theme().card)
        .child(terminal::demo())
}
