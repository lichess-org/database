use crate::input::RawUser;
use crate::input::UserId;
use crate::input::UserInfo;
use crate::output::BorrowedPlayer;
use crate::output::PlayerId;
use std::collections::HashMap;

#[derive(Default)]
pub struct Players {
    ids: HashMap<UserId, PlayerId>,
    players: Vec<UserId>, // indexed by PlayerId
}

impl Players {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn assign_id(&mut self, user_id: &UserId) -> PlayerId {
        if let Some(player_id) = self.ids.get(user_id).copied() {
            player_id
        } else {
            let player_id = PlayerId(self.players.len() as u32);
            self.ids.insert(user_id.clone(), player_id);
            self.players.push(user_id.clone());
            player_id
        }
    }

    pub fn export<'a>(
        &'a self,
        mut get_info: impl FnMut(&UserId) -> Option<&'a UserInfo>,
    ) -> impl Iterator<Item = BorrowedPlayer<'a>> {
        self.players
            .iter()
            .enumerate()
            .map(move |(index, user_id)| {
                let player_id = PlayerId(u32::try_from(index).expect("32 bit player id"));
                let user_info = get_info(user_id);
                BorrowedPlayer {
                    id: player_id,
                    name: user_info
                        .and_then(|u| u.name.as_deref())
                        .unwrap_or(user_id.as_str()),
                    title: user_info.and_then(|u| u.title.as_deref()),
                    bot: user_info.is_some_and(|u| u.bot),
                }
            })
    }
}
