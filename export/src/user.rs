use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct UserId(Box<str>);

#[derive(Debug, Deserialize)]
pub struct User {
    #[serde(rename = "_id")]
    id: UserId,
    username: Option<Box<str>>,
    title: Option<Box<str>>,
}
