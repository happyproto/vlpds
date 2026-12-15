//! `--signup-captcha`: a CAPTCHA on the OAuth sign-up page and
//! vlpds.account.startSignup. A passed one stands in for an invite code on
//! those paths only (src/xrpc/pending_signup.rs `start`); createAccount and
//! migrations keep `--invite-required` as it is.
//!
//! The token the widget gives the browser is checked with the provider's
//! siteverify before anything is held or mailed. Checking fails closed: a
//! provider that can't be reached, or that refuses our secret, refuses the
//! sign-up with "try again".

use serde::{Deserialize, Serialize};
use std::time::Duration;

const VERIFY_TIMEOUT: Duration = Duration::from_secs(10);
/// Turnstile's documented maximum; hCaptcha's are shorter.
const MAX_TOKEN_LEN: usize = 2048;

#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum Provider {
    /// Cloudflare Turnstile.
    Turnstile,
    Hcaptcha,
}

impl Provider {
    pub fn name(self) -> &'static str {
        match self {
            Provider::Turnstile => "turnstile",
            Provider::Hcaptcha => "hcaptcha",
        }
    }

    pub fn verify_url(self) -> &'static str {
        match self {
            Provider::Turnstile => "https://challenges.cloudflare.com/turnstile/v0/siteverify",
            Provider::Hcaptcha => "https://api.hcaptcha.com/siteverify",
        }
    }

    pub fn script_url(self) -> &'static str {
        match self {
            Provider::Turnstile => "https://challenges.cloudflare.com/turnstile/v0/api.js",
            Provider::Hcaptcha => "https://js.hcaptcha.com/1/api.js",
        }
    }

    /// The page's CSP sources for the script and its frame (hCaptcha also
    /// loads styles and calls home from the page).
    pub fn sources(self) -> &'static str {
        match self {
            Provider::Turnstile => "https://challenges.cloudflare.com",
            Provider::Hcaptcha => "https://hcaptcha.com https://*.hcaptcha.com",
        }
    }

    pub fn widget_class(self) -> &'static str {
        match self {
            Provider::Turnstile => "cf-turnstile",
            Provider::Hcaptcha => "h-captcha",
        }
    }

    /// The widget follows the page's colour scheme and fills its slot's
    /// width (hCaptcha has neither).
    pub fn widget_attrs(self) -> &'static str {
        match self {
            Provider::Turnstile => " data-theme=\"auto\" data-size=\"flexible\"",
            Provider::Hcaptcha => "",
        }
    }

    /// The form field the widget fills with its token.
    pub fn response_field(self) -> &'static str {
        match self {
            Provider::Turnstile => "cf-turnstile-response",
            Provider::Hcaptcha => "h-captcha-response",
        }
    }
}

/// How a sign-up got past `--invite-required`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Admission {
    /// The server's invite rule: a code when invites are required.
    #[default]
    Invite,
    /// A passed CAPTCHA, in place of a code.
    Captcha,
}

impl Admission {
    pub fn is_invite(&self) -> bool {
        *self == Admission::Invite
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    Passed,
    /// No token came with the sign-up.
    Missing,
    /// The token is spent, expired, not the widget's, or from a hostname
    /// not on the list.
    Failed,
    /// The provider couldn't say (unreachable, an error, our secret refused).
    Unavailable,
}

pub struct Captcha {
    pub provider: Provider,
    pub site_key: String,
    secret: String,
    /// The pages the widget may be solved on (siteverify's `hostname`);
    /// empty: any.
    hostnames: Vec<String>,
    verify_url: reqwest::Url,
    timeout: Duration,
    client: reqwest::Client,
}

#[derive(Deserialize)]
struct SiteVerify {
    success: bool,
    #[serde(default, rename = "error-codes")]
    error_codes: Vec<String>,
    #[serde(default)]
    hostname: Option<String>,
}

impl Captcha {
    pub fn new(provider: Provider, site_key: &str, secret: &str) -> anyhow::Result<Captcha> {
        Captcha::with_verify_url(provider, site_key, secret, provider.verify_url())
    }

    /// Tests point it at a local stand-in.
    pub fn with_verify_url(provider: Provider, site_key: &str, secret: &str, url: &str) -> anyhow::Result<Captcha> {
        let (site_key, secret) = (site_key.trim(), secret.trim());
        anyhow::ensure!(!site_key.is_empty(), "--signup-captcha needs --captcha-site-key");
        anyhow::ensure!(!secret.is_empty(), "--signup-captcha needs --captcha-secret-file");
        let verify_url = reqwest::Url::parse(url).map_err(|e| anyhow::anyhow!("CAPTCHA verify URL: {e}"))?;
        Ok(Captcha {
            provider,
            site_key: site_key.to_string(),
            secret: secret.to_string(),
            hostnames: Vec::new(),
            verify_url,
            timeout: VERIFY_TIMEOUT,
            client: crate::http::dedicated("captcha", 4, None, false)?,
        })
    }

    pub fn with_hostnames(mut self, hostnames: &[String]) -> Captcha {
        self.hostnames = hostnames
            .iter()
            .map(|h| h.trim().trim_end_matches('.').to_ascii_lowercase())
            .filter(|h| !h.is_empty())
            .collect();
        self
    }

    /// Tests wait less than [`VERIFY_TIMEOUT`].
    pub fn with_timeout(mut self, timeout: Duration) -> Captcha {
        self.timeout = timeout;
        self
    }

    pub async fn verify(&self, token: &str) -> Verdict {
        let token = token.trim();
        let verdict = match token.len() {
            0 => Verdict::Missing,
            n if n > MAX_TOKEN_LEN => Verdict::Failed,
            _ => self.siteverify(token).await,
        };
        let label = match verdict {
            Verdict::Passed => "passed",
            Verdict::Missing => "missing",
            Verdict::Failed => "failed",
            Verdict::Unavailable => "unavailable",
        };
        crate::metrics::SIGNUP_CAPTCHAS.with_label_values(&[label]).inc();
        verdict
    }

    async fn siteverify(&self, token: &str) -> Verdict {
        let mut form = vec![("secret", self.secret.as_str()), ("response", token)];
        if self.provider == Provider::Hcaptcha {
            form.push(("sitekey", self.site_key.as_str()));
        }
        let sent = self.client.post(self.verify_url.clone()).timeout(self.timeout).form(&form).send().await;
        let r = match sent {
            Ok(r) if r.status().is_success() => r,
            Ok(r) => {
                tracing::warn!(status = %r.status(), "CAPTCHA siteverify refused the call");
                return Verdict::Unavailable;
            }
            Err(e) => {
                tracing::warn!("CAPTCHA siteverify unreachable: {e}");
                return Verdict::Unavailable;
            }
        };
        let out: SiteVerify = match r.json().await {
            Ok(o) => o,
            Err(e) => {
                tracing::warn!("CAPTCHA siteverify answered with something else: {e}");
                return Verdict::Unavailable;
            }
        };
        if out.success {
            let host = out.hostname.as_deref().unwrap_or_default().trim_end_matches('.').to_ascii_lowercase();
            if self.hostnames.is_empty() || self.hostnames.contains(&host) {
                return Verdict::Passed;
            }
            tracing::warn!(hostname = %host, "CAPTCHA solved on a page not in --captcha-hostnames");
            return Verdict::Failed;
        }
        let ours = |c: &String| {
            c.contains("secret") || matches!(c.as_str(), "internal-error" | "bad-request" | "sitekey-secret-mismatch")
        };
        if out.error_codes.iter().any(ours) {
            tracing::error!(codes = ?out.error_codes, "CAPTCHA siteverify refused the server's own settings");
            return Verdict::Unavailable;
        }
        Verdict::Failed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    /// Answers `body` with `status`; records each form.
    async fn stand_in(status: u16, body: &'static str) -> (String, Arc<Mutex<Vec<HashMap<String, String>>>>) {
        let seen: Arc<Mutex<Vec<HashMap<String, String>>>> = Default::default();
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/v", l.local_addr().unwrap());
        let s = seen.clone();
        let router = axum::Router::new().route(
            "/v",
            axum::routing::post(move |axum::Form(f): axum::Form<HashMap<String, String>>| {
                s.lock().unwrap().push(f);
                async move { (axum::http::StatusCode::from_u16(status).unwrap(), body) }
            }),
        );
        tokio::spawn(async move { axum::serve(l, router).await.unwrap() });
        (url, seen)
    }

    async fn verdict(provider: Provider, status: u16, body: &'static str, token: &str) -> (Verdict, usize) {
        let (url, seen) = stand_in(status, body).await;
        let c = Captcha::with_verify_url(provider, "site", "secret", &url).unwrap();
        let v = c.verify(token).await;
        let n = seen.lock().unwrap().len();
        (v, n)
    }

    #[tokio::test]
    async fn siteverify_verdicts() {
        assert_eq!(verdict(Provider::Turnstile, 200, r#"{"success":true}"#, "t").await, (Verdict::Passed, 1));
        let spent = r#"{"success":false,"error-codes":["timeout-or-duplicate"]}"#;
        assert_eq!(verdict(Provider::Turnstile, 200, spent, "t").await, (Verdict::Failed, 1));
        let ours = r#"{"success":false,"error-codes":["invalid-input-secret"]}"#;
        assert_eq!(verdict(Provider::Turnstile, 200, ours, "t").await, (Verdict::Unavailable, 1));
        let theirs = r#"{"success":false,"error-codes":["internal-error"]}"#;
        assert_eq!(verdict(Provider::Turnstile, 200, theirs, "t").await, (Verdict::Unavailable, 1));
        let malformed = r#"{"success":false,"error-codes":["bad-request"]}"#;
        assert_eq!(verdict(Provider::Turnstile, 200, malformed, "t").await, (Verdict::Unavailable, 1));
        assert_eq!(verdict(Provider::Turnstile, 502, "", "t").await, (Verdict::Unavailable, 1));
        assert_eq!(verdict(Provider::Turnstile, 200, "<html>", "t").await, (Verdict::Unavailable, 1));
        // no call for a token that can't be one
        assert_eq!(verdict(Provider::Turnstile, 200, r#"{"success":true}"#, " ").await, (Verdict::Missing, 0));
        let long = "x".repeat(MAX_TOKEN_LEN + 1);
        assert_eq!(verdict(Provider::Turnstile, 200, r#"{"success":true}"#, &long).await, (Verdict::Failed, 0));
    }

    #[tokio::test]
    async fn sends_the_secret_and_token_and_for_hcaptcha_the_site_key() {
        let (url, seen) = stand_in(200, r#"{"success":true}"#).await;
        let t = Captcha::with_verify_url(Provider::Turnstile, "site", "secret", &url).unwrap();
        assert_eq!(t.verify("tok").await, Verdict::Passed);
        let h = Captcha::with_verify_url(Provider::Hcaptcha, "site", "secret", &url).unwrap();
        assert_eq!(h.verify("tok").await, Verdict::Passed);
        let seen = seen.lock().unwrap();
        assert_eq!(seen[0].get("secret").map(String::as_str), Some("secret"));
        assert_eq!(seen[0].get("response").map(String::as_str), Some("tok"));
        assert!(!seen[0].contains_key("sitekey"));
        assert_eq!(seen[1].get("sitekey").map(String::as_str), Some("site"));
    }

    #[tokio::test]
    async fn only_listed_hostnames_pass() {
        let (url, _) = stand_in(200, r#"{"success":true,"hostname":"Happyproto.at"}"#).await;
        let listed = ["pds.happyproto.at".to_string(), "happyproto.at".to_string()];
        let c = Captcha::with_verify_url(Provider::Turnstile, "site", "secret", &url).unwrap().with_hostnames(&listed);
        assert_eq!(c.verify("tok").await, Verdict::Passed);
        let c = Captcha::with_verify_url(Provider::Turnstile, "site", "secret", &url)
            .unwrap()
            .with_hostnames(&["pds.happyproto.at".to_string()]);
        assert_eq!(c.verify("tok").await, Verdict::Failed);
        let (url, _) = stand_in(200, r#"{"success":true,"hostname":"pds.happyproto.at."}"#).await;
        let c = Captcha::with_verify_url(Provider::Turnstile, "site", "secret", &url).unwrap().with_hostnames(&listed);
        assert_eq!(c.verify("tok").await, Verdict::Passed);
        let (url, _) = stand_in(200, r#"{"success":true}"#).await;
        let c = Captcha::with_verify_url(Provider::Turnstile, "site", "secret", &url).unwrap().with_hostnames(&listed);
        assert_eq!(c.verify("tok").await, Verdict::Failed);
        let c = Captcha::with_verify_url(Provider::Turnstile, "site", "secret", &url).unwrap();
        assert_eq!(c.verify("tok").await, Verdict::Passed);
    }

    #[tokio::test]
    async fn unreachable_is_unavailable() {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/v", l.local_addr().unwrap());
        drop(l);
        let c = Captcha::with_verify_url(Provider::Turnstile, "site", "secret", &url).unwrap();
        assert_eq!(c.verify("tok").await, Verdict::Unavailable);
    }

    #[tokio::test]
    async fn a_provider_that_never_answers_is_unavailable() {
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/v", l.local_addr().unwrap());
        // accepts and never answers
        let held = tokio::spawn(async move {
            let mut open = Vec::new();
            while let Ok((c, _)) = l.accept().await {
                open.push(c);
            }
        });
        let c = Captcha::with_verify_url(Provider::Turnstile, "site", "secret", &url)
            .unwrap()
            .with_timeout(Duration::from_millis(300));
        let t = std::time::Instant::now();
        assert_eq!(c.verify("tok").await, Verdict::Unavailable);
        assert!(t.elapsed() < Duration::from_secs(5));
        held.abort();
    }

    #[tokio::test]
    async fn needs_both_keys() {
        assert!(Captcha::new(Provider::Turnstile, "", "secret").is_err());
        assert!(Captcha::new(Provider::Turnstile, "site", " ").is_err());
        assert!(Captcha::new(Provider::Turnstile, "site", "secret").is_ok());
    }
}
