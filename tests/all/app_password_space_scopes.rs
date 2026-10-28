//! `space:` scopes on scoped app passwords (`--spaces`;
//! docs/oauth-2fa.md, docs/spaces/reading.md "Only with a space: grant"):
//! the only way an app password reaches space data.

use crate::common::spaces::SpaceClient;
use crate::common::*;

const TYPE: &str = "com.example.group";
const COLL: &str = "com.example.post";
const OWNER: &str =
    "space:com.example.group?collection=com.example.post&action=read&action=create&manage=create&manage=update";

async fn spawn(f: impl FnOnce(&mut vlpds::server::Config) + Send + 'static) -> TestServer {
    TestServer::spawn_with(move |c| {
        c.spaces = true;
        f(c);
    })
    .await
}

fn rec(text: &str) -> J {
    json!({"$type": COLL, "text": text, "createdAt": "2026-10-01T00:00:00.000Z"})
}

fn bearer(j: &J, field: &str) -> Auth {
    Auth::Bearer(j[field].as_str().unwrap().into())
}

async fn space_write(s: &TestServer, auth: &Auth, space: &str, repo: &str) -> Resp {
    let body = json!({"space": space, "repo": repo, "collection": COLL, "record": rec("hi")});
    s.xrpc.post("com.atproto.space.createRecord", &body, auth).await
}

async fn space_read(s: &TestServer, auth: &Auth, space: &str, repo: &str, rkey: &str) -> Resp {
    let q = [("space", space), ("repo", repo), ("collection", COLL), ("rkey", rkey)];
    s.xrpc.get("com.atproto.space.getRecord", &q, auth).await
}

async fn repo_write(s: &TestServer, auth: &Auth, repo: &str, collection: &str) -> Resp {
    let body = json!({"repo": repo, "collection": collection, "record": {"$type": collection, "text": "x", "createdAt": now_iso()}});
    s.xrpc.post("com.atproto.repo.createRecord", &body, auth).await
}

/// Scoped app passwords may carry `space:` scopes (with `--spaces`); an
/// unscoped app password and a password session still get no space data.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn scoped_app_passwords_carry_space_scopes() {
    let s = spawn(|_| {}).await;
    let a = SpaceClient::new(&s, "spap", OWNER).await;
    let space = a.create_space(TYPE, "main").await;
    let w = a.create_record(&space, COLL, Some("r1"), rec("x")).await.ok();
    assert!(w["uri"].is_string());
    let session = Auth::Bearer(a.session_jwt.clone());
    let app_pw = |body: J| {
        let session = session.clone();
        let s = &s;
        let handle = a.handle.clone();
        async move {
            let p = s.xrpc.post("com.atproto.server.createAppPassword", &body, &session).await.ok();
            let j = s.create_session(&handle, p["password"].as_str().unwrap()).await.ok();
            bearer(&j, "accessJwt")
        }
    };
    let plain = app_pw(json!({"name": "plain", "privileged": true})).await;
    // a password session: no space: grant at all; an unscoped app password:
    // the reference's token-scope refusal (as upstream since the Nov 17 alpha)
    space_read(&s, &session, &space, &a.did, "r1").await.err(403, "InsufficientScope");
    space_write(&s, &session, &space, &a.did).await.err(403, "InsufficientScope");
    space_read(&s, &plain, &space, &a.did, "r1").await.err(400, "InvalidToken");
    space_write(&s, &plain, &space, &a.did).await.err(400, "InvalidToken");

    let scope = format!("space:{TYPE}?authority={}&collection={COLL}&action=read&action=create", a.did);
    let scoped = app_pw(json!({"name": "spaces", "scopes": scope})).await;
    space_read(&s, &scoped, &space, &a.did, "r1").await.ok();
    space_write(&s, &scoped, &space, &a.did).await.ok();
    // held to it: another collection, a delete, a repo write
    let body = json!({"space": space, "repo": a.did, "collection": "com.example.other", "record": rec("x")});
    s.xrpc.post("com.atproto.space.createRecord", &body, &scoped).await.err(403, "ScopeMissingError");
    let body = json!({"space": space, "repo": a.did, "collection": COLL, "rkey": "r1"});
    s.xrpc.post("com.atproto.space.deleteRecord", &body, &scoped).await.err(403, "ScopeMissingError");
    repo_write(&s, &scoped, &a.did, "app.bsky.feed.post").await.err(403, "ScopeMissingError");
    // the listing shows them
    let list = s.xrpc.get("com.atproto.server.listAppPasswords", &[], &session).await.ok();
    let p = list["passwords"].as_array().unwrap().iter().find(|p| p["name"] == "spaces").unwrap().clone();
    assert_eq!(p["scopes"], json!(scope));

    // concrete grants only: no `self`, and a grant that writes lists its collections
    for bad in
        [format!("space:{TYPE}?collection={COLL}&action=create"), format!("space:{TYPE}?authority=*&action=create")]
    {
        let body = json!({"name": "bad", "scopes": bad});
        s.xrpc.post("com.atproto.server.createAppPassword", &body, &session).await.err(400, "InvalidRequest");
    }
    // without --spaces a space scope is no scope at all
    let off = TestServer::spawn().await;
    let b = off.create_account("spapoff").await;
    let body = json!({"name": "x", "scopes": format!("space:{TYPE}?authority=*&action=read")});
    off.xrpc.post("com.atproto.server.createAppPassword", &body, &b.auth()).await.err(400, "InvalidRequest");
}
