use serde::Deserialize;
use serde::Serialize;

#[derive(Debug, Deserialize, Serialize)]
pub struct Message {
    pub id: String,
    #[serde(rename = "replyToId", skip_serializing_if = "Option::is_none")]
    pub reply_to_id: Option<String>,
    #[serde(rename = "messageType", skip_serializing_if = "Option::is_none")]
    pub message_type: Option<String>,
    #[serde(rename = "createdDateTime", skip_serializing_if = "Option::is_none")]
    pub created_date_time: Option<String>,
    #[serde(
        rename = "lastModifiedDateTime",
        skip_serializing_if = "Option::is_none"
    )]
    pub last_modified_date_time: Option<String>,
    #[serde(rename = "deletedDateTime", skip_serializing_if = "Option::is_none")]
    pub deleted_date_time: Option<String>,
    #[serde(rename = "chatId", skip_serializing_if = "Option::is_none")]
    pub chat_id: Option<String>,
    #[serde(rename = "channelIdentity", skip_serializing_if = "Option::is_none")]
    pub channel_identity: Option<ChannelIdentity>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<MessageFrom>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<MessageBody>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub attachments: Option<Vec<MessageAttachment>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mentions: Option<Vec<MessageMention>>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct ChannelIdentity {
    #[serde(rename = "teamId", skip_serializing_if = "Option::is_none")]
    pub team_id: Option<String>,
    #[serde(rename = "channelId", skip_serializing_if = "Option::is_none")]
    pub channel_id: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct MessageFrom {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub application: Option<Identity>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user: Option<Identity>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Identity {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(rename = "displayName", skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct MessageBody {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    #[serde(rename = "contentType", skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct MessageAttachment {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(rename = "contentType", skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
    #[serde(rename = "contentUrl", skip_serializing_if = "Option::is_none")]
    pub content_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub content: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(rename = "thumbnailUrl", skip_serializing_if = "Option::is_none")]
    pub thumbnail_url: Option<String>,
    #[serde(rename = "teamsAppId", skip_serializing_if = "Option::is_none")]
    pub teams_app_id: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct MessageMention {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<i32>,
    #[serde(rename = "mentionText", skip_serializing_if = "Option::is_none")]
    pub mention_text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mentioned: Option<MessageMentioned>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct MessageMentioned {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub application: Option<Identity>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user: Option<Identity>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conversation: Option<ConversationIdentity>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct ConversationIdentity {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(rename = "displayName", skip_serializing_if = "Option::is_none")]
    pub display_name: Option<String>,
    #[serde(
        rename = "conversationIdentityType",
        skip_serializing_if = "Option::is_none"
    )]
    pub conversation_identity_type: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn bot_message_round_trips_without_nulls() {
        let input = json!({
            "id": "1",
            "replyToId": null,
            "messageType": "message",
            "createdDateTime": "2026-01-01T00:00:00Z",
            "lastModifiedDateTime": "2026-01-01T00:00:00Z",
            "deletedDateTime": null,
            "subject": null,
            "chatId": "19:abc@thread.v2",
            "channelIdentity": null,
            "from": {
                "application": {
                    "@odata.type": "#microsoft.graph.teamworkApplicationIdentity",
                    "id": "app-1",
                    "displayName": "Bot",
                    "applicationIdentityType": "bot"
                },
                "device": null,
                "user": null
            },
            "body": { "contentType": "html", "content": "<at id=\"0\">Alex</at>" },
            "attachments": [],
            "mentions": [{
                "id": 0,
                "mentionText": "Alex",
                "mentioned": {
                    "application": null,
                    "device": null,
                    "conversation": null,
                    "user": { "id": "user-1", "displayName": "Alex" }
                }
            }]
        });
        let message: Message = serde_json::from_value(input).unwrap();
        let output = serde_json::to_value(&message).unwrap();
        assert_eq!(
            output,
            json!({
                "id": "1",
                "messageType": "message",
                "createdDateTime": "2026-01-01T00:00:00Z",
                "lastModifiedDateTime": "2026-01-01T00:00:00Z",
                "chatId": "19:abc@thread.v2",
                "from": { "application": { "id": "app-1", "displayName": "Bot" } },
                "body": { "content": "<at id=\"0\">Alex</at>", "contentType": "html" },
                "attachments": [],
                "mentions": [{
                    "id": 0,
                    "mentionText": "Alex",
                    "mentioned": { "user": { "id": "user-1", "displayName": "Alex" } }
                }]
            })
        );
    }
}
