//! Scoped app passwords started from an app (`--app-directory`,
//! docs/oauth-2fa.md): search an app directory that speaks
//! `fyi.atstore.directory.*` (such as https://atstore.fyi), find the picked
//! app's OAuth client metadata by probing its site, and turn the scope it
//! asks for into scopes an app password may carry, for the account page to
//! fill in and the person to review before createAppPassword.
//!
//! The directory lists apps, not their client metadata, so the metadata is
//! found the way the directory's own probes find it: the listing's URL,
//! then the usual client-metadata paths on its origin and on its `api.`
//! host. Each candidate is loaded as an OAuth client is (`get_client`), so
//! a document only counts if its `client_id` is its own URL.

use super::authn::Auth;
use super::server::{app_password_scopes, full_access};
use super::*;
use std::time::Duration;

const SEARCH: &str = "fyi.atstore.directory.searchListings";
const GET: &str = "fyi.atstore.directory.getListing";
const MAX_BYTES: usize = 1 << 20;
const TIMEOUT: Duration = Duration::from_secs(10);
const MAX_RESULTS: u32 = 25;

/// Where apps publish client metadata, after the listing's own URL (the
/// paths ATStore's probe tries, src/lib/oauth-listing-auth-probe.ts).
const CLIENT_METADATA_PATHS: &[&str] = &[
    "/.well-known/oauth-client-metadata.json",
    "/.well-known/client-metadata.json",
    "/.well-known/client-metadata",
    "/client-metadata.json",
    "/api/auth/atproto/metadata.json",
    "/oauth-client-metadata.json",
    "/oauth/client-metadata.json",
    "/oauth/upstream/client-metadata.json",
    "/oauth/bluesky/client-metadata.json",
    "/api/oauth/client-metadata.json",
    "/api/oauth/metadata",
    "/oauth-client.json",
];

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/xrpc/vlpds.account.searchApps", get(search_apps))
        .route("/xrpc/vlpds.account.getAppScopes", get(get_app_scopes))
}

fn directory(app: &App) -> XResult<&str> {
    app.config.app_directory.as_deref().ok_or_else(|| XrpcError {
        status: StatusCode::NOT_IMPLEMENTED,
        error: "MethodNotImplemented".into(),
        message: "This PDS has no app directory (--app-directory)".into(),
    })
}

fn upstream(message: impl Into<String>) -> XrpcError {
    XrpcError { status: StatusCode::BAD_GATEWAY, error: "UpstreamFailure".into(), message: message.into() }
}

/// A directory query. Not found and bad params come back as the
/// directory's own error name with a 400; anything else is a 502.
async fn directory_get(app: &App, method: &str, params: &[(&str, &str)]) -> XResult<J> {
    use futures::StreamExt;
    let base = directory(app)?.trim_end_matches('/');
    let mut url =
        reqwest::Url::parse(&format!("{base}/xrpc/{method}")).map_err(|e| upstream(format!("app directory: {e}")))?;
    url.query_pairs_mut().extend_pairs(params);
    let resp = vlatproto::http::guarded(app.config.dev_mode)
        .get(url.as_str())
        .map_err(|e| upstream(format!("app directory: {e}")))?
        .header("accept", "application/json")
        .timeout(TIMEOUT)
        .send()
        .await
        .map_err(|e| upstream(format!("app directory: {e}")))?;
    let status = resp.status();
    if resp.content_length().is_some_and(|l| l as usize > MAX_BYTES) {
        return Err(upstream("app directory: response too large"));
    }
    let mut buf = Vec::new();
    let mut s = resp.bytes_stream();
    while let Some(chunk) = s.next().await {
        let chunk = chunk.map_err(|e| upstream(format!("app directory: {e}")))?;
        if buf.len() + chunk.len() > MAX_BYTES {
            return Err(upstream("app directory: response too large"));
        }
        buf.extend_from_slice(&chunk);
    }
    let body: J = serde_json::from_slice(&buf).map_err(|e| upstream(format!("app directory: invalid JSON: {e}")))?;
    if status == StatusCode::BAD_REQUEST || status == StatusCode::NOT_FOUND {
        let error = body["error"].as_str().unwrap_or("InvalidRequest");
        let message = body["message"].as_str().unwrap_or(error);
        return Err(XrpcError::bad(error, message.to_string()));
    }
    if !status.is_success() {
        return Err(upstream(format!("app directory: HTTP {}", status.as_u16())));
    }
    Ok(body)
}

#[derive(Deserialize)]
struct SearchQ {
    q: Option<String>,
    limit: Option<u32>,
}

async fn search_apps(State(app): AppState, Auth(creds): Auth, Query(q): Query<SearchQ>) -> XResult<Json<J>> {
    full_access(&creds)?;
    let limit = q.limit.unwrap_or(10).clamp(1, MAX_RESULTS).to_string();
    let query = q.q.as_deref().map(str::trim).unwrap_or("");
    let mut params = vec![("limit", limit.as_str())];
    if !query.is_empty() {
        params.push(("q", query));
    }
    let body = directory_get(&app, SEARCH, &params).await?;
    let apps: Vec<J> = body["listings"]
        .as_array()
        .map(|ls| {
            ls.iter()
                .filter_map(|l| {
                    let (uri, name) = (l["uri"].as_str()?, l["name"].as_str()?);
                    let mut a = json!({"uri": uri, "name": name});
                    for k in ["tagline", "category"] {
                        if let Some(v) = l[k].as_str().filter(|v| !v.is_empty()) {
                            a[k] = json!(v);
                        }
                    }
                    Some(a)
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(Json(json!({ "apps": apps })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ScopesQ {
    /// A directory listing (its `fyi.atstore.listing.detail` AT URI).
    uri: Option<String>,
    /// Or the app's client metadata URL, if known.
    client_id: Option<String>,
}

/// Where to look for an app's client metadata, in order of preference.
fn candidates(site: &str) -> Vec<String> {
    let Ok(u) = reqwest::Url::parse(site) else { return vec![] };
    if !matches!(u.scheme(), "https" | "http") {
        return vec![];
    }
    let mut out = vec![site.split('#').next().unwrap_or(site).to_string()];
    let origin = u.origin().ascii_serialization();
    out.extend(CLIENT_METADATA_PATHS.iter().map(|p| format!("{origin}{p}")));
    // apps often publish it on an api. host while the listing names the
    // marketing site (semble.so vs api.semble.so)
    if let Some(host) = u.host_str() {
        let host = host.trim_start_matches("www.");
        if host.contains('.') && !host.starts_with("api.") && host.parse::<std::net::IpAddr>().is_err() {
            let mut alt = u.clone();
            if alt.set_host(Some(&format!("api.{host}"))).is_ok() {
                let alt = alt.origin().ascii_serialization();
                out.extend(CLIENT_METADATA_PATHS.iter().map(|p| format!("{alt}{p}")));
            }
        }
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|c| seen.insert(c.clone()));
    out
}

/// The first candidate that loads as an OAuth client, all tried at once;
/// else why the first one didn't.
async fn find_client(app: &App, cands: &[String]) -> Result<Arc<crate::oauth::client::Client>, String> {
    let tries = cands.iter().map(|c| crate::oauth::client::get_client(c, app.config.dev_mode, &app.public_url));
    let mut first_err = None;
    for r in futures::future::join_all(tries).await {
        match r {
            Ok(c) => return Ok(c),
            Err(e) => {
                first_err.get_or_insert(e.description);
            }
        }
    }
    Err(first_err.unwrap_or_default())
}

async fn get_app_scopes(State(app): AppState, Auth(creds): Auth, Query(q): Query<ScopesQ>) -> XResult<Json<J>> {
    full_access(&creds)?;
    directory(&app)?;
    let (cands, site) = match (q.uri.as_deref().map(str::trim), q.client_id.as_deref().map(str::trim)) {
        (Some(uri), None) if uri.starts_with("at://") => {
            let l = directory_get(&app, GET, &[("uri", uri)]).await?;
            let site = l["externalUrl"]
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or_else(|| {
                    XrpcError::bad(
                        "NoClientMetadata",
                        "This app's listing has no website to look for its OAuth client metadata on.",
                    )
                })?
                .to_string();
            (candidates(&site), site)
        }
        (None, Some(id)) if id.starts_with("https://") || id.starts_with("http://") => {
            (vec![id.to_string()], id.to_string())
        }
        _ => {
            return Err(XrpcError::bad(
                "InvalidRequest",
                "Give one of uri (an app listing) or clientId (a client metadata URL)",
            ))
        }
    };
    let client = find_client(&app, &cands).await.map_err(|why| {
        // a client ID was the only place to look, so its failure is the answer
        let why = if q.client_id.is_some() { format!(" ({why})") } else { String::new() };
        XrpcError::bad(
            "NoClientMetadata",
            format!("Couldn't find OAuth client metadata for {site}{why}. The app may only take app passwords: pick its permissions by hand."),
        )
    })?;
    let requested = client.metadata["scope"].as_str().map(String::from).unwrap_or_else(|| client.scopes.join(" "));
    let x = crate::oauth::lexicon::expand_includes(&app, &requested).await;
    let mut kept = Vec::new();
    let mut skipped: Vec<J> = x.unresolved.iter().map(|(s, why)| json!({"scope": s, "reason": why})).collect();
    for s in x.scopes {
        match app_password_scopes(&app, Some(&s)) {
            Ok(_) => kept.push(s),
            Err(e) => skipped.push(json!({"scope": s, "reason": e.message})),
        }
    }
    let mut out = json!({
        "clientId": client.id,
        "requested": requested,
        "scopes": kept.join(" "),
        "sets": x.sets.iter().map(|(nsid, title)| match title {
            Some(t) => json!({"nsid": nsid, "title": t}),
            None => json!({"nsid": nsid}),
        }).collect::<Vec<_>>(),
        "skipped": skipped,
    });
    for (k, m) in [("name", "client_name"), ("clientUri", "client_uri")] {
        if let Some(v) = client.metadata[m].as_str().filter(|v| !v.is_empty()) {
            out[k] = json!(v);
        }
    }
    Ok(Json(out))
}
