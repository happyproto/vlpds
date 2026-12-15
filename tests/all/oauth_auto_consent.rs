//! `--auto-consent-clients`: a listed confidential client is approved
//! without the consent screen, for the scopes it requests. Sign-in, the
//! second factor and `prompt` still apply, a public client always sees the
//! screen, and the token is an ordinary OAuth token. A child module of
//! `oauth` (declared there with `#[path]`) for its client and browser
//! simulation.

use super::*;

const SCOPE: &str = "atproto transition:generic";
const CALLBACK: &str = "https://app.example.com/callback";

struct WebApp {
    id: String,
    sk: SigningKey,
}

impl WebApp {
    async fn confidential() -> WebApp {
        let (sk, jwk) = client_key();
        let id = serve_metadata(|id| confidential_metadata(id, CALLBACK, &jwk)).await;
        WebApp { id, sk }
    }

    fn auth(&self, s: &Srv) -> [(String, String); 2] {
        [
            ("client_assertion_type".into(), JWT_BEARER.into()),
            ("client_assertion".into(), client_assertion(&self.sk, &self.id, &s.base)),
        ]
    }

    fn flow<'a>(&self, s: &Srv, key: &'a DpopKey, extra: &[(&str, &str)]) -> Flow<'a> {
        let mut f = Flow::new(&self.id, CALLBACK, SCOPE, key);
        f.extra.extend(self.auth(s));
        f.extra.extend(extra.iter().map(|(k, v)| (k.to_string(), v.to_string())));
        f
    }

    async fn exchange(&self, s: &Srv, f: &Flow<'_>, code: &str, p: &Pkce) -> Tokens {
        let auth = self.auth(s);
        let auth: Vec<(&str, &str)> = auth.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
        tokens(&exchange(s, f, code, p, &auth).await)
    }
}

fn listing(ids: &[&str]) -> impl FnOnce(&mut vlpds::server::Config) {
    let ids: Vec<_> =
        ids.iter().map(|id| vlpds::oauth::client::DiscoverableClientId::parse(id, true).unwrap()).collect();
    move |c| c.auto_consent_clients = ids
}

fn code_of(page: &Page) -> String {
    assert_eq!(page.0, 303, "{}", page.2);
    location_params(&page.1).1.get("code").unwrap_or_else(|| panic!("{:?}", page.1)).clone()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_listed_client_skips_the_consent_screen() {
    let listed = WebApp::confidential().await;
    let unlisted = WebApp::confidential().await;
    let s = spawn_with(listing(&[&listed.id])).await;
    let acct = create_account(&s, "auto").await;
    let key = DpopKey::new();
    let mut b = Browser::default();

    // first sign-in: the password page, then straight back to the app
    let f = listed.flow(&s, &key, &[]);
    let p = pkce();
    let ru = f.request_uri(&s, &p, "a").await;
    let (st, _, html) = b.authorize(&s, &f, &ru).await;
    assert_eq!(st, 200);
    assert!(html.contains("name=\"password\""), "{html}");
    let code = code_of(&b.sign_in(&s, &ru, &csrf_of(&html), &acct.handle, PASSWORD).await);
    let t = listed.exchange(&s, &f, &code, &p).await;
    assert_eq!(t.scope, SCOPE);
    assert_eq!(create_post(&s, &key, &t.access, &acct.did, "app.bsky.feed.post").await.status, 200);

    // returning on the same browser with login_hint: no page at all
    let f = listed.flow(&s, &key, &[("login_hint", &acct.handle)]);
    let p = pkce();
    let ru = f.request_uri(&s, &p, "b").await;
    let code = code_of(&b.authorize(&s, &f, &ru).await);
    listed.exchange(&s, &f, &code, &p).await;

    // prompt=none: silent
    let f = listed.flow(&s, &key, &[("prompt", "none")]);
    let ru = f.request_uri(&s, &pkce(), "c").await;
    code_of(&b.authorize(&s, &f, &ru).await);

    // prompt=consent: the screen
    let f = listed.flow(&s, &key, &[("login_hint", &acct.handle), ("prompt", "consent")]);
    let ru = f.request_uri(&s, &pkce(), "d").await;
    let (st, _, html) = b.authorize(&s, &f, &ru).await;
    assert_eq!(st, 200);
    assert!(html.contains("Authorize access"), "{html}");

    // prompt=login: the password again, then no screen
    let f = listed.flow(&s, &key, &[("login_hint", &acct.handle), ("prompt", "login")]);
    let ru = f.request_uri(&s, &pkce(), "e").await;
    let (st, _, html) = b.authorize(&s, &f, &ru).await;
    assert_eq!(st, 200);
    assert!(html.contains("name=\"password\""), "{html}");
    let (st, _, html) = b.sign_in(&s, &ru, &csrf_of(&html), &acct.handle, "wrong").await;
    assert_eq!(st, 401, "{html}");
    code_of(&b.sign_in(&s, &ru, &csrf_of(&html), &acct.handle, PASSWORD).await);

    // prompt=select_account: the chooser, then no screen
    let f = listed.flow(&s, &key, &[("prompt", "select_account")]);
    let ru = f.request_uri(&s, &pkce(), "f").await;
    let (st, _, html) = b.authorize(&s, &f, &ru).await;
    assert_eq!(st, 200);
    assert!(html.contains("Choose an account"), "{html}");
    let form = [("request_uri", ru.as_str()), ("csrf", &csrf_of(&html)), ("did", &acct.did)];
    code_of(&b.post(&s, "/oauth/authorize/select", &form).await);

    // prompt=none from a fresh browser still needs a sign-in
    let f = listed.flow(&s, &key, &[("prompt", "none")]);
    let ru = f.request_uri(&s, &pkce(), "g").await;
    let (st, h, _) = Browser::default().authorize(&s, &f, &ru).await;
    assert_eq!(st, 303);
    assert_eq!(location_params(&h).1["error"], "login_required");

    // an unlisted confidential client the account never approved: the screen
    let f = unlisted.flow(&s, &key, &[("login_hint", &acct.handle)]);
    let ru = f.request_uri(&s, &pkce(), "h").await;
    let (st, _, html) = b.authorize(&s, &f, &ru).await;
    assert_eq!(st, 200);
    assert!(html.contains("Authorize access"), "{html}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_listed_client_still_needs_the_second_factor() {
    let listed = WebApp::confidential().await;
    let s = spawn_with(listing(&[&listed.id])).await;
    let acct = create_account(&s, "autototp").await;
    let (secret, step) = enable_totp(&s, &acct).await;
    let key = DpopKey::new();
    let mut b = Browser::default();
    let f = listed.flow(&s, &key, &[("login_hint", &acct.handle)]);
    let ru = f.request_uri(&s, &pkce(), "t").await;
    let (_, _, html) = b.authorize(&s, &f, &ru).await;
    let csrf = csrf_of(&html);
    let (st, _, html) = b.sign_in(&s, &ru, &csrf, &acct.handle, PASSWORD).await;
    assert_eq!(st, 200);
    assert!(html.contains("name=\"code\""), "expected the second factor: {html}");
    let (st, html) = b.second_factor(&s, &ru, &csrf, "000000").await;
    assert_eq!(st, 401, "{html}");
    let pairs = [
        ("request_uri", ru.as_str()),
        ("csrf", csrf.as_str()),
        ("step", "2fa"),
        ("code", &vlpds::totp::code_for_step(&secret, step + 1)),
        ("action", "sign-in"),
    ];
    code_of(&b.post(&s, "/oauth/authorize/sign-in", &pairs).await);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_listed_public_client_sees_the_consent_screen() {
    let id = serve_metadata(|id| {
        let mut md = confidential_metadata(id, CALLBACK, &json!({}));
        let o = md.as_object_mut().unwrap();
        o.insert("token_endpoint_auth_method".into(), json!("none"));
        o.remove("token_endpoint_auth_signing_alg");
        o.remove("jwks");
        md
    })
    .await;
    let s = spawn_with(listing(&[&id])).await;
    let acct = create_account(&s, "autopublic").await;
    let key = DpopKey::new();
    let mut b = Browser::default();
    let f = Flow::new(&id, CALLBACK, SCOPE, &key);
    let p = pkce();
    let code = authorize_interactive(&s, &mut b, &f, &acct, &p).await;
    tokens(&exchange(&s, &f, &code, &p, &[]).await);
    // the screen every time, even signed in with login_hint
    let f = Flow::new(&id, CALLBACK, SCOPE, &key).with("login_hint", &acct.handle);
    let ru = f.request_uri(&s, &pkce(), "again").await;
    let (st, _, html) = b.authorize(&s, &f, &ru).await;
    assert_eq!(st, 200);
    assert!(html.contains("Authorize access"), "{html}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_auto_approved_session_is_an_ordinary_one() {
    let listed = WebApp::confidential().await;
    let s = spawn_with(listing(&[&listed.id])).await;
    let acct = create_account(&s, "autosession").await;
    let key = DpopKey::new();
    let mut b = Browser::default();
    let f = listed.flow(&s, &key, &[]);
    let p = pkce();
    let ru = f.request_uri(&s, &p, "s").await;
    let (_, _, html) = b.authorize(&s, &f, &ru).await;
    let code = code_of(&b.sign_in(&s, &ru, &csrf_of(&html), &acct.handle, PASSWORD).await);
    let t = listed.exchange(&s, &f, &code, &p).await;

    // nothing a password session alone may do
    let call = |nsid: &'static str, body: Option<J>| {
        let method = if body.is_some() { "POST" } else { "GET" };
        xrpc_dpop(&s, &key, &t.access, method, nsid, body)
    };
    assert_eq!(call("vlpds.oauth.listSessions", None).await.status, 403);
    assert_ne!(call("com.atproto.server.createAppPassword", Some(json!({"name": "x"}))).await.status, 200);
    assert_ne!(call("com.atproto.server.listAppPasswords", None).await.status, 200);

    // the user sees it and revokes it
    let (_, list) = s.bearer(&acct.jwt, "vlpds.oauth.listSessions", false, None).await;
    let sessions = list["sessions"].as_array().unwrap();
    assert_eq!(sessions.len(), 1, "{list}");
    assert_eq!(sessions[0]["clientId"], json!(listed.id));
    let (_, _, html) = b.get(&s, &format!("{}/oauth/account", s.base)).await;
    assert!(html.contains("Connected apps") && html.contains(&acct.handle), "{html}");
    let (st, _) = s.bearer(&acct.jwt, "vlpds.oauth.revokeSession", true, Some(json!({"id": sessions[0]["id"]}))).await;
    assert_eq!(st, 200);
    assert_eq!(create_post(&s, &key, &t.access, &acct.did, "app.bsky.feed.post").await.status, 401);
}
