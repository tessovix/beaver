//! The seller of a proxy request follows the upstream address of its route. No request leaves the
//! test.

#![allow(clippy::expect_used, reason = "test code")]

use std::time::Instant;

use axum::http::{HeaderMap, HeaderValue};
use tokio::sync::{mpsc, watch};

use super::guard::Guard;
use super::{ServeConfig, state};
use crate::price::Prices;
use crate::profile::{Api, Features, Row};
use crate::usage::UsageTap;

/// 2026-11-30T00:00:00Z: no peak.
const OFF_PEAK: u64 = 1_795_996_800_000;

/// The cost in the row of one request of 1 million input tokens.
fn cost(anthropic_base: &str, openai_base: &str, anthropic: bool) -> Option<f64> {
    let (rows, mut received) = mpsc::channel::<Row>(1);
    let st = state(ServeConfig {
        anthropic_base: anthropic_base.to_owned(),
        openai_base: openai_base.to_owned(),
        salt: "salt".to_owned(),
        prices: Prices::default(),
        rows,
        local: watch::channel(None).1,
        providers: watch::channel(Default::default()).1,
        listen_port: 0,
        key_store: None,
    })
    .expect("the HTTP client starts");
    let mut headers = HeaderMap::new();
    if anthropic {
        headers.insert("anthropic-version", HeaderValue::from_static("2023-06-01"));
    }
    let mut features = Features::default();
    features.model = "deepseek-v4-pro".to_owned();
    let api = Api::AnthropicMessages;
    let mut guard = Guard::new(&st, api, &features, &headers, None, Instant::now());
    guard.row.ts = OFF_PEAK;
    let mut tap = UsageTap::new(false);
    tap.push(br#"{"usage":{"input_tokens":1000000}}"#);
    guard.tap = Some(tap);
    drop(guard);
    received.try_recv().unwrap().cost_usd
}

#[test]
fn only_a_route_to_the_deepseek_api_has_the_deepseek_price() {
    let deepseek = "https://api.deepseek.com/anthropic";
    let other = "https://api.openai.com";
    assert_eq!(cost(deepseek, other, true), Some(0.66));
    assert_eq!(cost(deepseek, other, false), None);
    assert_eq!(cost(other, deepseek, false), Some(0.66));
    assert_eq!(cost(other, deepseek, true), None);
    let look_alike = "https://api.deepseek.com.example.net";
    assert_eq!(cost(look_alike, look_alike, true), None);
}
