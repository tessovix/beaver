//! The platforms of the catalog that Beaver did not check. The addresses come from the source of
//! freellmapi (MIT), commit `2ef10455e67004ab98c241b122ec4de6f28b84f5`.

use super::{Row, Training};
use crate::providers::MessagesAuth;

/// The note of each row here.
pub const NOTE: &str =
    "Beaver did not check the privacy terms. The provider can keep or train on your prompts.";

/// A row with no checked label. All these platforms get the key as a bearer token.
const fn unchecked(
    platform: &'static str,
    name: &'static str,
    base_url: &'static str,
    key_url: &'static str,
) -> Row {
    Row {
        platform,
        name,
        base_url,
        key_url: Some(key_url),
        messages_auth: MessagesAuth::Bearer,
        training: Training::Unknown,
        retention: None,
        source: None,
        checked: None,
        note: Some(NOTE),
    }
}

/// The platforms with an OpenAI-compatible API below `/v1` that Beaver did not check.
pub const UNCHECKED: [Row; 30] = [
    unchecked(
        "agnes",
        "Agnes AI",
        "https://apihub.agnes-ai.com",
        "https://platform.agnes-ai.com",
    ),
    unchecked(
        "aion",
        "Aion Labs",
        "https://api.aionlabs.ai",
        "https://www.aionlabs.ai",
    ),
    unchecked(
        "bazaarlink",
        "BazaarLink",
        "https://bazaarlink.ai/api",
        "https://bazaarlink.ai",
    ),
    unchecked(
        "blaze",
        "BlazeAPI",
        "https://api.blazeapi.org/paid",
        "https://blazeapi.org/dashboard",
    ),
    unchecked(
        "blockrun",
        "BlockRun",
        "https://api.blockrun.ai",
        "https://user.blockrun.ai/dashboard/keys",
    ),
    unchecked("clod", "CLōD", "https://api.clod.io", "https://app.clod.io"),
    unchecked(
        "dreamprompting",
        "DreamPrompting",
        "https://dreamprompting.com/api",
        "https://dreamprompting.com",
    ),
    unchecked(
        "electronhub",
        "ElectronHub",
        "https://api.electronhub.ai",
        "https://app.electronhub.ai",
    ),
    unchecked(
        "gizmo",
        "Gizmo",
        "https://api.gizmoplatforms.com/api",
        "https://gizmoplatforms.com/developers",
    ),
    unchecked(
        "inferbase",
        "Inferbase",
        "https://api.inferbase.ai",
        "https://inferbase.ai",
    ),
    unchecked("kenari", "Kenari", "https://kenari.id", "https://kenari.id"),
    unchecked(
        "kilo",
        "Kilo Gateway",
        "https://api.kilo.ai/api/gateway",
        "https://app.kilo.ai",
    ),
    unchecked(
        "kiosapi",
        "KiosAPI",
        "https://api.kiosapi.id",
        "https://kiosapi.id/dashboard/keys",
    ),
    unchecked("llmtr", "LLMTR", "https://llmtr.com", "https://llmtr.com"),
    unchecked(
        "logfare",
        "Logfare",
        "https://logfare.ai",
        "https://logfare.ai",
    ),
    unchecked(
        "modelscope",
        "ModelScope",
        "https://api-inference.modelscope.cn",
        "https://modelscope.cn/my/myaccesstoken",
    ),
    unchecked(
        "moondream",
        "Moondream",
        "https://api.moondream.ai",
        "https://moondream.ai/c/cloud/api-keys",
    ),
    unchecked(
        "nabh",
        "nabh.cloud",
        "https://api.nabh.cloud",
        "https://app.nabh.cloud",
    ),
    unchecked(
        "novai",
        "NovAI",
        "https://aiapi-pro.com",
        "https://aiapi-pro.com",
    ),
    unchecked(
        "plugsky",
        "Plugsky",
        "https://plugsky.com",
        "https://plugsky.com/dashboard",
    ),
    unchecked(
        "radeon",
        "AMD Radeon Cloud",
        "https://developer.amd.com.cn/radeon/api",
        "https://developer.amd.com.cn/radeon/tokenfactory",
    ),
    unchecked(
        "requesty",
        "Requesty",
        "https://router.requesty.ai",
        "https://www.requesty.ai",
    ),
    unchecked(
        "router9",
        "Router9",
        "https://api.router9.com",
        "https://www.router9.com",
    ),
    unchecked(
        "routeway",
        "Routeway",
        "https://api.routeway.ai",
        "https://routeway.ai",
    ),
    unchecked(
        "sealion",
        "SEA-LION",
        "https://api.sea-lion.ai",
        "https://sea-lion.ai",
    ),
    unchecked(
        "septor",
        "Septor Labs",
        "https://api.septorlabs.com",
        "https://septorlabs.com/dashboard",
    ),
    unchecked(
        "simplellm",
        "SimpleLLM",
        "https://api.simplellm.eu",
        "https://app.simplellm.eu",
    ),
    unchecked(
        "typhoon",
        "Typhoon",
        "https://api.opentyphoon.ai",
        "https://playground.opentyphoon.ai",
    ),
    unchecked(
        "unorouter",
        "UnoRouter",
        "https://api.unorouter.com",
        "https://unorouter.com",
    ),
    unchecked(
        "waterfall",
        "Waterfall",
        "https://api.getwaterfall.org",
        "https://getwaterfall.org",
    ),
];
