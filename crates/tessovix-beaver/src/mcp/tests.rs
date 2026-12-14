#![allow(clippy::unwrap_used, reason = "test code")]

use serde_json::{Value, json};

use super::{Action, handle, tool_list};

fn of(message: Value) -> Action {
    handle(message.to_string().as_bytes())
}

fn reply(message: Value) -> Value {
    match of(message) {
        Action::Reply(reply) => reply,
        other => panic!("{other:?}"),
    }
}

fn request(method: &str, params: Value) -> Value {
    json!({"jsonrpc": "2.0", "id": 7, "method": method, "params": params})
}

#[test]
fn initialize_returns_a_known_version_and_the_tools_capability() {
    for version in ["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"] {
        let got = reply(request("initialize", json!({"protocolVersion": version})));
        assert_eq!(got["result"]["protocolVersion"], version);
        assert_eq!(got["result"]["capabilities"], json!({"tools": {}}));
        assert_eq!(got["result"]["serverInfo"]["name"], "beaver");
        assert_eq!((&got["jsonrpc"], &got["id"]), (&json!("2.0"), &json!(7)));
    }
    for params in [
        json!({"protocolVersion": "1999-01-01"}),
        json!({}),
        Value::Null,
    ] {
        let got = reply(request("initialize", params));
        assert_eq!(got["result"]["protocolVersion"], "2025-06-18");
    }
}

#[test]
fn ping_and_the_tool_list_reply() {
    assert_eq!(reply(request("ping", Value::Null))["result"], json!({}));
    let Action::List(id) = of(request("tools/list", json!({}))) else {
        panic!("not a list");
    };
    assert_eq!(id, 7);
    let got = tool_list(&id, true);
    let tools = got["result"]["tools"].as_array().unwrap();
    let names: Vec<_> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(
        names,
        [
            "beaver-models",
            "beaver-delegate",
            "beaver-result",
            "beaver-stats"
        ]
    );
    for tool in tools {
        assert_eq!(tool["inputSchema"]["type"], "object");
        assert_eq!(tool["inputSchema"]["additionalProperties"], false);
    }
    let delegate = tools[1]["description"].as_str().unwrap();
    assert!(delegate.contains("untrusted"), "{delegate}");
}

#[test]
fn a_tool_call_gives_its_name_and_arguments() {
    let params = json!({"name": "beaver-models", "arguments": {"free": true}});
    let Action::Call {
        id,
        name,
        arguments,
    } = of(request("tools/call", params))
    else {
        panic!("no call");
    };
    assert_eq!((id, name.as_str()), (json!(7), "beaver-models"));
    assert_eq!(arguments, json!({"free": true}));
    let Action::Call { arguments, .. } =
        of(request("tools/call", json!({"name": "beaver-models"})))
    else {
        panic!("no call");
    };
    assert_eq!(arguments, json!({}));
}

#[test]
fn errors_have_their_codes() {
    for (line, code) in [
        ("not json", -32700),
        ("{\"jsonrpc\":", -32700),
        ("[]", -32600),
        ("5", -32600),
        (r#"{"id":1,"method":"ping"}"#, -32600),
        (r#"{"jsonrpc":"2.0","id":{},"method":"ping"}"#, -32600),
        (r#"{"jsonrpc":"2.0","id":1}"#, -32600),
        (
            r#"{"jsonrpc":"2.0","id":1,"method":"resources/list"}"#,
            -32601,
        ),
        (r#"{"jsonrpc":"2.0","id":1,"method":"tools/call"}"#, -32602),
        (
            r#"{"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"x"}}"#,
            -32602,
        ),
    ] {
        let Action::Reply(got) = handle(line.as_bytes()) else {
            panic!("no reply: {line}");
        };
        assert_eq!(got["error"]["code"], code, "{line}");
        assert_eq!(got["jsonrpc"], "2.0");
    }
}

#[test]
fn a_notification_gets_no_reply_and_a_cancel_names_its_call() {
    for message in [
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        json!({"jsonrpc": "2.0", "method": "other"}),
        json!({"jsonrpc": "2.0", "method": "tools/call", "params": {"name": "beaver-models"}}),
        // A reply of the client.
        json!({"jsonrpc": "2.0", "id": 1, "result": {}}),
    ] {
        assert!(matches!(of(message.clone()), Action::Nothing), "{message}");
    }
    assert!(matches!(handle(b"  \r\n"), Action::Nothing));
    let cancel = json!({"jsonrpc": "2.0", "method": "notifications/cancelled",
        "params": {"requestId": "a"}});
    let Action::Cancel(id) = of(cancel) else {
        panic!("no cancel");
    };
    assert_eq!(id, json!("a"));
}

#[test]
fn token_budget_of_the_tool_list() {
    let id = json!(1);
    let with = tool_list(&id, true)["result"].to_string();
    let without = tool_list(&id, false)["result"].to_string();
    assert!(with.len() < 1500, "{} characters", with.len());
    assert!(without.len() < 400, "{} characters", without.len());
    let names: Vec<_> = tool_list(&id, false)["result"]["tools"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|t| t["name"].clone())
        .collect();
    assert_eq!(names, [json!("beaver-stats")]);
}
