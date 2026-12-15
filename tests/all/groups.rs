//! Atmosphere Groups (`--groups`, src/groups): group accounts, their meta
//! and members spaces under `org.atgrp.policy`, and access by role.
use crate::common::spaces::{space_uri, SpaceClient};
use crate::common::*;

async fn spawn() -> TestServer {
    TestServer::spawn_with(|c| {
        c.spaces = true;
        c.groups = true;
    })
    .await
}

const MEMBERS: &str = "org.atgrp.members";
const META: &str = "org.atgrp.meta";
/// Reads any group's members and meta spaces.
const READER: &str = "space:org.atgrp.members?authority=*&action=read space:org.atgrp.meta?authority=*&action=read";

fn handle(prefix: &str) -> String {
    format!("{}.{HANDLE_DOMAIN}", unique_name(prefix))
}

async fn create_group(s: &TestServer, founder: &str, extra: J) -> Resp {
    let mut body = json!({"handle": handle("grp"), "founder": founder});
    body.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
    s.xrpc.post("vlpds.admin.createGroup", &body, &Auth::Admin).await
}

/// The group's records in one of its spaces, read with `who`'s credential:
/// `(collection/rkey, value)`.
async fn records(
    s: &TestServer,
    who: &SpaceClient,
    group: &str,
    space_type: &str,
) -> Result<Vec<(String, J)>, Box<Resp>> {
    let space = space_uri(group, space_type, "self");
    let token = who.delegation_token(&space).await.ok()["token"].as_str().unwrap().to_string();
    let r = who.exchange(&s.url, &space, &token).await;
    if !r.is_ok() {
        return Err(Box::new(r));
    }
    let cred = r.json["credential"].as_str().unwrap().to_string();
    let q = [("space", space.as_str()), ("repo", group)];
    let out = who.signed_get(&s.url, "com.atproto.space.listRecords", &q, &cred, group).await.ok();
    Ok(out["records"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (format!("{}/{}", r["collection"].as_str().unwrap(), r["rkey"].as_str().unwrap()), r["value"].clone()))
        .collect())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_server_says_it_hosts_groups() {
    let s = spawn().await;
    let d = s.xrpc.get("com.atproto.server.describeServer", &[], &Auth::None).await.ok();
    assert_eq!(d["vlpds"]["groups"], true);
    let doc: J = s.xrpc.http.get(format!("{}/.well-known/did.json", s.url)).send().await.unwrap().json().await.unwrap();
    let ids: Vec<&str> = doc["service"].as_array().unwrap().iter().map(|x| x["id"].as_str().unwrap()).collect();
    assert_eq!(ids, ["#atproto_pds", "#atgrp"]);
    assert_eq!(doc["service"][1]["type"], "AtgrpGroupHost");

    let off = TestServer::spawn_with(|c| c.spaces = true).await;
    let d = off.xrpc.get("com.atproto.server.describeServer", &[], &Auth::None).await.ok();
    assert!(d["vlpds"].get("groups").is_none());
    let doc: J =
        off.xrpc.http.get(format!("{}/.well-known/did.json", off.url)).send().await.unwrap().json().await.unwrap();
    assert_eq!(doc["service"].as_array().unwrap().len(), 1);
    assert!(!create_group(&off, "did:plc:someone", json!({})).await.is_ok());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn groups_need_spaces() {
    let c = vlpds::server::Config { groups: true, ..Default::default() };
    let Err(e) = vlpds::server::build(c).await else { panic!("refused") };
    assert!(e.to_string().contains("--spaces"), "{e}");
}

/// vivarium "createGroup": meta (about, config, published policy) and
/// members (admin and member roles, the founder's membership, published
/// policy), a public declaration.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_operator_makes_a_group_its_founder_reads() {
    let s = spawn().await;
    let founder = SpaceClient::new(&s, "gfounder", READER).await;
    let stranger = SpaceClient::new(&s, "gstranger", READER).await;
    let g = create_group(&s, &founder.did, json!({"displayName": "Garden Club", "joinPolicy": "open"})).await.ok();
    let group = g["did"].as_str().unwrap().to_string();

    let members = records(&s, &founder, &group, MEMBERS).await.expect("the founder reads members");
    let paths: Vec<&str> = members.iter().map(|(p, _)| p.as_str()).collect();
    let membership = format!("org.atgrp.membership/{}", founder.did);
    for want in ["org.atgrp.role/admin", "org.atgrp.role/member", "com.atproto.space.policy/self", &membership] {
        assert!(paths.contains(&want), "{want} in {paths:?}");
    }
    let rec = |p: &str| members.iter().find(|(x, _)| x == p).unwrap().1.clone();
    assert_eq!(rec(&membership)["roles"], json!(["admin", "member"]));
    assert_eq!(rec("org.atgrp.role/member")["default"], true);
    assert_eq!(rec("org.atgrp.role/admin")["canAssign"], json!(["*"]));
    let policy = rec("com.atproto.space.policy/self")["policy"].clone();
    assert_eq!(policy["$type"], "org.atgrp.policy");
    assert_eq!(policy["grants"][0], json!({"role": "admin", "read": true, "write": true}));

    let meta = records(&s, &founder, &group, META).await.expect("the founder reads meta");
    let about = meta.iter().find(|(p, _)| p == "org.atgrp.about/self").unwrap();
    assert_eq!(about.1["displayName"], "Garden Club");
    let config = meta.iter().find(|(p, _)| p == "org.atgrp.config/self").unwrap();
    assert_eq!(config.1["joinPolicy"], "open");

    // a stranger holds no role: members is closed (answered as though it
    // didn't exist, as every refused credential is), meta is public
    records(&s, &stranger, &group, MEMBERS).await.expect_err("refused").err(400, "SpaceNotFound");
    assert!(records(&s, &stranger, &group, META).await.is_ok());

    // discovery: the public declaration
    s.get_record(&group, "org.atgrp.declaration", "self").await.ok();

    // audited as the operator's
    let log = s.xrpc.get("vlpds.admin.getAuditLog", &[], &Auth::Admin).await.ok();
    let e = log["entries"].as_array().unwrap().iter().find(|e| e["action"] == "group.create").unwrap().clone();
    assert_eq!(e["subject"]["did"], json!(group));
    assert_eq!(e["detail"]["founder"], json!(founder.did));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_private_group_is_not_declared_and_its_meta_is_closed() {
    let s = spawn().await;
    let founder = SpaceClient::new(&s, "gpfounder", READER).await;
    let stranger = SpaceClient::new(&s, "gpstranger", READER).await;
    let g = create_group(&s, &founder.did, json!({"publicRead": false})).await.ok();
    let group = g["did"].as_str().unwrap();
    assert!(records(&s, &founder, group, META).await.is_ok());
    records(&s, &stranger, group, META).await.expect_err("refused").err(400, "SpaceNotFound");
    assert!(!s.get_record(group, "org.atgrp.declaration", "self").await.is_ok());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_group_has_no_credentials() {
    let s = spawn().await;
    let founder = s.create_account("gcfounder").await;
    let g = create_group(&s, &founder.did, json!({})).await.ok();
    let (group, handle) = (g["did"].as_str().unwrap(), g["handle"].as_str().unwrap());
    s.create_session(handle, "").await.err_status(401);
    s.create_session(group, "anything").await.err_status(401);
    let body = json!({"did": group, "password": "hunter22hunter22"});
    s.xrpc.post("com.atproto.admin.updateAccountPassword", &body, &Auth::Admin).await.err(400, "InvalidRequest");
    let body = json!({"account": group, "email": "g@example.com"});
    s.xrpc.post("com.atproto.admin.updateAccountEmail", &body, &Auth::Admin).await.err(400, "InvalidRequest");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn bad_input_makes_no_group() {
    let s = spawn().await;
    create_group(&s, "did:plc:x", json!({"joinPolicy": "whenever"})).await.err(400, "InvalidRequest");
    create_group(&s, "not a did", json!({})).await.err(400, "InvalidRequest");
    let body = json!({"handle": handle("grp"), "founder": "did:plc:x"});
    s.xrpc.post("vlpds.admin.createGroup", &body, &Auth::None).await.err_status(401);
}

/// Only a group takes `org.atgrp.policy` (spec: a peer of the baseline
/// policies, which group hosts implement).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_account_cannot_use_the_group_policy() {
    let s = spawn().await;
    let a = SpaceClient::new(&s, "gpol", "space:com.example.x?collection=com.example.y&manage=create").await;
    let body =
        json!({"spaceType": "com.example.x", "skey": "a", "policy": {"$type": "org.atgrp.policy", "grants": []}});
    a.post("com.atproto.space.createSpace", body).await.err(400, "UnsupportedPolicy");
}

/// The operator makes a group with its first members and roles in place,
/// with nobody signed in.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_operator_makes_a_group_with_members_and_roles() {
    let s = spawn().await;
    let founder = SpaceClient::new(&s, "gmfounder", READER).await;
    let service = SpaceClient::new(&s, "gmservice", READER).await;
    let roles = json!([
        {"id": "billing", "displayName": "Billing"},
        {"id": "deployer", "permissions": [], "canAssign": []},
    ]);
    let members = json!([
        {"did": founder.did, "roles": ["admin", "billing", "member"]},
        {"did": service.did, "roles": ["member"]},
    ]);
    let g = create_group(&s, &founder.did, json!({"joinPolicy": "approval", "roles": roles, "members": members}))
        .await
        .ok();
    let group = g["did"].as_str().unwrap().to_string();

    let records = records(&s, &service, &group, MEMBERS).await.expect("a member reads members");
    let rec = |p: &str| records.iter().find(|(x, _)| x == p).map(|(_, v)| v.clone());
    assert_eq!(
        rec(&format!("org.atgrp.membership/{}", founder.did)).unwrap()["roles"],
        json!(["admin", "billing", "member"])
    );
    assert_eq!(rec(&format!("org.atgrp.membership/{}", service.did)).unwrap()["roles"], json!(["member"]));
    let billing = rec("org.atgrp.role/billing").unwrap();
    assert_eq!(billing["displayName"], "Billing");
    assert!(billing.get("default").is_none());
    assert!(rec("org.atgrp.role/deployer").unwrap().get("default").is_none());
    assert_eq!(rec("org.atgrp.role/member").unwrap()["default"], true);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn bad_members_or_roles_make_no_group() {
    let s = spawn().await;
    let f = "did:plc:founder";
    let cases = [
        json!({"members": [{"did": f, "roles": ["member"]}]}),
        json!({"members": [{"did": "did:plc:other", "roles": ["owner"]}]}),
        json!({"members": [{"did": "not a did", "roles": ["member"]}]}),
        json!({"members": [{"did": "did:plc:other", "roles": []}]}),
        json!({"members": [{"did": "did:plc:other", "roles": ["member"]}, {"did": "did:plc:other", "roles": ["member"]}]}),
        json!({"roles": [{"id": "admin"}]}),
        json!({"roles": [{"id": "Bill"}]}),
        json!({"roles": [{"id": "billing"}, {"id": "billing"}]}),
        json!({"roles": [{"id": "billing", "canAssign": ["owner"]}]}),
    ];
    for extra in cases {
        create_group(&s, f, extra.clone()).await.err(400, "InvalidRequest");
    }
}

/// What a members or meta space holds, without the times records were made.
async fn shape(s: &TestServer, who: &SpaceClient, group: &str, space_type: &str) -> Vec<(String, J)> {
    let mut out: Vec<(String, J)> = records(s, who, group, space_type)
        .await
        .expect("readable")
        .into_iter()
        .map(|(p, mut v)| {
            if let Some(o) = v.as_object_mut() {
                o.remove("createdAt");
            }
            (p, v)
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// A group the operator sets up in one call holds exactly the records of
/// one its founder sets up afterwards through the ordinary methods.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_operator_s_setup_matches_the_founder_s() {
    let s = spawn().await;
    let founder = SpaceClient::new(&s, "gsfounder", READER).await;
    let service = SpaceClient::new(&s, "gsservice", READER).await;
    let base = json!({"displayName": "Garden Club", "joinPolicy": "approval"});

    let mut whole = base.clone();
    whole["roles"] = json!([{"id": "billing", "displayName": "Billing"}, {"id": "deployer"}]);
    whole["members"] = json!([{"did": service.did, "roles": ["member"]}]);
    let one = create_group(&s, &founder.did, whole).await.ok()["did"].as_str().unwrap().to_string();

    let two = create_group(&s, &founder.did, base).await.ok()["did"].as_str().unwrap().to_string();
    let me = Auth::Bearer(founder.session_jwt.clone());
    for (nsid, body) in [
        ("vlpds.groups.putRole", json!({"group": two, "id": "billing", "displayName": "Billing"})),
        ("vlpds.groups.putRole", json!({"group": two, "id": "deployer"})),
        ("vlpds.groups.putMember", json!({"group": two, "member": service.did, "roles": ["member"]})),
    ] {
        s.xrpc.post(nsid, &body, &me).await.ok();
    }

    for space_type in [MEMBERS, META] {
        assert_eq!(
            shape(&s, &founder, &one, space_type).await,
            shape(&s, &founder, &two, space_type).await,
            "{space_type}"
        );
    }
    assert_eq!(
        s.get_record(&one, "org.atgrp.declaration", "self").await.ok()["value"],
        s.get_record(&two, "org.atgrp.declaration", "self").await.ok()["value"]
    );
}

/// A group whose spaces can't all be written is not left half made.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_group_that_fails_midway_is_undone() {
    let s = TestServer::spawn_with(|c| {
        c.spaces = true;
        c.groups = true;
        c.space_repo_max_records = 5;
    })
    .await;
    let h = handle("grp");
    let members: Vec<J> =
        (0..4).map(|i| json!({"did": format!("did:plc:member{i}aaaaaaaaaaaaaaaa"), "roles": ["member"]})).collect();
    let body = json!({"handle": h, "founder": "did:plc:founder", "members": members});
    let r = s.xrpc.post("vlpds.admin.createGroup", &body, &Auth::Admin).await;
    // refused by the members space's write, after the account was made
    assert!(r.json["message"].as_str().unwrap_or_default().contains("record limit"), "{:?}", r.json);
    s.xrpc.get("com.atproto.identity.resolveHandle", &[("handle", h.as_str())], &Auth::None).await.err_status(400);
    let body = json!({"handle": h, "founder": "did:plc:founder"});
    s.xrpc.post("vlpds.admin.createGroup", &body, &Auth::Admin).await.ok();
}
