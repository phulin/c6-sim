use crate::{ids::ReligionId, model::Game, rules::Ruleset};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum NamedReligionSymbol {
    Buddhism,
    Catholicism,
    Confucianism,
    Hinduism,
    Islam,
    Judaism,
    Orthodoxy,
    Protestantism,
    Shinto,
    Sikhism,
    Taoism,
    Zoroastrianism,
}

impl NamedReligionSymbol {
    pub const fn display_name(self) -> &'static str {
        match self {
            Self::Buddhism => "Buddhism",
            Self::Catholicism => "Catholicism",
            Self::Confucianism => "Confucianism",
            Self::Hinduism => "Hinduism",
            Self::Islam => "Islam",
            Self::Judaism => "Judaism",
            Self::Orthodoxy => "Orthodoxy",
            Self::Protestantism => "Protestantism",
            Self::Shinto => "Shinto",
            Self::Sikhism => "Sikhism",
            Self::Taoism => "Taoism",
            Self::Zoroastrianism => "Zoroastrianism",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum CustomReligionSymbol {
    One = 1,
    Two,
    Three,
    Four,
    Five,
    Six,
    Seven,
    Eight,
    Nine,
    Ten,
    Eleven,
    Twelve,
}

impl CustomReligionSymbol {
    pub const MAX_NAME_CHARACTERS: usize = 32;

    pub const fn number(self) -> u8 {
        self as u8
    }

    pub fn accepts_name(name: &str) -> bool {
        !name.trim_matches(' ').is_empty()
            && !name.eq_ignore_ascii_case("Set Religion Name")
            && name.chars().count() <= Self::MAX_NAME_CHARACTERS
    }
}

/// A stock religion definition independent of its founding-order ID and display name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum ReligionSymbol {
    Named(NamedReligionSymbol),
    Custom(CustomReligionSymbol),
}

impl ReligionSymbol {
    pub const ALL: [Self; 24] = {
        use CustomReligionSymbol as Custom;
        use NamedReligionSymbol as Named;
        [
            Self::Named(Named::Buddhism),
            Self::Named(Named::Catholicism),
            Self::Named(Named::Confucianism),
            Self::Named(Named::Hinduism),
            Self::Named(Named::Islam),
            Self::Named(Named::Judaism),
            Self::Named(Named::Orthodoxy),
            Self::Named(Named::Protestantism),
            Self::Named(Named::Shinto),
            Self::Named(Named::Sikhism),
            Self::Named(Named::Taoism),
            Self::Named(Named::Zoroastrianism),
            Self::Custom(Custom::One),
            Self::Custom(Custom::Two),
            Self::Custom(Custom::Three),
            Self::Custom(Custom::Four),
            Self::Custom(Custom::Five),
            Self::Custom(Custom::Six),
            Self::Custom(Custom::Seven),
            Self::Custom(Custom::Eight),
            Self::Custom(Custom::Nine),
            Self::Custom(Custom::Ten),
            Self::Custom(Custom::Eleven),
            Self::Custom(Custom::Twelve),
        ]
    };

    /// Zero-based order in the stock founding catalog, which excludes Pantheon.
    pub const fn native_order(self) -> usize {
        match self {
            Self::Named(symbol) => symbol as usize,
            Self::Custom(symbol) => 11 + symbol.number() as usize,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ReligionSymbolChoice {
    Named(NamedReligionSymbol),
    Custom {
        symbol: CustomReligionSymbol,
        name: String,
    },
}

impl ReligionSymbolChoice {
    pub const fn symbol(&self) -> ReligionSymbol {
        match self {
            Self::Named(symbol) => ReligionSymbol::Named(*symbol),
            Self::Custom { symbol, .. } => ReligionSymbol::Custom(*symbol),
        }
    }

    pub(crate) fn checked_display_name(&self) -> Option<&str> {
        match self {
            Self::Named(symbol) => Some(symbol.display_name()),
            Self::Custom { name, .. } => CustomReligionSymbol::accepts_name(name).then_some(name),
        }
    }
}

/// The stock symbol selected at founding, when recorded in the game.
pub fn religion_symbol(game: &Game, religion: ReligionId) -> Option<ReligionSymbol> {
    game.systems
        .religion
        .religion_symbols
        .get(&religion)
        .copied()
}

pub(super) fn symbol_is_claimed(game: &Game, symbol: ReligionSymbol) -> bool {
    game.systems
        .religion
        .religion_symbols
        .values()
        .any(|&founded| founded == symbol)
}

pub(super) fn available_symbols(rules: &Ruleset, game: &Game) -> Vec<ReligionSymbol> {
    if rules.id != crate::content::STOCK_RULESET_ID {
        return Vec::new();
    }
    ReligionSymbol::ALL
        .into_iter()
        .filter(|&symbol| !symbol_is_claimed(game, symbol))
        .collect()
}

pub(super) fn validate_symbols(rules: &Ruleset, game: &Game) -> Result<(), String> {
    let symbols = &game.systems.religion.religion_symbols;
    if !symbols.is_empty() && rules.id != crate::content::STOCK_RULESET_ID {
        return Err("religion symbols require the stock ruleset".into());
    }
    let mut claimed = BTreeSet::new();
    for (&religion, &symbol) in symbols {
        let founded = game
            .world
            .religions
            .get(religion)
            .ok_or("religion symbol has missing religion")?;
        if !claimed.insert(symbol) {
            return Err("duplicate religion symbol".into());
        }
        let valid_name = match symbol {
            ReligionSymbol::Named(symbol) => founded.name == symbol.display_name(),
            ReligionSymbol::Custom(_) => CustomReligionSymbol::accepts_name(&founded.name),
        };
        if !valid_name {
            return Err("invalid display name for religion symbol".into());
        }
    }
    Ok(())
}
