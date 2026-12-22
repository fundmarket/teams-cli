use crate::error::Error;
use crate::id::validate_id;
use crate::pagination::Page;
use crate::types::Channel;
use crate::types::Chat;
use crate::types::Message;
use crate::types::Team;
use crate::types::User;
use reqwest::RequestBuilder;
use reqwest::StatusCode;
use reqwest::Url;
use reqwest::header::ACCEPT;
use reqwest::header::AUTHORIZATION;
use reqwest::header::CONTENT_TYPE;
use reqwest::header::HeaderMap;
use reqwest::header::HeaderValue;
use reqwest::header::RETRY_AFTER;
use serde::de::DeserializeOwned;
use std::time::Duration;

pub const GRAPH_BASE_URL: &str = "https://graph.microsoft.com/v1.0";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_RETRIES: u32 = 3;
const INITIAL_BACKOFF: Duration = Duration::from_secs(1);
const MAX_RETRY_DELAY: Duration = Duration::from_secs(30);

pub struct TeamsClient {
    http: reqwest::Client,
    base_url: String,
}

impl TeamsClient {
    pub fn new(access_token: &str) -> Result<Self, Error> {
        Self::with_base_url(access_token, GRAPH_BASE_URL)
    }

    pub fn with_base_url(access_token: &str, base_url: &str) -> Result<Self, Error> {
        let mut headers = HeaderMap::new();
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        headers.insert(ACCEPT, HeaderValue::from_static("application/json"));
        let mut auth = HeaderValue::from_str(&format!("Bearer {access_token}"))
            .map_err(|_| Error::InvalidAccessToken)?;
        auth.set_sensitive(true);
        headers.insert(AUTHORIZATION, auth);

        let http = reqwest::Client::builder()
            .default_headers(headers)
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(REQUEST_TIMEOUT)
            .build()?;

        Ok(Self {
            http,
            base_url: base_url.to_owned(),
        })
    }

    fn url(&self, path: &str) -> Result<String, Error> {
        let url = if path.starts_with("http://") || path.starts_with("https://") {
            path.to_owned()
        } else {
            format!("{}{}", self.base_url, path)
        };
        let same_origin = match (Url::parse(&self.base_url), Url::parse(&url)) {
            (Ok(base), Ok(target)) => base.origin() == target.origin(),
            _ => false,
        };
        if same_origin {
            Ok(url)
        } else {
            Err(Error::UntrustedUrl(url))
        }
    }

    pub async fn get<R: DeserializeOwned>(&self, path: &str) -> Result<R, Error> {
        let url = self.url(path)?;
        self.send(
            || self.http.get(&url),
            |status| {
                status == StatusCode::TOO_MANY_REQUESTS || status == StatusCode::SERVICE_UNAVAILABLE
            },
        )
        .await
    }

    /// Retries only on 429: a 503 may arrive after the write was applied.
    pub async fn post<B: serde::Serialize, R: DeserializeOwned>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<R, Error> {
        let url = self.url(path)?;
        self.send(
            || self.http.post(&url).json(body),
            |status| status == StatusCode::TOO_MANY_REQUESTS,
        )
        .await
    }

    async fn send<R: DeserializeOwned>(
        &self,
        request: impl Fn() -> RequestBuilder,
        is_retryable: impl Fn(StatusCode) -> bool,
    ) -> Result<R, Error> {
        let mut attempt = 0;
        loop {
            let response = request().send().await?;
            let status = response.status();
            if attempt < MAX_RETRIES && is_retryable(status) {
                tokio::time::sleep(retry_delay(response.headers().get(RETRY_AFTER), attempt)).await;
                attempt += 1;
                continue;
            }
            let bytes = response.bytes().await?;
            if !status.is_success() {
                return Err(Error::from_response_body(status.as_u16(), &bytes));
            }
            return Ok(serde_json::from_slice(&bytes)?);
        }
    }

    pub async fn me(&self) -> Result<User, Error> {
        self.get("/me").await
    }

    pub async fn joined_teams(&self) -> Result<Page<Team>, Error> {
        self.get("/me/joinedTeams").await
    }

    pub async fn team(&self, id: &str) -> Result<Team, Error> {
        validate_id("team", id)?;
        self.get(&format!("/teams/{id}")).await
    }

    pub async fn channels(&self, team_id: &str) -> Result<Page<Channel>, Error> {
        validate_id("team", team_id)?;
        self.get(&format!("/teams/{team_id}/channels")).await
    }

    pub async fn channel(&self, team_id: &str, channel_id: &str) -> Result<Channel, Error> {
        validate_id("team", team_id)?;
        validate_id("channel", channel_id)?;
        self.get(&format!("/teams/{team_id}/channels/{channel_id}"))
            .await
    }

    pub async fn chats(
        &self,
        chat_type: Option<&str>,
        top: Option<u32>,
    ) -> Result<Page<Chat>, Error> {
        let mut params: Vec<String> = vec![
            "$expand=members".to_owned(),
            "$orderby=lastMessagePreview/createdDateTime%20desc".to_owned(),
        ];
        if let Some(t) = chat_type {
            params.push(format!("$filter=chatType%20eq%20'{t}'"));
        }
        if let Some(n) = top {
            params.push(format!("$top={n}"));
        }
        let path = format!("/me/chats?{}", params.join("&"));
        self.get(&path).await
    }

    pub async fn chat(&self, id: &str) -> Result<Chat, Error> {
        validate_id("chat", id)?;
        self.get(&format!("/chats/{id}?$expand=members")).await
    }

    pub async fn create_chat(&self, chat_type: &str, members: &[&str]) -> Result<Chat, Error> {
        for id in members {
            validate_id("user", id)?;
        }
        let members_json: Vec<serde_json::Value> = members
            .iter()
            .map(|id| {
                serde_json::json!({
                    "@odata.type": "#microsoft.graph.aadUserConversationMember",
                    "roles": ["owner"],
                    "user@odata.bind": format!("{}/users('{id}')", self.base_url),
                })
            })
            .collect();
        let body = serde_json::json!({
            "chatType": chat_type,
            "members": members_json,
        });
        self.post("/chats", &body).await
    }

    pub async fn channel_messages(
        &self,
        team_id: &str,
        channel_id: &str,
        top: Option<u32>,
    ) -> Result<Page<Message>, Error> {
        validate_id("team", team_id)?;
        validate_id("channel", channel_id)?;
        let path = match top {
            Some(n) => format!("/teams/{team_id}/channels/{channel_id}/messages?$top={n}"),
            None => format!("/teams/{team_id}/channels/{channel_id}/messages"),
        };
        self.get(&path).await
    }

    pub async fn chat_messages(
        &self,
        chat_id: &str,
        top: Option<u32>,
    ) -> Result<Page<Message>, Error> {
        validate_id("chat", chat_id)?;
        let path = match top {
            Some(n) => format!("/chats/{chat_id}/messages?$top={n}"),
            None => format!("/chats/{chat_id}/messages"),
        };
        self.get(&path).await
    }

    pub async fn next_page<T: DeserializeOwned>(&self, next_link: &str) -> Result<Page<T>, Error> {
        self.get(next_link).await
    }

    pub async fn collect_pages<T: DeserializeOwned>(
        &self,
        mut page: Page<T>,
    ) -> Result<Vec<T>, Error> {
        let mut all = std::mem::take(&mut page.value);
        while let Some(next) = page.next_link {
            page = self.next_page(&next).await?;
            all.append(&mut page.value);
        }
        Ok(all)
    }

    pub async fn send_channel_message(
        &self,
        team_id: &str,
        channel_id: &str,
        content: &str,
        content_type: &str,
    ) -> Result<Message, Error> {
        validate_id("team", team_id)?;
        validate_id("channel", channel_id)?;
        let body = serde_json::json!({
            "body": { "content": content, "contentType": content_type }
        });
        self.post(
            &format!("/teams/{team_id}/channels/{channel_id}/messages"),
            &body,
        )
        .await
    }

    pub async fn send_chat_message(
        &self,
        chat_id: &str,
        content: &str,
        content_type: &str,
    ) -> Result<Message, Error> {
        validate_id("chat", chat_id)?;
        let body = serde_json::json!({
            "body": { "content": content, "contentType": content_type }
        });
        self.post(&format!("/chats/{chat_id}/messages"), &body)
            .await
    }
}

fn retry_delay(retry_after: Option<&HeaderValue>, attempt: u32) -> Duration {
    retry_after
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.trim().parse::<u64>().ok())
        .map_or_else(
            || INITIAL_BACKOFF.saturating_mul(2u32.saturating_pow(attempt)),
            Duration::from_secs,
        )
        .min(MAX_RETRY_DELAY)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use wiremock::Mock;
    use wiremock::MockServer;
    use wiremock::ResponseTemplate;
    use wiremock::matchers::any;
    use wiremock::matchers::body_json;
    use wiremock::matchers::header;
    use wiremock::matchers::method;
    use wiremock::matchers::path;
    use wiremock::matchers::query_param;
    use wiremock::matchers::query_param_is_missing;

    #[test]
    fn new_rejects_token_with_invalid_header_characters() {
        let result = TeamsClient::new("bad\ntoken");
        assert!(matches!(result, Err(Error::InvalidAccessToken)));
    }

    fn client() -> TeamsClient {
        TeamsClient::new("token").unwrap()
    }

    #[test]
    fn url_joins_relative_path_to_base_url() {
        assert_eq!(
            client().url("/me").unwrap(),
            "https://graph.microsoft.com/v1.0/me"
        );
    }

    #[test]
    fn url_accepts_absolute_url_on_graph_origin() {
        let next = "https://graph.microsoft.com/v1.0/chats?$skiptoken=abc";
        assert_eq!(client().url(next).unwrap(), next);
    }

    #[test]
    fn url_rejects_absolute_url_on_other_origin() {
        for url in [
            "https://example.com/v1.0/me",
            "http://graph.microsoft.com/v1.0/me",
            "https://graph.microsoft.com:8443/v1.0/me",
            "https://graph.microsoft.com.example.com/v1.0/me",
        ] {
            assert!(
                matches!(client().url(url), Err(Error::UntrustedUrl(_))),
                "{url}"
            );
        }
    }

    #[test]
    fn url_rejects_relative_path_that_changes_host() {
        let client = TeamsClient::with_base_url("token", "https://graph.microsoft.com").unwrap();
        assert!(matches!(
            client.url("@example.com/me"),
            Err(Error::UntrustedUrl(_))
        ));
    }

    #[tokio::test]
    async fn invalid_ids_are_rejected_without_sending_a_request() {
        fn assert_invalid<T>(result: Result<T, Error>, expected: &str) {
            match result {
                Err(Error::InvalidId { kind, id }) => {
                    assert_eq!((kind, id.as_str()), (expected, "a/b"));
                }
                Err(error) => panic!("{expected}: {error}"),
                Ok(_) => panic!("{expected}: accepted"),
            }
        }

        let server = MockServer::start().await;
        Mock::given(any())
            .respond_with(ResponseTemplate::new(500))
            .expect(0)
            .mount(&server)
            .await;
        let client = mock_client(&server);
        let bad = "a/b";

        assert_invalid(client.team(bad).await, "team");
        assert_invalid(client.channels(bad).await, "team");
        assert_invalid(client.channel(bad, "c1").await, "team");
        assert_invalid(client.channel("t1", bad).await, "channel");
        assert_invalid(client.chat(bad).await, "chat");
        assert_invalid(client.create_chat("group", &["u1", bad]).await, "user");
        assert_invalid(client.channel_messages(bad, "c1", None).await, "team");
        assert_invalid(client.channel_messages("t1", bad, None).await, "channel");
        assert_invalid(client.chat_messages(bad, None).await, "chat");
        assert_invalid(
            client.send_channel_message(bad, "c1", "hi", "text").await,
            "team",
        );
        assert_invalid(
            client.send_channel_message("t1", bad, "hi", "text").await,
            "channel",
        );
        assert_invalid(client.send_chat_message(bad, "hi", "text").await, "chat");
    }

    #[test]
    fn retry_delay_honours_retry_after_seconds() {
        let value = HeaderValue::from_static("7");
        assert_eq!(retry_delay(Some(&value), 0), Duration::from_secs(7));
    }

    #[test]
    fn retry_delay_caps_retry_after() {
        let value = HeaderValue::from_static("3600");
        assert_eq!(retry_delay(Some(&value), 0), MAX_RETRY_DELAY);
    }

    #[test]
    fn retry_delay_backs_off_exponentially_without_retry_after() {
        assert_eq!(retry_delay(None, 0), Duration::from_secs(1));
        assert_eq!(retry_delay(None, 1), Duration::from_secs(2));
        assert_eq!(retry_delay(None, 2), Duration::from_secs(4));
        assert_eq!(retry_delay(None, 40), MAX_RETRY_DELAY);
    }

    #[test]
    fn retry_delay_falls_back_on_http_date() {
        let value = HeaderValue::from_static("Wed, 21 Oct 2015 07:28:00 GMT");
        assert_eq!(retry_delay(Some(&value), 1), Duration::from_secs(2));
    }

    fn mock_client(server: &MockServer) -> TeamsClient {
        TeamsClient::with_base_url("token", &server.uri()).unwrap()
    }

    fn throttled() -> ResponseTemplate {
        ResponseTemplate::new(429).insert_header("Retry-After", "0")
    }

    #[tokio::test]
    async fn collect_pages_follows_next_link_on_mock_server() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/chats/c1/messages"))
            .and(header("Authorization", "Bearer token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "value": [{ "id": "1" }, { "id": "2" }],
                "@odata.nextLink": format!("{}/page2", server.uri()),
            })))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/page2"))
            .and(header("Authorization", "Bearer token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "value": [{ "id": "3" }],
            })))
            .expect(1)
            .mount(&server)
            .await;

        let client = mock_client(&server);
        let first = client.chat_messages("c1", None).await.unwrap();
        let ids: Vec<String> = client
            .collect_pages(first)
            .await
            .unwrap()
            .into_iter()
            .map(|message| message.id)
            .collect();
        assert_eq!(ids, ["1", "2", "3"]);
    }

    #[tokio::test]
    async fn joined_teams_pages_are_collected() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/me/joinedTeams"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "value": [{ "id": "1" }],
                "@odata.nextLink": format!("{}/page2", server.uri()),
            })))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/page2"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "value": [{ "id": "2" }],
            })))
            .expect(1)
            .mount(&server)
            .await;

        let client = mock_client(&server);
        let first = client.joined_teams().await.unwrap();
        let ids: Vec<String> = client
            .collect_pages(first)
            .await
            .unwrap()
            .into_iter()
            .map(|team| team.id)
            .collect();
        assert_eq!(ids, ["1", "2"]);
    }

    #[tokio::test]
    async fn channels_pages_are_collected() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/teams/t1/channels"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "value": [{ "id": "1" }],
                "@odata.nextLink": format!("{}/page2", server.uri()),
            })))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/page2"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "value": [{ "id": "2" }],
            })))
            .expect(1)
            .mount(&server)
            .await;

        let client = mock_client(&server);
        let first = client.channels("t1").await.unwrap();
        let ids: Vec<String> = client
            .collect_pages(first)
            .await
            .unwrap()
            .into_iter()
            .map(|channel| channel.id)
            .collect();
        assert_eq!(ids, ["1", "2"]);
    }

    #[tokio::test]
    async fn chats_are_ordered_by_last_message() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/me/chats"))
            .and(query_param("$expand", "members"))
            .and(query_param(
                "$orderby",
                "lastMessagePreview/createdDateTime desc",
            ))
            .and(query_param_is_missing("$filter"))
            .and(query_param_is_missing("$top"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "value": [] })))
            .expect(1)
            .mount(&server)
            .await;

        mock_client(&server).chats(None, None).await.unwrap();
    }

    #[tokio::test]
    async fn chats_combine_ordering_with_filter_and_top() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/me/chats"))
            .and(query_param("$expand", "members"))
            .and(query_param(
                "$orderby",
                "lastMessagePreview/createdDateTime desc",
            ))
            .and(query_param("$filter", "chatType eq 'group'"))
            .and(query_param("$top", "10"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "value": [] })))
            .expect(1)
            .mount(&server)
            .await;

        mock_client(&server)
            .chats(Some("group"), Some(10))
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn collect_pages_rejects_next_link_on_other_origin() {
        let server = MockServer::start().await;
        let page = Page::<User> {
            value: Vec::new(),
            next_link: Some("https://example.com/page2".to_owned()),
        };
        let result = mock_client(&server).collect_pages(page).await;
        assert!(matches!(result, Err(Error::UntrustedUrl(_))));
    }

    #[tokio::test]
    async fn get_retries_after_throttling() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/me"))
            .respond_with(throttled())
            .up_to_n_times(1)
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/me"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "id": "me" })))
            .expect(1)
            .mount(&server)
            .await;

        let user = mock_client(&server).me().await.unwrap();
        assert_eq!(user.id, "me");
    }

    #[tokio::test]
    async fn get_retries_after_service_unavailable() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/me"))
            .respond_with(ResponseTemplate::new(503).insert_header("Retry-After", "0"))
            .up_to_n_times(1)
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path("/me"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "id": "me" })))
            .expect(1)
            .mount(&server)
            .await;

        let user = mock_client(&server).me().await.unwrap();
        assert_eq!(user.id, "me");
    }

    #[tokio::test]
    async fn get_gives_up_after_max_retries() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/me"))
            .respond_with(throttled())
            .expect(u64::from(MAX_RETRIES) + 1)
            .mount(&server)
            .await;

        let result = mock_client(&server).me().await;
        assert!(matches!(result, Err(Error::GraphRaw { status: 429, .. })));
    }

    #[tokio::test]
    async fn create_chat_sends_type_and_members() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chats"))
            .and(body_json(json!({
                "chatType": "oneOnOne",
                "members": [
                    {
                        "@odata.type": "#microsoft.graph.aadUserConversationMember",
                        "roles": ["owner"],
                        "user@odata.bind": format!("{}/users('u1')", server.uri()),
                    },
                    {
                        "@odata.type": "#microsoft.graph.aadUserConversationMember",
                        "roles": ["owner"],
                        "user@odata.bind": format!("{}/users('u2')", server.uri()),
                    },
                ],
            })))
            .respond_with(ResponseTemplate::new(201).set_body_json(json!({ "id": "c1" })))
            .expect(1)
            .mount(&server)
            .await;

        let chat = mock_client(&server)
            .create_chat("oneOnOne", &["u1", "u2"])
            .await
            .unwrap();
        assert_eq!(chat.id, "c1");
    }

    #[tokio::test]
    async fn send_channel_message_sends_content_and_type() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/teams/t1/channels/19:c1@thread.tacv2/messages"))
            .and(body_json(json!({
                "body": { "content": "<p>hi</p>", "contentType": "html" },
            })))
            .respond_with(ResponseTemplate::new(201).set_body_json(json!({ "id": "m1" })))
            .expect(1)
            .mount(&server)
            .await;

        let message = mock_client(&server)
            .send_channel_message("t1", "19:c1@thread.tacv2", "<p>hi</p>", "html")
            .await
            .unwrap();
        assert_eq!(message.id, "m1");
    }

    #[tokio::test]
    async fn send_chat_message_sends_content_and_type() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chats/19:c1@thread.v2/messages"))
            .and(body_json(json!({
                "body": { "content": "a \"quoted\"\nmessage", "contentType": "text" },
            })))
            .respond_with(ResponseTemplate::new(201).set_body_json(json!({ "id": "m1" })))
            .expect(1)
            .mount(&server)
            .await;

        let message = mock_client(&server)
            .send_chat_message("19:c1@thread.v2", "a \"quoted\"\nmessage", "text")
            .await
            .unwrap();
        assert_eq!(message.id, "m1");
    }

    #[tokio::test]
    async fn post_retries_after_throttling() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chats/c1/messages"))
            .respond_with(throttled())
            .up_to_n_times(1)
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/chats/c1/messages"))
            .respond_with(ResponseTemplate::new(201).set_body_json(json!({ "id": "m1" })))
            .expect(1)
            .mount(&server)
            .await;

        let message = mock_client(&server)
            .send_chat_message("c1", "hi", "text")
            .await
            .unwrap();
        assert_eq!(message.id, "m1");
    }

    #[tokio::test]
    async fn post_does_not_retry_service_unavailable() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/chats/c1/messages"))
            .respond_with(ResponseTemplate::new(503).insert_header("Retry-After", "0"))
            .expect(1)
            .mount(&server)
            .await;

        let result = mock_client(&server)
            .send_chat_message("c1", "hi", "text")
            .await;
        assert!(matches!(result, Err(Error::GraphRaw { status: 503, .. })));
    }
}
