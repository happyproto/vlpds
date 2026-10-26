//! Controlled accounts (`--controlled-accounts`, docs/controlled-accounts.md):
//! accounts with controller DIDs instead of a password and an email, and the
//! character passwords a controller signs them in with.
use crate::common::*;
use std::sync::Arc;
use vlatproto::crypto::Keypair;
use vlpds::plc::mock::MockPlc;

async fn server(limit: u32) -> TestServer {
    TestServer::spawn_with(move |c| {
        c.controlled_accounts = true;
        c.controlled_accounts_per_controller = limit;
    })
    .await
}

fn handle(prefix: &str) -> String {
    format!("{}.{HANDLE_DOMAIN}", unique_name(prefix))
}

async fn create(s: &TestServer, auth: &Auth, prefix: &str) -> Resp {
    let body = json!({"handle": handle(prefix), "displayName": "Goblin Rider"});
    s.xrpc.post("vlpds.account.createControlledAccount", &body, auth).await
}

/// (did, handle)
async fn character(s: &TestServer, ctrl: &TestAccount, prefix: &str) -> (String, String) {
    let j = create(s, &ctrl.auth(), prefix).await.ok();
    (j["did"].as_str().unwrap().into(), j["handle"].as_str().unwrap().into())
}

async fn app_password(s: &TestServer, ctrl: &TestAccount, name: &str, characters: J, scopes: Option<&str>) -> Resp {
    let mut body = json!({"name": name});
    if !characters.is_null() {
        body["characters"] = characters;
    }
    if let Some(sc) = scopes {
        body["scopes"] = json!(sc);
    }
    s.xrpc.post("com.atproto.server.createAppPassword", &body, &ctrl.auth()).await
}

async fn password(s: &TestServer, ctrl: &TestAccount, name: &str, characters: J, scopes: Option<&str>) -> String {
    app_password(s, ctrl, name, characters, scopes).await.ok()["password"].as_str().unwrap().into()
}

/// (access, refresh)
async fn login(s: &TestServer, ident: &str, pw: &str) -> (Auth, Auth) {
    let j = s.create_session(ident, pw).await.ok();
    (Auth::Bearer(j["accessJwt"].as_str().unwrap().into()), Auth::Bearer(j["refreshJwt"].as_str().unwrap().into()))
}

async fn write(s: &TestServer, auth: &Auth, repo: &str, collection: &str) -> Resp {
    let body = json!({"repo": repo, "collection": collection, "record": {"$type": collection, "text": "hp 7", "createdAt": now_iso()}});
    s.xrpc.post("com.atproto.repo.createRecord", &body, auth).await
}

async fn refresh(s: &TestServer, refresh: &Auth) -> Resp {
    s.xrpc.post_empty("com.atproto.server.refreshSession", refresh).await
}

async fn set_controllers(s: &TestServer, did: &str, controllers: J, remove_password: bool) -> J {
    let body = json!({"did": did, "controllers": controllers, "removePassword": remove_password});
    s.xrpc.post("vlpds.admin.setAccountControllers", &body, &Auth::Admin).await.ok()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn off_by_default() {
    let s = TestServer::spawn().await;
    let a = s.create_account("ctloff").await;
    create(&s, &a.auth(), "gob").await.err(501, "MethodNotImplemented");
    app_password(&s, &a, "game", json!(["*"]), None).await.err(501, "MethodNotImplemented");
    let body = json!({"did": a.did, "controllers": ["did:plc:aaaaaaaaaaaaaaaaaaaaaaaa"]});
    s.xrpc.post("vlpds.admin.setAccountControllers", &body, &Auth::Admin).await.err(501, "MethodNotImplemented");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_controller_creates_accounts_up_to_its_limit() {
    let s = server(2).await;
    let ctrl = s.create_account("ctl").await;
    let (g1, _) = character(&s, &ctrl, "gob").await;
    character(&s, &ctrl, "cow").await;
    // the initial profile is in the repo
    let p = s.get_record(&g1, "app.bsky.actor.profile", "self").await.ok();
    assert_eq!(p["value"]["displayName"], json!("Goblin Rider"));

    create(&s, &ctrl.auth(), "pig").await.err(400, "ControlledAccountLimit");
    let list = s.xrpc.get("vlpds.account.listControlledAccounts", &[], &ctrl.auth()).await.ok();
    assert_eq!(list["accounts"].as_array().unwrap().len(), 2);
    assert_eq!(list["limit"], json!(2));
    assert_eq!(list["accounts"][0]["controllers"], json!([ctrl.did]));

    // the operator's override raises it; clearing it restores the default
    let body = json!({"did": ctrl.did, "limit": 3});
    let v = s.xrpc.post("vlpds.admin.setControlledAccountLimit", &body, &Auth::Admin).await.ok();
    assert_eq!((&v["limit"], &v["override"], &v["default"]), (&json!(3), &json!(3), &json!(2)));
    character(&s, &ctrl, "pig").await;
    create(&s, &ctrl.auth(), "hen").await.err(400, "ControlledAccountLimit");
    let body = json!({"did": ctrl.did, "limit": null});
    let v = s.xrpc.post("vlpds.admin.setControlledAccountLimit", &body, &Auth::Admin).await.ok();
    assert_eq!((&v["limit"], &v["override"]), (&json!(2), &J::Null));
    create(&s, &ctrl.auth(), "hen").await.err(400, "ControlledAccountLimit");
    // 0: unlimited
    let body = json!({"did": ctrl.did, "limit": 0});
    s.xrpc.post("vlpds.admin.setControlledAccountLimit", &body, &Auth::Admin).await.ok();
    character(&s, &ctrl, "hen").await;

    // the console's view, also on getSubject
    let subj = s.xrpc.get("vlpds.admin.getSubject", &[("did", ctrl.did.as_str())], &Auth::Admin).await.ok();
    assert_eq!(subj["controlled"]["controls"].as_array().unwrap().len(), 4);
    let subj = s.xrpc.get("vlpds.admin.getSubject", &[("did", g1.as_str())], &Auth::Admin).await.ok();
    assert_eq!(subj["controlled"]["controllers"], json!([ctrl.did]));
    let log = s.xrpc.get("vlpds.admin.getAuditLog", &[("did", ctrl.did.as_str())], &Auth::Admin).await.ok();
    let n = log["entries"].as_array().unwrap().iter().filter(|e| e["action"] == "controlled.limit").count();
    assert_eq!(n, 3);

    // only the controller's full session creates them
    let app_pw = password(&s, &ctrl, "plain", J::Null, None).await;
    let (ap, _) = login(&s, &ctrl.handle, &app_pw).await;
    create(&s, &ap, "elf").await.client_err();
    // and a controlled account can't control others
    let body = json!({"account": g1});
    let gs = s.xrpc.post("vlpds.account.createControlledSession", &body, &ctrl.auth()).await.ok();
    let g_auth = Auth::Bearer(gs["accessJwt"].as_str().unwrap().into());
    create(&s, &g_auth, "elf").await.err(400, "InvalidRequest");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_controlled_account_has_no_password_and_no_email() {
    let s = server(10).await;
    let ctrl = s.create_account("ctl").await;
    let (g1, h1) = character(&s, &ctrl, "gob").await;
    // nothing signs it in by password: not the controller's either
    s.create_session(&h1, &ctrl.password).await.err_status(401);
    s.create_session(&g1, "").await.err_status(401);
    let info = s.account_info(&g1).await.ok();
    assert!(info["email"].is_null(), "{info}");
    // its controller gets a full session for it
    let body = json!({"account": h1});
    let gs = s.xrpc.post("vlpds.account.createControlledSession", &body, &ctrl.auth()).await.ok();
    assert_eq!(gs["did"], json!(g1));
    assert!(gs["email"].is_null());
    let g_auth = Auth::Bearer(gs["accessJwt"].as_str().unwrap().into());
    write(&s, &g_auth, &g1, "app.bsky.feed.post").await.ok();
    // nobody else does
    let other = s.create_account("other").await;
    s.xrpc.post("vlpds.account.createControlledSession", &body, &other.auth()).await.err(400, "InvalidRequest");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_character_password_signs_in_only_the_characters_it_names() {
    let s = server(10).await;
    let ctrl = s.create_account("ctl").await;
    let (g1, h1) = character(&s, &ctrl, "gob").await;
    let (g2, h2) = character(&s, &ctrl, "cow").await;
    let pw = password(&s, &ctrl, "game", json!([g1]), None).await;

    let (a1, _) = login(&s, &h1, &pw).await;
    let sess = s.get_session(&a1).await.ok();
    assert_eq!(sess["did"], json!(g1));
    assert_eq!(
        jwt_claims(match &a1 {
            Auth::Bearer(t) => t,
            _ => unreachable!(),
        })["scope"],
        json!("com.atproto.appPass")
    );
    write(&s, &a1, &g1, "actor.rpg.stats").await.ok();
    // not another character's repo, nor the controller's own
    write(&s, &a1, &g2, "actor.rpg.stats").await.err_status(401);
    write(&s, &a1, &ctrl.did, "actor.rpg.stats").await.err_status(401);
    // it signs in neither the unnamed character nor the controller itself
    s.create_session(&h2, &pw).await.err_status(401);
    s.create_session(&ctrl.handle, &pw).await.err_status(401);
    s.create_session(&ctrl.did, &pw).await.err_status(401);

    // `*`: every account the controller controls
    let all = password(&s, &ctrl, "all", json!(["*"]), None).await;
    let (a2, _) = login(&s, &g2, &all).await;
    write(&s, &a2, &g2, "actor.rpg.stats").await.ok();
    s.create_session(&ctrl.handle, &all).await.err_status(401);

    // only accounts it controls, and never privileged
    let stranger = s.create_account("stranger").await;
    app_password(&s, &ctrl, "x", json!([stranger.did]), None).await.err(400, "InvalidRequest");
    let body = json!({"name": "y", "characters": ["*"], "privileged": true});
    s.xrpc.post("com.atproto.server.createAppPassword", &body, &ctrl.auth()).await.err(400, "InvalidRequest");
    let list = s.xrpc.get("com.atproto.server.listAppPasswords", &[], &ctrl.auth()).await.ok();
    let game = list["passwords"].as_array().unwrap().iter().find(|p| p["name"] == "game").unwrap().clone();
    assert_eq!(game["characters"], json!([g1]));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_character_session_cant_change_the_account() {
    let plc = MockPlc::start().await;
    let url = plc.url.clone();
    let s = TestServer::spawn_with(move |c| {
        use_plc(c, url, Arc::new(Keypair::generate()));
        c.controlled_accounts = true;
    })
    .await;
    let ctrl = s.create_account("ctl").await;
    let (g1, h1) = character(&s, &ctrl, "gob").await;
    let pw = password(&s, &ctrl, "game", json!(["*"]), None).await;
    let (a1, _) = login(&s, &h1, &pw).await;
    let refused = [
        ("com.atproto.server.createAppPassword", json!({"name": "more"})),
        ("com.atproto.identity.updateHandle", json!({"handle": handle("newname")})),
        ("com.atproto.server.requestEmailUpdate", json!({})),
        ("com.atproto.server.updateEmail", json!({"email": "npc@example.com"})),
        ("com.atproto.server.requestAccountDelete", json!({})),
        ("com.atproto.server.deactivateAccount", json!({})),
        ("com.atproto.identity.requestPlcOperationSignature", json!({})),
        ("vlpds.account.createControlledAccount", json!({"handle": handle("elf")})),
        ("vlpds.account.createControlledSession", json!({"account": g1})),
    ];
    for (nsid, body) in refused {
        let r = s.xrpc.post(nsid, &body, &a1).await;
        assert!((400..500).contains(&r.status), "{nsid} answered {}: {}", r.status, r.text());
    }
    // still active, still its handle
    let info = s.account_info(&g1).await.ok();
    assert_eq!(info["handle"], json!(h1));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_character_password_is_held_to_its_collections() {
    let s = server(10).await;
    let ctrl = s.create_account("ctl").await;
    let (g1, h1) = character(&s, &ctrl, "gob").await;
    let pw = password(&s, &ctrl, "rpg", json!(["*"]), Some("repo:actor.rpg.sprite blob:image/*")).await;
    let (a1, _) = login(&s, &h1, &pw).await;
    write(&s, &a1, &g1, "actor.rpg.sprite").await.ok();
    write(&s, &a1, &g1, "app.bsky.feed.post").await.err(403, "ScopeMissingError");
    let r = s.xrpc.post_bytes("com.atproto.repo.uploadBlob", b"\x89PNG....".to_vec(), "image/png", &a1).await;
    r.ok();
    let r = s.xrpc.post_bytes("com.atproto.repo.uploadBlob", b"text".to_vec(), "text/plain", &a1).await;
    r.err(403, "ScopeMissingError");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ordinary_app_passwords_are_unchanged() {
    let s = server(10).await;
    let ctrl = s.create_account("ctl").await;
    let (_, h1) = character(&s, &ctrl, "gob").await;
    let pw = password(&s, &ctrl, "phone", J::Null, None).await;
    // signs in the controller as before, and none of its characters
    let (a, _) = login(&s, &ctrl.handle, &pw).await;
    write(&s, &a, &ctrl.did, "app.bsky.feed.post").await.ok();
    s.create_session(&h1, &pw).await.err_status(401);
    let list = s.xrpc.get("com.atproto.server.listAppPasswords", &[], &ctrl.auth()).await.ok();
    assert!(list["passwords"][0].get("characters").is_none(), "{list}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn revoking_the_password_or_detaching_ends_character_sessions() {
    let s = server(10).await;
    let ctrl = s.create_account("ctl").await;
    let (g1, h1) = character(&s, &ctrl, "gob").await;
    let (_, h2) = character(&s, &ctrl, "cow").await;
    let pw = password(&s, &ctrl, "game", json!(["*"]), None).await;
    let (a1, r1) = login(&s, &h1, &pw).await;
    let (_, r2) = login(&s, &h2, &pw).await;
    let r1 = refresh(&s, &r1).await.ok();
    let r1 = Auth::Bearer(r1["refreshJwt"].as_str().unwrap().into());

    s.xrpc.post("com.atproto.server.revokeAppPassword", &json!({"name": "game"}), &ctrl.auth()).await.ok();
    refresh(&s, &r1).await.err_status(400);
    refresh(&s, &r2).await.err_status(400);
    write(&s, &a1, &g1, "actor.rpg.stats").await.err_status(400);
    s.create_session(&h1, &pw).await.err_status(401);

    // detaching the controller ends its sessions, and its passwords stop working
    let pw = password(&s, &ctrl, "game2", json!(["*"]), None).await;
    let (_, r1) = login(&s, &h1, &pw).await;
    let full = s.xrpc.post("vlpds.account.createControlledSession", &json!({"account": g1}), &ctrl.auth()).await.ok();
    let full_refresh = Auth::Bearer(full["refreshJwt"].as_str().unwrap().into());
    set_controllers(&s, &g1, json!([]), false).await;
    refresh(&s, &r1).await.err_status(400);
    refresh(&s, &full_refresh).await.err_status(400);
    s.create_session(&h1, &pw).await.err_status(401);
    let list = s.xrpc.get("vlpds.account.listControlledAccounts", &[], &ctrl.auth()).await.ok();
    assert_eq!(list["accounts"].as_array().unwrap().len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_operator_converts_an_existing_account() {
    let s = server(10).await;
    let ctrl = s.create_account("ctl").await;
    let npc = s.create_account("npc").await;
    let pw = password(&s, &ctrl, "game", json!(["*"]), None).await;
    s.create_session(&npc.handle, &pw).await.err_status(401);

    let j = set_controllers(&s, &npc.did, json!([ctrl.did]), true).await;
    assert_eq!(j["controllers"], json!([ctrl.did]));
    // its password is gone, with its sessions
    s.create_session(&npc.handle, &npc.password).await.err_status(401);
    s.get_session(&npc.auth()).await.err_status(400);
    let (a, _) = login(&s, &npc.handle, &pw).await;
    write(&s, &a, &npc.did, "actor.rpg.stats").await.ok();
    let list = s.xrpc.get("vlpds.account.listControlledAccounts", &[], &ctrl.auth()).await.ok();
    assert_eq!(list["accounts"][0]["did"], json!(npc.did));
    let v = s.xrpc.get("vlpds.admin.getControlledAccounts", &[("did", ctrl.did.as_str())], &Auth::Admin).await.ok();
    assert_eq!(v["controls"][0]["did"], json!(npc.did));

    let log = s.xrpc.get("vlpds.admin.getAuditLog", &[("did", npc.did.as_str())], &Auth::Admin).await.ok();
    let e = log["entries"].as_array().unwrap().iter().find(|e| e["action"] == "account.controllers").unwrap().clone();
    assert_eq!(e["detail"]["added"], json!([ctrl.did]));

    // not a controlled account as controller, nor itself
    let body = json!({"did": ctrl.did, "controllers": [npc.did]});
    s.xrpc.post("vlpds.admin.setAccountControllers", &body, &Auth::Admin).await.err(400, "InvalidRequest");
    let body = json!({"did": npc.did, "controllers": [npc.did]});
    s.xrpc.post("vlpds.admin.setAccountControllers", &body, &Auth::Admin).await.err(400, "InvalidRequest");

    // detached: an ordinary account again (with no password until one is set)
    let j = set_controllers(&s, &npc.did, json!([]), false).await;
    assert_eq!(j["controllers"], json!([]));
    s.create_session(&npc.handle, &pw).await.err_status(401);
    let log = s.xrpc.get("vlpds.admin.getAuditLog", &[("did", npc.did.as_str())], &Auth::Admin).await.ok();
    let n = log["entries"].as_array().unwrap().iter().filter(|e| e["action"] == "account.controllers").count();
    assert_eq!(n, 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_controlled_accounts_mail_goes_to_its_controller() {
    let plc = MockPlc::start().await;
    let url = plc.url.clone();
    let s = TestServer::spawn_with(move |c| {
        use_plc(c, url, Arc::new(Keypair::generate()));
        c.controlled_accounts = true;
    })
    .await;
    let ctrl = s.create_account("ctl").await;
    let (g1, _) = character(&s, &ctrl, "gob").await;
    let full = s.xrpc.post("vlpds.account.createControlledSession", &json!({"account": g1}), &ctrl.auth()).await.ok();
    let g_auth = Auth::Bearer(full["accessJwt"].as_str().unwrap().into());

    s.xrpc.post_empty("com.atproto.identity.requestPlcOperationSignature", &g_auth).await.ok();
    let mail = s.dev_mail(&ctrl.email).await.ok();
    let m = mail["messages"].as_array().unwrap().iter().rev().find(|m| m["purpose"] == "plc_operation").cloned();
    let m = m.expect("the PLC code went to the controller");
    assert_eq!(m["did"], json!(g1));
    // the code signs the character's operation
    let body = json!({"token": m["token"], "alsoKnownAs": [format!("at://{}", handle("moved"))]});
    s.xrpc.post("com.atproto.identity.signPlcOperation", &body, &g_auth).await.ok();

    s.xrpc.post_empty("com.atproto.server.requestAccountDelete", &g_auth).await.ok();
    let mail = s.dev_mail(&ctrl.email).await.ok();
    assert!(mail["messages"]
        .as_array()
        .unwrap()
        .iter()
        .any(|m| m["purpose"] == "delete_account" && m["did"] == json!(g1)));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_controller_on_another_server_uses_service_auth() {
    let plc = MockPlc::start().await;
    let spawn = |sd: &'static str| {
        let url = plc.url.clone();
        TestServer::spawn_with(move |c| {
            use_plc(c, url, Arc::new(Keypair::generate()));
            c.service_did = sd.into();
            c.controlled_accounts = true;
        })
    };
    let home = spawn("did:web:home-pds.test").await;
    let here = spawn("did:web:game-pds.test").await;
    let ctrl = home.create_account("ctl").await;
    let token = |lxm: &'static str| {
        let (home, ctrl) = (&home, &ctrl);
        async move {
            let q = [("aud", "did:web:game-pds.test"), ("lxm", lxm)];
            let j = home.xrpc.get("com.atproto.server.getServiceAuth", &q, &ctrl.auth()).await.ok();
            Auth::Bearer(j["token"].as_str().unwrap().into())
        }
    };
    // only once the operator gives it a limit
    let t = token("vlpds.account.createControlledAccount").await;
    create(&here, &t, "gob").await.err(400, "ControlledAccountLimit");
    let body = json!({"did": ctrl.did, "limit": 5});
    here.xrpc.post("vlpds.admin.setControlledAccountLimit", &body, &Auth::Admin).await.ok();
    let t = token("vlpds.account.createControlledAccount").await;
    let j = create(&here, &t, "gob").await.ok();
    let g1 = j["did"].as_str().unwrap().to_string();
    // a token for another method doesn't do
    let t = token("vlpds.account.listControlledAccounts").await;
    create(&here, &t, "cow").await.err_status(401);
    let list = here.xrpc.get("vlpds.account.listControlledAccounts", &[], &t).await.ok();
    assert_eq!(list["accounts"][0]["did"], json!(g1));

    // a session held to the scopes it asks for
    let t = token("vlpds.account.createControlledSession").await;
    let body = json!({"account": g1, "scopes": "repo:actor.rpg.sprite"});
    let gs = here.xrpc.post("vlpds.account.createControlledSession", &body, &t).await.ok();
    let g_auth = Auth::Bearer(gs["accessJwt"].as_str().unwrap().into());
    write(&here, &g_auth, &g1, "actor.rpg.sprite").await.ok();
    write(&here, &g_auth, &g1, "app.bsky.feed.post").await.err(403, "ScopeMissingError");
    here.xrpc.post("com.atproto.server.createAppPassword", &json!({"name": "x"}), &g_auth).await.client_err();
}
