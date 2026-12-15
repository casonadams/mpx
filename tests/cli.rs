mod cli {
    #[cfg(unix)]
    mod attach;
    mod buffers;
    mod clients;
    mod definition;
    #[cfg(unix)]
    mod e2e;
    mod entry;
    mod fixture;
    mod if_shell;
    #[cfg(unix)]
    mod incompatible;
    #[cfg(unix)]
    mod interoperability;
    mod nodes;
    mod panic_log;
    mod render;
    mod resolve;
    #[cfg(unix)]
    mod rex;
    #[cfg(unix)]
    mod service;
    #[cfg(unix)]
    mod terminfo;
    mod windows;
}
