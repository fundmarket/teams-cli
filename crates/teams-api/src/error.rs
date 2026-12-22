use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct GraphErrorBody {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Deserialize)]
struct GraphErrorEnvelope {
    error: GraphErrorBody,
}

impl std::fmt::Display for GraphErrorBody {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error(transparent)]
    Http(#[from] reqwest::Error),

    #[error("Graph error ({status}): {body}")]
    Graph { status: u16, body: GraphErrorBody },

    #[error("Graph error ({status}): {body}")]
    GraphRaw { status: u16, body: String },

    #[error("access token is not a valid HTTP header value; run `teams auth login`")]
    InvalidAccessToken,

    #[error(
        "invalid {kind} ID {id:?}: only letters, digits and -_.~:@+=! are allowed, optionally percent-encoded except for dots"
    )]
    InvalidId { kind: &'static str, id: String },

    #[error("refusing to send the access token to {0}: origin differs from the Graph base URL")]
    UntrustedUrl(String),

    #[error("failed to parse the Graph response")]
    Deserialize(#[from] serde_json::Error),
}

impl Error {
    pub(crate) fn from_response_body(status: u16, bytes: &[u8]) -> Self {
        match serde_json::from_slice::<GraphErrorEnvelope>(bytes) {
            Ok(env) => Error::Graph {
                status,
                body: env.error,
            },
            Err(_) => Error::GraphRaw {
                status,
                body: String::from_utf8_lossy(bytes).into_owned(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::TeamsClient;
    use crate::types::User;

    fn chain(error: &Error) -> Vec<String> {
        std::iter::successors(Some(error as &dyn std::error::Error), |error| {
            error.source()
        })
        .map(ToString::to_string)
        .collect()
    }

    fn assert_each_cause_appears_once(chain: &[String]) {
        assert!(chain.len() > 1, "{chain:?}");
        let formatted = chain.join(": ");
        for message in chain {
            assert_eq!(formatted.matches(message).count(), 1, "{formatted}");
        }
    }

    #[tokio::test]
    async fn http_error_does_not_repeat_its_cause() {
        let client = TeamsClient::with_base_url("token", "http://127.0.0.1:1").unwrap();
        let error = client.me().await.unwrap_err();
        assert!(matches!(error, Error::Http(_)));
        assert_each_cause_appears_once(&chain(&error));
    }

    #[test]
    fn deserialize_error_does_not_repeat_its_cause() {
        let error = Error::from(serde_json::from_str::<User>("[]").unwrap_err());
        assert!(matches!(error, Error::Deserialize(_)));
        assert_each_cause_appears_once(&chain(&error));
    }

    #[test]
    fn from_response_body_parses_graph_error_envelope() {
        let body = br#"{"error":{"code":"Forbidden","message":"Missing scope","innerError":{}}}"#;
        let error = Error::from_response_body(403, body);
        assert!(matches!(
            &error,
            Error::Graph { status: 403, body } if body.code == "Forbidden" && body.message == "Missing scope"
        ));
        assert_eq!(
            error.to_string(),
            "Graph error (403): Forbidden: Missing scope"
        );
    }

    #[test]
    fn from_response_body_keeps_non_json_body_verbatim() {
        let error = Error::from_response_body(502, b"<html>Bad Gateway</html>");
        assert!(matches!(
            &error,
            Error::GraphRaw { status: 502, body } if body == "<html>Bad Gateway</html>"
        ));
    }

    #[test]
    fn from_response_body_keeps_json_without_envelope_verbatim() {
        let error = Error::from_response_body(400, br#"{"message":"nope"}"#);
        assert!(matches!(
            &error,
            Error::GraphRaw { status: 400, body } if body == r#"{"message":"nope"}"#
        ));
    }
}
