use anyhow::Context;
use anyhow::Result;
use reqwest::StatusCode;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use std::fmt;
use std::time::Duration;

pub const DEFAULT_TENANT: &str = "common";
pub const DEFAULT_SCOPES: &str = "offline_access User.Read Team.ReadBasic.All Channel.ReadBasic.All ChannelMessage.Read.All ChannelMessage.Send Chat.Read Chat.Create ChatMessage.Send";
pub const ADMIN_CONSENT_SCOPE: &str = "ChannelMessage.Read.All";
pub const DEVICE_CODE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";

pub fn device_code_url(tenant: &str) -> String {
    format!("https://login.microsoftonline.com/{tenant}/oauth2/v2.0/devicecode")
}

pub fn token_url(tenant: &str) -> String {
    format!("https://login.microsoftonline.com/{tenant}/oauth2/v2.0/token")
}

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

pub fn http_client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(REQUEST_TIMEOUT)
        .build()
        .context("failed to build HTTP client")
}

#[derive(Debug, Deserialize)]
pub struct DeviceCodeResponse {
    pub device_code: String,
    pub expires_in: u64,
    pub interval: u64,
    pub message: String,
}

#[derive(Debug, Deserialize)]
pub struct TokenResponse {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_in: u64,
    pub scope: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ErrorResponse {
    error: String,
    error_description: Option<String>,
}

/// An error response from the device code or token endpoint.
#[derive(Debug)]
pub struct OAuthError {
    status: StatusCode,
    /// The OAuth error code, or `None` if the body isn't an OAuth error.
    code: Option<String>,
    /// The error description, or the raw body if it isn't an OAuth error.
    description: Option<String>,
}

impl OAuthError {
    fn new(status: StatusCode, body: &[u8]) -> Self {
        match serde_json::from_slice::<ErrorResponse>(body) {
            Ok(err) => Self {
                status,
                code: Some(err.error),
                description: err.error_description,
            },
            Err(_) => Self {
                status,
                code: None,
                description: Some(String::from_utf8_lossy(body).into_owned()),
            },
        }
    }
}

impl fmt::Display for OAuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "login server returned {}", self.status.as_u16())?;
        match &self.code {
            Some(code) => write!(f, ": {code}")?,
            None => write!(f, " with an unexpected body")?,
        }
        match &self.description {
            Some(description) => write!(f, ": {description}"),
            None => Ok(()),
        }
    }
}

impl std::error::Error for OAuthError {}

async fn parse_response<T: DeserializeOwned>(response: reqwest::Response) -> Result<T> {
    let status = response.status();
    let bytes = response.bytes().await?;
    if !status.is_success() {
        return Err(OAuthError::new(status, &bytes).into());
    }
    serde_json::from_slice(&bytes).context("failed to parse login server response")
}

pub async fn request_device_code(
    http: &reqwest::Client,
    tenant: &str,
    client_id: &str,
    scope: &str,
) -> Result<DeviceCodeResponse> {
    let response = http
        .post(device_code_url(tenant))
        .form(&[("client_id", client_id), ("scope", scope)])
        .send()
        .await
        .context("device code request failed")?;
    parse_response(response).await
}

pub async fn poll_for_token(
    http: &reqwest::Client,
    tenant: &str,
    client_id: &str,
    device_code: &str,
) -> Result<TokenResponse> {
    let response = http
        .post(token_url(tenant))
        .form(&[
            ("grant_type", DEVICE_CODE_GRANT),
            ("client_id", client_id),
            ("device_code", device_code),
        ])
        .send()
        .await?;
    parse_response(response).await
}

fn has_code(err: &anyhow::Error, code: &str) -> bool {
    err.downcast_ref::<OAuthError>()
        .is_some_and(|e| e.code.as_deref() == Some(code))
}

/// A server-side failure, which may clear up before the device code expires.
pub fn is_transient(err: &anyhow::Error) -> bool {
    err.downcast_ref::<OAuthError>()
        .is_some_and(|e| e.status.is_server_error())
}

pub fn is_pending(err: &anyhow::Error) -> bool {
    has_code(err, "authorization_pending")
}

pub fn is_slow_down(err: &anyhow::Error) -> bool {
    has_code(err, "slow_down")
}

pub fn is_timeout(err: &anyhow::Error) -> bool {
    err.chain().any(|e| {
        e.downcast_ref::<reqwest::Error>()
            .is_some_and(reqwest::Error::is_timeout)
    })
}

/// Adds a remedy to errors caused by scopes the tenant has not consented to,
/// typically `ADMIN_CONSENT_SCOPE`, which only a tenant admin can grant.
pub fn with_consent_hint(err: anyhow::Error, scope: &str) -> anyhow::Error {
    if !is_consent_error(&err) {
        return err;
    }
    let reduced = scope
        .split_whitespace()
        .filter(|s| !s.eq_ignore_ascii_case(ADMIN_CONSENT_SCOPE))
        .collect::<Vec<_>>()
        .join(" ");
    err.context(format!(
        "consent has not been granted for the requested scopes; {ADMIN_CONSENT_SCOPE} requires \
         tenant admin consent, so ask an admin to grant it or log in without it: \
         teams auth login --scope \"{reduced}\""
    ))
}

fn is_consent_error(err: &anyhow::Error) -> bool {
    err.chain().any(|e| {
        let message = e.to_string().to_ascii_lowercase();
        message.contains("consent")
            || message.contains("aadsts65001")
            || message.contains("aadsts90094")
    })
}

pub async fn refresh_token(
    http: &reqwest::Client,
    tenant: &str,
    client_id: &str,
    refresh_token: &str,
    scope: &str,
) -> Result<TokenResponse> {
    let response = http
        .post(token_url(tenant))
        .form(&[
            ("grant_type", "refresh_token"),
            ("client_id", client_id),
            ("refresh_token", refresh_token),
            ("scope", scope),
        ])
        .send()
        .await?;
    parse_response(response).await.map_err(with_login_hint)
}

/// Adds a remedy when the refresh token was rejected, which only a new login can fix.
fn with_login_hint(err: anyhow::Error) -> anyhow::Error {
    if has_code(&err, "invalid_grant") {
        return err.context("the saved login is no longer valid — run `teams auth login`");
    }
    err
}

#[cfg(test)]
mod tests {
    use super::DEFAULT_SCOPES;
    use super::OAuthError;
    use super::is_pending;
    use super::is_slow_down;
    use super::is_transient;
    use super::with_consent_hint;
    use super::with_login_hint;
    use anyhow::anyhow;
    use reqwest::StatusCode;

    const HTML: &[u8] = b"<html><body>502 Bad Gateway</body></html>";

    fn error(status: StatusCode, body: &[u8]) -> anyhow::Error {
        OAuthError::new(status, body).into()
    }

    #[test]
    fn server_errors_are_transient_whatever_the_body() {
        assert!(is_transient(&error(StatusCode::BAD_GATEWAY, HTML)));
        assert!(is_transient(&error(
            StatusCode::SERVICE_UNAVAILABLE,
            br#"{"error":"temporarily_unavailable"}"#
        )));
    }

    #[test]
    fn pending_and_slow_down_are_recognised_by_code() {
        let pending = error(
            StatusCode::BAD_REQUEST,
            br#"{"error":"authorization_pending","error_description":"waiting"}"#,
        );
        assert!(is_pending(&pending));
        assert!(!is_transient(&pending));
        assert!(is_slow_down(&error(
            StatusCode::BAD_REQUEST,
            br#"{"error":"slow_down"}"#
        )));

        let mentioned = error(
            StatusCode::BAD_REQUEST,
            br#"{"error":"invalid_request","error_description":"not authorization_pending or slow_down"}"#,
        );
        assert!(!is_pending(&mentioned));
        assert!(!is_slow_down(&mentioned));
    }

    #[test]
    fn client_errors_without_json_report_the_status_and_body() {
        let err = error(StatusCode::FORBIDDEN, b"blocked");
        assert!(!is_transient(&err));
        assert!(!is_pending(&err));
        assert_eq!(
            err.to_string(),
            "login server returned 403 with an unexpected body: blocked"
        );
    }

    #[test]
    fn client_errors_with_json_report_the_error_code() {
        let err = error(
            StatusCode::BAD_REQUEST,
            br#"{"error":"expired_token","error_description":"AADSTS70020"}"#,
        );
        assert!(!is_transient(&err));
        assert_eq!(
            err.to_string(),
            "login server returned 400: expired_token: AADSTS70020"
        );
    }

    #[test]
    fn only_a_rejected_refresh_token_suggests_a_new_login() {
        let rejected = with_login_hint(error(
            StatusCode::BAD_REQUEST,
            br#"{"error":"invalid_grant","error_description":"AADSTS700082"}"#,
        ));
        assert!(rejected.to_string().contains("run `teams auth login`"));
        assert!(rejected.root_cause().to_string().contains("AADSTS700082"));

        let other = with_login_hint(error(
            StatusCode::BAD_REQUEST,
            br#"{"error":"invalid_client"}"#,
        ));
        assert_eq!(
            other.to_string(),
            "login server returned 400: invalid_client"
        );
    }

    #[test]
    fn consent_errors_suggest_scopes_without_admin_consent() {
        let err = anyhow!(
            "invalid_grant: AADSTS65001: The user or administrator has not consented to use the application"
        );
        let hinted =
            with_consent_hint(err, "User.Read ChannelMessage.Read.All Chat.Read").to_string();
        assert!(hinted.contains("--scope \"User.Read Chat.Read\""));
    }

    #[test]
    fn other_errors_are_unchanged() {
        let err = anyhow!("expired_token: AADSTS70020: The provided value is expired");
        assert_eq!(
            with_consent_hint(err, DEFAULT_SCOPES).to_string(),
            "expired_token: AADSTS70020: The provided value is expired"
        );
    }
}
