use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Account {
    pub id: String,
    pub email: String,
    pub display_name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Folder {
    pub name: String,
    pub delimiter: Option<String>,
    pub special_use: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MessageMeta {
    pub uid: u32,
    pub subject: String,
    pub from_name: String,
    pub from_address: String,
    pub date: String,
    pub is_read: bool,
    pub has_attachments: bool,
    pub preview: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct MessageBody {
    pub html: Option<String>,
    pub text: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutboxRow {
    pub id:         String,
    pub to_address: String,
    pub subject:    String,
    pub status:     String,
    pub error_msg:  Option<String>,
    pub created_at: String,
}
