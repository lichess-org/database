use serde::Deserialize;

#[derive(Debug, Clone, Deserialize, Eq, PartialEq, Hash)]
pub struct UserId(Box<str>);

impl UserId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl From<String> for UserId {
    fn from(mut value: String) -> Self {
        value.make_ascii_lowercase();
        Self(value.into())
    }
}

impl From<&str> for UserId {
    fn from(value: &str) -> Self {
        Self(value.to_ascii_lowercase().into())
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct User {
    #[serde(rename = "_id")]
    pub id: UserId,
    pub username: Option<Box<str>>,
    pub title: Option<Box<str>>,
}

impl User {
    pub fn into_id_and_info(self) -> Option<(UserId, UserInfo)> {
        let info = UserInfo {
            name: self.username.filter(|n| n != &self.id.0),
            bot: self.title.as_deref().is_some_and(|t| t == "BOT"),
            title: self.title.filter(|t| t.as_ref() != "BOT"),
        };
        (info.name.is_some() || info.title.is_some() || info.bot).then_some((self.id, info))
    }
}

pub struct UserInfo {
    pub name: Option<Box<str>>,
    pub title: Option<Box<str>>,
    pub bot: bool,
}
