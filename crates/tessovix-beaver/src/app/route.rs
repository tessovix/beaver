//! The command `beaver hook subagent-route`.

use crate::paths::data_dir;
use crate::route::{Host, run};

use super::settings_file;

fn env(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

/// `hook subagent-route`: reads the hook input on standard input and keeps a record. In on mode
/// it prints JSON that overrides the model of the subagent. Never fails.
pub fn hook() -> Option<String> {
    let now_ms = u64::try_from(jiff::Timestamp::now().as_millisecond()).ok()?;
    let host = Host {
        settings_file: settings_file().ok(),
        data_dir: data_dir(),
        now_ms,
        env: &env,
    };
    run(std::io::stdin(), &host).output
}
