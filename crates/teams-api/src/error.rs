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
    #[error("HTTP error: {0}")]
    Http(#[from] reqwest::Error),

    #[error("Graph error ({status}): {body}")]
    Graph { status: u16, body: GraphErrorBody },

    #[error("Graph error ({status}): {body}")]
    GraphRaw { status: u16, body: String },

    #[error("access token is not a valid HTTP header value; run `teams auth login`")]
    InvalidAccessToken,

    #[error("refusing to send the access token to {0}: origin differs from the Graph base URL")]
    UntrustedUrl(String),

    #[error("JSON deserialization error: {0}")]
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
