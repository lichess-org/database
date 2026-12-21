use crate::parquet::BorrowedPlayer;
use crate::parquet::PlayerId;
use crate::user::User;
use crate::user::UserId;
use std::collections::HashMap;

#[derive(Default)]
pub struct Players {
    ids: HashMap<UserId, PlayerId>,
    players: Vec<UserId>, // indexed by PlayerId
    users: HashMap<UserId, User>,
}

impl Players {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_user(&mut self, user: User) {
        self.users.insert(user.id.clone(), user);
    }

    pub fn id(&mut self, user_id: &UserId) -> PlayerId {
        if let Some(player_id) = self.ids.get(user_id).copied() {
            player_id
        } else {
            let player_id = PlayerId(self.players.len() as u32);
            self.ids.insert(user_id.clone(), player_id);
            self.players.push(user_id.clone());
            player_id
        }
    }

    pub fn iter(&self) -> impl Iterator<Item = BorrowedPlayer<'_>> {
        self.players
            .iter()
            .enumerate()
            .map(move |(index, user_id)| {
                let player_id = PlayerId(index as u32);
                let user = self.users.get(user_id);
                BorrowedPlayer {
                    id: player_id,
                    name: user
                        .and_then(|u| u.username.as_deref())
                        .unwrap_or(user_id.as_str()),
                    title: user.and_then(User::non_bot_title),
                    bot: user.is_some_and(User::is_bot),
                }
            })
    }
}

impl FromIterator<User> for Players {
    fn from_iter<T: IntoIterator<Item = User>>(iter: T) -> Self {
        let mut players = Players::new();
        for user in iter {
            players.add_user(user);
        }
        players
    }
}
