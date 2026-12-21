use serde::Deserialize;

#[derive(Debug, Clone, Deserialize, Eq, PartialEq, Hash)]
pub struct UserId(Box<str>);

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
