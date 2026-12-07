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
    mod pacing;
    mod panes;
    mod plan;
    mod prompt;
    mod renumber;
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
