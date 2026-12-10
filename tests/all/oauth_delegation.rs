//! `--oauth-delegation` (src/xrpc/oauth_delegation.rs): an app granted
//! `transition:delegate` trades its access token for a one-time code, and
//! another app redeems it for a session of its own with part of the first
//! app's scope. A child module of `oauth` (declared there with `#[path]`)
//! for its client and browser simulation.

use super::*;

const EXCHANGE: &str = "urn:ietf:params:oauth:grant-type:token-exchange";
const ACCESS: &str = "urn:ietf:params:oauth:token-type:access_token";
const CODE: &str = "urn:vlpds:params:oauth:token-type:delegation_code";
const SHARER: &str = "atproto transition:generic transition:delegate";
const SAVES: &str = "atproto repo:com.example.save";

fn on(c: &mut vlpds::server::Config) {
    c.oauth_delegation = true;
}

/// The sharing app's step: its access token for a code for `audience`.
async fn share(s: &Srv, f: &Flow<'_>, access: &str, audience: &str, scope: &str) -> Resp {
    let pairs = [
        ("grant_type", EXCHANGE),
        ("client_id", f.client_id.as_str()),
        ("subject_token", access),
        ("subject_token_type", ACCESS),
        ("audience", audience),
        ("scope", scope),
    ];
    as_post(s, f.key, "/oauth/token", &pairs).await
}

fn code_of(r: &Resp) -> String {
    assert_eq!(r.status, 200, "share: {}", r.body);
    assert_eq!(r.body["issued_token_type"], CODE);
    assert_eq!(r.body["token_type"], "N_A");
    assert_eq!(r.body["expires_in"], 300);
    r.body["access_token"].as_str().unwrap().to_string()
}

/// The other app's step: the code for a session of its own.
async fn redeem(s: &Srv, f: &Flow<'_>, code: &str) -> Resp {
    let pairs = [
        ("grant_type", EXCHANGE),
        ("client_id", f.client_id.as_str()),
        ("subject_token", code),
        ("subject_token_type", CODE),
    ];
    as_post(s, f.key, "/oauth/token", &pairs).await
}

fn claims(access: &str) -> J {
    serde_json::from_slice(&B64.decode(access.split('.').nth(1).unwrap()).unwrap()).unwrap()
}

fn scope_error(r: &Resp) -> String {
    assert_eq!(r.status, 400, "{}", r.body);
    assert_eq!(r.body["error"], "invalid_scope", "{}", r.body);
    r.body["error_description"].as_str().unwrap().to_string()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_app_shares_part_of_its_access_with_another() {
    let s = spawn_with(on).await;
    let acct = create_account(&s, "sharer").await;
    let (ka, kb) = (DpopKey::new(), DpopKey::new());
    let a = Flow::loopback(SHARER, &ka);
    let b = Flow::loopback(SAVES, &kb);
    let ta = grant(&s, &mut Browser::default(), &a, &acct).await;
    assert_eq!(ta.scope, SHARER);

    // what both apps have and was asked for: B declares only its saves
    let r = share(&s, &a, &ta.access, &b.client_id, "atproto repo:* transition:generic").await;
    assert_eq!(r.body["scope"], SAVES, "{}", r.body);
    let code = code_of(&r);
    let r = redeem(&s, &b, &code).await;
    assert_eq!(r.body["issued_token_type"], ACCESS, "{}", r.body);
    assert_eq!(r.body["sub"], acct.did);
    let tb = tokens(&r);
    assert_eq!(tb.scope, SAVES);
    let rb = tb.refresh.clone().expect("a refresh token of its own");

    // its own session: another sid, its client, its DPoP key
    let (ca, cb) = (claims(&ta.access), claims(&tb.access));
    assert_ne!(ca["sid"], cb["sid"]);
    assert_eq!(cb["client_id"], b.client_id);
    assert_eq!(cb["cnf"]["jkt"], kb.jkt());
    assert_eq!(cb["sub"], acct.did);

    // what was shared, and nothing more
    let r = create_post(&s, &kb, &tb.access, &acct.did, "com.example.save").await;
    assert_eq!(r.status, 200, "{}", r.body);
    let r = create_post(&s, &kb, &tb.access, &acct.did, "app.bsky.feed.post").await;
    assert_eq!(r.status, 403, "{}", r.body);
    // the token is bound to its own key, not the sharer's
    assert_eq!(create_post(&s, &ka, &tb.access, &acct.did, "com.example.save").await.status, 401);

    // renewed on its own, and the sharer is untouched
    let tb2 = tokens(&refresh(&s, &b, &rb, &[]).await);
    assert_eq!(tb2.scope, SAVES);
    assert_eq!(create_post(&s, &kb, &tb2.access, &acct.did, "com.example.save").await.status, 200);
    assert_eq!(create_post(&s, &kb, &tb.access, &acct.did, "com.example.save").await.status, 401);
    assert_eq!(create_post(&s, &ka, &ta.access, &acct.did, "app.bsky.feed.post").await.status, 200);

    // the account sees it, and which app shared it
    let (st, list) = s.bearer(&acct.jwt, "vlpds.oauth.listSessions", false, None).await;
    assert_eq!(st, 200, "{list}");
    let sessions = list["sessions"].as_array().unwrap();
    let shared = sessions.iter().find(|x| x["clientId"] == b.client_id).expect("the shared session");
    assert_eq!(shared["delegatedBy"]["clientId"], a.client_id);
    assert_eq!(shared["delegatedBy"]["sessionId"], ca["sid"]);
    let own = sessions.iter().find(|x| x["clientId"] == a.client_id).unwrap();
    assert!(own.get("delegatedBy").is_none());

    // a code works once; a second use ends what the first made
    let r = redeem(&s, &b, &code).await;
    assert_eq!(r.body["error"], "invalid_grant", "{}", r.body);
    assert!(r.body["error_description"].as_str().unwrap().contains("replayed"));
    assert_eq!(create_post(&s, &kb, &tb2.access, &acct.did, "com.example.save").await.status, 401);
    assert_eq!(refresh(&s, &b, tb2.refresh.as_deref().unwrap(), &[]).await.body["error"], "invalid_grant");
    assert_eq!(create_post(&s, &ka, &ta.access, &acct.did, "app.bsky.feed.post").await.status, 200);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sharing_needs_transition_delegate_at_sign_in() {
    let s = spawn_with(on).await;
    let md = s.get_json("/.well-known/oauth-authorization-server").await;
    assert!(md["scopes_supported"].as_array().unwrap().contains(&json!("transition:delegate")), "{md}");
    assert!(md["grant_types_supported"].as_array().unwrap().contains(&json!(EXCHANGE)), "{md}");

    let acct = create_account(&s, "nodelegate").await;
    let (ka, kb) = (DpopKey::new(), DpopKey::new());
    let a = Flow::loopback("atproto transition:generic", &ka);
    let b = Flow::loopback(SAVES, &kb);
    let ta = grant(&s, &mut Browser::default(), &a, &acct).await;
    let e = scope_error(&share(&s, &a, &ta.access, &b.client_id, SAVES).await);
    assert!(e.contains("transition:delegate"), "{e}");

    // the consent screen says what it means
    let a = Flow::loopback(SHARER, &ka);
    let mut br = Browser::default();
    let ru = a.request_uri(&s, &pkce(), "t").await;
    let (_, _, html) = br.authorize(&s, &a, &ru).await;
    let (st, _, html) = br.sign_in(&s, &ru, &csrf_of(&html), &acct.handle, PASSWORD).await;
    assert_eq!(st, 200, "{html}");
    assert!(html.contains("Share with other apps"), "{html}");

    // transition:delegate is never shared, even to an app that declares
    // it, so a session made by sharing can't share again
    let ta = grant(&s, &mut Browser::default(), &a, &acct).await;
    let wide = Flow::loopback(SHARER, &kb);
    let r = share(&s, &a, &ta.access, &wide.client_id, SHARER).await;
    assert_eq!(r.body["scope"], "atproto transition:generic", "{}", r.body);
    let tb = tokens(&redeem(&s, &wide, &code_of(&r)).await);
    assert_eq!(tb.scope, "atproto transition:generic");
    let e = scope_error(&share(&s, &wide, &tb.access, &b.client_id, SAVES).await);
    assert!(e.contains("transition:delegate"), "{e}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_intersection_of_sharer_audience_and_request() {
    let s = spawn_with(on).await;
    let acct = create_account(&s, "narrow").await;
    let (ka, kb) = (DpopKey::new(), DpopKey::new());
    let a = Flow::loopback("atproto repo:com.example.save?action=create blob:*/* transition:delegate", &ka);
    let b = Flow::loopback("atproto repo:* blob:image/*", &kb);
    let ta = grant(&s, &mut Browser::default(), &a, &acct).await;
    for (asked, shared) in [
        ("atproto repo:com.example.save", "atproto repo:com.example.save?action=create"),
        ("atproto repo:*", "atproto repo:com.example.save?action=create"),
        ("atproto repo:com.example.other", "atproto"),
        ("atproto blob:*/*", "atproto blob:image/*"),
        ("atproto blob:image/png repo:*?action=delete", "atproto blob:image/png"),
        ("atproto transition:generic", "atproto"),
        ("atproto include:com.example.set bogus transition:delegate", "atproto"),
    ] {
        let r = share(&s, &a, &ta.access, &b.client_id, asked).await;
        assert_eq!(r.status, 200, "{asked}: {}", r.body);
        assert_eq!(r.body["scope"], shared, "{asked}");
    }
    let e = scope_error(&share(&s, &a, &ta.access, &b.client_id, "repo:com.example.save").await);
    assert!(e.contains("\"atproto\" scope is required"), "{e}");

    let code = code_of(&share(&s, &a, &ta.access, &b.client_id, "atproto repo:* blob:*/*").await);
    let tb = tokens(&redeem(&s, &b, &code).await);
    assert_eq!(tb.scope, "atproto repo:com.example.save?action=create blob:image/*");
    assert_eq!(create_post(&s, &kb, &tb.access, &acct.did, "com.example.save").await.status, 200);
    assert_eq!(create_post(&s, &kb, &tb.access, &acct.did, "com.example.other").await.status, 403);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_code_is_for_its_app_and_the_sharers_key() {
    let s = spawn_with(on).await;
    let acct = create_account(&s, "keys").await;
    let (ka, kb, kc) = (DpopKey::new(), DpopKey::new(), DpopKey::new());
    let a = Flow::loopback(SHARER, &ka);
    let b = Flow::loopback(SAVES, &kb);
    let c = Flow::loopback("atproto transition:generic", &kc);
    let ta = grant(&s, &mut Browser::default(), &a, &acct).await;

    // someone holding the access token but not its key
    let stolen = Flow::loopback(SHARER, &kc);
    let r = share(&s, &stolen, &ta.access, &b.client_id, SAVES).await;
    assert_eq!(r.body["error"], "invalid_dpop_proof", "{}", r.body);
    // another client presenting it
    let r = share(&s, &c, &ta.access, &b.client_id, SAVES).await;
    assert_eq!(r.body["error"], "invalid_grant", "{}", r.body);
    // an audience that isn't a client
    let r = share(&s, &a, &ta.access, "https://not a client", SAVES).await;
    assert_eq!(r.body["error"], "invalid_target", "{}", r.body);

    // redeemed by another app: refused, and it stays good for its own
    let code = code_of(&share(&s, &a, &ta.access, &b.client_id, SAVES).await);
    let r = redeem(&s, &c, &code).await;
    assert_eq!(r.body["error"], "invalid_grant", "{}", r.body);
    assert!(r.body["error_description"].as_str().unwrap().contains("another client"));
    let r = redeem(&s, &b, "dlg-garbage").await;
    assert_eq!(r.body["error"], "invalid_grant", "{}", r.body);
    tokens(&redeem(&s, &b, &code).await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn revoking_the_sharer_ends_what_it_shared() {
    let s = spawn_with(on).await;
    let acct = create_account(&s, "revoker").await;
    let (ka, kb) = (DpopKey::new(), DpopKey::new());
    let a = Flow::loopback(SHARER, &ka);
    let b = Flow::loopback(SAVES, &kb);
    let ta = grant(&s, &mut Browser::default(), &a, &acct).await;
    let code = code_of(&share(&s, &a, &ta.access, &b.client_id, SAVES).await);
    let tb = tokens(&redeem(&s, &b, &code).await);
    let code = code_of(&share(&s, &a, &ta.access, &b.client_id, SAVES).await);
    let tb_other = tokens(&redeem(&s, &b, &code).await);

    // the shared app ending its own session leaves the sharer and the rest
    let rb_other = tb_other.refresh.as_deref().unwrap();
    assert_eq!(
        as_post(&s, &kb, "/oauth/revoke", &[("client_id", &b.client_id), ("token", rb_other)]).await.status,
        200
    );
    assert_eq!(create_post(&s, &kb, &tb_other.access, &acct.did, "com.example.save").await.status, 401);
    assert_eq!(create_post(&s, &ka, &ta.access, &acct.did, "app.bsky.feed.post").await.status, 200);
    assert_eq!(create_post(&s, &kb, &tb.access, &acct.did, "com.example.save").await.status, 200);

    // the sharer's revocation takes the shared session with it
    let ra = ta.refresh.as_deref().unwrap();
    assert_eq!(as_post(&s, &ka, "/oauth/revoke", &[("client_id", &a.client_id), ("token", ra)]).await.status, 200);
    assert_eq!(create_post(&s, &kb, &tb.access, &acct.did, "com.example.save").await.status, 401);
    assert_eq!(refresh(&s, &b, tb.refresh.as_deref().unwrap(), &[]).await.body["error"], "invalid_grant");

    // a code whose sharer has ended is no good
    let ta = grant(&s, &mut Browser::default(), &a, &acct).await;
    let code = code_of(&share(&s, &a, &ta.access, &b.client_id, SAVES).await);
    let ra = ta.refresh.as_deref().unwrap();
    assert_eq!(as_post(&s, &ka, "/oauth/revoke", &[("client_id", &a.client_id), ("token", ra)]).await.status, 200);
    let r = redeem(&s, &b, &code).await;
    assert_eq!(r.body["error"], "invalid_grant", "{}", r.body);
    assert!(r.body["error_description"].as_str().unwrap().contains("has ended"));

    // and the account's own revocation, from its list
    let ta = grant(&s, &mut Browser::default(), &a, &acct).await;
    let code = code_of(&share(&s, &a, &ta.access, &b.client_id, SAVES).await);
    let tb = tokens(&redeem(&s, &b, &code).await);
    let sid = claims(&ta.access)["sid"].as_str().unwrap().to_string();
    let (st, r) = s.bearer(&acct.jwt, "vlpds.oauth.revokeSession", true, Some(json!({"id": sid}))).await;
    assert_eq!(st, 200, "{r}");
    assert_eq!(create_post(&s, &kb, &tb.access, &acct.did, "com.example.save").await.status, 401);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_shared_session_is_never_first_party() {
    let (kb_probe, ka) = (DpopKey::new(), DpopKey::new());
    let b_id = loopback_client_id("atproto transition:generic", REDIRECT);
    let s = spawn_with(|c| {
        on(c);
        c.first_party_clients = vec![b_id.clone()];
        c.first_party_reauth_secs = 600;
    })
    .await;
    let acct = create_account(&s, "firstp").await;
    let a = Flow::loopback(SHARER, &ka);
    let b = Flow::loopback("atproto transition:generic", &kb_probe);
    let ta = grant(&s, &mut Browser::default(), &a, &acct).await;
    let code = code_of(&share(&s, &a, &ta.access, &b.client_id, "atproto transition:generic").await);
    let tb = tokens(&redeem(&s, &b, &code).await);
    let r = xrpc_dpop(&s, &kb_probe, &tb.access, "GET", "com.atproto.server.listAppPasswords", None).await;
    assert_eq!(r.status, 403, "{}", r.body);
    // the same client signed in itself is first-party
    let kb = DpopKey::new();
    let tb = grant(&s, &mut Browser::default(), &Flow::loopback("atproto transition:generic", &kb), &acct).await;
    let r = xrpc_dpop(&s, &kb, &tb.access, "GET", "com.atproto.server.listAppPasswords", None).await;
    assert_eq!(r.status, 200, "{}", r.body);
}

/// `--auto-consent-clients` doesn't reach a shared session: an app on the
/// list gets what was shared with it, never first party.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_shared_session_is_never_auto_approved() {
    let (client_sk, jwk) = client_key();
    let redirect = "https://app.example.com/callback";
    let b_id = serve_metadata(|id| confidential_metadata(id, redirect, &jwk)).await;
    let listed = vlpds::oauth::client::DiscoverableClientId::parse(&b_id, true).unwrap();
    let s = spawn_with(|c| {
        on(c);
        c.auto_consent_clients = vec![listed];
    })
    .await;
    let acct = create_account(&s, "autoshare").await;
    let (ka, kb) = (DpopKey::new(), DpopKey::new());
    let a = Flow::loopback(SHARER, &ka);
    let b = Flow::new(&b_id, redirect, "atproto transition:generic", &kb);
    let ta = grant(&s, &mut Browser::default(), &a, &acct).await;
    let code = code_of(&share(&s, &a, &ta.access, &b_id, SAVES).await);
    let assertion = client_assertion(&client_sk, &b_id, &s.base);
    let pairs = [
        ("grant_type", EXCHANGE),
        ("client_id", b_id.as_str()),
        ("subject_token", code.as_str()),
        ("subject_token_type", CODE),
        ("client_assertion_type", JWT_BEARER),
        ("client_assertion", assertion.as_str()),
    ];
    let tb = tokens(&as_post(&s, b.key, "/oauth/token", &pairs).await);
    assert_eq!(tb.scope, SAVES);
    assert_eq!(create_post(&s, &kb, &tb.access, &acct.did, "com.example.save").await.status, 200);
    assert_eq!(create_post(&s, &kb, &tb.access, &acct.did, "app.bsky.feed.post").await.status, 403);
    let r = xrpc_dpop(&s, &kb, &tb.access, "GET", "vlpds.oauth.listSessions", None).await;
    assert_eq!(r.status, 403, "{}", r.body);
}

/// A listed app asking for `transition:delegate` gets the consent screen
/// until the user approves it, so they see "Share with other apps" once.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_listed_client_asking_to_share_sees_the_consent_screen_once() {
    let (client_sk, jwk) = client_key();
    let redirect = "https://app.example.com/callback";
    let id = serve_metadata(|id| {
        let mut md = confidential_metadata(id, redirect, &jwk);
        md["scope"] = json!(SHARER);
        md
    })
    .await;
    let listed = vlpds::oauth::client::DiscoverableClientId::parse(&id, true).unwrap();
    let s = spawn_with(|c| {
        on(c);
        c.auto_consent_clients = vec![listed];
    })
    .await;
    let acct = create_account(&s, "autodelegate").await;
    let key = DpopKey::new();
    let flow = |scope: &str, extra: &[(&str, &str)]| {
        let mut f = Flow::new(&id, redirect, scope, &key)
            .with("client_assertion_type", JWT_BEARER)
            .with("client_assertion", &client_assertion(&client_sk, &id, &s.base));
        for (k, v) in extra {
            f = f.with(k, v);
        }
        f
    };
    let mut b = Browser::default();

    // without it: straight back after the password
    let f = flow("atproto transition:generic", &[]);
    let ru = f.request_uri(&s, &pkce(), "a").await;
    let (_, _, html) = b.authorize(&s, &f, &ru).await;
    let (st, h, html) = b.sign_in(&s, &ru, &csrf_of(&html), &acct.handle, PASSWORD).await;
    assert_eq!(st, 303, "{html}");
    assert!(location_params(&h).1.contains_key("code"), "{h:?}");

    // with it: the screen, then remembered
    let f = flow(SHARER, &[("login_hint", &acct.handle), ("prompt", "none")]);
    let ru = f.request_uri(&s, &pkce(), "n").await;
    let (st, h, _) = b.authorize(&s, &f, &ru).await;
    assert_eq!(st, 303);
    assert_eq!(location_params(&h).1["error"], "consent_required");
    let f = flow(SHARER, &[("login_hint", &acct.handle)]);
    let ru = f.request_uri(&s, &pkce(), "d").await;
    let (st, _, html) = b.authorize(&s, &f, &ru).await;
    assert_eq!(st, 200, "{html}");
    assert!(html.contains("Authorize access") && html.contains("Share with other apps"), "{html}");
    let form = [("request_uri", ru.as_str()), ("csrf", &csrf_of(&html)), ("did", &acct.did), ("action", "allow")];
    let (st, _, body) = b.post(&s, "/oauth/authorize/consent", &form).await;
    assert_eq!(st, 303, "{body}");
    let f = flow(SHARER, &[("login_hint", &acct.handle)]);
    let ru = f.request_uri(&s, &pkce(), "d2").await;
    let (st, h, html) = b.authorize(&s, &f, &ru).await;
    assert_eq!(st, 303, "{html}");
    assert!(location_params(&h).1.contains_key("code"), "{h:?}");

    // prompt=consent still asks
    let f = flow(SHARER, &[("login_hint", &acct.handle), ("prompt", "consent")]);
    let ru = f.request_uri(&s, &pkce(), "c").await;
    let (st, _, html) = b.authorize(&s, &f, &ru).await;
    assert_eq!(st, 200);
    assert!(html.contains("Share with other apps"), "{html}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn off_by_default() {
    let s = spawn().await;
    let md = s.get_json("/.well-known/oauth-authorization-server").await;
    assert!(!md["scopes_supported"].as_array().unwrap().contains(&json!("transition:delegate")), "{md}");
    assert!(!md["grant_types_supported"].as_array().unwrap().contains(&json!(EXCHANGE)), "{md}");
    let acct = create_account(&s, "off").await;
    let (ka, kb) = (DpopKey::new(), DpopKey::new());
    let a = Flow::loopback(SHARER, &ka);
    let b = Flow::loopback(SAVES, &kb);
    // an unknown scope is left out of the grant, as any other
    let ta = grant(&s, &mut Browser::default(), &a, &acct).await;
    assert_eq!(ta.scope, "atproto transition:generic");
    let r = share(&s, &a, &ta.access, &b.client_id, SAVES).await;
    assert_eq!(r.body["error"], "unsupported_grant_type", "{}", r.body);
}
