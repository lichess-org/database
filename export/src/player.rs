use crate::user::User;
use crate::user::UserId;
use std::collections::HashMap;

#[derive(Debug, Copy, Clone)]
pub struct PlayerId(u32);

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
