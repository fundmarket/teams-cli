use anyhow::Context;
use anyhow::Result;
use anyhow::anyhow;
use serde::Deserialize;
use std::time::Duration;

pub const DEFAULT_TENANT: &str = "common";
pub const DEFAULT_SCOPES: &str = "offline_access User.Read Team.ReadBasic.All Channel.ReadBasic.All Chat.ReadBasic ChannelMessage.Read.All ChannelMessage.Send Chat.Read Chat.Create ChatMessage.Send";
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
    let err: TokenErrorResponse =
        serde_json::from_slice(&bytes).context("failed to parse token error response")?;
    let message = match err.error_description {
        Some(desc) => format!("{}: {desc}", err.error),
        None => err.error,
    };
    Err(anyhow!(message).context(format!("token endpoint returned {}", status.as_u16())))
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
