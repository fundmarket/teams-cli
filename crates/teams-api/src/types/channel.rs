use serde::Deserialize;
use serde::Serialize;

#[derive(Debug, Deserialize, Serialize)]
pub struct Channel {
    pub id: String,
    #[serde(rename = "displayName")]
    pub display_name: Option<String>,
    pub description: Option<String>,
    #[serde(rename = "membershipType")]
    pub membership_type: Option<String>,
    #[serde(rename = "webUrl")]
    pub web_url: Option<String>,
    pub email: Option<String>,
}
