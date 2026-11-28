use super::{CityStateCategory, SuzerainAbility};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Clone, Copy, Debug)]
pub struct CityStateDefinition {
    pub identity: CityStateIdentity,
    pub name: &'static str,
    pub category: CityStateCategory,
    pub ability: SuzerainAbility,
    pub content: &'static str,
}

macro_rules! city_state_roster {
    ($($kind:ident => $key:literal, $name:literal, $category:ident, $content:literal;)*) => {
        /// A stock City-State identity. Individual City-State seats have their own PlayerId.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub enum CityStateIdentity {
            $($kind,)*
        }

        impl CityStateIdentity {
            /// The stock content key used at configuration and snapshot boundaries.
            pub const fn key(self) -> &'static str {
                match self {
                    $(Self::$kind => $key,)*
                }
            }

            pub fn from_key(key: &str) -> Option<Self> {
                match key {
                    $($key => Some(Self::$kind),)*
                    _ => None,
                }
            }
        }

        pub const CITY_STATE_ROSTER: &[CityStateDefinition] = &[
            $(CityStateDefinition {
                identity: CityStateIdentity::$kind,
                name: $name,
                category: CityStateCategory::$category,
                ability: SuzerainAbility::$kind,
                content: $content,
            },)*
        ];
    };
}

city_state_roster! {
    Akkad => "akkad", "Akkad", Militaristic, "gathering_storm";
    Anshan => "anshan", "Anshan", Scientific, "babylon";
    Antananarivo => "antananarivo", "Antananarivo", Cultural, "vikings";
    Armagh => "armagh", "Armagh", Religious, "vikings";
    Auckland => "auckland", "Auckland", Industrial, "vikings";
    Ayutthaya => "ayutthaya", "Ayutthaya", Cultural, "portugal";
    BandarBrunei => "bandar_brunei", "Bandar Brunei", Trade, "khmer_indonesia";
    Bologna => "bologna", "Bologna", Scientific, "gathering_storm";
    Brussels => "brussels", "Brussels", Industrial, "base";
    BuenosAires => "buenos_aires", "Buenos Aires", Industrial, "base";
    Caguana => "caguana", "Caguana", Cultural, "maya_gran_colombia";
    Cahokia => "cahokia", "Cahokia", Trade, "gathering_storm";
    Cardiff => "cardiff", "Cardiff", Industrial, "gathering_storm";
    Chinguetti => "chinguetti", "Chinguetti", Religious, "babylon";
    Fez => "fez", "Fez", Scientific, "gathering_storm";
    Geneva => "geneva", "Geneva", Scientific, "base";
    Granada => "granada", "Granada", Militaristic, "vikings";
    Hattusa => "hattusa", "Hattusa", Scientific, "base";
    HongKong => "hong_kong", "Hong Kong", Industrial, "base";
    Hunza => "hunza", "Hunza", Trade, "maya_gran_colombia";
    Jerusalem => "jerusalem", "Jerusalem", Religious, "base";
    Johannesburg => "johannesburg", "Johannesburg", Industrial, "maya_gran_colombia";
    Kabul => "kabul", "Kabul", Militaristic, "base";
    Kandy => "kandy", "Kandy", Religious, "base";
    Kumasi => "kumasi", "Kumasi", Cultural, "base";
    LaVenta => "la_venta", "La Venta", Religious, "base";
    Lahore => "lahore", "Lahore", Militaristic, "maya_gran_colombia";
    MexicoCity => "mexico_city", "Mexico City", Industrial, "gathering_storm";
    Mitla => "mitla", "Mitla", Scientific, "babylon";
    Mogadishu => "mogadishu", "Mogadishu", Trade, "portugal";
    MohenjoDaro => "mohenjo_daro", "Mohenjo-Daro", Cultural, "base";
    Muscat => "muscat", "Muscat", Trade, "vikings";
    Nalanda => "nalanda", "Nalanda", Scientific, "babylon";
    NanMadol => "nan_madol", "Nan Madol", Cultural, "base";
    Nazca => "nazca", "Nazca", Religious, "gathering_storm";
    Ngazargamu => "ngazargamu", "Ngazargamu", Militaristic, "gathering_storm";
    Preslav => "preslav", "Preslav", Militaristic, "base";
    RapaNui => "rapa_nui", "Rapa Nui", Cultural, "gathering_storm";
    Samarkand => "samarkand", "Samarkand", Trade, "babylon";
    Singapore => "singapore", "Singapore", Industrial, "maya_gran_colombia";
    Taruga => "taruga", "Taruga", Scientific, "maya_gran_colombia";
    Valletta => "valletta", "Valletta", Militaristic, "base";
    VaticanCity => "vatican_city", "Vatican City", Religious, "maya_gran_colombia";
    Venice => "venice", "Venice", Trade, "byzantium_gaul";
    Vilnius => "vilnius", "Vilnius", Cultural, "base";
    Wolin => "wolin", "Wolin", Militaristic, "babylon";
    Yerevan => "yerevan", "Yerevan", Religious, "base";
    Zanzibar => "zanzibar", "Zanzibar", Trade, "base";
}

/// Eligible identities in native Gathering Storm definition order.
pub(crate) const STOCK_CITY_STATES: &[CityStateIdentity] = &[
    CityStateIdentity::Brussels,
    CityStateIdentity::BuenosAires,
    CityStateIdentity::Geneva,
    CityStateIdentity::Hattusa,
    CityStateIdentity::HongKong,
    CityStateIdentity::BandarBrunei,
    CityStateIdentity::Jerusalem,
    CityStateIdentity::Kabul,
    CityStateIdentity::Kandy,
    CityStateIdentity::Kumasi,
    CityStateIdentity::LaVenta,
    CityStateIdentity::Mogadishu,
    CityStateIdentity::MohenjoDaro,
    CityStateIdentity::NanMadol,
    CityStateIdentity::Preslav,
    CityStateIdentity::Valletta,
    CityStateIdentity::Vilnius,
    CityStateIdentity::Yerevan,
    CityStateIdentity::Zanzibar,
    CityStateIdentity::Venice,
    CityStateIdentity::Anshan,
    CityStateIdentity::Akkad,
    CityStateIdentity::Bologna,
    CityStateIdentity::Cahokia,
    CityStateIdentity::Cardiff,
    CityStateIdentity::Fez,
    CityStateIdentity::MexicoCity,
    CityStateIdentity::Nazca,
    CityStateIdentity::Ngazargamu,
    CityStateIdentity::RapaNui,
];

pub fn city_state_definition(identity: CityStateIdentity) -> &'static CityStateDefinition {
    &CITY_STATE_ROSTER[identity as usize]
}

// The original snapshot format used dedicated variants for these seven
// identities and stored every other stock identity as a key under Other.
#[derive(Serialize, Deserialize)]
#[serde(rename = "CityStateIdentity")]
enum SnapshotIdentity<K> {
    Geneva,
    Kumasi,
    Jerusalem,
    Kabul,
    Brussels,
    Zanzibar,
    Antananarivo,
    Other(K),
}

impl Serialize for CityStateIdentity {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Geneva => SnapshotIdentity::Geneva,
            Self::Kumasi => SnapshotIdentity::Kumasi,
            Self::Jerusalem => SnapshotIdentity::Jerusalem,
            Self::Kabul => SnapshotIdentity::Kabul,
            Self::Brussels => SnapshotIdentity::Brussels,
            Self::Zanzibar => SnapshotIdentity::Zanzibar,
            Self::Antananarivo => SnapshotIdentity::Antananarivo,
            identity => SnapshotIdentity::Other(identity.key()),
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for CityStateIdentity {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let identity = match SnapshotIdentity::<String>::deserialize(deserializer)? {
            SnapshotIdentity::Geneva => Self::Geneva,
            SnapshotIdentity::Kumasi => Self::Kumasi,
            SnapshotIdentity::Jerusalem => Self::Jerusalem,
            SnapshotIdentity::Kabul => Self::Kabul,
            SnapshotIdentity::Brussels => Self::Brussels,
            SnapshotIdentity::Zanzibar => Self::Zanzibar,
            SnapshotIdentity::Antananarivo => Self::Antananarivo,
            SnapshotIdentity::Other(key) => Self::from_key(&key).ok_or_else(|| {
                serde::de::Error::custom(format_args!("unknown city-state key {key:?}"))
            })?,
        };
        Ok(identity)
    }
}
