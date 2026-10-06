//! `--first-party-clients` (poasters.club patch): this PDS's own app's OAuth
//! tokens are trusted like a password session, and changes to how the
//! account signs in need a recent sign-in in place of the password. A child
//! module of `oauth` (declared there with `#[path]`) for its client and
//! browser simulation.

use super::*;

const SCOPE: &str = "atproto transition:generic";

fn first_party(reauth_secs: i64) -> impl FnOnce(&mut vlpds::server::Config) {
    move |c| {
        c.first_party_clients = vec![loopback_client_id(SCOPE, REDIRECT)];
        c.first_party_reauth_secs = reauth_secs;
    }
}

async fn call(s: &Srv, key: &DpopKey, tok: &str, nsid: &str, body: Option<J>) -> Resp {
    let method = if body.is_some() { "POST" } else { "GET" };
    xrpc_dpop(s, key, tok, method, nsid, body).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn other_clients_are_still_refused() {
    // a first-party list that doesn't name this client
    let s = spawn_with(|c| c.first_party_clients = vec!["https://app.example/client-metadata.json".into()]).await;
    let acct = create_account(&s, "thirdparty").await;
    let (key, tok) = login(&s, &acct, SCOPE).await;
    for (nsid, body) in [
        ("com.atproto.server.listAppPasswords", None),
        ("com.atproto.server.getAccountInviteCodes", None),
        ("vlpds.server.getTotpStatus", None),
        ("vlpds.oauth.listSessions", None),
        ("com.atproto.server.createAppPassword", Some(json!({"name": "x"}))),
        ("vlpds.server.setupTotp", Some(json!({}))),
        ("vlpds.server.regenerateRecoveryCodes", Some(json!({}))),
    ] {
        let r = call(&s, &key, &tok, nsid, body).await;
        assert_eq!(r.status, 403, "{nsid}: {}", r.body);
        assert!(matches!(r.body["error"].as_str(), Some("Forbidden" | "InsufficientScope")), "{nsid}: {}", r.body);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn first_party_tokens_get_full_access_after_a_recent_sign_in() {
    let s = spawn_with(first_party(600)).await;
    let acct = create_account(&s, "firstparty").await;
    let (key, tok) = login(&s, &acct, SCOPE).await;

    for nsid in [
        "com.atproto.server.listAppPasswords",
        "com.atproto.server.getAccountInviteCodes",
        "vlpds.server.getTotpStatus",
        "vlpds.server.listPasskeys",
        "vlpds.oauth.listSessions",
    ] {
        let r = call(&s, &key, &tok, nsid, None).await;
        assert_eq!(r.status, 200, "{nsid}: {}", r.body);
    }

    // just signed in: changes to how the account signs in go through
    let r = call(&s, &key, &tok, "com.atproto.server.createAppPassword", Some(json!({"name": "fp"}))).await;
    assert_eq!(r.status, 200, "{}", r.body);
    let r = call(&s, &key, &tok, "vlpds.server.setupTotp", Some(json!({}))).await;
    assert_eq!(r.status, 200, "{}", r.body);
    // the passkey start takes the recent sign-in in place of a password
    let r = call(&s, &key, &tok, "vlpds.server.startPasskeyRegistration", Some(json!({}))).await;
    assert_eq!(r.status, 200, "{}", r.body);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn first_party_tokens_need_a_recent_sign_in_to_change_sign_in() {
    // any sign-in is too old
    let s = spawn_with(first_party(-1)).await;
    let acct = create_account(&s, "stale").await;
    let (key, tok) = login(&s, &acct, SCOPE).await;

    // reads still work
    let r = call(&s, &key, &tok, "com.atproto.server.listAppPasswords", None).await;
    assert_eq!(r.status, 200, "{}", r.body);

    for (nsid, body) in [
        ("com.atproto.server.createAppPassword", json!({"name": "late"})),
        ("vlpds.server.setupTotp", json!({})),
        ("vlpds.server.disableTotp", json!({})),
        ("vlpds.server.regenerateRecoveryCodes", json!({})),
        ("vlpds.server.startPasskeyRegistration", json!({})),
        ("vlpds.server.removePasskey", json!({"id": "nope"})),
        ("vlpds.server.updateSignInSecurity", json!({})),
    ] {
        let r = call(&s, &key, &tok, nsid, Some(body)).await;
        assert_eq!(r.status, 403, "{nsid}: {}", r.body);
        assert_eq!(r.body["error"], "ReauthRequired", "{nsid}: {}", r.body);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn password_sessions_still_need_the_password() {
    let s = spawn_with(first_party(600)).await;
    let acct = create_account(&s, "pwsession").await;
    for nsid in ["vlpds.server.regenerateRecoveryCodes", "vlpds.server.startPasskeyRegistration"] {
        let (st, j) = s.bearer(&acct.jwt, nsid, true, Some(json!({}))).await;
        assert_eq!(st, 401, "{nsid}: {j}");
        assert!(j["message"].as_str().unwrap().contains("Invalid password"), "{nsid}: {j}");
    }
}
