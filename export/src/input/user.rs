use std::collections::HashMap;

use mongodb::bson::{Document, doc};
use serde::Deserialize;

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
    pub fn into_id_and_info(self, keep: impl Fn(&UserId) -> bool) -> Option<(UserId, UserInfo)> {
        let name = self.username?;
        let info = UserInfo::new(&self.id, Some(name), self.title);
        (info != UserInfo::default() || keep(&self.id)).then_some((self.id, info))
    }

    pub fn projection() -> Document {
        doc! {
            "username": 1,
            "title": 1,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UserInfo {
    pub name: Option<Box<str>>,
    pub title: Option<Box<str>>,
    pub bot: bool,
}

impl UserInfo {
    pub fn new(id: &UserId, name: Option<Box<str>>, title: Option<Box<str>>) -> UserInfo {
        UserInfo {
            name: name.filter(|name| name.as_ref() != id.as_str()),
            bot: title.as_deref() == Some("BOT"),
            title: title.filter(|title| title.as_ref() != "BOT"),
        }
    }
}
