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
