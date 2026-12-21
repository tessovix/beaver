//! The command `beaver hook subagent-route`.

use crate::paths::data_dir;
use crate::route::{Host, run};

use super::settings_file;

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

/// `hook subagent-route`: reads the hook input on standard input and keeps a record. In mode `on`
/// it can print one JSON object. It never fails: a failed hook shows an error to the user.
pub fn hook() {
    let Some(now_ms) = u64::try_from(jiff::Timestamp::now().as_millisecond()).ok() else {
        return;
    };
    let host = Host {
        settings_file: settings_file().ok(),
        data_dir: data_dir(),
        now_ms,
        env: &env,
    };
    run(std::io::stdin(), std::io::stdout(), &host);
}
