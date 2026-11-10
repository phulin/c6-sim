use serde::{Deserialize, Serialize};
use std::ops::{Add, AddAssign, Sub};
/// All yield amounts use hundredths. One food is 100, with truncation toward zero.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Yields {
    pub food: i32,
    pub production: i32,
    pub gold: i32,
    pub science: i32,
    pub culture: i32,
    pub faith: i32,
}
impl Yields {
    pub const ZERO: Self = Self {
        food: 0,
        production: 0,
        gold: 0,
        science: 0,
        culture: 0,
        faith: 0,
    };
    pub fn scale_percent(self, percent: i32) -> Self {
        fn scale(v: i32, p: i32) -> i32 {
            (i64::from(v) * i64::from(p) / 100).clamp(i32::MIN as i64, i32::MAX as i64) as i32
        }
        Self {
            food: scale(self.food, percent),
            production: scale(self.production, percent),
            gold: scale(self.gold, percent),
            science: scale(self.science, percent),
            culture: scale(self.culture, percent),
            faith: scale(self.faith, percent),
        }
    }
}
impl Add for Yields {
    type Output = Self;
    fn add(self, b: Self) -> Self {
        Self {
            food: self.food.saturating_add(b.food),
            production: self.production.saturating_add(b.production),
            gold: self.gold.saturating_add(b.gold),
            science: self.science.saturating_add(b.science),
            culture: self.culture.saturating_add(b.culture),
            faith: self.faith.saturating_add(b.faith),
        }
    }
}
impl AddAssign for Yields {
    fn add_assign(&mut self, b: Self) {
        *self = *self + b;
    }
}
impl Sub for Yields {
    type Output = Self;
    fn sub(self, b: Self) -> Self {
        Self {
            food: self.food.saturating_sub(b.food),
            production: self.production.saturating_sub(b.production),
            gold: self.gold.saturating_sub(b.gold),
            science: self.science.saturating_sub(b.science),
            culture: self.culture.saturating_sub(b.culture),
            faith: self.faith.saturating_sub(b.faith),
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fixed_point() {
        let y = Yields {
            food: 150,
            gold: -101,
            ..Yields::ZERO
        };
        assert_eq!(y.scale_percent(50).food, 75);
        assert_eq!(y.scale_percent(50).gold, -50);
    }
}
