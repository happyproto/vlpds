//! Atmosphere Groups' XRPC side (`--groups`, src/groups): making a group,
//! and (later patches) the `org.atgrp.*` methods.
//!
//! A group is made as the reference group host makes one (spec "Creating a
//! group"): an account with no credentials, its meta space (about, config;
//! public unless asked otherwise) and members space (an `admin` role holding
//! every permission and a default `member` role, the founder's membership
//! with both), each under `org.atgrp.policy`, and a public
//! `org.atgrp.declaration` when the meta space is public.

use super::admin::require_admin;
use super::moderation::{audit, ClientIp, SubjectRef, Who};
use super::space::{submit_space, Space};
use super::*;
use crate::groups::model::{
    self, did_to_record_key, GroupPolicy, Membership, ABOUT, CONFIG, DECLARATION, JOIN_POLICIES, MEMBERSHIP,
    MEMBERS_SPACE, META_SPACE, ROLE,
};
use crate::space::repo::{SpaceOp, SpaceWrite};
use crate::space::rows::{Policy, SpaceRow};
use vlatproto::cid::Cid;

pub fn routes() -> Router<Arc<App>> {
    Router::new().route("/xrpc/vlpds.admin.createGroup", post(admin_create_group))
}

fn enabled(app: &App) -> XResult<()> {
    match app.config.groups {
        true => Ok(()),
        false => Err(crate::groups::off()),
    }
}

/// What a new group is made with.
pub(crate) struct NewGroup {
    pub handle: String,
    /// The first admin. Need not be hosted here.
    pub founder: String,
    pub display_name: Option<String>,
    pub description: Option<String>,
    /// `open` | `approval` (default) | `invite`.
    pub join_policy: Option<String>,
    /// Whether anyone may read the meta space (default true).
    pub public_read: Option<bool>,
    /// Roles beside `admin` and `member` (the operator's only).
    pub roles: Vec<model::Role>,
    /// Members beside the founder, or the founder with other roles that
    /// keep `admin` (the operator's only).
    pub members: Vec<NewMember>,
}

#[derive(Clone, Debug, Deserialize)]
pub(crate) struct NewMember {
    pub did: String,
    pub roles: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RoleIn {
    id: String,
    display_name: Option<String>,
    description: Option<String>,
    #[serde(default)]
    default: bool,
    #[serde(default)]
    permissions: Vec<String>,
    #[serde(default)]
    can_assign: Vec<String>,
}

/// Trimmed and deduplicated as vlpds.groups.putRole writes a role.
impl From<RoleIn> for model::Role {
    fn from(r: RoleIn) -> model::Role {
        let text = |s: Option<String>| s.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
        model::Role {
            id: r.id,
            display_name: text(r.display_name),
            description: text(r.description),
            default: r.default,
            permissions: distinct(r.permissions.into_iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())),
            can_assign: distinct(r.can_assign.into_iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())),
        }
    }
}

fn distinct(v: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = std::collections::BTreeSet::new();
    v.into_iter().filter(|s| seen.insert(s.clone())).collect()
}

/// The group's roles and memberships: the built-in roles with `extra`, and
/// the founder as `admin` and `member` unless `members` names them.
fn roster(
    founder: &str,
    extra: Vec<model::Role>,
    members: Vec<NewMember>,
) -> XResult<(Vec<model::Role>, Vec<(String, Vec<String>)>)> {
    let bad = |m: String| XrpcError::bad("InvalidRequest", m);
    let mut roles: Vec<model::Role> = model::default_roles().into_values().collect();
    for r in extra {
        if !model::valid_role_id(&r.id) || r.id.len() > 64 {
            return Err(bad(format!("Invalid role ID: {}", r.id)));
        }
        if roles.iter().any(|x| x.id == r.id) {
            return Err(bad(format!("Duplicate role: {}", r.id)));
        }
        roles.push(r);
    }
    let known = |id: &str| roles.iter().any(|r| r.id == id);
    for r in &roles {
        if let Some(a) = r.can_assign.iter().find(|a| *a != model::EVERY && !known(a)) {
            return Err(bad(format!("Role {} can assign an unknown role: {a}", r.id)));
        }
    }
    let mut seen = std::collections::HashSet::new();
    if let Some(m) = members.iter().find(|m| !seen.insert(m.did.as_str())) {
        return Err(bad(format!("Duplicate member: {}", m.did)));
    }
    let mut out = vec![(founder.to_string(), vec!["admin".to_string(), "member".to_string()])];
    for m in members {
        if !vlatproto::syntax::valid_did(&m.did) {
            return Err(bad(format!("Invalid DID: {}", m.did)));
        }
        if m.roles.is_empty() {
            return Err(bad(format!("No roles for {}", m.did)));
        }
        if let Some(r) = m.roles.iter().find(|r| !known(r)) {
            return Err(bad(format!("Unknown role for {}: {r}", m.did)));
        }
        let held = distinct(m.roles);
        if m.did == founder {
            if !held.iter().any(|r| r == "admin") {
                return Err(bad("The founder must keep admin".into()));
            }
            out[0].1 = held;
            continue;
        }
        out.push((m.did, held));
    }
    Ok((roles, out))
}

/// A record the group writes: `$type` set, checked against its lexicon.
fn record(collection: &str, rkey: &str, mut v: J) -> XResult<(Cid, bytes::Bytes)> {
    v["$type"] = json!(collection);
    let cbor = vlatproto::cbor::Value::from_json(&v).map_err(XrpcError::from_err)?;
    crate::lexicon::validate_record(collection, rkey, &cbor, Some(true), None)
        .map_err(|e| XrpcError::bad("InvalidRequest", format!("{collection}: {e}")))?;
    let bytes = cbor.to_cbor();
    Ok((Cid::dag_cbor(&bytes), bytes.into()))
}

fn create(collection: &str, rkey: &str, v: J) -> XResult<SpaceWrite> {
    let (cid, bytes) = record(collection, rkey, v)?;
    Ok(SpaceWrite::Create { collection: collection.into(), rkey: rkey.into(), cid, bytes, blobs: Vec::new() })
}

/// createAccount's checks of a new group's handle, so a mistyped or taken
/// one costs no `group-create-account-day` point.
pub(crate) async fn check_handle(app: &App, handle: &str) -> XResult<()> {
    use super::server as srv;
    let handle = srv::normalize_handle(handle)?;
    srv::ensure_no_slur(&handle)?;
    srv::ensure_service_handle(app, &handle, false)?;
    if !srv::handle_available(app, &handle).await? {
        return Err(XrpcError::bad("HandleNotAvailable", format!("Handle already taken: {handle}")));
    }
    Ok(())
}

/// `group-create-account-day`: the groups one person founds, outside the
/// operator's vlpds.admin.createGroup. Counted per node, like every DID
/// bucket: exact on one node.
pub(crate) fn check_founder_limit(founder: &str) -> XResult<()> {
    crate::ratelimit::check(&[&crate::ratelimit::GROUP_CREATE_ACCOUNT_DAY], founder, 1).map_err(|e| XrpcError {
        message: "You've created as many groups as you can today. Please try again tomorrow.".into(),
        ..e
    })
}

/// Makes the group: Ok((did, handle)). A failure after the account exists
/// deletes it again; only if that fails too is it left, and the error says so.
pub(crate) async fn create_group(app: &App, g: NewGroup) -> XResult<(String, String)> {
    enabled(app)?;
    let join_policy = g.join_policy.as_deref().unwrap_or("approval");
    if !JOIN_POLICIES.contains(&join_policy) {
        return Err(XrpcError::bad(
            "InvalidRequest",
            format!("joinPolicy must be one of {}", JOIN_POLICIES.join(", ")),
        ));
    }
    if !vlatproto::syntax::valid_did(&g.founder) {
        return Err(XrpcError::bad("InvalidRequest", format!("Invalid DID: {}", g.founder)));
    }
    let public_read = g.public_read.unwrap_or(true);
    let display_name = match g.display_name.as_deref().map(str::trim).filter(|d| !d.is_empty()) {
        Some(d) => d.to_string(),
        None => g.handle.split('.').next().unwrap_or_default().to_string(),
    };
    let mut about = json!({"displayName": display_name});
    if let Some(d) = g.description.as_deref().filter(|d| !d.is_empty()) {
        about["description"] = json!(d);
    }
    let now = vlatproto::events::now_rfc3339();
    // every record is encoded (and checked) before the account exists
    let meta_writes = vec![create(ABOUT, "self", about)?, create(CONFIG, "self", json!({"joinPolicy": join_policy}))?];
    let (roles, members) = roster(&g.founder, g.roles, g.members)?;
    let mut members_writes = Vec::new();
    for role in &roles {
        members_writes.push(create(ROLE, &role.id, role.to_record())?);
    }
    for (member, held) in &members {
        let m = Membership { roles: held.clone(), created_at: now.clone() };
        members_writes.push(create(MEMBERSHIP, &did_to_record_key(member), m.to_record())?);
    }
    let mut genesis = Vec::new();
    if public_read {
        // discovery only: a private group stays undeclared
        let (cid, bytes) = record(DECLARATION, "self", json!({}))?;
        genesis.push((format!("{DECLARATION}/self"), cid, bytes));
    }
    let acct = super::server::create_account_by_operator(
        app,
        super::server::CreateAccountIn {
            handle: g.handle,
            group: Some(g.founder.clone()),
            genesis,
            ..Default::default()
        },
    )
    .await?;
    let did = acct.did.clone();
    let open = |space_type: &'static str, policy: GroupPolicy, writes: Vec<SpaceWrite>| {
        let did = did.clone();
        let now = now.clone();
        async move {
            let space = Space::parse(&format!("{}{did}/{space_type}/self", vlatproto::syntax::SPACE_URI_PREFIX))?;
            let row =
                SpaceRow { uri: space.uri.clone(), policy: Policy::Group(policy), created_at: now, deleted_at: None };
            submit_space(app, &did, &space, SpaceOp::CreateSpace { row }).await?;
            submit_space(app, &did, &space, SpaceOp::Write { writes }).await?;
            Ok::<_, XrpcError>(())
        }
    };
    let made = async {
        open(META_SPACE, GroupPolicy::meta_default(public_read), meta_writes).await?;
        open(MEMBERS_SPACE, GroupPolicy::members_default(), members_writes).await
    };
    if let Err(e) = made.await {
        tracing::warn!(did = %did, "a group's spaces failed, undoing its account: {}", e.message);
        if let Err(u) = undo(app, &did).await {
            tracing::warn!(did = %did, "undoing a half-made group: {}", u.message);
            return Err(XrpcError::internal(format!(
                "the group's account {did} was made, but not all of its spaces: {}",
                e.message
            )));
        }
        return Err(e);
    }
    // each member's side of their membership, when their account is here
    for (member, _) in &members {
        super::groups_member::confirm_if_here(app, member, &did).await;
    }
    Ok((did, acct.handle))
}

/// Deletes a group whose spaces failed, and ends its DID as deleteGroup does.
async fn undo(app: &App, did: &str) -> XResult<()> {
    super::groups_admin::tombstone_if_ours(app, did).await?;
    let from = super::server::delete_from(app, did).await?;
    super::server::finish_delete(app, did, from, "group", None).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateGroupIn {
    handle: String,
    founder: String,
    display_name: Option<String>,
    description: Option<String>,
    join_policy: Option<String>,
    public_read: Option<bool>,
    #[serde(default)]
    roles: Vec<RoleIn>,
    #[serde(default)]
    members: Vec<NewMember>,
    reason: Option<String>,
    actor: Option<String>,
}

/// vlpds.admin.createGroup: the operator makes a group for `founder`.
async fn admin_create_group(
    State(app): AppState,
    Auth(creds): Auth,
    ClientIp(ip): ClientIp,
    Json(inp): Json<CreateGroupIn>,
) -> XResult<Json<J>> {
    require_admin(&creds)?;
    enabled(&app)?;
    let reason = super::admin_audit::bounded_note(inp.reason.as_deref());
    let founder = inp.founder.clone();
    let (did, handle) = create_group(
        &app,
        NewGroup {
            handle: inp.handle,
            founder: inp.founder,
            display_name: inp.display_name,
            description: inp.description,
            join_policy: inp.join_policy,
            public_read: inp.public_read,
            roles: inp.roles.into_iter().map(Into::into).collect(),
            members: inp.members,
        },
    )
    .await?;
    super::group_acting::follow_now(&app, &did).await;
    let who = Who::of(&creds, inp.actor.as_deref(), ip);
    let detail = json!({"handle": handle, "founder": founder});
    audit(&app, &who, "group.create", Some(&SubjectRef::account(&did)), reason.as_deref(), None, Some(detail)).await?;
    Ok(Json(json!({"did": did, "handle": handle})))
}
