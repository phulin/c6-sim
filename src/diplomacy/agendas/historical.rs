use super::HiddenAgenda::{self, *};
use crate::model::LeaderKind;
use serde::{Deserialize, Serialize};

// Keep the stock identity, display name, leader key, and random agenda exclusions in a single row.
macro_rules! historical_agendas {
    ($($leader:ident => $agenda:ident, $key:literal, $name:literal, [$($blocked:ident),*];)+) => {
        /// The historical agenda fixed by a stock leader's identity.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        pub enum HistoricalAgenda {
            $(#[serde(rename = $key)] $agenda,)+
        }

        impl HistoricalAgenda {
            pub fn name(self) -> &'static str {
                match self { $(Self::$agenda => $name,)+ }
            }

            pub(super) fn exclusions(self) -> &'static [HiddenAgenda] {
                match self { $(Self::$agenda => &[$($blocked),*],)+ }
            }
        }

        pub(crate) fn historical_agenda(leader: LeaderKind) -> HistoricalAgenda {
            match leader {
                $(LeaderKind::$leader => HistoricalAgenda::$agenda,)+
            }
        }
    };
}

historical_agendas! {
    TeddyRoosevelt => TheBullMoose, "AGENDA_BULL_MOOSE", "The Bull Moose", [Exploitative, Darwinist];
    RoughRiderTeddy => BigStickPolicy, "AGENDA_BIG_STICK_POLICY", "Big Stick Policy", [Exploitative, Darwinist];
    AbrahamLincoln => PreserverOfTheUnion, "AGENDA_PRESERVER_OF_THE_UNION", "Preserver of the Union", [Ideologue];
    Saladin => AyyubidDynasty, "AGENDA_AYYUBID_DYNASTY", "Ayyubid Dynasty", [];
    SultanSaladin => SultanOfEgyptAndSyria, "AGENDA_SULTAN", "Sultan of Egypt and Syria", [];
    JohnCurtin => PerpetuallyOnGuard, "AGENDA_PERPETUALLY_ON_GUARD", "Perpetually on Guard", [Darwinist];
    Montezuma => Tlatoani, "AGENDA_TLATOANI", "Tlatoani", [];
    Hammurabi => CradleOfCivilization, "AGENDA_HAMMURABI_DISTRICTS", "Cradle of Civilization", [];
    PedroIi => PatronOfTheArts, "AGENDA_GREAT_PERSON_OBSESSED", "Patron of the Arts", [GreatPersonAdvocate];
    BasilIi => DivineGuardian, "AGENDA_BASIL_ZEALOT", "Divine Guardian", [Zealot];
    Theodora => NewRome, "AGENDA_NEW_ROME", "New Rome", [Cultured];
    WilfridLaurier => CanadianExpeditionaryForce, "AGENDA_CANADIAN_EXPEDITIONARY", "Canadian Expeditionary Force", [Exploitative];
    QinShiHuang => WallOfTenThousandLi, "AGENDA_WONDER_OBSESSED", "Wall of 10,000 Li", [WonderAdvocate];
    QinUnifier => Sihai, "AGENDA_SIHAI", "Sihai", [Civilized];
    KublaiKhan => PaxMongolica, "AGENDA_KUBLAI_PAX", "Pax Mongolica", [];
    Yongle => Yinding, "AGENDA_YINDING", "Yinding", [MoneyGrubber];
    WuZetian => CourtIntrigue, "AGENDA_COURT_INTRIGUE", "Court Intrigue", [Paranoid];
    Poundmaker => IronConfederacy, "AGENDA_IRON_CONFEDERACY", "Iron Confederacy", [];
    Cleopatra => QueenOfTheNile, "AGENDA_QUEEN_OF_NILE", "Queen of the Nile", [Paranoid, StandingArmy];
    PtolemaicCleopatra => BasilikeGe, "AGENDA_PREFER_FOOD", "Basilike Ge", [];
    RamsesIi => Maat, "AGENDA_MAAT", "Ma'at", [Exploitative, Environmentalist];
    Victoria => SunNeverSets, "AGENDA_SUN_NEVER_SETS", "Sun Never Sets", [];
    VictoriaSteam => IndustrialRevolution, "AGENDA_INDUSTRIAL_REVOLUTION", "Industrial Revolution", [HeavyIndustry, Environmentalist];
    ElizabethI => TradeAgreement, "AGENDA_TRADE_AGREEMENT", "Trade Agreement", [];
    Eleanor => AngevinEmpire, "AGENDA_ANGEVIN_EMPIRE", "Angevin Empire", [Populous];
    MenelikIi => EthiopianHighlands, "AGENDA_ETHIOPIAN_HIGHLANDS", "Ethiopian Highlands", [];
    CatherineDeMedici => BlackQueen, "AGENDA_BLACK_QUEEN", "Black Queen", [Gossip];
    MagnificentCatherine => SumptuousFinery, "AGENDA_MAGNIFICENCES", "Sumptuous Finery", [];
    Ambiorix => ScourgeOfRome, "AGENDA_AMBIORIX_ARMY", "Scourge of Rome", [StandingArmy];
    Tamar => NarikalaFortress, "AGENDA_NARIKALA_FORTRESS", "Narikala Fortress", [];
    FrederickBarbarossa => IronCrown, "AGENDA_IRON_CROWN", "Iron Crown", [CityStateAlly, CityStateProtector];
    LudwigIi => EternalEnigma, "AGENDA_ETERNAL", "Eternal Enigma", [];
    SimonBolivar => Carabobo, "AGENDA_SIMON_BOLIVAR", "Carabobo", [];
    Pericles => DelianLeague, "AGENDA_DELIAN_LEAGUE", "Delian League", [CityStateAlly];
    Gorgo => WithYourShieldOrOnIt, "AGENDA_WITH_YOUR_SHIELD_OR_ON_IT", "With Your Shield Or On It", [];
    MatthiasCorvinus => RavenBanner, "AGENDA_RAVEN_BANNER", "Raven Banner", [];
    Pachacuti => SapaInca, "AGENDA_SAPA_INCA", "Sapa Inca", [];
    Gandhi => Peacekeeper, "AGENDA_PEACEKEEPER", "Peacekeeper", [Darwinist];
    Chandragupta => MauryaEmpire, "AGENDA_MAURYA_EMPIRE", "Maurya Empire", [];
    Gitarja => ArchipelagicState, "AGENDA_ARCHIPELAGIC_STATE", "Archipelagic State", [];
    HojoTokimune => Bushido, "AGENDA_BUSHIDO", "Bushido", [Devout, Paranoid, StandingArmy, Cultured];
    Tokugawa => Sakoku, "AGENDA_SAKOKU", "Sakoku", [Turtler];
    JayavarmanVii => AnEndToSuffering, "AGENDA_END_TO_SUFFERING", "An End to Suffering", [];
    MvembaANzinga => EnthusiasticDisciple, "AGENDA_ENTHUSIASTIC_DISCIPLE", "Enthusiastic Disciple", [Devout, Intolerant];
    NzingaMbande => Decolonization, "AGENDA_DECOLONIZATION", "Decolonization", [];
    Seondeok => Cheomseongdae, "AGENDA_CHEOMSEONGDAE", "Cheomseongdae", [Technophile, FlatEarther];
    Sejong => NeoConfucianism, "AGENDA_SEJONG", "Neo-Confucianism", [Cultured, Technophile];
    Alexander => ShortLifeOfGlory, "AGENDA_SHORT_LIFE_GLORY", "Short Life of Glory", [CityStateProtector, Paranoid, Darwinist, Turtler];
    MansaMusa => LordOfTheMines, "AGENDA_LORD_OF_MINES", "Lord of the Mines", [MoneyGrubber];
    SundiataKeita => LionOfMali, "AGENDA_LION_OF_MALI", "Lion of Mali", [DestinationCiv];
    Kupe => Kaitiakitanga, "AGENDA_KAITIAKITANGA", "Kaitiakitanga", [Exploitative, HeavyIndustry, Environmentalist];
    Lautaro => SpiritOfTucapel, "AGENDA_SPIRIT_OF_TUCAPEL", "Spirit of Tucapel", [];
    LadySixSky => Solitary, "AGENDA_LADY_SIX_SKY", "Solitary", [Expansionist, Paranoid];
    GenghisKhan => HorseLord, "AGENDA_HORSE_LORD", "Horse Lord", [Paranoid];
    Wilhelmina => Billionaire, "AGENDA_BILLIONAIRE", "Billionaire", [];
    HaraldHardrada => LastVikingKing, "AGENDA_LAST_VIKING_KING", "Last Viking King", [GreatWhiteFleet, Paranoid];
    VarangianHarald => HaraldsSaga, "AGENDA_SAGA", "Harald's Saga", [CityStateProtector];
    Amanitore => CityPlanner, "AGENDA_CITY_PLANNER", "City Planner", [];
    Suleiman => Lawgiver, "AGENDA_LAWGIVER", "Lawgiver", [FunLoving];
    SuleimanMuhtesem => GoldenAgeOfSuleiman, "AGENDA_GOLDEN_AGE", "Golden Age of Suleiman", [Sycophant, Sympathizer];
    Cyrus => Opportunist, "AGENDA_BACKSTABBER", "Opportunist", [CityStateProtector];
    NaderShah => Jazayerchi, "AGENDA_PREFER_LANDPOWER", "Jazayerchi", [GreatWhiteFleet, StandingArmy, AirPower];
    Dido => SicilianWars, "AGENDA_SICILIAN_WARS", "Sicilian Wars", [];
    Jadwiga => Saint, "AGENDA_SAINT", "Saint", [Devout];
    JoaoIii => NavigatorsLegacy, "AGENDA_JOAO_EXPLORER", "Navigator's Legacy", [Explorer];
    Trajan => OptimusPrinceps, "AGENDA_OPTIMUS_PRINCEPS", "Optimus Princeps", [Expansionist];
    JuliusCaesar => GallicWars, "AGENDA_GALLIC_WARS", "Gallic Wars", [Civilized];
    Peter => Westernizer, "AGENDA_WESTERNIZER", "Westernizer", [Cultured, Technophile];
    RobertTheBruce => FlowerOfScotland, "AGENDA_FLOWER_OF_SCOTLAND", "Flower of Scotland", [];
    Tomyris => BackstabAverse, "AGENDA_BACKSTAB_AVERSE", "Backstab Averse", [];
    PhilipIi => CounterReformer, "AGENDA_COUNTER_REFORMER", "Counter Reformer", [Intolerant];
    Gilgamesh => AllyOfEnkidu, "AGENDA_ALLY_OF_ENKIDU", "Ally of Enkidu", [Darwinist];
    Kristina => Bibliophile, "AGENDA_PATRON_OF_ARTS", "Bibliophile", [];
    BaTrieu => DefenderOfTheHomeland, "AGENDA_TRIEU_DEFENDER", "Defender of the Homeland", [];
    Shaka => HornChestLoins, "AGENDA_HORN_CHEST_LOINS", "Horn, Chest, Loins", [Paranoid];
}
