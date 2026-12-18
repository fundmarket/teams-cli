use anyhow::Context;
use anyhow::Result;
use anyhow::anyhow;
use reqwest::StatusCode;
use serde::Deserialize;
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
pub struct TokenErrorResponse {
    pub error: String,
    pub error_description: Option<String>,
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
    let status = response.status();
    let bytes = response.bytes().await?;
    if !status.is_success() {
        return Err(token_error(status.as_u16(), &bytes));
    }
    serde_json::from_slice(&bytes).context("failed to parse device code response")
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
    let status = response.status();
    let bytes = response.bytes().await?;
    if status.is_success() {
        return serde_json::from_slice(&bytes).context("failed to parse token response");
    }
    Err(poll_error(status, &bytes))
}

/// A server-side failure while polling, which may clear up before the device
/// code expires.
#[derive(Debug)]
struct TransientPollError {
    status: StatusCode,
}

impl fmt::Display for TransientPollError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "token endpoint returned {}", self.status.as_u16())
    }
}

impl std::error::Error for TransientPollError {}

fn poll_error(status: StatusCode, bytes: &[u8]) -> anyhow::Error {
    if status.is_server_error() {
        return TransientPollError { status }.into();
    }
    match serde_json::from_slice::<TokenErrorResponse>(bytes) {
        Ok(err) => {
            let message = match err.error_description {
                Some(desc) => format!("{}: {desc}", err.error),
                None => err.error,
            };
            anyhow!(message).context(format!("token endpoint returned {}", status.as_u16()))
        }
        Err(_) => anyhow!(
            "token endpoint returned {} with an unexpected body: {}",
            status.as_u16(),
            String::from_utf8_lossy(bytes)
        ),
    }
}

pub fn is_transient(err: &anyhow::Error) -> bool {
    err.chain().any(|e| e.is::<TransientPollError>())
}

pub fn is_pending(err: &anyhow::Error) -> bool {
    err.chain()
        .any(|e| e.to_string().contains("authorization_pending"))
}

pub fn is_slow_down(err: &anyhow::Error) -> bool {
    err.chain().any(|e| e.to_string().contains("slow_down"))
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
    let status = response.status();
    let bytes = response.bytes().await?;
    if !status.is_success() {
        return Err(token_error(status.as_u16(), &bytes));
    }
    serde_json::from_slice(&bytes).context("failed to parse refresh response")
}

fn token_error(status: u16, bytes: &[u8]) -> anyhow::Error {
    match serde_json::from_slice::<TokenErrorResponse>(bytes) {
        Ok(err) => anyhow!(err.error_description.unwrap_or(err.error))
            .context(format!("token endpoint returned {status}")),
        Err(_) => anyhow!(
            "token endpoint returned {status}: {}",
            String::from_utf8_lossy(bytes)
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::DEFAULT_SCOPES;
    use super::is_pending;
    use super::is_slow_down;
    use super::is_transient;
    use super::poll_error;
    use super::with_consent_hint;
    use anyhow::anyhow;
    use reqwest::StatusCode;

    const HTML: &[u8] = b"<html><body>502 Bad Gateway</body></html>";

    #[test]
    fn server_errors_are_transient_whatever_the_body() {
        assert!(is_transient(&poll_error(StatusCode::BAD_GATEWAY, HTML)));
        assert!(is_transient(&poll_error(
            StatusCode::SERVICE_UNAVAILABLE,
            br#"{"error":"temporarily_unavailable"}"#
        )));
    }

    #[test]
    fn pending_and_slow_down_are_recognised() {
        let pending = poll_error(
            StatusCode::BAD_REQUEST,
            br#"{"error":"authorization_pending","error_description":"waiting"}"#,
        );
        assert!(is_pending(&pending));
        assert!(!is_transient(&pending));
        assert!(is_slow_down(&poll_error(
            StatusCode::BAD_REQUEST,
            br#"{"error":"slow_down"}"#
        )));
    }

    #[test]
    fn client_errors_without_json_fail_with_the_status() {
        let err = poll_error(StatusCode::FORBIDDEN, HTML);
        assert!(!is_transient(&err));
        assert!(!is_pending(&err));
        assert!(err.to_string().contains("403"));
    }

    #[test]
    fn client_errors_with_json_report_the_error_code() {
        let err = poll_error(
            StatusCode::BAD_REQUEST,
            br#"{"error":"expired_token","error_description":"AADSTS70020"}"#,
        );
        assert!(!is_transient(&err));
        assert_eq!(err.to_string(), "token endpoint returned 400");
        assert_eq!(err.root_cause().to_string(), "expired_token: AADSTS70020");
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
