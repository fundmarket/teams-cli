use anyhow::Context;
use anyhow::Result;
use reqwest::StatusCode;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use std::fmt;
use std::time::Duration;
use std::time::Instant;

const BASE_URL: &str = "https://login.microsoftonline.com";
pub const DEFAULT_TENANT: &str = "common";
pub const DEFAULT_SCOPES: &str = "offline_access User.Read Team.ReadBasic.All Channel.ReadBasic.All ChannelMessage.Read.All ChannelMessage.Send Chat.Read Chat.Create ChatMessage.Send";
pub const ADMIN_CONSENT_SCOPE: &str = "ChannelMessage.Read.All";
/// Entra error codes for missing user or admin consent. They only appear in the error
/// description; the OAuth error code is a generic one such as `invalid_grant`.
const CONSENT_ERROR_CODES: [&str; 2] = ["AADSTS65001", "AADSTS90094"];
const DEVICE_CODE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

const SLOW_DOWN_STEP: Duration = Duration::from_secs(5);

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

/// The time source for login polling, replaceable in tests.
pub trait Clock {
    fn now(&self) -> Instant;
    async fn sleep(&self, duration: Duration);
}

pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }

    async fn sleep(&self, duration: Duration) {
        tokio::time::sleep(duration).await;
    }
}

pub struct OAuthClient {
    http: reqwest::Client,
    base_url: String,
}

impl OAuthClient {
    pub fn new() -> Result<Self> {
        Self::with_base_url(BASE_URL)
    }

    /// Refresh tokens are sent to `base_url`, so it must never come from a flag, the
    /// environment or the config.
    pub fn with_base_url(base_url: &str) -> Result<Self> {
        let http = reqwest::Client::builder()
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_TIMEOUT)
            .build()
            .context("failed to build HTTP client")?;
        Ok(Self {
            http,
            base_url: base_url.to_owned(),
        })
    }

    fn url(&self, tenant: &str, endpoint: &str) -> String {
        format!("{}/{tenant}/oauth2/v2.0/{endpoint}", self.base_url)
    }

    pub async fn request_device_code(
        &self,
        tenant: &str,
        client_id: &str,
        scope: &str,
    ) -> Result<DeviceCodeResponse> {
        let response = self
            .http
            .post(self.url(tenant, "devicecode"))
            .form(&[("client_id", client_id), ("scope", scope)])
            .send()
            .await
            .context("device code request failed")?;
        parse_response(response).await
    }

    /// Polls until the user approves the login, the device code expires or the login fails.
    pub async fn wait_for_token(
        &self,
        tenant: &str,
        client_id: &str,
        device: &DeviceCodeResponse,
        clock: &impl Clock,
    ) -> Result<TokenResponse> {
        let deadline = clock.now() + Duration::from_secs(device.expires_in);
        let mut interval = Duration::from_secs(device.interval.max(1));
        loop {
            clock.sleep(interval).await;
            match self
                .poll_for_token(tenant, client_id, &device.device_code)
                .await
            {
                Ok(token) => return Ok(token),
                Err(err) if is_pending(&err) || is_timeout(&err) || is_transient(&err) => {
                    if clock.now() >= deadline {
                        return Err(err.context("device code expired before login completed"));
                    }
                }
                Err(err) if is_slow_down(&err) => interval += SLOW_DOWN_STEP,
                Err(err) => return Err(err),
            }
        }
    }

    async fn poll_for_token(
        &self,
        tenant: &str,
        client_id: &str,
        device_code: &str,
    ) -> Result<TokenResponse> {
        let response = self
            .http
            .post(self.url(tenant, "token"))
            .form(&[
                ("grant_type", DEVICE_CODE_GRANT),
                ("client_id", client_id),
                ("device_code", device_code),
            ])
            .send()
            .await?;
        parse_response(response).await
    }

    pub async fn refresh_token(
        &self,
        tenant: &str,
        client_id: &str,
        refresh_token: &str,
        scope: &str,
    ) -> Result<TokenResponse> {
        let response = self
            .http
            .post(self.url(tenant, "token"))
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
}

fn has_code(err: &anyhow::Error, code: &str) -> bool {
    err.downcast_ref::<OAuthError>()
        .is_some_and(|e| e.code.as_deref() == Some(code))
}

/// A server-side failure, which may clear up before the device code expires.
fn is_transient(err: &anyhow::Error) -> bool {
    err.downcast_ref::<OAuthError>()
        .is_some_and(|e| e.status.is_server_error())
}

fn is_pending(err: &anyhow::Error) -> bool {
    has_code(err, "authorization_pending")
}

fn is_slow_down(err: &anyhow::Error) -> bool {
    has_code(err, "slow_down")
}

fn is_timeout(err: &anyhow::Error) -> bool {
    err.chain().any(|e| {
        e.downcast_ref::<reqwest::Error>()
            .is_some_and(reqwest::Error::is_timeout)
    })
}

/// Adds a remedy to errors caused by scopes the tenant has not consented to: dropping
/// `ADMIN_CONSENT_SCOPE` if that leaves any scopes, else approval by a tenant admin.
pub fn with_consent_hint(err: anyhow::Error, scope: &str) -> anyhow::Error {
    if !is_consent_error(&err) {
        return err;
    }
    let (admin, rest): (Vec<_>, Vec<_>) = scope
        .split_whitespace()
        .partition(|s| s.eq_ignore_ascii_case(ADMIN_CONSENT_SCOPE));
    if admin.is_empty() || rest.is_empty() {
        return err.context(format!(
            "consent has not been granted for the requested scopes; a tenant admin needs to \
             approve them: {scope}"
        ));
    }
    let reduced = rest.join(" ");
    err.context(format!(
        "consent has not been granted for the requested scopes; {ADMIN_CONSENT_SCOPE} requires \
         tenant admin consent, so ask an admin to grant it or log in without it: \
         teams auth login --scope \"{reduced}\""
    ))
}

fn is_consent_error(err: &anyhow::Error) -> bool {
    err.downcast_ref::<OAuthError>()
        .and_then(|e| e.description.as_deref())
        .is_some_and(|description| {
            CONSENT_ERROR_CODES
                .iter()
                .any(|code| description.contains(code))
        })
}

/// Adds a remedy when the refresh token was rejected, which only a new login can fix.
fn with_login_hint(err: anyhow::Error) -> anyhow::Error {
    if has_code(&err, "invalid_grant") {
        return err.context("the saved login is no longer valid — run `teams auth login`");
    }
    err
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use serde_json::json;
    use std::cell::Cell;
    use std::cell::RefCell;
    use wiremock::Mock;
    use wiremock::MockServer;
    use wiremock::ResponseTemplate;
    use wiremock::matchers::body_string_contains;
    use wiremock::matchers::method;
    use wiremock::matchers::path;

    /// Advances only when slept on, and records each sleep in seconds.
    pub struct FakeClock {
        now: Cell<Instant>,
        pub sleeps: RefCell<Vec<u64>>,
    }

    impl FakeClock {
        pub fn new() -> Self {
            Self {
                now: Cell::new(Instant::now()),
                sleeps: RefCell::default(),
            }
        }
    }

    impl Clock for FakeClock {
        fn now(&self) -> Instant {
            self.now.get()
        }

        async fn sleep(&self, duration: Duration) {
            self.now.set(self.now.get() + duration);
            self.sleeps.borrow_mut().push(duration.as_secs());
        }
    }

    fn oauth_error(code: &str) -> ResponseTemplate {
        ResponseTemplate::new(400).set_body_json(json!({"error": code}))
    }

    fn token() -> ResponseTemplate {
        ResponseTemplate::new(200)
            .set_body_json(json!({"access_token": "access", "expires_in": 3600}))
    }

    /// Answers one poll per response in order, then keeps repeating the last one.
    async fn polling_server(responses: Vec<ResponseTemplate>) -> MockServer {
        let server = MockServer::start().await;
        let last = responses.len() - 1;
        for (i, response) in responses.into_iter().enumerate() {
            let mock = Mock::given(method("POST"))
                .and(path("/tenant/oauth2/v2.0/token"))
                .and(body_string_contains("client_id=client"))
                .and(body_string_contains("device_code=device"))
                .respond_with(response);
            let mock = if i < last {
                mock.up_to_n_times(1)
            } else {
                mock
            };
            mock.mount(&server).await;
        }
        server
    }

    /// Polls with a 5 s interval and a device code that expires after 20 s.
    async fn poll(oauth: &OAuthClient) -> (Result<TokenResponse>, Vec<u64>) {
        let device = DeviceCodeResponse {
            device_code: "device".to_owned(),
            expires_in: 20,
            interval: 5,
            message: String::new(),
        };
        let clock = FakeClock::new();
        let result = oauth
            .wait_for_token("tenant", "client", &device, &clock)
            .await;
        (result, clock.sleeps.into_inner())
    }

    async fn poll_responses(responses: Vec<ResponseTemplate>) -> (Result<TokenResponse>, Vec<u64>) {
        let server = polling_server(responses).await;
        poll(&OAuthClient::with_base_url(&server.uri()).unwrap()).await
    }

    #[test]
    fn default_client_uses_the_microsoft_login_host() {
        assert_eq!(
            OAuthClient::new().unwrap().url("common", "token"),
            "https://login.microsoftonline.com/common/oauth2/v2.0/token"
        );
    }

    #[tokio::test]
    async fn polling_continues_while_pending_and_on_server_errors() {
        let (result, sleeps) = poll_responses(vec![
            oauth_error("authorization_pending"),
            ResponseTemplate::new(502).set_body_string("<html>"),
            token(),
        ])
        .await;
        assert_eq!(result.unwrap().access_token, "access");
        assert_eq!(sleeps, [5, 5, 5]);
    }

    #[tokio::test]
    async fn slow_down_lengthens_the_interval_for_later_polls() {
        let (result, sleeps) = poll_responses(vec![
            oauth_error("slow_down"),
            oauth_error("authorization_pending"),
            token(),
        ])
        .await;
        assert!(result.is_ok());
        assert_eq!(sleeps, [5, 10, 10]);
    }

    #[tokio::test]
    async fn polling_continues_after_a_request_timeout() {
        let server =
            polling_server(vec![token().set_delay(Duration::from_secs(60)), token()]).await;
        let oauth = OAuthClient {
            http: reqwest::Client::builder()
                .timeout(Duration::from_millis(500))
                .build()
                .unwrap(),
            base_url: server.uri(),
        };
        let (result, sleeps) = poll(&oauth).await;
        assert!(result.is_ok());
        assert_eq!(sleeps, [5, 5]);
    }

    #[tokio::test]
    async fn polling_stops_when_the_device_code_expires() {
        for response in [
            oauth_error("authorization_pending"),
            ResponseTemplate::new(503),
        ] {
            let (result, sleeps) = poll_responses(vec![response]).await;
            let err = result.unwrap_err().to_string();
            assert_eq!(err, "device code expired before login completed");
            assert_eq!(sleeps, [5, 5, 5, 5]);
        }
    }

    #[tokio::test]
    async fn polling_stops_on_other_errors() {
        let (result, sleeps) = poll_responses(vec![oauth_error("expired_token")]).await;
        let err = result.unwrap_err().to_string();
        assert_eq!(err, "login server returned 400: expired_token");
        assert_eq!(sleeps, [5]);
    }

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

    fn hint(description: &str, scope: &str) -> String {
        let body = json!({"error": "invalid_grant", "error_description": description});
        let err = error(StatusCode::BAD_REQUEST, body.to_string().as_bytes());
        with_consent_hint(err, scope).to_string()
    }

    #[test]
    fn consent_errors_suggest_scopes_without_admin_consent() {
        for code in ["AADSTS65001", "AADSTS90094"] {
            let hinted = hint(
                &format!("{code}: denied"),
                "User.Read ChannelMessage.Read.All Chat.Read",
            );
            assert!(
                hinted.contains("--scope \"User.Read Chat.Read\""),
                "{hinted}"
            );
        }
    }

    #[test]
    fn consent_errors_without_a_smaller_scope_set_ask_for_admin_approval() {
        for scope in ["User.Read Chat.Read", "ChannelMessage.Read.All"] {
            let hinted = hint("AADSTS65001: denied", scope);
            assert!(
                hinted.ends_with(&format!("a tenant admin needs to approve them: {scope}")),
                "{hinted}"
            );
            assert!(!hinted.contains("--scope"), "{hinted}");
        }
    }

    #[test]
    fn unrelated_errors_that_mention_consent_are_unchanged() {
        assert_eq!(
            hint("AADSTS50105: consent is not the problem", DEFAULT_SCOPES),
            "login server returned 400: invalid_grant: AADSTS50105: consent is not the problem"
        );
    }
}
