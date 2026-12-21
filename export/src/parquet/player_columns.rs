use arrow::array::{BooleanBuilder, StringBuilder, UInt32Builder};

pub struct PlayerId(pub u32);

impl From<u32> for PlayerId {
    fn from(value: u32) -> Self {
        PlayerId(value)
    }
}

impl From<PlayerId> for u32 {
    fn from(player_id: PlayerId) -> Self {
        player_id.0
    }
}

pub struct Player {
    pub id: PlayerId,
    pub name: Box<str>,
    pub title: Option<Box<str>>,
    pub bot: bool,
}

pub struct PlayerColumns {
    id: UInt32Builder,
    name: StringBuilder,
    title: StringBuilder,
    bot: BooleanBuilder,
}

impl PlayerColumns {
    pub fn new() -> PlayerColumns {
        PlayerColumns {
            id: UInt32Builder::new(),
            name: StringBuilder::new(),
            title: StringBuilder::new(),
            bot: BooleanBuilder::new(),
        }
    }

    pub fn push(&mut self, player: Player) {
        self.id.append_value(player.id.into());
        self.name.append_value(player.name);
        self.title.append_option(player.title);
        self.bot.append_value(player.bot);
    }
}
