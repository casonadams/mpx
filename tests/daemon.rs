mod daemon {
    mod basics;
    mod capture;
    mod channels;
    mod clients;
    mod config_policy;
    mod cursor;
    #[cfg(unix)]
    mod direct_render;
    mod env;
    mod environment;
    mod exit_drain;
    mod hooks;
    mod idempotency;
    mod idempotent;
    mod input;
    mod layout;
    mod lifecycle;
    mod links;
    mod logs;
    mod moves;
    #[cfg(unix)]
    mod ordered;
    mod pacing;
    mod panes;
    mod plan;
    mod prompt;
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    mod pty;
    mod renumber;
    #[cfg(unix)]
    mod rex;
    mod rotate;
    mod scrollback;
    mod snapshot;
    mod state;
    mod stream;
    mod support;
    mod task_node;
    mod wait;
    mod zoom;
}
