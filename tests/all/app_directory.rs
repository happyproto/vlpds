//! Scoped app passwords started from an app (`--app-directory`,
//! src/xrpc/app_directory.rs): search the directory, find the picked app's
//! client metadata on its site, and get its scope with `include:` sets
//! expanded into scopes an app password may carry.
use crate::common::*;

const LISTING: &str = "at://did:plc:appdirtest/fyi.atstore.listing.detail/3abc";

/// One local server standing in for both the directory and the app's site:
/// the listing points at `/app`, and the client metadata is at the first
/// well-known path the PDS probes.
async fn serve_directory(scope: &'static str) -> (String, String) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let client_id = format!("{base}/.well-known/oauth-client-metadata.json");
    let md = json!({
        "client_id": client_id,
        "client_name": "Test Boards",
        "client_uri": base.clone(),
        "redirect_uris": ["https://boards.example.com/callback"],
        "scope": scope,
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
        "token_endpoint_auth_method": "none",
        "application_type": "web",
        "dpop_bound_access_tokens": true,
    });
    let listing = json!({
        "uri": LISTING, "name": "Test Boards", "tagline": "Boards for testing", "description": "",
        "category": "Productivity", "accent": "blue", "reviewCount": 0, "priceLabel": "GET",
        "appTags": [], "categorySlugs": [],
    });
    let detail = json!({"listing": listing, "isStoreManaged": false, "externalUrl": format!("{base}/app")});
    let search = json!({"listings": [listing, {"name": "No URI"}]});
    let router = axum::Router::new()
        .route(
            "/xrpc/fyi.atstore.directory.searchListings",
            axum::routing::get(move || std::future::ready(axum::Json(search.clone()))),
        )
        .route(
            "/xrpc/fyi.atstore.directory.getListing",
            axum::routing::get(move |q: axum::extract::Query<std::collections::HashMap<String, String>>| {
                let detail = detail.clone();
                async move {
                    if q.get("uri").map(String::as_str) == Some(LISTING) {
                        (axum::http::StatusCode::OK, axum::Json(detail))
                    } else {
                        (axum::http::StatusCode::BAD_REQUEST, axum::Json(json!({"error": "ListingNotFound"})))
                    }
                }
            }),
        )
        .route(
            "/.well-known/oauth-client-metadata.json",
            axum::routing::get(move || std::future::ready(axum::Json(md.clone()))),
        );
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    (base, client_id)
}

/// Publishes a permission set from `publisher` and pins its NSID's
/// authority there.
async fn publish_set(s: &TestServer, publisher: &TestAccount, nsid: &str) {
    let lex = json!({
        "$type": "com.atproto.lexicon.schema",
        "lexicon": 1,
        "id": nsid,
        "defs": {"main": {
            "type": "permission-set",
            "title": "Boards",
            "permissions": [
                {"type": "permission", "resource": "repo", "collection": ["com.example.appdir.board", "com.example.appdir.card"]},
            ],
        }},
    });
    let body = json!({"repo": publisher.did, "collection": "com.atproto.lexicon.schema", "rkey": nsid, "record": lex, "validate": false});
    s.xrpc.post("com.atproto.repo.createRecord", &body, &publisher.auth()).await.ok();
    vlpds::oauth::lexicon::override_authority(&vlpds::oauth::lexicon::nsid_authority(nsid), &publisher.did);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn off_without_a_directory() {
    let s = TestServer::spawn_with(|_| {}).await;
    let a = s.create_account("appdiroff").await;
    s.xrpc.get("vlpds.account.searchApps", &[("q", "x")], &a.auth()).await.err(501, "MethodNotImplemented");
    s.xrpc.get("vlpds.account.getAppScopes", &[("uri", LISTING)], &a.auth()).await.err(501, "MethodNotImplemented");
    let d = s.xrpc.get("com.atproto.server.describeServer", &[], &Auth::None).await.ok();
    assert!(d["vlpds"]["appDirectory"].is_null(), "{d}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_apps_scopes_start_a_scoped_app_password() {
    let set = "com.example.appdir.boardsPerms";
    let missing = "com.example.appdir.missingPerms";
    let scope: &'static str =
        "atproto include:com.example.appdir.boardsPerms blob:image/* include:com.example.appdir.missingPerms";
    let (base, client_id) = serve_directory(scope).await;
    let dir = base.clone();
    let s = TestServer::spawn_with(move |c| c.app_directory = Some(dir)).await;
    let publisher = s.create_account("appdirpub").await;
    let a = s.create_account("appdir").await;
    publish_set(&s, &publisher, set).await;
    // a set that isn't published: left out, with why
    vlpds::oauth::lexicon::override_authority(&vlpds::oauth::lexicon::nsid_authority(missing), &publisher.did);

    let d = s.xrpc.get("com.atproto.server.describeServer", &[], &Auth::None).await.ok();
    assert_eq!(d["vlpds"]["appDirectory"], json!("127.0.0.1"), "{d}");

    // search: only listings with a URI and a name
    let r = s.xrpc.get("vlpds.account.searchApps", &[("q", "boards")], &a.auth()).await.ok();
    assert_eq!(
        r["apps"],
        json!([{"uri": LISTING, "name": "Test Boards", "tagline": "Boards for testing", "category": "Productivity"}])
    );

    // a listing: its site is probed for client metadata
    let r = s.xrpc.get("vlpds.account.getAppScopes", &[("uri", LISTING)], &a.auth()).await.ok();
    assert_eq!(r["clientId"], json!(client_id));
    assert_eq!(r["name"], json!("Test Boards"));
    assert_eq!(r["requested"], json!(scope));
    let scopes = r["scopes"].as_str().unwrap();
    assert!(!scopes.contains("include:"), "{r}");
    for want in ["atproto", "blob:image/*"] {
        assert!(scopes.split(' ').any(|x| x == want), "{want} in {r}");
    }
    assert!(scopes.contains("com.example.appdir.board") && scopes.contains("com.example.appdir.card"), "{r}");
    assert_eq!(r["sets"], json!([{"nsid": set, "title": "Boards"}]));
    let skipped = r["skipped"].as_array().unwrap();
    assert_eq!(skipped.len(), 1, "{r}");
    assert_eq!(skipped[0]["scope"], json!(format!("include:{missing}")));

    // the same by client ID
    let by_id = s.xrpc.get("vlpds.account.getAppScopes", &[("clientId", &client_id)], &a.auth()).await.ok();
    assert_eq!(by_id["scopes"], r["scopes"]);

    // the scopes are ones createAppPassword takes
    let p = s
        .xrpc
        .post("com.atproto.server.createAppPassword", &json!({"name": "boards", "scopes": scopes}), &a.auth())
        .await
        .ok();
    assert_eq!(p["scopes"], json!(scopes));

    // an unknown listing is the directory's error; a site with no metadata is NoClientMetadata
    s.xrpc
        .get(
            "vlpds.account.getAppScopes",
            &[("uri", "at://did:plc:appdirtest/fyi.atstore.listing.detail/nope")],
            &a.auth(),
        )
        .await
        .err(400, "ListingNotFound");
    s.xrpc
        .get("vlpds.account.getAppScopes", &[("clientId", &format!("{base}/nothing.json"))], &a.auth())
        .await
        .err(400, "NoClientMetadata");
    s.xrpc.get("vlpds.account.getAppScopes", &[], &a.auth()).await.err(400, "InvalidRequest");

    // an app password can't use it
    let ap = s.xrpc.post("com.atproto.server.createAppPassword", &json!({"name": "plain"}), &a.auth()).await.ok();
    let sess = s.create_session(&a.handle, ap["password"].as_str().unwrap()).await.ok();
    let ap_auth = Auth::Bearer(sess["accessJwt"].as_str().unwrap().into());
    s.xrpc.get("vlpds.account.searchApps", &[], &ap_auth).await.err_status(400);
}
