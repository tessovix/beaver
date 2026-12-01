//! The platforms of the catalog that Beaver suggests, with the facts that Beaver checked. Keep
//! each address and each label here only.
//!
//! **NOTE:** A label `Yes` or `No` needs an official source and the date of the check.

use serde::Serialize;

use super::{Catalog, Model};
use crate::providers::MessagesAuth;

#[cfg(test)]
mod tests;

/// Does the provider train a model on the data of the user? The order is the order on the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Training {
    /// An official source says that it does not.
    No,
    /// Not checked. It counts as unfavorable.
    Unknown,
    /// An official source says that it does.
    Yes,
}

/// One platform that Beaver suggests.
#[derive(Debug, Serialize)]
pub struct Row {
    /// The platform id of the catalog.
    pub platform: &'static str,
    /// The name that the page shows.
    pub name: &'static str,
    /// The base address, without `/v1`, in its saved form.
    pub base_url: &'static str,
    /// How the Messages API gets the key.
    pub messages_auth: MessagesAuth,
    /// The training label.
    pub training: Training,
    /// How long the provider keeps the data. `None`: not known.
    pub retention: Option<&'static str>,
    /// The official page of the labels.
    pub source: Option<&'static str>,
    /// The date of the check, as `YYYY-MM-DD`.
    pub checked: Option<&'static str>,
    /// A short text that the user must know.
    pub note: Option<&'static str>,
}

/// The suggested platforms. Google and Zhipu are not here: their APIs are not below `/v1`.
pub const ROWS: [Row; 8] = [
    Row {
        platform: "cloudflare",
        name: "Cloudflare Workers AI",
        base_url: "https://api.cloudflare.com/client/v4/accounts/ACCOUNT_ID/ai",
        messages_auth: MessagesAuth::Bearer,
        training: Training::No,
        retention: Some("No retention after the request, with limited exceptions."),
        source: Some("https://developers.cloudflare.com/workers-ai/platform/data-usage/"),
        checked: Some("2026-12-01"),
        note: Some("Replace ACCOUNT_ID with your account id."),
    },
    Row {
        platform: "ovh",
        name: "OVHcloud AI Endpoints",
        base_url: "https://oai.endpoints.kepler.ai.cloud.ovh.net",
        messages_auth: MessagesAuth::Bearer,
        training: Training::Unknown,
        retention: Some(
            "The provider says: data is not stored or shared during or after model use.",
        ),
        source: Some(
            "https://docs.ovhcloud.com/en/guides/public-cloud/ai-machine-learning/ai-endpoints-capabilities",
        ),
        checked: Some("2026-12-01"),
        note: None,
    },
    Row {
        platform: "groq",
        name: "Groq",
        base_url: "https://api.groq.com/openai",
        messages_auth: MessagesAuth::Bearer,
        training: Training::Unknown,
        retention: Some("No retention by default. Abuse and reliability logs: up to 30 days."),
        source: Some("https://console.groq.com/docs/your-data"),
        checked: Some("2026-12-01"),
        note: None,
    },
    Row {
        platform: "openrouter",
        name: "OpenRouter",
        base_url: "https://openrouter.ai/api",
        messages_auth: MessagesAuth::Bearer,
        training: Training::Unknown,
        retention: None,
        source: Some("https://openrouter.ai/docs/guides/privacy/provider-logging"),
        checked: Some("2026-12-01"),
        note: Some("The model provider decides. Some can train on prompts."),
    },
    Row {
        platform: "mistral",
        name: "Mistral",
        base_url: "https://api.mistral.ai",
        messages_auth: MessagesAuth::Bearer,
        training: Training::Yes,
        retention: None,
        source: Some(
            "https://help.mistral.ai/en/articles/347617-do-you-use-my-user-data-to-train-your-artificial-intelligence-models",
        ),
        checked: Some("2026-12-01"),
        note: Some("The free mode trains by default. You can turn this off in the account."),
    },
    Row {
        platform: "cohere",
        name: "Cohere",
        base_url: "https://api.cohere.ai/compatibility",
        messages_auth: MessagesAuth::Bearer,
        training: Training::Yes,
        retention: None,
        source: Some("https://cohere.com/privacy"),
        checked: Some("2026-12-01"),
        note: Some("Applies to trial keys."),
    },
    Row {
        platform: "nvidia",
        name: "NVIDIA NIM",
        base_url: "https://integrate.api.nvidia.com",
        messages_auth: MessagesAuth::Bearer,
        training: Training::Yes,
        retention: None,
        source: Some(
            "https://assets.ngc.nvidia.com/products/api-catalog/legal/NVIDIA%20API%20Trial%20Terms%20of%20Service.pdf",
        ),
        checked: Some("2026-12-01"),
        note: Some("Trial terms."),
    },
    Row {
        platform: "xkiro",
        name: "xKiro",
        base_url: "https://api.xkiro.com",
        messages_auth: MessagesAuth::XApiKey,
        training: Training::Unknown,
        retention: None,
        source: None,
        checked: None,
        note: None,
    },
];

/// The text in an address of the table that the user replaces with the id of the account.
const ACCOUNT_ID: &str = "ACCOUNT_ID";

/// The row of a provider with this saved base address. [`ACCOUNT_ID`] in the address of a row
/// stands for one part of a path.
pub fn by_base_url(base_url: &str) -> Option<&'static Row> {
    ROWS.iter()
        .find(|row| match row.base_url.split_once(ACCOUNT_ID) {
            Some((start, end)) => {
                let rest = base_url.strip_prefix(start);
                let id = rest.and_then(|rest| rest.strip_suffix(end));
                id.is_some_and(|id| !id.is_empty() && !id.contains('/'))
            }
            None => row.base_url == base_url,
        })
}

/// A row of the table with its models of the catalog.
#[derive(Debug, Serialize)]
pub struct Suggestion<'a> {
    /// The facts of the table.
    #[serde(flatten)]
    pub row: &'a Row,
    /// The free chat models.
    pub models: Vec<Model>,
}

/// The rows that have a model in the catalog: first by the training label, then by name.
pub fn suggestions(mut catalog: Catalog, rows: &[Row]) -> Vec<Suggestion<'_>> {
    let mut found: Vec<Suggestion> = rows
        .iter()
        .filter_map(|row| {
            let models = catalog.platforms.remove(row.platform)?;
            (!models.is_empty()).then_some(Suggestion { row, models })
        })
        .collect();
    found.sort_by_key(|suggestion| (suggestion.row.training, suggestion.row.name));
    found
}
