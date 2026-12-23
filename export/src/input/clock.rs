use anyhow::Context as _;
use mongodb::bson::Binary;
use serde::Deserialize;

use crate::input::Centis;

#[derive(Debug, Copy, Clone, PartialEq, Eq, Deserialize)]
#[serde(try_from = "Binary")]
pub struct Clock {
    pub limit_seconds: u32,
    pub increment_seconds: u8,
}

impl Clock {
    pub fn limit(self) -> Centis {
        Centis(self.limit_seconds as i32 * 100)
    }

    pub fn initial(self, berserk: bool) -> Centis {
        let limit = self.limit();
        if berserk && self.limit_seconds >= 40 * u32::from(self.increment_seconds) {
            Centis(limit.0 / 2)
        } else {
            limit
        }
    }

    pub fn estimated_total_seconds(self) -> u32 {
        self.limit_seconds
            .saturating_add(40 * u32::from(self.increment_seconds))
    }

    pub fn speed(self) -> Speed {
        match self.estimated_total_seconds() {
            0..30 => Speed::UltraBullet,
            30..180 => Speed::Bullet,
            180..480 => Speed::Blitz,
            480..1500 => Speed::Rapid,
            1500..21600 => Speed::Classical,
            _ => Speed::Correspondence,
        }
    }

    fn from_bytes(bytes: &[u8]) -> Option<Clock> {
        let &[limit, increment, ..] = bytes.first_chunk::<8>()?;
        Some(Clock {
            limit_seconds: if limit <= 180 {
                u32::from(limit) * 60
            } else {
                (u32::from(limit) - 180) * 15
            },
            increment_seconds: increment,
        })
    }
}

impl TryFrom<Binary> for Clock {
    type Error = anyhow::Error;

    fn try_from(binary: Binary) -> anyhow::Result<Clock> {
        Clock::from_bytes(&binary.bytes).context("binary clock of at least 8 bytes")
    }
}

#[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
pub enum Speed {
    UltraBullet,
    Bullet,
    Blitz,
    Rapid,
    Classical,
    Correspondence,
}

impl Speed {
    pub fn as_str(self) -> &'static str {
        match self {
            Speed::UltraBullet => "ultraBullet",
            Speed::Bullet => "bullet",
            Speed::Blitz => "blitz",
            Speed::Rapid => "rapid",
            Speed::Classical => "classical",
            Speed::Correspondence => "correspondence",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_limit() {
        for (byte, seconds) in [
            (0, 0),
            (1, 60),
            (3, 180),
            (180, 10800),
            (181, 15),
            (182, 30),
            (183, 45),
        ] {
            let clock = Clock::from_bytes(&[byte, 2, 0, 0, 0, 0, 0, 0]).unwrap();
            assert_eq!(clock.limit_seconds, seconds);
            assert_eq!(clock.increment_seconds, 2);
        }
        assert!(Clock::from_bytes(&[1, 2, 0, 0, 0, 0, 0]).is_none());
    }

    #[test]
    fn test_initial() {
        for (limit_seconds, increment_seconds, normal, berserk) in [
            (180, 0, 18000, 9000),
            (15, 0, 1500, 750),
            (120, 3, 12000, 6000),
            (60, 2, 6000, 6000),
        ] {
            let clock = Clock {
                limit_seconds,
                increment_seconds,
            };
            assert_eq!(clock.initial(false), Centis(normal));
            assert_eq!(clock.initial(true), Centis(berserk));
        }
    }

    #[test]
    fn test_speed() {
        for (limit_seconds, increment_seconds, speed) in [
            (15, 0, Speed::UltraBullet),
            (0, 1, Speed::Bullet),
            (60, 0, Speed::Bullet),
            (120, 1, Speed::Bullet),
            (120, 2, Speed::Blitz),
            (180, 0, Speed::Blitz),
            (180, 2, Speed::Blitz),
            (300, 3, Speed::Blitz),
            (300, 5, Speed::Rapid),
            (600, 0, Speed::Rapid),
            (900, 15, Speed::Classical),
            (1800, 0, Speed::Classical),
            (10800, 180, Speed::Classical),
            (10800, 255, Speed::Classical),
        ] {
            let clock = Clock {
                limit_seconds,
                increment_seconds,
            };
            assert_eq!(clock.speed(), speed, "{limit_seconds}+{increment_seconds}");
        }
    }
}
