use serde::Deserialize;
use serde::Serialize;

#[derive(Debug, Deserialize, Serialize)]
pub struct Message {
    pub id: String,
    #[serde(rename = "messageType")]
    pub message_type: Option<String>,
    #[serde(rename = "createdDateTime")]
    pub created_date_time: Option<String>,
    pub from: Option<MessageFrom>,
    pub body: Option<MessageBody>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct MessageFrom {
    pub user: Option<MessageUser>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct MessageUser {
    pub id: Option<String>,
    #[serde(rename = "displayName")]
    pub display_name: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct MessageBody {
    pub content: Option<String>,
    #[serde(rename = "contentType")]
    pub content_type: Option<String>,
}
