use crate::error::Error;
use crate::pagination::Page;
use crate::types::Channel;
use crate::types::Chat;
use crate::types::Message;
use crate::types::Team;
use crate::types::User;
use reqwest::Url;
use reqwest::header::ACCEPT;
use reqwest::header::AUTHORIZATION;
use reqwest::header::CONTENT_TYPE;
use reqwest::header::HeaderMap;
use reqwest::header::HeaderValue;
use serde::de::DeserializeOwned;
use std::time::Duration;

pub const GRAPH_BASE_URL: &str = "https://graph.microsoft.com/v1.0";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);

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
        let response = self.http.get(self.url(path)?).send().await?;
        let status = response.status();
        let bytes = response.bytes().await?;
        if !status.is_success() {
            return Err(Error::from_response_body(status.as_u16(), &bytes));
        }
        Ok(serde_json::from_slice(&bytes)?)
    }

    pub async fn post<B: serde::Serialize, R: DeserializeOwned>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<R, Error> {
        let response = self.http.post(self.url(path)?).json(body).send().await?;
        let status = response.status();
        let bytes = response.bytes().await?;
        if !status.is_success() {
            return Err(Error::from_response_body(status.as_u16(), &bytes));
        }
        Ok(serde_json::from_slice(&bytes)?)
    }

    pub async fn me(&self) -> Result<User, Error> {
        self.get("/me").await
    }

    pub async fn joined_teams(&self) -> Result<Page<Team>, Error> {
        self.get("/me/joinedTeams").await
    }

    pub async fn team(&self, id: &str) -> Result<Team, Error> {
        self.get(&format!("/teams/{id}")).await
    }

    pub async fn channels(&self, team_id: &str) -> Result<Page<Channel>, Error> {
        self.get(&format!("/teams/{team_id}/channels")).await
    }

    pub async fn channel(&self, team_id: &str, channel_id: &str) -> Result<Channel, Error> {
        self.get(&format!("/teams/{team_id}/channels/{channel_id}"))
            .await
    }

    pub async fn chats(
        &self,
        chat_type: Option<&str>,
        top: Option<u32>,
    ) -> Result<Page<Chat>, Error> {
        let mut params: Vec<String> = vec!["$expand=members".to_owned()];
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
        self.get(&format!("/chats/{id}?$expand=members")).await
    }

    pub async fn create_chat(&self, chat_type: &str, members: &[&str]) -> Result<Chat, Error> {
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
        let path = match top {
            Some(n) => format!("/chats/{chat_id}/messages?$top={n}"),
            None => format!("/chats/{chat_id}/messages"),
        };
        self.get(&path).await
    }

    pub async fn next_page<T: DeserializeOwned>(&self, next_link: &str) -> Result<Page<T>, Error> {
        self.get(next_link).await
    }

    pub async fn send_channel_message(
        &self,
        team_id: &str,
        channel_id: &str,
        content: &str,
        content_type: &str,
    ) -> Result<Message, Error> {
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
        let body = serde_json::json!({
            "body": { "content": content, "contentType": content_type }
        });
        self.post(&format!("/chats/{chat_id}/messages"), &body)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
