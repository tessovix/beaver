//! The providers that the web page suggests. Keep each preset address here only.
//!
//! **NOTE:** The project lead checked both base addresses and their routes on 2026-12-01.

use serde::Serialize;

use super::MessagesAuth;

/// A provider that the page can fill in.
#[derive(Debug, Serialize)]
pub struct Preset {
    /// The name that the page shows.
    pub name: &'static str,
    /// The base address, without `/v1`.
    pub base_url: &'static str,
    /// How the Messages API gets the key.
    pub messages_auth: MessagesAuth,
}

/// The presets. The page also has a custom address.
pub const PRESETS: [Preset; 2] = [
    Preset {
        name: "xKiro",
        base_url: "https://api.xkiro.com",
        messages_auth: MessagesAuth::XApiKey,
    },
    Preset {
        name: "OpenRouter",
        base_url: "https://openrouter.ai/api",
        messages_auth: MessagesAuth::Bearer,
    },
];
