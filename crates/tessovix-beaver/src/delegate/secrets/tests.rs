//! Each token here is invented, and built at run time.

use super::{SecretKind, find};

fn token(prefix: &str, length: usize) -> String {
    format!("{prefix}{}", "a1B2".repeat(20).get(..length).unwrap_or(""))
}

#[test]
fn a_private_key_block_is_found() {
    for kind in ["", "RSA ", "EC ", "OPENSSH ", "ENCRYPTED "] {
        let text = format!("x\n-----BEGIN {kind}PRIVATE {}-----\nabc\n", "KEY");
        assert_eq!(find(&text, &[]), Some(SecretKind::PrivateKey), "{kind}");
    }
    let pgp = format!("-----BEGIN PGP PRIVATE {} BLOCK-----", "KEY");
    assert_eq!(find(&pgp, &[]), Some(SecretKind::PrivateKey));
    let ssh2 = format!("---- BEGIN SSH2 ENCRYPTED PRIVATE {} ----", "KEY");
    assert_eq!(find(&ssh2, &[]), Some(SecretKind::PrivateKey));
    for text in [
        "-----BEGIN PUBLIC KEY-----",
        "-----BEGIN CERTIFICATE-----\nPRIVATE KEY",
        "A PRIVATE KEY is secret.",
    ] {
        assert_eq!(find(text, &[]), None, "{text}");
    }
}

#[test]
fn a_token_with_a_known_prefix_and_16_characters_is_found() {
    for prefix in [
        "sk-",
        "ghp_",
        "gho_",
        "ghs_",
        "github_pat_",
        "xoxb-",
        "xoxp-",
        "AIza",
        "ghu_",
        "ghr_",
        "glpat-",
        "xai-",
        "sk_live_",
        "rk_live_",
        "gsk_",
        "hf_",
        "npm_",
    ] {
        for before in ["", "key = \"", "\n", "KEY_", "x=\\n", "q=%3D"] {
            let text = format!("{before}{}\"", token(prefix, 16));
            assert_eq!(find(&text, &[]), Some(SecretKind::Token), "{text}");
        }
        let short = format!("key = {} end", token(prefix, 15));
        assert_eq!(find(&short, &[]), None, "{short}");
    }
    // The long forms of two providers.
    let long = token("sk-ant-api03-", 40);
    assert_eq!(find(&long, &[]), Some(SecretKind::Token));
}

#[test]
fn an_aws_id_and_a_beaver_key_are_found() {
    for prefix in ["AKIA", "ASIA"] {
        let aws = format!("{prefix}{}", "Z9".repeat(8));
        assert_eq!(find(&aws, &[]), Some(SecretKind::Token), "{prefix}");
        for text in [
            format!("{prefix}{}", "Z".repeat(15)),
            format!("{prefix}{}", "z".repeat(16)),
        ] {
            assert_eq!(find(&text, &[]), None, "{text}");
        }
    }
    for prefix in ["beaver-", "BEAVER-"] {
        let key = format!("a {prefix}{} b", "0f".repeat(32));
        assert_eq!(find(&key, &[]), Some(SecretKind::Token), "{prefix}");
    }
    let short = format!("beaver-{}", "0".repeat(63));
    assert_eq!(find(&short, &[]), None);
}

#[test]
fn a_word_with_the_letters_of_a_prefix_is_not_a_token() {
    for text in [
        "task-scheduler-configuration-file",
        "disk-usage-monitor-service-name",
        "use sk-... as the key",
        "let beaver-meter = 1;",
    ] {
        assert_eq!(find(text, &[]), None, "{text}");
    }
}

#[test]
fn a_short_prefix_needs_letters_and_digits_and_a_word_start() {
    for text in [
        "hf_hub_download_file_name",
        "npm_config_registry_url_value",
        "gsk_model_list_of_the_provider",
        "let x = hf_abcdefgh-ijklmnopqrstuvwx;",
    ] {
        assert_eq!(find(text, &[]), None, "{text}");
    }
    for prefix in ["gsk_", "hf_", "npm_"] {
        // The prefix is the end of a longer word.
        let inside = format!("a{}", token(prefix, 16));
        assert_eq!(find(&inside, &[]), None, "{inside}");
    }
}

#[test]
fn a_saved_key_is_found_by_its_exact_text() {
    let saved = vec!["invented-saved-value".to_owned(), "short".to_owned()];
    let found = find("a invented-saved-value b", &saved);
    assert_eq!(found, Some(SecretKind::SavedKey));
    assert_eq!(find("invented-saved-valu", &saved), None);
    // A very short key is not a secret that a search can find.
    assert_eq!(find("a short text", &saved), None);
}
