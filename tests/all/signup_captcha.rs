//! `--signup-captcha` (src/captcha.rs): on the OAuth sign-up page and
//! vlpds.account.startSignup a passed CAPTCHA stands in for an invite code,
//! checked with siteverify (here a stand-in) before anything is held or
//! mailed, and refused when the provider can't say. An account moving in
//! (createAccount with its DID and service auth from it) takes one too;
//! createAccount otherwise keeps the invite rule. The accounts it lets in
//! spend the cluster's `signup-cluster-*` caps as they're created; groups
//! one person founds spend `group-create-account-day`.

use crate::common::{Auth, TestServer};
use crate::oauth::*;
use object_store::ObjectStoreExt;
use parking_lot::Mutex;
use serde_json::{json, Value as J};
use std::collections::HashMap;
use std::sync::Arc;
use vlpds::captcha::{Captcha, Provider};

const SITE_KEY: &str = "0x4AAAAAAGrBADji-lUrcGhC";
const SECRET: &str = "1x0000000000000000000000000000000AA";

/// A siteverify stand-in: token `pass` passes, `down` gets a 500, `ours`
/// a refused secret, anything else fails. Records each call's form.
async fn siteverify() -> (String, Arc<Mutex<Vec<HashMap<String, String>>>>) {
    use axum::extract::State;
    let calls: Arc<Mutex<Vec<HashMap<String, String>>>> = Default::default();
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/siteverify", l.local_addr().unwrap());
    let router = axum::Router::new()
        .route(
            "/siteverify",
            axum::routing::post(
                |State(calls): State<Arc<Mutex<Vec<HashMap<String, String>>>>>,
                 axum::Form(f): axum::Form<HashMap<String, String>>| async move {
                    calls.lock().push(f.clone());
                    let ok = f.get("secret").map(String::as_str) == Some(SECRET);
                    match f.get("response").map(String::as_str) {
                        Some("down") => (axum::http::StatusCode::INTERNAL_SERVER_ERROR, axum::Json(json!({}))),
                        Some("ours") => (
                            axum::http::StatusCode::OK,
                            axum::Json(json!({"success": false, "error-codes": ["invalid-input-secret"]})),
                        ),
                        Some("pass") if ok => (axum::http::StatusCode::OK, axum::Json(json!({"success": true}))),
                        _ => (
                            axum::http::StatusCode::OK,
                            axum::Json(json!({"success": false, "error-codes": ["invalid-input-response"]})),
                        ),
                    }
                },
            ),
        )
        .with_state(calls.clone());
    tokio::spawn(async move { axum::serve(l, router).await.unwrap() });
    (url, calls)
}

/// An address nothing listens on.
async fn closed_url() -> String {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/siteverify", l.local_addr().unwrap());
    drop(l);
    url
}

async fn srv(verify_url: &str, f: impl FnOnce(&mut vlpds::server::Config)) -> Srv {
    let captcha = Captcha::with_verify_url(Provider::Turnstile, SITE_KEY, SECRET, verify_url).unwrap();
    spawn_with(move |c| {
        c.require_email_confirmation = true;
        c.invite_required = true;
        c.signup_captcha = Some(Arc::new(captcha));
        f(c);
    })
    .await
}

fn fresh(prefix: &str) -> String {
    format!("{prefix}{}", rand::random::<u32>() % 100000)
}

async fn xrpc(s: &Srv, nsid: &str, body: J) -> (u16, J) {
    let r = s.http.post(format!("{}/xrpc/{nsid}", s.base)).json(&body).send().await.unwrap();
    (r.status().as_u16(), r.json().await.unwrap_or(J::Null))
}

async fn admin(s: &Srv, nsid: &str, body: J) -> J {
    let r = s
        .http
        .post(format!("{}/xrpc/{nsid}", s.base))
        .basic_auth("admin", Some("dev-admin-token"))
        .json(&body)
        .send()
        .await
        .unwrap();
    assert!(r.status().is_success(), "{nsid}: {}", r.status());
    r.json().await.unwrap()
}

async fn mailed(s: &Srv, email: &str) -> bool {
    let url = format!("{}/xrpc/vlpds.admin.getDevMail?email={}", s.base, enc(email));
    let v: J = s.http.get(url).basic_auth("admin", Some("dev-admin-token")).send().await.unwrap().json().await.unwrap();
    v["messages"].as_array().is_some_and(|m| !m.is_empty())
}

fn signup(label: &str, extra: J) -> J {
    let mut body =
        json!({"handle": format!("{label}.vlpds.test"), "email": format!("{label}@example.com"), "password": PASSWORD});
    body.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    body
}

async fn sign_up_page(s: &Srv, b: &mut Browser) -> (String, Page) {
    let dk = DpopKey::new();
    let f = Flow::loopback("atproto", &dk).with("prompt", "create");
    let ru = f.request_uri(s, &pkce(), "cap").await;
    let page = b.authorize(s, &f, &ru).await;
    (ru, page)
}

async fn post_sign_up(s: &Srv, b: &mut Browser, ru: &str, html: &str, label: &str, token: Option<&str>) -> Page {
    let csrf = csrf_of(html);
    let email = format!("{label}@example.com");
    let mut pairs = vec![
        ("request_uri", ru),
        ("csrf", csrf.as_str()),
        ("handle", label),
        ("email", email.as_str()),
        ("password", PASSWORD),
        ("action", "sign-up"),
    ];
    if let Some(t) = token {
        pairs.push(("cf-turnstile-response", t));
    }
    b.post(s, "/oauth/authorize/sign-up", &pairs).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_sign_up_and_migrate_pages_may_load_the_widget() {
    let (url, _) = siteverify().await;
    let s = srv(&url, |_| {}).await;
    let r = s.http.get(format!("{}/migrate", s.base)).send().await.unwrap();
    assert_eq!(r.status(), 200);
    let csp = r.headers()["content-security-policy"].to_str().unwrap().to_owned();
    assert!(csp.contains("script-src 'self' https://challenges.cloudflare.com;"), "{csp}");
    assert!(csp.contains("frame-src https://challenges.cloudflare.com;"), "{csp}");
    let plain = spawn().await;
    for path in ["/migrate", "/account/signup", "/"] {
        let r = s.http.get(format!("{}{path}", s.base)).send().await.unwrap();
        let csp = r.headers()["content-security-policy"].to_str().unwrap().to_owned();
        assert!(csp.contains("frame-src https://challenges.cloudflare.com;"), "{path}: {csp}");
        let r = plain.http.get(format!("{}{path}", plain.base)).send().await.unwrap();
        let csp = r.headers()["content-security-policy"].to_str().unwrap().to_owned();
        assert!(!csp.contains("challenges.cloudflare.com"), "{path}: {csp}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn start_signup_takes_a_captcha_in_place_of_an_invite() {
    let (url, calls) = siteverify().await;
    let s = srv(&url, |_| {}).await;
    let d = s.get_json("/xrpc/com.atproto.server.describeServer").await;
    assert_eq!(d["inviteCodeRequired"], json!(true));
    assert_eq!(d["vlpds"]["signupCaptcha"], json!({"provider": "turnstile", "siteKey": SITE_KEY}));

    // neither: refused without a call
    let label = fresh("cp");
    let (st, j) = xrpc(&s, "vlpds.account.startSignup", signup(&label, json!({}))).await;
    assert_eq!(
        (st, &j["error"], &j["message"]),
        (400, &json!("CaptchaRequired"), &json!("Please complete the CAPTCHA.")),
        "{j}"
    );
    assert!(calls.lock().is_empty());
    // a failed token: refused, nothing held, nothing mailed
    let (st, j) = xrpc(&s, "vlpds.account.startSignup", signup(&label, json!({"captchaToken": "nope"}))).await;
    assert_eq!((st, &j["error"]), (400, &json!("CaptchaFailed")), "{j}");
    assert_eq!(j["message"], json!("The CAPTCHA didn't pass. Please try it again."));
    assert_eq!(calls.lock()[0]["secret"], SECRET);
    assert_eq!(calls.lock()[0]["response"], "nope");
    assert!(!mailed(&s, &format!("{label}@example.com")).await);

    // passed: held and mailed, and the code makes the account with no invite
    let (st, out) = xrpc(&s, "vlpds.account.startSignup", signup(&label, json!({"captchaToken": "pass"}))).await;
    assert_eq!((st, &out["emailSent"]), (200, &json!(true)), "{out}");
    let token = out["signupToken"].as_str().unwrap().to_string();
    let code = crate::email_confirm::code_of(&s, &format!("{label}@example.com")).await;
    let (st, j) = xrpc(&s, "vlpds.account.confirmSignup", json!({"signupToken": token, "code": code})).await;
    assert_eq!(st, 200, "{j}");
    assert!(s.app.account(j["did"].as_str().unwrap()).await.is_ok());

    // an invite still works on its own, and the CAPTCHA isn't asked
    let n = calls.lock().len();
    let code = admin(&s, "com.atproto.server.createInviteCode", json!({"useCount": 1})).await["code"]
        .as_str()
        .unwrap()
        .to_string();
    let label = fresh("cp");
    let (st, j) = xrpc(&s, "vlpds.account.startSignup", signup(&label, json!({"inviteCode": code}))).await;
    assert_eq!(st, 200, "{j}");
    assert_eq!(calls.lock().len(), n);
    // a bad invite is the invite's error, not the CAPTCHA's
    let (st, j) = xrpc(&s, "vlpds.account.startSignup", signup(&fresh("cp"), json!({"inviteCode": "nope-nope"}))).await;
    assert_eq!((st, &j["error"]), (400, &json!("InvalidInviteCode")), "{j}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_provider_unreachable_or_refusing_us_fails_closed() {
    let s = srv(&closed_url().await, |_| {}).await;
    let label = fresh("cu");
    let (st, j) = xrpc(&s, "vlpds.account.startSignup", signup(&label, json!({"captchaToken": "pass"}))).await;
    assert_eq!((st, &j["error"]), (503, &json!("CaptchaUnavailable")), "{j}");
    assert_eq!(j["message"], json!("We couldn't check the CAPTCHA right now. Please try again."));
    let mut b = Browser::default();
    let (ru, (st, _, html)) = sign_up_page(&s, &mut b).await;
    assert_eq!(st, 200, "{html}");
    let (st, _, html) = post_sign_up(&s, &mut b, &ru, &html, &label, Some("pass")).await;
    assert_eq!(st, 503, "{html}");
    assert!(
        html.contains("We couldn&#39;t check the CAPTCHA right now")
            || html.contains("We couldn't check the CAPTCHA right now"),
        "{html}"
    );

    let (url, _) = siteverify().await;
    let s = srv(&url, |_| {}).await;
    for token in ["down", "ours"] {
        let (st, j) = xrpc(&s, "vlpds.account.startSignup", signup(&fresh("cu"), json!({"captchaToken": token}))).await;
        assert_eq!((st, &j["error"]), (503, &json!("CaptchaUnavailable")), "{token}: {j}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_oauth_sign_up_page_shows_the_widget_and_checks_it() {
    let (url, calls) = siteverify().await;
    let s = srv(&url, |_| {}).await;
    let mut b = Browser::default();
    let (ru, (st, h, html)) = sign_up_page(&s, &mut b).await;
    assert_eq!(st, 200, "{html}");
    assert!(
        html.contains(&format!(
            "<div class=\"captcha\"><div class=\"cf-turnstile\" data-sitekey=\"{SITE_KEY}\" data-theme=\"auto\" data-size=\"flexible\"></div>"
        )),
        "{html}"
    );
    assert!(
        html.contains("<script src=\"https://challenges.cloudflare.com/turnstile/v0/api.js\" async defer></script>"),
        "{html}"
    );
    assert!(html.contains("<noscript>"), "{html}");
    assert!(!html.contains("name=\"invite_code\""), "{html}");
    let csp = h["content-security-policy"].to_str().unwrap();
    assert!(csp.contains("script-src https://challenges.cloudflare.com"), "{csp}");
    assert!(csp.contains("frame-src https://challenges.cloudflare.com"), "{csp}");

    let label = fresh("cw");
    let (st, h, html) = post_sign_up(&s, &mut b, &ru, &html, &label, None).await;
    assert_eq!(st, 400, "{html}");
    assert!(html.contains("Please complete the CAPTCHA."), "{html}");
    assert!(h["content-security-policy"].to_str().unwrap().contains("frame-src https://challenges.cloudflare.com"));
    let (st, _, html) = post_sign_up(&s, &mut b, &ru, &html, &label, Some("nope")).await;
    assert_eq!(st, 400, "{html}");
    let (st, h, html) = post_sign_up(&s, &mut b, &ru, &html, &label, Some("pass")).await;
    assert_eq!(st, 303, "{html}");
    assert_eq!(location_params(&h).0, "/oauth/sign-up/email");
    assert_eq!(calls.lock().len(), 2);

    // sign-in stays script-free
    let dk = DpopKey::new();
    let f = Flow::loopback("atproto", &dk);
    let ru = f.request_uri(&s, &pkce(), "si").await;
    let (st, h, _) = Browser::default().authorize(&s, &f, &ru).await;
    assert_eq!(st, 200);
    assert!(!h["content-security-policy"].to_str().unwrap().contains("cloudflare"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn create_account_without_a_did_still_needs_an_invite() {
    let (url, calls) = siteverify().await;
    let s = srv(&url, |c| c.require_email_confirmation = false).await;
    // the page's plain path (no pending sign-up) never reads the CAPTCHA
    let (st, j) =
        xrpc(&s, "com.atproto.server.createAccount", signup(&fresh("ci"), json!({"captchaToken": "pass"}))).await;
    assert_eq!((st, &j["error"]), (400, &json!("InvalidInviteCode")), "{j}");
    assert!(calls.lock().is_empty());
}

async fn set_limits(s: &Srv, version: u64, limiters: J) {
    let body = json!({"config": {"limiters": limiters}, "ifVersion": version, "actor": "it-test"});
    admin(s, "vlpds.admin.updateRateLimits", body).await;
}

async fn used(s: &Srv, name: &str) -> J {
    let raw = s.app.store.raw.get(&vlpds::ratelimit::mail_budget::path(&s.app.store, name)).await.unwrap();
    let st: J = serde_json::from_slice(&raw.bytes().await.unwrap()).unwrap();
    st["used"].clone()
}

async fn confirm(s: &Srv, token: &str, email: &str) -> (u16, J) {
    let code = crate::email_confirm::code_of(s, email).await;
    xrpc(s, "vlpds.account.confirmSignup", json!({"signupToken": token, "code": code})).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn captcha_sign_ups_spend_the_cluster_caps_as_they_are_confirmed() {
    let (url, _) = siteverify().await;
    let s = srv(&url, |_| {}).await;
    set_limits(&s, 0, json!({"signup-cluster-hour": {"points": 2}})).await;
    // starting spends nothing
    let mut held = Vec::new();
    for _ in 0..3 {
        let label = fresh("cc");
        let (st, j) = xrpc(&s, "vlpds.account.startSignup", signup(&label, json!({"captchaToken": "pass"}))).await;
        assert_eq!(st, 200, "{j}");
        held.push((j["signupToken"].as_str().unwrap().to_string(), format!("{label}@example.com")));
    }
    for (token, email) in &held[..2] {
        let (st, j) = confirm(&s, token, email).await;
        assert_eq!(st, 200, "{j}");
    }
    // the third waits, its sign-up and code kept
    let (token, email) = &held[2];
    let (st, j) = confirm(&s, token, email).await;
    assert_eq!((st, &j["message"]), (429, &json!("Too many sign-ups right now. Please try again later.")), "{j}");
    set_limits(&s, 1, json!({"signup-cluster-hour": {"points": 3}})).await;
    let (st, j) = confirm(&s, token, email).await;
    assert_eq!(st, 200, "{j}");
    assert!(s.app.account(j["did"].as_str().unwrap()).await.is_ok());

    // an invite isn't counted
    let code = admin(&s, "com.atproto.server.createInviteCode", json!({"useCount": 1})).await["code"].clone();
    let label = fresh("cc");
    let (st, j) = xrpc(&s, "vlpds.account.startSignup", signup(&label, json!({"inviteCode": code}))).await;
    assert_eq!(st, 200, "{j}");
    let (st, j) = confirm(&s, j["signupToken"].as_str().unwrap(), &format!("{label}@example.com")).await;
    assert_eq!(st, 200, "{j}");
    // counted in the bucket, where every node reads it
    assert_eq!(used(&s, "signup-hour").await, json!(3));
    assert_eq!(used(&s, "signup-day").await, json!(3));
    let rl = s
        .http
        .get(format!("{}/xrpc/vlpds.admin.getRateLimits", s.base))
        .basic_auth("admin", Some("dev-admin-token"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(rl.contains("signup-cluster-hour") && rl.contains("signup-cluster-day"), "{rl}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_mailed_link_confirms_a_captcha_sign_up_and_waits_on_the_caps() {
    let (url, _) = siteverify().await;
    let s = srv(&url, |_| {}).await;
    set_limits(&s, 0, json!({"signup-cluster-hour": {"points": 1}})).await;
    let label = fresh("cl");
    let (_, j) = xrpc(&s, "vlpds.account.startSignup", signup(&label, json!({"captchaToken": "pass"}))).await;
    let (st, j) = confirm(&s, j["signupToken"].as_str().unwrap(), &format!("{label}@example.com")).await;
    assert_eq!(st, 200, "{j}");
    let mut b = Browser::default();
    let (ru, (_, _, html)) = sign_up_page(&s, &mut b).await;
    let label = fresh("cl");
    let (st, h, html) = post_sign_up(&s, &mut b, &ru, &html, &label, Some("pass")).await;
    assert_eq!(st, 303, "{html}");
    let did = crate::email_confirm::pending_did(&h);
    let link = crate::email_confirm::link_of(&s, &format!("{label}@example.com")).await;
    let mut phone = Browser::default();
    let (st, _, html) = phone.get(&s, &format!("{}{link}", s.base)).await;
    assert_eq!(st, 200, "{html}");
    let t = hidden_field(&html, "t").unwrap();
    let (st, _, html) = phone.post(&s, "/oauth/sign-up/confirm", &[("id", &did), ("t", &t)]).await;
    assert_eq!(st, 429, "{html}");
    assert!(html.contains("open the link again later today"), "{html}");
    assert!(s.app.account(&did).await.is_err());
    // the code, typed in the tab that signed up, waits too
    let (_, _, html) = crate::email_confirm::check_page(&s, &mut b, &did).await;
    let code = crate::email_confirm::code_of(&s, &format!("{label}@example.com")).await;
    let pairs = [("action", "confirm"), ("code", code.as_str())];
    let (st, _, html) = crate::email_confirm::post_check(&s, &mut b, &did, &html, &pairs).await;
    assert_eq!(st, 429, "{html}");
    assert!(html.contains("try the same code again later today"), "{html}");
    assert!(html.contains(&format!("value=\"{code}\"")), "the code is kept: {html}");

    set_limits(&s, 1, json!({"signup-cluster-hour": {"points": 50}})).await;
    let (st, _, done) = phone.post(&s, "/oauth/sign-up/confirm", &[("id", &did), ("t", &t)]).await;
    assert_eq!(st, 200, "{done}");
    assert!(done.contains("Email confirmed"), "{done}");
    assert!(s.app.account(&did).await.is_ok());
    assert_eq!(used(&s, "signup-hour").await, json!(2));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_provider_sign_up_stays_invite_only_and_never_asks_for_a_captcha() {
    use crate::federated::{add_provider, post_signup, through_idp, Idp};
    let (url, calls) = siteverify().await;
    let s = srv(&url, |_| {}).await;
    let idp = Idp::start().await;
    add_provider(&s, &idp, "example", json!({"signup": "invite"})).await;
    let label = fresh("cf");
    let email = format!("{label}@example.com");
    idp.state.lock().email = Some(email.clone());
    let dk = DpopKey::new();
    let f = Flow::loopback("atproto", &dk);
    let mut b = Browser::default();
    let ru = f.request_uri(&s, &pkce(), "fd").await;
    let (_, _, html) = b.authorize(&s, &f, &ru).await;
    let start = crate::federated::href(&html, "/oauth/federated/start?provider=").unwrap();
    let (st, _, form) = through_idp(&s, &mut b, &start).await;
    assert_eq!(st, 200, "{form}");
    assert!(!form.contains("cf-turnstile"), "{form}");
    let (st, _, body) = post_signup(&s, &mut b, &form, &label, &email, "").await;
    assert_eq!(st, 400, "{body}");
    assert!(body.contains("invite code is required") && !body.contains("cf-turnstile"), "{body}");
    let code = admin(&s, "com.atproto.server.createInviteCode", json!({"useCount": 1})).await["code"]
        .as_str()
        .unwrap()
        .to_string();
    let (st, _, body) = post_signup(&s, &mut b, &body, &label, &email, &code).await;
    assert_eq!(st, 303, "{body}");
    assert!(calls.lock().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_account_moving_in_takes_a_captcha_in_place_of_an_invite() {
    use crate::common::TestAccount;
    let (verify, calls) = siteverify().await;
    let (plc, docs) = crate::migration::stub_plc().await;
    let old = crate::migration::pds(&plc, "did:web:old-pds.test").await;
    let captcha = Captcha::with_verify_url(Provider::Turnstile, SITE_KEY, SECRET, &verify).unwrap();
    let new = TestServer::spawn_with(move |c| {
        c.plc_url = plc;
        c.service_did = "did:web:new-pds.test".into();
        c.require_email_confirmation = true;
        c.invite_required = true;
        c.rate_limits_enabled = true;
        c.signup_captcha = Some(Arc::new(captcha));
    })
    .await;
    let new_did = new.pds_did().await;
    let mover = |a: &TestAccount, extra: J| {
        let h = format!("{}.vlpds.test", crate::common::unique_name("mv"));
        let mut body = json!({
            "handle": h,
            "email": format!("{}@example.com", h.replace('.', "-")),
            "password": crate::common::PASSWORD,
            "did": a.did,
        });
        body.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        body
    };
    let mut leaving = Vec::new();
    for _ in 0..3 {
        let a = old.create_account("mig").await;
        let doc = old.xrpc.get("com.atproto.identity.resolveDid", &[("did", &a.did)], &Auth::None).await.ok()["didDoc"]
            .clone();
        docs.lock().unwrap().insert(a.did.clone(), doc);
        leaving.push(a);
    }
    const LXM: &str = "com.atproto.server.createAccount";
    let auth = |a: &TestAccount| {
        let (old, a, aud) = (&old, a.clone(), new_did.clone());
        async move { Auth::Bearer(crate::migration::service_auth(old, &a, &aud, LXM).await) }
    };

    // no token: asked for one; no service auth: refused before the provider is asked
    let r = new.xrpc.post(LXM, &mover(&leaving[0], json!({})), &auth(&leaving[0]).await).await;
    r.err(400, "CaptchaRequired");
    let r = new.xrpc.post(LXM, &mover(&leaving[0], json!({"captchaToken": "pass"})), &Auth::None).await;
    assert_eq!(r.status, 401, "{}", r.text());
    let r = new.xrpc.post(LXM, &mover(&leaving[0], json!({"captchaToken": "pass"})), &auth(&leaving[1]).await).await;
    assert_eq!(r.status, 401, "{}", r.text());
    assert!(calls.lock().is_empty());
    // a failed token
    let r = new.xrpc.post(LXM, &mover(&leaving[0], json!({"captchaToken": "nope"})), &auth(&leaving[0]).await).await;
    r.err(400, "CaptchaFailed");

    // passed: the account moves in, spending the cluster caps
    let body =
        json!({"config": {"limiters": {"signup-cluster-hour": {"points": 1}}}, "ifVersion": 0, "actor": "it-test"});
    new.xrpc.post("vlpds.admin.updateRateLimits", &body, &Auth::Admin).await.ok();
    let r = new.xrpc.post(LXM, &mover(&leaving[0], json!({"captchaToken": "pass"})), &auth(&leaving[0]).await).await;
    assert_eq!(r.ok()["did"], json!(leaving[0].did));
    let r = new.xrpc.post(LXM, &mover(&leaving[1], json!({"captchaToken": "pass"})), &auth(&leaving[1]).await).await;
    r.err(429, "RateLimitExceeded");
    assert!(new.app.account(&leaving[1].did).await.is_err());

    // an invite skips the CAPTCHA and the caps
    let n = calls.lock().len();
    let code = new.xrpc.post("com.atproto.server.createInviteCode", &json!({"useCount": 1}), &Auth::Admin).await.ok()
        ["code"]
        .clone();
    let r = new.xrpc.post(LXM, &mover(&leaving[2], json!({"inviteCode": code})), &auth(&leaving[2]).await).await;
    assert_eq!(r.ok()["did"], json!(leaving[2].did));
    assert_eq!(calls.lock().len(), n);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_person_founds_three_groups_a_day() {
    let s = TestServer::spawn_with(|c| {
        c.spaces = true;
        c.groups = true;
        c.rate_limits_enabled = true;
    })
    .await;
    let alice = s.create_account("gcalice").await;
    // a handle refused costs nothing
    for _ in 0..4 {
        let r = s.xrpc.post("vlpds.groups.createGroup", &json!({"handle": "no_good!"}), &alice.auth()).await;
        r.err(400, "InvalidHandle");
    }
    let r = s.xrpc.post("vlpds.groups.createGroup", &json!({"handle": alice.handle}), &alice.auth()).await;
    r.err(400, "HandleNotAvailable");
    for _ in 0..3 {
        let body = json!({"handle": crate::common::unique_name("grp")});
        s.xrpc.post("vlpds.groups.createGroup", &body, &alice.auth()).await.ok();
    }
    let body = json!({"handle": crate::common::unique_name("grp")});
    let r = s.xrpc.post("vlpds.groups.createGroup", &body, &alice.auth()).await;
    r.err(429, "RateLimitExceeded");
    // another person isn't held to alice's
    let bob = s.create_account("gcbob").await;
    let body = json!({"handle": crate::common::unique_name("grp")});
    s.xrpc.post("vlpds.groups.createGroup", &body, &bob.auth()).await.ok();
    // the operator is exempt
    let handle = format!("{}.{}", crate::common::unique_name("grp"), crate::common::HANDLE_DOMAIN);
    let body = json!({"handle": handle, "founder": alice.did});
    s.xrpc.post("vlpds.admin.createGroup", &body, &Auth::Admin).await.ok();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_passkey_sign_up_checks_its_captcha_once_at_the_first_step() {
    use crate::common::webauthn::{Lie, SoftKey};
    use crate::passkeys::{creation_options, post_registration};
    let (url, calls) = siteverify().await;
    let s = srv(&url, |c| c.signup_methods = true).await;
    let dk = DpopKey::new();
    let f = Flow::loopback("atproto", &dk).with("prompt", "create");
    let mut b = Browser::default();
    let ru = f.request_uri(&s, &pkce(), "pk").await;
    let (st, h, html) = b.authorize(&s, &f, &ru).await;
    assert_eq!(st, 200, "{html}");
    let csp = h["content-security-policy"].to_str().unwrap();
    assert!(
        csp.contains("script-src 'sha256-") && csp.contains(" https://challenges.cloudflare.com; frame-src"),
        "{csp}"
    );
    assert!(html.find("class=\"captcha\"").unwrap() < html.find("id=\"su-pk\"").unwrap(), "{html}");
    let label = fresh("ck");
    let email = format!("{label}@example.com");
    let csrf = csrf_of(&html);
    let pairs = [
        ("request_uri", ru.as_str()),
        ("csrf", csrf.as_str()),
        ("method", "passkey"),
        ("handle", label.as_str()),
        ("email", email.as_str()),
    ];
    let (st, _, html) = b.post(&s, "/oauth/authorize/sign-up", &pairs).await;
    assert_eq!(st, 400, "{html}");
    assert!(html.contains("Please complete the CAPTCHA."), "{html}");
    let mut with_token = pairs.to_vec();
    with_token.push(("cf-turnstile-response", "pass"));
    let (st, _, html) = b.post(&s, "/oauth/authorize/sign-up", &with_token).await;
    assert_eq!(st, 200, "{html}");
    assert!(html.contains("Save your passkey"), "{html}");
    let mut key = SoftKey::synced(&s.base);
    let cred = key.register(&creation_options(&html), &Lie::default());
    let (st, h, body) = post_registration(&s, &mut b, &ru, &html, &cred).await;
    assert_eq!(st, 303, "{body}");
    assert_eq!(location_params(&h).0, "/oauth/sign-up/email");
    assert_eq!(calls.lock().len(), 1);
}

struct Moving {
    new: TestServer,
    old: TestServer,
    docs: crate::migration::Docs,
    new_did: String,
}

impl Moving {
    async fn start() -> Moving {
        let (verify, _) = siteverify().await;
        let (plc, docs) = crate::migration::stub_plc().await;
        let old = crate::migration::pds(&plc, "did:web:old-pds.test").await;
        let captcha = Captcha::with_verify_url(Provider::Turnstile, SITE_KEY, SECRET, &verify).unwrap();
        let new = TestServer::spawn_with(move |c| {
            c.plc_url = plc;
            c.service_did = "did:web:new-pds.test".into();
            c.require_email_confirmation = true;
            c.invite_required = true;
            c.rate_limits_enabled = true;
            c.signup_captcha = Some(Arc::new(captcha));
            // the cancelled moves are swept without --delete-after
            c.delete_after_min_hold = None;
        })
        .await;
        let new_did = new.pds_did().await;
        Moving { new, old, docs, new_did }
    }

    /// An account on the old server, its DID document served.
    async fn leaving(&self) -> crate::common::TestAccount {
        let a = self.old.create_account("mig").await;
        let q = [("did", a.did.as_str())];
        let doc = self.old.xrpc.get("com.atproto.identity.resolveDid", &q, &Auth::None).await.ok()["didDoc"].clone();
        self.docs.lock().unwrap().insert(a.did.clone(), doc);
        a
    }

    async fn move_in(&self, a: &crate::common::TestAccount, email: &str, extra: J) -> crate::common::Resp {
        const LXM: &str = "com.atproto.server.createAccount";
        let token = crate::migration::service_auth(&self.old, a, &self.new_did, LXM).await;
        let h = format!("{}.vlpds.test", crate::common::unique_name("mv"));
        let mut body = json!({"handle": h, "email": email, "password": crate::common::PASSWORD, "did": a.did});
        body.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        self.new.xrpc.post(LXM, &body, &Auth::Bearer(token)).await
    }

    /// The DID document now names this server and the account's key here.
    async fn point_here(&self, did: &str, auth: &Auth) {
        let rec = self.new.xrpc.get("com.atproto.identity.getRecommendedDidCredentials", &[], auth).await.ok();
        let key = rec["verificationMethods"]["atproto"].as_str().unwrap();
        let doc = json!({
            "@context": ["https://www.w3.org/ns/did/v1"],
            "id": did,
            "alsoKnownAs": rec["alsoKnownAs"],
            "verificationMethod": [{
                "id": format!("{did}#atproto"), "type": "Multikey", "controller": did,
                "publicKeyMultibase": key.strip_prefix("did:key:").unwrap(),
            }],
            "service": [{"id": "#atproto_pds", "type": "AtprotoPersonalDataServer", "serviceEndpoint": rec["services"]["atproto_pds"]["endpoint"]}],
        });
        self.docs.lock().unwrap().insert(did.to_string(), doc);
    }

    async fn mail_token(&self, email: &str, purpose: &str) -> String {
        let v = self.new.xrpc.get("vlpds.admin.getDevMail", &[("email", email)], &Auth::Admin).await.ok();
        let m = v["messages"].as_array().unwrap().iter().rev().find(|m| m["purpose"] == purpose);
        m.unwrap_or_else(|| panic!("no {purpose} mail to {email}: {v}"))["token"].as_str().unwrap().into()
    }

    async fn activated(&self, auth: &Auth) -> J {
        self.new.xrpc.get("com.atproto.server.checkAccountStatus", &[], auth).await.ok()["activated"].clone()
    }

    /// A sign-up here with `email`, confirmed.
    async fn sign_up(&self, email: &str) -> crate::common::Resp {
        let h = format!("{}.vlpds.test", crate::common::unique_name("su"));
        let body = json!({"handle": h, "email": email, "password": crate::common::PASSWORD, "captchaToken": "pass"});
        let r = self.new.xrpc.post("vlpds.account.startSignup", &body, &Auth::None).await;
        if r.status != 200 {
            return r;
        }
        let code = self.mail_token(email, "confirm_signup").await;
        let body = json!({"signupToken": r.json["signupToken"], "code": code});
        self.new.xrpc.post("vlpds.account.confirmSignup", &body, &Auth::None).await
    }
}

fn session(created: &J) -> Auth {
    Auth::Bearer(created["accessJwt"].as_str().unwrap().to_string())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_captcha_move_in_waits_on_its_email_to_activate() {
    let m = Moving::start().await;
    let alice = m.leaving().await;
    let email = format!("{}@example.com", crate::common::unique_name("mv"));
    let created = m.move_in(&alice, &email, json!({"captchaToken": "pass"})).await.ok();
    assert_eq!(created["vlpds"], json!({"emailConfirmationRequired": true, "emailSent": true}), "{created}");
    let auth = session(&created);

    // the DID document is checked first, as for any move
    m.new.xrpc.post_empty("com.atproto.server.activateAccount", &auth).await.err(400, "InvalidRequest");
    m.point_here(&alice.did, &auth).await;
    let r = m.new.xrpc.post_empty("com.atproto.server.activateAccount", &auth).await;
    r.err(400, "EmailConfirmationRequired");
    assert_eq!(m.activated(&auth).await, json!(false));
    // deactivated meanwhile: no writes, nothing served
    let post = json!({"$type": "app.bsky.feed.post", "text": "hi", "createdAt": "2026-12-11T00:00:00Z"});
    let probe = json!({"repo": alice.did, "collection": "app.bsky.feed.post", "record": post});
    m.new.xrpc.post("com.atproto.repo.createRecord", &probe, &auth).await.err(401, "AccountDeactivated");
    let q = [("did", alice.did.as_str())];
    m.new.xrpc.get("com.atproto.sync.getLatestCommit", &q, &Auth::None).await.err(400, "RepoDeactivated");

    // the mailed token confirms the address and finishes the move
    let token = m.mail_token(&email, "confirm_email").await;
    let body = json!({"email": email, "token": token});
    m.new.xrpc.post("com.atproto.server.confirmEmail", &body, &auth).await.ok();
    assert_eq!(m.activated(&auth).await, json!(true));
    // the address is the account's now
    let r = m.sign_up(&email).await;
    assert_eq!(r.status, 400, "{}", r.text());
    assert!(r.text().contains("Email already taken"), "{}", r.text());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unconfirmed_move_in_holds_no_claim_on_its_email() {
    let m = Moving::start().await;
    let bob = m.leaving().await;
    let email = format!("{}@example.com", crate::common::unique_name("mv"));
    let created = m.move_in(&bob, &email, json!({"captchaToken": "pass"})).await.ok();
    let auth = session(&created);
    let token = m.mail_token(&email, "confirm_email").await;

    // the address's owner signs up with it, and another move-in may name it
    let r = m.sign_up(&email).await;
    assert_eq!(r.status, 200, "{}", r.text());
    let carol = m.leaving().await;
    let r = m.move_in(&carol, &email, json!({"captchaToken": "pass"})).await;
    assert_eq!(r.status, 200, "{}", r.text());

    // the first move-in can't confirm it any more: it's another account's
    let body = json!({"email": email, "token": token});
    let r = m.new.xrpc.post("com.atproto.server.confirmEmail", &body, &auth).await;
    r.err(400, "InvalidRequest");
    assert!(r.text().contains("already in use"), "{}", r.text());
    m.point_here(&bob.did, &auth).await;
    m.new.xrpc.post_empty("com.atproto.server.activateAccount", &auth).await.err(400, "EmailConfirmationRequired");

    // with an address of its own it confirms and moves in
    let other = format!("{}@example.com", crate::common::unique_name("mv"));
    m.new.xrpc.post("com.atproto.server.updateEmail", &json!({"email": other}), &auth).await.ok();
    m.new.xrpc.post_empty("com.atproto.server.requestEmailConfirmation", &auth).await.ok();
    let token = m.mail_token(&other, "confirm_email").await;
    m.new.xrpc.post("com.atproto.server.confirmEmail", &json!({"email": other, "token": token}), &auth).await.ok();
    assert_eq!(m.activated(&auth).await, json!(true));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn captcha_move_ins_share_the_networks_sign_up_limit_and_invites_are_unchanged() {
    let m = Moving::start().await;
    let body =
        json!({"config": {"limiters": {"signup-pending-ip": {"points": 2}}}, "ifVersion": 0, "actor": "it-test"});
    m.new.xrpc.post("vlpds.admin.updateRateLimits", &body, &Auth::Admin).await.ok();
    let mail = || format!("{}@example.com", crate::common::unique_name("mv"));
    let a = m.leaving().await;
    m.move_in(&a, &mail(), json!({"captchaToken": "pass"})).await.ok();
    m.sign_up(&mail()).await.ok();
    let b = m.leaving().await;
    let r = m.move_in(&b, &mail(), json!({"captchaToken": "pass"})).await;
    r.err(429, "RateLimitExceeded");
    assert_eq!(r.json["message"], json!("Too many sign-ups from your network. Please try again later."));

    // an invite: no CAPTCHA, no limit of the network's, the address claimed, activation as before
    let code = m.new.xrpc.post("com.atproto.server.createInviteCode", &json!({"useCount": 1}), &Auth::Admin).await.ok()
        ["code"]
        .clone();
    let email = mail();
    let created = m.move_in(&b, &email, json!({"inviteCode": code})).await.ok();
    assert!(created.get("vlpds").is_none(), "{created}");
    let auth = session(&created);
    m.point_here(&b.did, &auth).await;
    m.new.xrpc.post_empty("com.atproto.server.activateAccount", &auth).await.ok();
    assert_eq!(m.activated(&auth).await, json!(true));
    let r = m.sign_up(&email).await;
    assert!(r.text().contains("Email already taken"), "{}", r.text());
}

async fn sweep_in(m: &Moving, days: i64) -> vlpds::xrpc::scheduled_deletion::Swept {
    let at = chrono::Utc::now() + chrono::Duration::days(days);
    vlpds::xrpc::scheduled_deletion::sweep(&m.new.app, at, 100).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_move_in_unconfirmed_for_seven_days_is_cancelled() {
    let m = Moving::start().await;
    let dave = m.leaving().await;
    let email = format!("{}@example.com", crate::common::unique_name("mv"));
    let handle = format!("{}.vlpds.test", crate::common::unique_name("mv"));
    let created = m.move_in(&dave, &email, json!({"captchaToken": "pass", "handle": handle})).await.ok();
    let auth = session(&created);
    let v = m.new.xrpc.get("vlpds.admin.getDevMail", &[("email", email.as_str())], &Auth::Admin).await.ok();
    let body = v["messages"].as_array().unwrap().last().unwrap()["body"].as_str().unwrap().to_string();
    assert!(body.contains("Confirm within 7 days to finish moving your account here."), "{body}");
    assert!(body.contains("If you've already pointed your account at this server, confirm now"), "{body}");
    let s = m.new.xrpc.get("com.atproto.server.getSession", &[], &auth).await.ok();
    let at = chrono::DateTime::parse_from_rfc3339(s["deletionScheduledAt"].as_str().unwrap()).unwrap();
    let days = (at.to_utc() - chrono::Utc::now()).num_hours();
    assert!((7 * 24 - 1..=7 * 24).contains(&days), "{s}");

    assert_eq!(sweep_in(&m, 6).await.unconfirmed, 0);
    assert!(m.new.app.account(&dave.did).await.is_ok());
    let swept = sweep_in(&m, 8).await;
    assert_eq!((swept.unconfirmed, swept.deleted), (1, 1), "{swept:?}");
    assert!(m.new.app.account(&dave.did).await.is_err());
    // its handle is free again
    let erin = m.leaving().await;
    let r = m.move_in(&erin, &email, json!({"captchaToken": "pass", "handle": handle})).await;
    assert_eq!(r.status, 200, "{}", r.text());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn confirming_first_keeps_the_move_and_activation_still_works() {
    let m = Moving::start().await;
    let fay = m.leaving().await;
    let email = format!("{}@example.com", crate::common::unique_name("mv"));
    let created = m.move_in(&fay, &email, json!({"captchaToken": "pass"})).await.ok();
    let auth = session(&created);
    let token = m.mail_token(&email, "confirm_email").await;
    m.new.xrpc.post("com.atproto.server.confirmEmail", &json!({"email": email, "token": token}), &auth).await.ok();
    assert_eq!(m.activated(&auth).await, json!(false));
    let s = m.new.xrpc.get("com.atproto.server.getSession", &[], &auth).await.ok();
    assert!(s.get("deletionScheduledAt").is_none(), "{s}");
    assert_eq!(sweep_in(&m, 8).await.deleted, 0);
    m.point_here(&fay.did, &auth).await;
    m.new.xrpc.post_empty("com.atproto.server.activateAccount", &auth).await.ok();
    assert_eq!(m.activated(&auth).await, json!(true));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn deactivating_a_waiting_move_in_only_brings_its_deadline_closer() {
    let m = Moving::start().await;
    let gus = m.leaving().await;
    let email = format!("{}@example.com", crate::common::unique_name("mv"));
    let created = m.move_in(&gus, &email, json!({"captchaToken": "pass"})).await.ok();
    let auth = session(&created);
    let deadline = || async {
        let s = m.new.xrpc.get("com.atproto.server.getSession", &[], &auth).await.ok();
        s["deletionScheduledAt"].as_str().map(str::to_string)
    };
    let first = deadline().await.expect("a deadline");
    let later = (chrono::Utc::now() + chrono::Duration::days(365)).to_rfc3339();
    for body in [json!({}), json!({"deleteAfter": later})] {
        m.new.xrpc.post("com.atproto.server.deactivateAccount", &body, &auth).await.ok();
        assert_eq!(deadline().await.as_deref(), Some(first.as_str()), "{body}");
    }
    let sooner = (chrono::Utc::now() + chrono::Duration::days(1)).to_rfc3339();
    m.new.xrpc.post("com.atproto.server.deactivateAccount", &json!({"deleteAfter": sooner}), &auth).await.ok();
    assert_ne!(deadline().await.as_deref(), Some(first.as_str()));
    assert_eq!(sweep_in(&m, 2).await.unconfirmed, 1);
    assert!(m.new.app.account(&gus.did).await.is_err());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_operator_activating_a_waiting_move_in_vouches_for_it() {
    let m = Moving::start().await;
    let hal = m.leaving().await;
    let email = format!("{}@example.com", crate::common::unique_name("mv"));
    let created = m.move_in(&hal, &email, json!({"captchaToken": "pass"})).await.ok();
    let auth = session(&created);
    let body = json!({"subject": crate::common::repo_ref(&hal.did), "deactivated": {"applied": false}});
    m.new.xrpc.post("com.atproto.admin.updateSubjectStatus", &body, &Auth::Admin).await.ok();
    assert_eq!(m.activated(&auth).await, json!(true));
    // no longer a waiting move-in: its address is claimed, no deadline comes back
    let r = m.sign_up(&email).await;
    assert!(r.text().contains("Email already taken"), "{}", r.text());
    m.new.xrpc.post("com.atproto.server.deactivateAccount", &json!({}), &auth).await.ok();
    let s = m.new.xrpc.get("com.atproto.server.getSession", &[], &auth).await.ok();
    assert!(s.get("deletionScheduledAt").is_none(), "{s}");
    assert_eq!(sweep_in(&m, 30).await.deleted, 0);
    assert!(m.new.app.account(&hal.did).await.is_ok());
}
