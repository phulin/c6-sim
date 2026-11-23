use super::HiddenAgenda::{self, *};
use serde::{Deserialize, Serialize};

// Keep the stock identity, display name, leader key, and random agenda exclusions in a single row.
macro_rules! historical_agendas {
    ($($leader:literal => $agenda:ident, $key:literal, $name:literal, [$($blocked:ident),*];)+) => {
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

        pub(crate) fn historical_agenda(leader: &str) -> Option<HistoricalAgenda> {
            match leader {
                $($leader => Some(HistoricalAgenda::$agenda),)+
                _ => None,
            }
        }
    };
}

historical_agendas! {
    "teddy_roosevelt" => TheBullMoose, "AGENDA_BULL_MOOSE", "The Bull Moose", [Exploitative, Darwinist];
    "rough_rider_teddy" => BigStickPolicy, "AGENDA_BIG_STICK_POLICY", "Big Stick Policy", [Exploitative, Darwinist];
    "abraham_lincoln" => PreserverOfTheUnion, "AGENDA_PRESERVER_OF_THE_UNION", "Preserver of the Union", [Ideologue];
    "saladin" => AyyubidDynasty, "AGENDA_AYYUBID_DYNASTY", "Ayyubid Dynasty", [];
    "sultan_saladin" => SultanOfEgyptAndSyria, "AGENDA_SULTAN", "Sultan of Egypt and Syria", [];
    "john_curtin" => PerpetuallyOnGuard, "AGENDA_PERPETUALLY_ON_GUARD", "Perpetually on Guard", [Darwinist];
    "montezuma" => Tlatoani, "AGENDA_TLATOANI", "Tlatoani", [];
    "hammurabi" => CradleOfCivilization, "AGENDA_HAMMURABI_DISTRICTS", "Cradle of Civilization", [];
    "pedro_ii" => PatronOfTheArts, "AGENDA_GREAT_PERSON_OBSESSED", "Patron of the Arts", [GreatPersonAdvocate];
    "basil_ii" => DivineGuardian, "AGENDA_BASIL_ZEALOT", "Divine Guardian", [Zealot];
    "theodora" => NewRome, "AGENDA_NEW_ROME", "New Rome", [Cultured];
    "wilfrid_laurier" => CanadianExpeditionaryForce, "AGENDA_CANADIAN_EXPEDITIONARY", "Canadian Expeditionary Force", [Exploitative];
    "qin_shi_huang" => WallOfTenThousandLi, "AGENDA_WONDER_OBSESSED", "Wall of 10,000 Li", [WonderAdvocate];
    "qin_unifier" => Sihai, "AGENDA_SIHAI", "Sihai", [Civilized];
    "kublai_khan" => PaxMongolica, "AGENDA_KUBLAI_PAX", "Pax Mongolica", [];
    "yongle" => Yinding, "AGENDA_YINDING", "Yinding", [MoneyGrubber];
    "wu_zetian" => CourtIntrigue, "AGENDA_COURT_INTRIGUE", "Court Intrigue", [Paranoid];
    "poundmaker" => IronConfederacy, "AGENDA_IRON_CONFEDERACY", "Iron Confederacy", [];
    "cleopatra" => QueenOfTheNile, "AGENDA_QUEEN_OF_NILE", "Queen of the Nile", [Paranoid, StandingArmy];
    "ptolemaic_cleopatra" => BasilikeGe, "AGENDA_PREFER_FOOD", "Basilike Ge", [];
    "ramses_ii" => Maat, "AGENDA_MAAT", "Ma'at", [Exploitative, Environmentalist];
    "victoria" => SunNeverSets, "AGENDA_SUN_NEVER_SETS", "Sun Never Sets", [];
    "victoria_steam" => IndustrialRevolution, "AGENDA_INDUSTRIAL_REVOLUTION", "Industrial Revolution", [HeavyIndustry, Environmentalist];
    "elizabeth_i" => TradeAgreement, "AGENDA_TRADE_AGREEMENT", "Trade Agreement", [];
    "eleanor" => AngevinEmpire, "AGENDA_ANGEVIN_EMPIRE", "Angevin Empire", [Populous];
    "menelik_ii" => EthiopianHighlands, "AGENDA_ETHIOPIAN_HIGHLANDS", "Ethiopian Highlands", [];
    "catherine_de_medici" => BlackQueen, "AGENDA_BLACK_QUEEN", "Black Queen", [Gossip];
    "magnificent_catherine" => SumptuousFinery, "AGENDA_MAGNIFICENCES", "Sumptuous Finery", [];
    "ambiorix" => ScourgeOfRome, "AGENDA_AMBIORIX_ARMY", "Scourge of Rome", [StandingArmy];
    "tamar" => NarikalaFortress, "AGENDA_NARIKALA_FORTRESS", "Narikala Fortress", [];
    "frederick_barbarossa" => IronCrown, "AGENDA_IRON_CROWN", "Iron Crown", [CityStateAlly, CityStateProtector];
    "ludwig_ii" => EternalEnigma, "AGENDA_ETERNAL", "Eternal Enigma", [];
    "simon_bolivar" => Carabobo, "AGENDA_SIMON_BOLIVAR", "Carabobo", [];
    "pericles" => DelianLeague, "AGENDA_DELIAN_LEAGUE", "Delian League", [CityStateAlly];
    "gorgo" => WithYourShieldOrOnIt, "AGENDA_WITH_YOUR_SHIELD_OR_ON_IT", "With Your Shield Or On It", [];
    "matthias_corvinus" => RavenBanner, "AGENDA_RAVEN_BANNER", "Raven Banner", [];
    "pachacuti" => SapaInca, "AGENDA_SAPA_INCA", "Sapa Inca", [];
    "gandhi" => Peacekeeper, "AGENDA_PEACEKEEPER", "Peacekeeper", [Darwinist];
    "chandragupta" => MauryaEmpire, "AGENDA_MAURYA_EMPIRE", "Maurya Empire", [];
    "gitarja" => ArchipelagicState, "AGENDA_ARCHIPELAGIC_STATE", "Archipelagic State", [];
    "hojo_tokimune" => Bushido, "AGENDA_BUSHIDO", "Bushido", [Devout, Paranoid, StandingArmy, Cultured];
    "tokugawa" => Sakoku, "AGENDA_SAKOKU", "Sakoku", [Turtler];
    "jayavarman_vii" => AnEndToSuffering, "AGENDA_END_TO_SUFFERING", "An End to Suffering", [];
    "mvemba_a_nzinga" => EnthusiasticDisciple, "AGENDA_ENTHUSIASTIC_DISCIPLE", "Enthusiastic Disciple", [Devout, Intolerant];
    "nzinga_mbande" => Decolonization, "AGENDA_DECOLONIZATION", "Decolonization", [];
    "seondeok" => Cheomseongdae, "AGENDA_CHEOMSEONGDAE", "Cheomseongdae", [Technophile, FlatEarther];
    "sejong" => NeoConfucianism, "AGENDA_SEJONG", "Neo-Confucianism", [Cultured, Technophile];
    "alexander" => ShortLifeOfGlory, "AGENDA_SHORT_LIFE_GLORY", "Short Life of Glory", [CityStateProtector, Paranoid, Darwinist, Turtler];
    "mansa_musa" => LordOfTheMines, "AGENDA_LORD_OF_MINES", "Lord of the Mines", [MoneyGrubber];
    "sundiata_keita" => LionOfMali, "AGENDA_LION_OF_MALI", "Lion of Mali", [DestinationCiv];
    "kupe" => Kaitiakitanga, "AGENDA_KAITIAKITANGA", "Kaitiakitanga", [Exploitative, HeavyIndustry, Environmentalist];
    "lautaro" => SpiritOfTucapel, "AGENDA_SPIRIT_OF_TUCAPEL", "Spirit of Tucapel", [];
    "lady_six_sky" => Solitary, "AGENDA_LADY_SIX_SKY", "Solitary", [Expansionist, Paranoid];
    "genghis_khan" => HorseLord, "AGENDA_HORSE_LORD", "Horse Lord", [Paranoid];
    "wilhelmina" => Billionaire, "AGENDA_BILLIONAIRE", "Billionaire", [];
    "harald_hardrada" => LastVikingKing, "AGENDA_LAST_VIKING_KING", "Last Viking King", [GreatWhiteFleet, Paranoid];
    "varangian_harald" => HaraldsSaga, "AGENDA_SAGA", "Harald's Saga", [CityStateProtector];
    "amanitore" => CityPlanner, "AGENDA_CITY_PLANNER", "City Planner", [];
    "suleiman" => Lawgiver, "AGENDA_LAWGIVER", "Lawgiver", [FunLoving];
    "suleiman_muhtesem" => GoldenAgeOfSuleiman, "AGENDA_GOLDEN_AGE", "Golden Age of Suleiman", [Sycophant, Sympathizer];
    "cyrus" => Opportunist, "AGENDA_BACKSTABBER", "Opportunist", [CityStateProtector];
    "nader_shah" => Jazayerchi, "AGENDA_PREFER_LANDPOWER", "Jazayerchi", [GreatWhiteFleet, StandingArmy, AirPower];
    "dido" => SicilianWars, "AGENDA_SICILIAN_WARS", "Sicilian Wars", [];
    "jadwiga" => Saint, "AGENDA_SAINT", "Saint", [Devout];
    "joao_iii" => NavigatorsLegacy, "AGENDA_JOAO_EXPLORER", "Navigator's Legacy", [Explorer];
    "trajan" => OptimusPrinceps, "AGENDA_OPTIMUS_PRINCEPS", "Optimus Princeps", [Expansionist];
    "julius_caesar" => GallicWars, "AGENDA_GALLIC_WARS", "Gallic Wars", [Civilized];
    "peter" => Westernizer, "AGENDA_WESTERNIZER", "Westernizer", [Cultured, Technophile];
    "robert_the_bruce" => FlowerOfScotland, "AGENDA_FLOWER_OF_SCOTLAND", "Flower of Scotland", [];
    "tomyris" => BackstabAverse, "AGENDA_BACKSTAB_AVERSE", "Backstab Averse", [];
    "philip_ii" => CounterReformer, "AGENDA_COUNTER_REFORMER", "Counter Reformer", [Intolerant];
    "gilgamesh" => AllyOfEnkidu, "AGENDA_ALLY_OF_ENKIDU", "Ally of Enkidu", [Darwinist];
    "kristina" => Bibliophile, "AGENDA_PATRON_OF_ARTS", "Bibliophile", [];
    "ba_trieu" => DefenderOfTheHomeland, "AGENDA_TRIEU_DEFENDER", "Defender of the Homeland", [];
    "shaka" => HornChestLoins, "AGENDA_HORN_CHEST_LOINS", "Horn, Chest, Loins", [Paranoid];
}
