use mongodb::bson::{Document, doc};
use serde::Deserialize;

use std::collections::HashMap;

use crate::input::UserId;

pub type Users = HashMap<UserId, UserInfo>;

#[derive(Debug, Clone, Deserialize)]
pub struct RawUser {
    #[serde(rename = "_id")]
    id: UserId,
    username: Option<Box<str>>,
    title: Option<Box<str>>,
}

impl RawUser {
    pub fn into_id_and_info(self) -> Option<(UserId, UserInfo)> {
        let info = UserInfo {
            name: self.username.filter(|n| n.as_ref() != self.id.as_str()),
            bot: self.title.as_deref().is_some_and(|t| t == "BOT"),
            title: self.title.filter(|t| t.as_ref() != "BOT"),
        };
        (info.name.is_some() || info.title.is_some() || info.bot).then_some((self.id, info))
    }

    pub fn projection() -> Document {
        doc! {
            "username": 1,
            "title": 1,
        }
    }
}

pub struct UserInfo {
    pub name: Option<Box<str>>,
    pub title: Option<Box<str>>,
    pub bot: bool,
}
