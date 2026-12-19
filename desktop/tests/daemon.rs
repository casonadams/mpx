mod daemon {
    #[cfg(unix)]
    mod sessions;
    mod tray;
    use mpx::rex::remote::Endpoint;
    use nsh_core::prelude::*;
    use nsh_engine::EngineConfig;
    use nsh_testing::Headless;
    #[cfg(unix)]
    use std::path::Path;
    use std::time::Duration;
    const WAIT: Duration = Duration::from_millis(160);
}
