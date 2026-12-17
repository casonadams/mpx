mod rex {
    mod agents;
    mod cli;
    mod copy;
    mod data;
    mod format;
    mod help;
    mod input;
    mod layout;
    mod ownership;
    mod palette;
    mod peers;
    mod ports;
    #[cfg(unix)]
    mod procfs;
    mod program;
    mod prompt;
    mod resume;
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    mod runtime;
    mod script;
    mod snapshot;
    mod targets;
    mod workspace;
}
