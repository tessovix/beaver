//! A test key pair and invented catalog data. No test uses the key or the data of the service.

#![allow(clippy::unwrap_used, reason = "test code")]

use aws_lc_rs::signature::{Ed25519KeyPair, KeyPair as _};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

/// A key pair that is new for each test.
pub(crate) struct Signer(Ed25519KeyPair);

impl Signer {
    pub(crate) fn new() -> Self {
        Self(Ed25519KeyPair::generate().unwrap())
    }

    pub(crate) fn public(&self) -> [u8; 32] {
        self.0.public_key().as_ref().try_into().unwrap()
    }

    /// The value of the signature header for `body`.
    pub(crate) fn sign(&self, body: &[u8]) -> String {
        STANDARD.encode(self.0.sign(body).as_ref())
    }
}

/// One invented chat model.
pub(crate) fn model(platform: &str, id: &str) -> Value {
    json!({"platform": platform, "modelId": id, "displayName": format!("Name of {id}"),
        "contextWindow": 8000, "supportsTools": true, "enabled": true,
        "limits": {"rpm": 10, "rpd": null, "tpm": 2000, "tpd": null}})
}

/// An invented catalog with these models.
pub(crate) fn catalog(version: &str, models: &[Value]) -> Vec<u8> {
    let body = json!({"version": version, "tier": "monthly", "platforms": [], "models": models,
        "other": {"ignored": true}});
    serde_json::to_vec(&body).unwrap()
}

/// A catalog with one model of `openrouter` and one of a platform that is not in the table.
pub(crate) fn small(version: &str) -> Vec<u8> {
    let models = [
        model("openrouter", "test/one"),
        model("invented", "test/two"),
    ];
    catalog(version, &models)
}
