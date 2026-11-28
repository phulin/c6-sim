use super::milestones::StockMilestone;
use super::*;
use crate::civilization::is_district;
use crate::geography::{ContinentId, NaturalWonder};
use crate::model::BuildingKind;
use crate::model::CivilizationKind;
use crate::model::DistrictKind;
use crate::model::ImprovementKind;
use crate::modifier::{
    DistrictYieldModifier, DistrictYieldOperation, DistrictYieldRecipient, Operation,
    RecipientCondition, RecipientKind, Rule, TradeRouteCondition, TradeRouteContext, Value,
    YieldChannel, city_district_yields,
};
use crate::research::ResearchKey;
use crate::research::membership::TechnologyId;
use crate::rules::Domain;
use std::sync::LazyLock;

pub(crate) const AUTOMATON_WARFARE_REWARD: UnitKind = UnitKind::GiantDeathRobot;

const GOLDEN_DISTRICT_YIELDS: [(Dedication, DistrictYieldModifier); 3] = [
    (
        Dedication::FreeInquiry,
        DistrictYieldModifier {
            recipient: DistrictYieldRecipient::OperationalFamilies(&[
                DistrictKind::CommercialHub,
                DistrictKind::Harbor,
            ]),
            operation: DistrictYieldOperation::CopyAdjacency {
                source: YieldChannel::Gold,
                target: YieldChannel::Science,
            },
        },
    ),
    (
        Dedication::HeartbeatOfSteam,
        DistrictYieldModifier {
            recipient: DistrictYieldRecipient::OperationalFamilies(&[DistrictKind::Campus]),
            operation: DistrictYieldOperation::CopyAdjacency {
                source: YieldChannel::Science,
                target: YieldChannel::Production,
            },
        },
    ),
    (
        Dedication::PenBrushVoice,
        DistrictYieldModifier {
            recipient: DistrictYieldRecipient::UnpillagedSpecialty,
            operation: DistrictYieldOperation::Add(Value::Culture(100)),
        },
    ),
];

pub(super) fn dedication_district_yields(rules: &Ruleset, game: &Game, city: &City) -> Yields {
    let Some(era) = game
        .systems
        .environment
        .eras
        .get(&city.owner)
        .filter(|era| matches!(era.age, Age::Golden | Age::Heroic))
    else {
        return Yields::ZERO;
    };
    let active = GOLDEN_DISTRICT_YIELDS
        .map(|(dedication, modifier)| era.dedications.contains(&dedication).then_some(modifier));
    city_district_yields(rules, game, city, active.into_iter().flatten())
}

pub fn available_dedications(era: Era) -> Vec<Dedication> {
    dedication_choices(era).to_vec()
}

pub(super) fn dedication_choices(era: Era) -> &'static [Dedication] {
    use Dedication::*;
    match era {
        Era::Ancient => &[],
        Era::Classical | Era::Medieval => &[FreeInquiry, PenBrushVoice, Monumentality, Exodus],
        Era::Renaissance => &[Monumentality, Exodus, HicSuntDracones, ReformTheCoinage],
        Era::Industrial | Era::Modern => {
            &[HicSuntDracones, ReformTheCoinage, HeartbeatOfSteam, ToArms]
        }
        Era::Atomic => &[HeartbeatOfSteam, ToArms, BodyguardOfLies, WishYouWereHere],
        Era::Information | Era::Future => &[
            BodyguardOfLies,
            WishYouWereHere,
            SkyAndStars,
            AutomatonWarfare,
        ],
    }
}
pub fn speed_percent(game: &Game) -> u32 {
    if game.systems.environment.speed_percent == 0 {
        100
    } else {
        game.systems.environment.speed_percent
    }
}
pub fn loyalty_pressure_multiplier(game: &Game, actor: PlayerId) -> i32 {
    match game
        .systems
        .environment
        .eras
        .get(&actor)
        .map(|e| e.age)
        .unwrap_or_default()
    {
        Age::Dark => 50,
        Age::Golden | Age::Heroic => 150,
        Age::Normal => 100,
    }
}
pub fn dark_policy_available(game: &Game, actor: PlayerId) -> bool {
    game.systems
        .environment
        .eras
        .get(&actor)
        .is_some_and(|e| e.age == Age::Dark)
}
pub fn production_percent(rules: &Ruleset, game: &Game, actor: PlayerId, item: &Production) -> i32 {
    if golden_dedication(game, actor, Dedication::HeartbeatOfSteam)
        && let Production::Wonder { kind, .. } = item
        && rules
            .wonder_unlock_era(*kind)
            .is_some_and(|era| era >= Era::Industrial)
    {
        10
    } else {
        0
    }
}
pub fn dedication_trade_yields(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    destination: CityId,
) -> Yields {
    static REFORM_THE_COINAGE: LazyLock<Rule> = LazyLock::new(|| Rule {
        recipient: RecipientKind::TradeRouteOriginPerDestinationSpecialtyDistrict,
        conditions: vec![RecipientCondition::TradeRoute(
            TradeRouteCondition::International,
        )],
        operations: vec![Operation::Add(Value::Gold(300))],
    });

    if !golden_dedication(game, actor, Dedication::ReformTheCoinage) {
        return Yields::ZERO;
    }
    let Some(city) = game.cities.get(destination) else {
        return Yields::ZERO;
    };
    let mut out = Yields::ZERO;
    TradeRouteContext::add_destination_specialty_district_gold_rule(
        rules,
        game,
        destination,
        city.owner != actor,
        &REFORM_THE_COINAGE,
        &mut out,
    );
    out
}
pub fn trader_plunder_immune(game: &Game, actor: PlayerId) -> bool {
    golden_dedication(game, actor, Dedication::ReformTheCoinage)
}
pub fn spy_time_percent(game: &Game, actor: PlayerId, offensive: bool) -> u32 {
    if offensive && golden_dedication(game, actor, Dedication::BodyguardOfLies) {
        75
    } else {
        100
    }
}
pub fn spy_establishment_turns(game: &Game, actor: PlayerId, base: u32) -> u32 {
    if golden_dedication(game, actor, Dedication::BodyguardOfLies) {
        0
    } else {
        base
    }
}
pub fn air_experience_percent(game: &Game, actor: PlayerId) -> u32 {
    if golden_dedication(game, actor, Dedication::SkyAndStars) {
        200
    } else {
        100
    }
}
pub fn park_tourism_percent(game: &Game, actor: PlayerId) -> i32 {
    if golden_dedication(game, actor, Dedication::WishYouWereHere) {
        200
    } else {
        100
    }
}
pub fn governed_wonder_tourism_percent(game: &Game, city: CityId) -> i32 {
    if game.cities.get(city).is_some_and(|c| {
        c.governor.is_some() && golden_dedication(game, c.owner, Dedication::WishYouWereHere)
    }) {
        150
    } else {
        100
    }
}
pub fn golden_war_available(game: &Game, actor: PlayerId) -> bool {
    golden_dedication(game, actor, Dedication::ToArms)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FormationKind {
    Corps,
    Fleet,
    Army,
    Armada,
}
impl FormationKind {
    pub(crate) fn from_rank(domain: Domain, rank: UnitFormation) -> Option<Self> {
        match (domain, rank) {
            (Domain::Land, UnitFormation::CorpsOrFleet) => Some(Self::Corps),
            (Domain::Sea, UnitFormation::CorpsOrFleet) => Some(Self::Fleet),
            (Domain::Land, UnitFormation::ArmyOrArmada) => Some(Self::Army),
            (Domain::Sea, UnitFormation::ArmyOrArmada) => Some(Self::Armada),
            _ => None,
        }
    }

    fn moment_key(self) -> &'static str {
        match self {
            Self::Corps => "first-corps",
            Self::Fleet => "first-fleet",
            Self::Army => "first-army",
            Self::Armada => "first-armada",
        }
    }

    fn available(self, start_era: Era) -> bool {
        match self {
            Self::Corps => start_era <= Era::Modern,
            Self::Army => start_era <= Era::Atomic,
            Self::Fleet | Self::Armada => true,
        }
    }
}

/// Event identities belong to the producer. Persistent moments are awarded once per
/// player (or once per distinct object); repeatable dedication events use their
/// unique action identity, never an inferred count of technologies per turn.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HistoricMoment {
    TribalVillage {
        plot: PlotId,
    },
    BarbarianCamp {
        plot: PlotId,
        near_city: bool,
    },
    NaturalWonder {
        #[serde(with = "natural_wonder_key")]
        key: NaturalWonder,
    },
    Continent {
        id: ContinentId,
    },
    MetCivilization {
        player: PlayerId,
    },
    CityStateFirstSuzerain {
        city_state: PlayerId,
    },
    EnemyCityStatePacified {
        city_state: PlayerId,
        former_suzerain: PlayerId,
    },
    LeviedArmyStandsDown {
        city_state: PlayerId,
        former_suzerain: PlayerId,
    },
    CityStateArmyLevied {
        city_state: PlayerId,
        near_enemy: bool,
    },
    MetAllCivilizations,
    Circumnavigated,
    TechnologyEra {
        era: Era,
    },
    CivicEra {
        era: Era,
    },
    Wonder {
        key: WonderKind,
        era: Era,
    },
    UniqueUnit {
        key: UnitKind,
    },
    UniqueInfrastructure {
        key: InfrastructureKind,
    },
    ReligionFounded,
    ReligionCompleted,
    PantheonFounded,
    GovernmentTier {
        tier: u8,
    },
    CityPopulation {
        city: CityId,
        population: u32,
    },
    DistrictAdjacency {
        city: CityId,
        kind: DistrictKind,
        adjacency: i32,
    },
    FirstNeighborhood {
        city: CityId,
        plot: PlotId,
    },
    DistrictFullyDeveloped {
        city: CityId,
        kind: DistrictKind,
    },
    GreatPerson {
        person: crate::culture::PersonDefId,
    },
    FirstUnit {
        class: String,
    },
    FirstFormation {
        formation: FormationKind,
    },
    CityFounded {
        city: CityId,
        foreign_continent: bool,
        desert: bool,
        tundra: bool,
        near_volcano: bool,
    },
    CityOnNewContinent {
        city: CityId,
    },
    CityConquered {
        city: CityId,
        capital: bool,
    },
    CivilizationEliminated {
        player: PlayerId,
    },
    CityReturnedToOriginalOwner {
        plot: PlotId,
    },
    ReligionConversion {
        city: CityId,
        holy_city: bool,
        during_war: bool,
    },
    EmergencyWon {
        id: u32,
    },
    AllianceLevel {
        partner: PlayerId,
        level: u8,
    },
    TradingPost {
        player: PlayerId,
    },
    TradeCompleted {
        route: u64,
    },
    SpyOperation {
        operation: u64,
    },
    FirstShipwreck,
    Artifact {
        id: u64,
    },
    UnitKilled {
        action: u64,
        naval: bool,
        barbarian: bool,
        giant_robot: bool,
    },
    NationalPark {
        plot: PlotId,
    },
    FirstRockBandConcert,
    SeasideResort {
        plot: PlotId,
    },
    Canal {
        plot: PlotId,
    },
    MountainTunnel {
        plot: PlotId,
    },
    RailroadConnected {
        city: CityId,
    },
    PowerConnected {
        city: CityId,
    },
    GreenImprovement {
        plot: PlotId,
    },
    ImprovedAfterDisaster {
        plot: PlotId,
    },
    FloodPrevented {
        city: CityId,
    },
    VolcanoSettlement {
        city: CityId,
    },
    WorldCongressResolution {
        session: u32,
    },
    Project {
        city: CityId,
        key: ProjectKind,
    },
}

// Geography snapshots use the enum variant name. Historic Moment history
// stores the same wonder under its catalog key.
mod natural_wonder_key {
    use crate::geography::NaturalWonder;
    use serde::{Deserialize, Deserializer, Serializer};
    use std::borrow::Cow;

    pub(super) fn serialize<S: Serializer>(
        kind: &NaturalWonder,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(kind.as_str())
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<NaturalWonder, D::Error> {
        let key = Cow::<str>::deserialize(deserializer)?;
        NaturalWonder::from_key(&key)
            .ok_or_else(|| serde::de::Error::custom(format!("unknown Natural Wonder {key}")))
    }
}

impl HistoricMoment {
    fn definition(&self) -> (MilestoneKey, i32, Option<Dedication>, i32) {
        use HistoricMoment::*;
        let (key, points, dedication, dedication_points) = match self {
            TribalVillage { plot } => (format!("village:{}", plot.0), 1, None, 0),
            BarbarianCamp { plot, near_city } => (
                format!("camp:{}", plot.0),
                if *near_city { 3 } else { 2 },
                None,
                0,
            ),
            NaturalWonder { key } => {
                return (
                    MilestoneKey::Stock(StockMilestone::NaturalWonder(*key)),
                    1,
                    Some(Dedication::HicSuntDracones),
                    3,
                );
            }
            Continent { id } => {
                return (
                    MilestoneKey::Stock(StockMilestone::Continent(*id)),
                    0,
                    Some(Dedication::HicSuntDracones),
                    3,
                );
            }
            MetCivilization { player } => (format!("met:{}", player.0), 1, None, 0),
            CityStateFirstSuzerain { city_state } => (
                format!("city-state-first-suzerain:{}", city_state.0),
                2,
                None,
                0,
            ),
            EnemyCityStatePacified { city_state, .. } => (
                format!("enemy-city-state-pacified:{}", city_state.0),
                2,
                None,
                0,
            ),
            LeviedArmyStandsDown { city_state, .. } => (
                format!("levied-army-stands-down:{}", city_state.0),
                2,
                None,
                0,
            ),
            CityStateArmyLevied {
                city_state,
                near_enemy,
            } => (
                if *near_enemy {
                    format!("city-state-army-levied-near-enemy:{}", city_state.0)
                } else {
                    format!("city-state-army-levied:{}", city_state.0)
                },
                if *near_enemy { 2 } else { 1 },
                None,
                0,
            ),
            MetAllCivilizations => ("met-all".into(), 3, None, 0),
            Circumnavigated => (CIRCUMNAVIGATION_KEY.into(), 3, None, 0),
            TechnologyEra { era } => {
                return (
                    MilestoneKey::Stock(StockMilestone::TechnologyEra(*era)),
                    1,
                    None,
                    0,
                );
            }
            CivicEra { era } => {
                return (
                    MilestoneKey::Stock(StockMilestone::CivicEra(*era)),
                    1,
                    None,
                    0,
                );
            }
            Wonder { key, .. } => return (MilestoneKey::wonder(*key), 3, None, 0),
            UniqueUnit { key } => return (MilestoneKey::unique_unit(*key), 4, None, 0),
            UniqueInfrastructure { key } => return (MilestoneKey::unique(key.clone()), 4, None, 0),
            ReligionFounded => ("religion-founded".into(), 2, None, 0),
            ReligionCompleted => ("religion-completed".into(), 3, None, 0),
            PantheonFounded => ("pantheon".into(), 1, None, 0),
            GovernmentTier { tier } => (format!("government:{tier}"), 2, None, 0),
            CityPopulation {
                city: _,
                population,
            } => (
                format!("population:{population}"),
                if [10, 15, 20, 25].contains(population) {
                    1
                } else {
                    0
                },
                None,
                0,
            ),
            DistrictAdjacency {
                kind, adjacency, ..
            } => {
                let threshold = if matches!(
                    kind,
                    DistrictKind::CommercialHub
                        | DistrictKind::Harbor
                        | DistrictKind::IndustrialZone
                ) {
                    4
                } else {
                    3
                };
                return (
                    MilestoneKey::Stock(StockMilestone::DistrictAdjacency(*kind)),
                    if *adjacency >= threshold { 3 } else { 0 },
                    None,
                    0,
                );
            }
            FirstNeighborhood { .. } => ("first-neighborhood".into(), 2, None, 0),
            DistrictFullyDeveloped { kind, .. } => {
                return (
                    MilestoneKey::Stock(StockMilestone::DistrictFullyDeveloped(*kind)),
                    3,
                    None,
                    0,
                );
            }
            GreatPerson { person } => {
                return (
                    MilestoneKey::great_person(*person),
                    1,
                    Some(Dedication::SkyAndStars),
                    1,
                );
            }
            FirstUnit { class } => (
                format!("first-unit:{class}"),
                if class == "sea" {
                    2
                } else if class == "air" {
                    3
                } else {
                    1
                },
                None,
                0,
            ),
            FirstFormation { formation } => (formation.moment_key().into(), 1, None, 0),
            CityFounded {
                city,
                foreign_continent,
                desert,
                tundra,
                near_volcano,
            } => (
                format!("founded:{}", city.0),
                if *foreign_continent { 2 } else { 0 }
                    + if *desert || *tundra { 1 } else { 0 }
                    + if *near_volcano { 1 } else { 0 },
                None,
                0,
            ),
            CityOnNewContinent { city } => {
                (format!("city-on-new-continent:{}", city.0), 2, None, 0)
            }
            CityConquered { city, capital } => (
                format!("conquered:{}", city.0),
                if *capital { 4 } else { 0 },
                None,
                0,
            ),
            CivilizationEliminated { player } => (format!("eliminated:{}", player.0), 5, None, 0),
            CityReturnedToOriginalOwner { plot } => {
                (format!("city-returned:{}", plot.0), 2, None, 0)
            }
            ReligionConversion {
                city,
                holy_city,
                during_war,
            } => (
                format!(
                    "religion-conversion-{}:{}",
                    if *holy_city { "holy" } else { "war" },
                    city.0
                ),
                if *holy_city {
                    4
                } else if *during_war {
                    3
                } else {
                    0
                },
                Some(Dedication::Exodus),
                2,
            ),
            EmergencyWon { id } => (format!("emergency:{id}"), 3, None, 0),
            AllianceLevel { partner, level } => (
                format!("alliance:{}:{level}", partner.0),
                if *level == 3 { 2 } else { 0 },
                None,
                0,
            ),
            TradingPost { player } => (format!("trading-post:{}", player.0), 1, None, 0),
            TradeCompleted { route } => (
                format!("trade-completed:{route}"),
                0,
                Some(Dedication::ReformTheCoinage),
                1,
            ),
            SpyOperation { operation } => (
                format!("spy-operation:{operation}"),
                0,
                Some(Dedication::BodyguardOfLies),
                1,
            ),
            FirstShipwreck => ("first-shipwreck".into(), 2, None, 0),
            Artifact { id } => (
                format!("artifact:{id}"),
                0,
                Some(Dedication::WishYouWereHere),
                1,
            ),
            UnitKilled {
                action,
                naval,
                barbarian,
                giant_robot,
            } => (
                format!("kill:{action}"),
                0,
                if *barbarian {
                    None
                } else if *giant_robot {
                    Some(Dedication::AutomatonWarfare)
                } else if *naval {
                    Some(Dedication::HicSuntDracones)
                } else {
                    Some(Dedication::ToArms)
                },
                1,
            ),
            NationalPark { plot } => (format!("national-park:{}", plot.0), 3, None, 0),
            FirstRockBandConcert => (FIRST_ROCK_BAND_CONCERT_KEY.into(), 2, None, 0),
            SeasideResort { .. } => ("first-seaside-resort".into(), 2, None, 0),
            Canal { .. } => ("first-canal".into(), 2, None, 0),
            MountainTunnel { .. } => ("first-mountain-tunnel".into(), 2, None, 0),
            RailroadConnected { .. } => (FIRST_RAILROAD_KEY.into(), 2, None, 0),
            PowerConnected { .. } => ("first-power".into(), 2, None, 0),
            GreenImprovement { .. } => ("first-green-improvement".into(), 2, None, 0),
            ImprovedAfterDisaster { .. } => ("first-improvement-after-disaster".into(), 1, None, 0),
            FloodPrevented { city } => (format!("flood-prevented:{}", city.0), 1, None, 0),
            VolcanoSettlement { city } => (format!("volcano-settlement:{}", city.0), 1, None, 0),
            WorldCongressResolution { session } => (format!("congress:{session}"), 2, None, 0),
            Project { key, .. } => {
                let points = if key.is_space_launch() { 2 } else { 0 };
                return (MilestoneKey::project(*key), points, None, 0);
            }
        };
        (
            MilestoneKey::other(key),
            points,
            dedication,
            dedication_points,
        )
    }
}
pub(crate) const FIRST_RAILROAD_KEY: &str = "first-railroad";
pub(crate) const CIRCUMNAVIGATION_KEY: &str = "circumnavigation";
const FIRST_ROCK_BAND_CONCERT_KEY: &str = "first-rock-band-concert";

pub fn historic_moment(game: &mut Game, actor: PlayerId, moment: HistoricMoment) {
    record_historic_moment(game, actor, moment, true);
}

pub(crate) fn rock_band_concert_moment(game: &mut Game, actor: PlayerId) {
    let key = FIRST_ROCK_BAND_CONCERT_KEY;
    let environment = &mut game.systems.environment;
    if !environment.world_firsts.contains(key) {
        // Old saves recorded concerts before this Historic Moment was tracked.
        for concert in &game.systems.culture.rock_bands.concerts {
            environment.world_firsts.insert_other(key.into());
            environment
                .historic_moments
                .entry(concert.owner)
                .or_default()
                .insert(MilestoneKey::other(key.into()));
        }
    }
    historic_moment(game, actor, HistoricMoment::FirstRockBandConcert);
}

pub(crate) fn city_return_to_original_owner(
    game: &Game,
    actor: PlayerId,
    city: CityId,
) -> Option<HistoricMoment> {
    let city = game.cities.get(city)?;
    (city.owner == actor && city.founder == actor)
        .then_some(HistoricMoment::CityReturnedToOriginalOwner { plot: city.plot })
}

/// First-faith Exodus has already settled in the common religion kernel.
/// The independent profile treats holy and war as separate moments. Holy is
/// first-only per actor/city; genuine wartime conversions may recur.
pub(crate) fn conversion_moment_after_dedication(
    game: &mut Game,
    actor: PlayerId,
    city: CityId,
    holy_city: bool,
    during_war: bool,
) {
    if holy_city {
        record_historic_moment(
            game,
            actor,
            HistoricMoment::ReligionConversion {
                city,
                holy_city: true,
                during_war: false,
            },
            false,
        );
    }
    if during_war {
        record_historic_moment(
            game,
            actor,
            HistoricMoment::ReligionConversion {
                city,
                holy_city: false,
                during_war: true,
            },
            false,
        );
    }
}

fn record_historic_moment(
    game: &mut Game,
    actor: PlayerId,
    moment: HistoricMoment,
    include_declared_dedication: bool,
) {
    if !game
        .players
        .get(actor)
        .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
    {
        return;
    }
    if let HistoricMoment::FirstFormation { formation } = &moment
        && !formation.available(game.world.start_era.era())
    {
        return;
    }
    let (key, mut points, dedication, dedication_points) = moment.definition();
    if matches!(moment, HistoricMoment::CityStateFirstSuzerain { .. })
        && (!game.systems.environment.world_firsts.insert(key.clone())
            || game.world.era > Era::Classical)
    {
        return;
    }
    if matches!(
        moment,
        HistoricMoment::TechnologyEra { era: Era::Ancient }
            | HistoricMoment::CivicEra { era: Era::Ancient }
    ) {
        return;
    }
    let first_score = match &moment {
        HistoricMoment::TechnologyEra { era } if *era > Era::Ancient => Some(2),
        HistoricMoment::CivicEra { era } if *era > Era::Ancient => Some(2),
        HistoricMoment::NaturalWonder { .. } => Some(3),
        HistoricMoment::GovernmentTier { .. } | HistoricMoment::ReligionFounded => Some(3),
        HistoricMoment::ReligionCompleted | HistoricMoment::NationalPark { .. } => Some(4),
        HistoricMoment::PantheonFounded => Some(2),
        HistoricMoment::FirstShipwreck => Some(3),
        HistoricMoment::MetAllCivilizations | HistoricMoment::Circumnavigated => Some(5),
        HistoricMoment::CityPopulation { population, .. }
            if [10, 15, 20, 25].contains(population) =>
        {
            Some(2)
        }
        HistoricMoment::FirstNeighborhood { .. } if game.world.start_era.era() <= Era::Modern => {
            Some(3)
        }
        HistoricMoment::SeasideResort { .. } | HistoricMoment::FirstRockBandConcert => Some(3),
        HistoricMoment::GreenImprovement { .. }
        | HistoricMoment::PowerConnected { .. }
        | HistoricMoment::MountainTunnel { .. }
        | HistoricMoment::RailroadConnected { .. } => Some(3),
        HistoricMoment::FirstUnit { class } if class == "air" => Some(5),
        HistoricMoment::FirstUnit { class } if class == "sea" => Some(3),
        HistoricMoment::FirstUnit { .. } => Some(2),
        HistoricMoment::FirstFormation { .. } => Some(2),
        HistoricMoment::Project { key, .. } if key.is_space_launch() => Some(4),
        _ => None,
    };
    if let HistoricMoment::Wonder { era, .. } = &moment
        && *era < game.world.era
    {
        points = 4;
    }
    if let Some(first) = first_score
        && game.systems.environment.world_firsts.insert(key.clone())
    {
        points = first;
    }
    if matches!(
        moment,
        HistoricMoment::TechnologyEra { era: Era::Ancient }
            | HistoricMoment::CivicEra { era: Era::Ancient }
    ) {
        return;
    }
    // Moment-specific era windows prevent late village/camp farming.
    if matches!(moment, HistoricMoment::TribalVillage { .. }) && game.world.era != Era::Ancient {
        return;
    }
    if matches!(moment, HistoricMoment::BarbarianCamp { .. }) && game.world.era > Era::Medieval {
        return;
    }
    if points == 0 && dedication_points == 0 {
        return;
    }
    let ledger = game
        .systems
        .environment
        .historic_moments
        .entry(actor)
        .or_default();
    let first = ledger.insert(key.clone());
    let recurring = matches!(
        moment,
        HistoricMoment::ReligionConversion {
            holy_city: false,
            during_war: true,
            ..
        } | HistoricMoment::EnemyCityStatePacified { .. }
            | HistoricMoment::LeviedArmyStandsDown { .. }
            | HistoricMoment::CityStateArmyLevied { .. }
    );
    if !first && !recurring {
        return;
    }
    let e = game.systems.environment.eras.get(&actor);
    let normal = e.is_some_and(|e| matches!(e.age, Age::Normal | Age::Dark))
        || game
            .players
            .get(actor)
            .is_some_and(|p| p.major_civilization() == Some(CivilizationKind::Georgia));
    if include_declared_dedication
        && normal
        && dedication.is_some_and(|d| e.is_some_and(|e| e.dedications.contains(&d)))
    {
        points += dedication_points;
    }
    if let HistoricMoment::UnitKilled {
        barbarian: false, ..
    } = moment
        && normal
        && e.is_some_and(|e| e.dedications.contains(&Dedication::ToArms))
        && dedication != Some(Dedication::ToArms)
    {
        points += 1;
    }
    if points > 0 {
        award_era_score(game, actor, points, &key.to_string());
        game.systems.environment.events.push(Event::HistoricMoment {
            player: actor,
            moment,
            points,
        });
    }
}
/// Apply immediate golden dedication rewards once, immediately after the choice.
pub fn dedication_chosen(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    dedication: Dedication,
) {
    if !golden_dedication(game, actor, dedication) {
        return;
    }
    if dedication == Dedication::SkyAndStars {
        let keys = if game.world.era == Era::Future {
            vec![
                TechnologyId::SmartMaterials,
                TechnologyId::PredictiveSystems,
                TechnologyId::OffworldMission,
            ]
        } else {
            vec![
                TechnologyId::Satellites,
                TechnologyId::NuclearFusion,
                TechnologyId::Nanotechnology,
            ]
        };
        for key in keys {
            let _ = crate::research::grant_boost(
                rules,
                game,
                actor,
                &key.into(),
                crate::research::ResearchKind::Technology,
            );
        }
    }
    if dedication == Dedication::AutomatonWarfare {
        game.systems
            .environment
            .pending_unit_rewards
            .entry(actor)
            .or_default()
            .push(AUTOMATON_WARFARE_REWARD);
    }
}

fn splendid_adjacency(
    rules: &Ruleset,
    game: &Game,
    plot: PlotId,
    kind: DistrictKind,
) -> Option<i32> {
    let yield_kind = match kind {
        DistrictKind::Campus => |adj: Yields| adj.science,
        DistrictKind::HolySite => |adj: Yields| adj.faith,
        DistrictKind::TheaterSquare => |adj: Yields| adj.culture,
        DistrictKind::Harbor | DistrictKind::CommercialHub => |adj: Yields| adj.gold,
        DistrictKind::IndustrialZone => |adj: Yields| adj.production,
        _ => return None,
    };
    let adjacency = crate::query::starting_district_adjacency(rules, game, plot, kind);
    Some(yield_kind(adjacency) / 100)
}

fn fully_developed_district<'a>(
    rules: &'a Ruleset,
    game: &Game,
    city: CityId,
    building: BuildingKind,
) -> Option<DistrictKind> {
    use crate::civilization::{infrastructure, is_building};

    let building_district = &rules.buildings.get(building)?.district;
    let family = infrastructure::district_root(rules, *building_district).ok()?;
    let tiers: &[&[BuildingKind]] = match family {
        DistrictKind::Aerodrome => &[&[BuildingKind::Hangar], &[BuildingKind::Airport]],
        DistrictKind::Encampment => &[
            &[BuildingKind::Barracks, BuildingKind::Stable],
            &[BuildingKind::Armory],
            &[BuildingKind::MilitaryAcademy],
        ],
        DistrictKind::EntertainmentComplex => &[
            &[BuildingKind::Arena],
            &[BuildingKind::Zoo],
            &[BuildingKind::Stadium],
        ],
        DistrictKind::WaterPark => &[
            &[BuildingKind::FerrisWheel],
            &[BuildingKind::Aquarium],
            &[BuildingKind::AquaticCenter],
        ],
        _ => return None,
    };
    let district = game
        .cities
        .get(city)?
        .districts
        .iter()
        .filter_map(|&id| game.districts.get(id))
        .find(|district| {
            district.city == city
                && crate::production::district_completed(district)
                && is_district(rules, district.kind, *building_district)
                && district.buildings.is_installed(building)
        })?;
    // Completion is about installed structures, even if a lower tier is pillaged.
    tiers
        .iter()
        .all(|tier| {
            district
                .buildings
                .installed()
                .any(|actual| tier.iter().any(|base| is_building(rules, actual, *base)))
        })
        .then_some(family)
}

pub(crate) fn improvement_created_moments(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    plot: PlotId,
    kind: ImprovementKind,
) {
    if matches!(
        kind,
        ImprovementKind::WindFarm
            | ImprovementKind::SolarFarm
            | ImprovementKind::OffshoreWindFarm
            | ImprovementKind::GeothermalPlant
    ) {
        historic_moment(game, actor, HistoricMoment::GreenImprovement { plot });
    }
    if game
        .systems
        .environment
        .hazards
        .get(&plot)
        .is_some_and(|h| h.fertility.food > 0 || h.fertility.production > 0)
    {
        historic_moment(game, actor, HistoricMoment::ImprovedAfterDisaster { plot });
    }
    if rules.unique_content.improvements.contains_key(kind) {
        historic_moment(
            game,
            actor,
            HistoricMoment::UniqueInfrastructure {
                key: InfrastructureKind::Improvement(kind),
            },
        );
    }
    if kind == ImprovementKind::SeasideResort {
        historic_moment(game, actor, HistoricMoment::SeasideResort { plot });
    }
    if kind == ImprovementKind::MountainTunnel {
        historic_moment(game, actor, HistoricMoment::MountainTunnel { plot });
    }
}

/// Consumer for core semantic transitions. The core dispatches this before
/// publishing the next decision, so points and one-time rewards are immediate.
pub fn on_event(rules: &Ruleset, game: &mut Game, event: &crate::engine::GameEvent) {
    use crate::engine::GameEvent as E;
    let mut moments = Vec::new();
    match event {
        E::ResearchCompleted { actor, key, civic } => {
            let def = if *civic {
                rules.civics.get(key)
            } else {
                rules.technologies.get(key)
            };
            if let Some(d) = def {
                moments.push((
                    *actor,
                    if *civic {
                        HistoricMoment::CivicEra { era: d.era }
                    } else {
                        HistoricMoment::TechnologyEra { era: d.era }
                    },
                ));
            }
        }
        E::ProductionCompleted {
            actor,
            city,
            item,
            source,
            ..
        } => match item {
            Production::Repair(_) => (),
            Production::Unit(key) => {
                if rules.unique_content.items.contains_key(key.kind) {
                    moments.push((*actor, HistoricMoment::UniqueUnit { key: key.kind }));
                }
                if let Some(d) = rules.units.get(key.kind) {
                    if d.domain == crate::rules::Domain::Sea {
                        moments.push((
                            *actor,
                            HistoricMoment::FirstUnit {
                                class: "sea".into(),
                            },
                        ));
                    }
                    if d.domain == crate::rules::Domain::Air {
                        moments.push((
                            *actor,
                            HistoricMoment::FirstUnit {
                                class: "air".into(),
                            },
                        ));
                    }
                    if let Some(cost) = &d.resource_cost {
                        moments.push((
                            *actor,
                            HistoricMoment::FirstUnit {
                                class: format!("strategic:{}", cost.resource),
                            },
                        ));
                    }
                    if matches!(
                        source,
                        crate::engine::ProductionSource::Production
                            | crate::engine::ProductionSource::Purchase
                    ) && let Some(formation) = FormationKind::from_rank(d.domain, key.formation)
                    {
                        moments.push((*actor, HistoricMoment::FirstFormation { formation }));
                    }
                }
            }
            Production::Wonder { kind, .. } => {
                let era = rules
                    .wonders
                    .get(*kind)
                    .and_then(|d| d.requirements.technology.as_ref())
                    .and_then(|t| rules.technologies.get(&(*t).into()))
                    .map_or(game.world.era, |t| t.era);
                moments.push((*actor, HistoricMoment::Wonder { key: *kind, era }));
            }
            Production::Building(key) => {
                if rules.unique_content.buildings.contains_key(*key) {
                    moments.push((
                        *actor,
                        HistoricMoment::UniqueInfrastructure {
                            key: InfrastructureKind::Building(*key),
                        },
                    ));
                }
                if let Some(kind) = fully_developed_district(rules, game, *city, *key) {
                    moments.push((
                        *actor,
                        HistoricMoment::DistrictFullyDeveloped { city: *city, kind },
                    ));
                }
            }
            Production::District { kind, plot, .. } => {
                if *kind == DistrictKind::Canal {
                    moments.push((*actor, HistoricMoment::Canal { plot: *plot }));
                }
                if rules.unique_districts.contains_key(*kind) {
                    moments.push((
                        *actor,
                        HistoricMoment::UniqueInfrastructure {
                            key: InfrastructureKind::District(*kind),
                        },
                    ));
                } else if *kind == DistrictKind::Neighborhood {
                    moments.push((
                        *actor,
                        HistoricMoment::FirstNeighborhood {
                            city: *city,
                            plot: *plot,
                        },
                    ));
                } else if let Some(adjacency) = splendid_adjacency(rules, game, *plot, *kind) {
                    moments.push((
                        *actor,
                        HistoricMoment::DistrictAdjacency {
                            city: *city,
                            kind: *kind,
                            adjacency,
                        },
                    ));
                }
            }
            Production::Project(key) => {
                project_completed(game, *actor, *city, *key);
                moments.push((
                    *actor,
                    HistoricMoment::Project {
                        city: *city,
                        key: *key,
                    },
                ));
            }
        },
        E::OutpostCleared { actor, plot, .. } => {
            let near = game.cities.iter().any(|(_, c)| {
                c.owner == *actor && game.board.distance(c.plot, *plot).is_some_and(|n| n <= 6)
            });
            moments.push((
                *actor,
                HistoricMoment::BarbarianCamp {
                    plot: *plot,
                    near_city: near,
                },
            ));
        }
        E::UnitKilled {
            actor,
            attacker,
            killer,
            victim_owner,
            victim_kind,
            ..
        } => {
            let action = game.systems.environment.next_moment_event;
            game.systems.environment.next_moment_event = action.saturating_add(1);
            let naval = rules
                .units
                .get(*victim_kind)
                .is_some_and(|d| d.domain == crate::rules::Domain::Sea);
            let barbarian = game
                .players
                .get(*victim_owner)
                .is_some_and(|p| p.kind == PlayerKind::Barbarian);
            let giant_robot = killer
                .as_ref()
                .map(|k| k.kind)
                .or_else(|| attacker.and_then(|id| game.units.get(id)).map(|u| u.kind))
                == Some(UnitKind::GiantDeathRobot);
            moments.push((
                *actor,
                HistoricMoment::UnitKilled {
                    action,
                    naval,
                    barbarian,
                    giant_robot,
                },
            ));
        }
        E::CityFounded { actor, city } => {
            if let Some(c) = game.cities.get(*city) {
                let site = crate::geography::continent(game, c.plot);
                let foreign = {
                    if let Some(site) = site
                        && let Some(player) = game.players.get(*actor)
                        && player.cities.len() >= 2
                        && c.owner == *actor
                        && !player.cities.iter().any(|&id| {
                            id != *city
                                && game.cities.get(id).is_some_and(|other| {
                                    crate::geography::continent(game, other.plot) == Some(site)
                                })
                        })
                    {
                        moments.push((*actor, HistoricMoment::CityOnNewContinent { city: *city }));
                    }
                    false
                };
                let terrain = game.board.get(c.plot).map(|p| p.terrain);
                let near_volcano = game.board.neighbors(c.plot).iter().any(|p| {
                    game.systems
                        .environment
                        .hazards
                        .get(p)
                        .is_some_and(|h| h.volcano)
                });
                moments.push((
                    *actor,
                    HistoricMoment::CityFounded {
                        city: *city,
                        foreign_continent: foreign,
                        desert: terrain == Some(Terrain::Desert),
                        tundra: matches!(terrain, Some(Terrain::Tundra | Terrain::Snow)),
                        near_volcano,
                    },
                ));
                if foreign && golden_dedication(game, *actor, Dedication::HicSuntDracones) {
                    let c = game.cities.get_mut(*city).unwrap();
                    let previous = c.population;
                    c.population = previous.saturating_add(3);
                    {
                        crate::city_economy::population_changed(rules, game, *city, previous);
                    }
                }
            }
        }
        E::CityCaptured {
            actor,
            city,
            previous_owner,
        } => {
            // The checked attack has finished transferring the city and eliminating
            // a major defender whose city roster is now empty.
            let final_city = game
                .players
                .get(*previous_owner)
                .is_some_and(|p| p.kind == PlayerKind::Major && !p.alive && p.cities.is_empty());
            moments.push((
                *actor,
                if final_city {
                    HistoricMoment::CivilizationEliminated {
                        player: *previous_owner,
                    }
                } else {
                    HistoricMoment::CityConquered {
                        city: *city,
                        capital: crate::capital::has_foreign_major_claim(game, *actor, *city),
                    }
                },
            ));
            if let Some(moment) = city_return_to_original_owner(game, *actor, *city) {
                moments.push((*actor, moment));
            }
        }
        E::ImprovementBuilt { actor, plot, kind } => {
            improvement_created_moments(rules, game, *actor, *plot, *kind);
        }
        _ => (),
    }
    if let E::ProductionCompleted {
        actor, city, item, ..
    } = event
    {
        match item {
            Production::District { kind, plot, .. } => {
                let district = game
                    .districts
                    .iter()
                    .find(|(_, d)| d.city == *city && d.plot == *plot)
                    .map(|(id, _)| id);
                if rules.districts.get(*kind).is_some_and(|d| d.specialty)
                    && let Some(id) = district
                {
                    dedication_score(
                        game,
                        *actor,
                        Dedication::Monumentality,
                        MilestoneKey::other(format!("dedication-district:{}", id.0)),
                        1,
                    );
                }
            }
            Production::Building(key) => {
                let id = game
                    .districts
                    .iter()
                    .find(|(_, d)| d.city == *city && d.buildings.is_installed(*key))
                    .map(|(id, _)| id);
                if let Some(id) = id {
                    if *key == super::reactors::NUCLEAR_PLANT {
                        game.systems.environment.reactor_age.entry(id).or_default();
                    }
                    if rules
                        .buildings
                        .get(*key)
                        .is_some_and(|b| b.yields.science > 0)
                    {
                        dedication_score(
                            game,
                            *actor,
                            Dedication::FreeInquiry,
                            MilestoneKey::building(BuildingMilestone::Science, id, *key),
                            1,
                        );
                    }
                    if matches!(
                        *key,
                        BuildingKind::Amphitheater
                            | BuildingKind::ArtMuseum
                            | BuildingKind::ArchaeologicalMuseum
                            | BuildingKind::BroadcastCenter
                            | BuildingKind::FilmStudio
                            | BuildingKind::Palace
                    ) {
                        dedication_score(
                            game,
                            *actor,
                            Dedication::PenBrushVoice,
                            MilestoneKey::building(BuildingMilestone::GreatWork, id, *key),
                            1,
                        );
                    }
                    if building_era(rules, *key) >= Era::Industrial {
                        dedication_score(
                            game,
                            *actor,
                            Dedication::HeartbeatOfSteam,
                            MilestoneKey::building(BuildingMilestone::Industrial, id, *key),
                            2,
                        );
                    }
                    if game
                        .districts
                        .get(id)
                        .is_some_and(|d| d.kind == DistrictKind::Aerodrome)
                    {
                        dedication_score(
                            game,
                            *actor,
                            Dedication::SkyAndStars,
                            MilestoneKey::building(BuildingMilestone::Aerodrome, id, *key),
                            1,
                        );
                    }
                }
            }
            _ => (),
        }
    }
    for (actor, moment) in moments {
        historic_moment(game, actor, moment);
    }
    reconcile_barriers(game);
}

/// Naval and embarked movement is determined by the unit's actual definition.
pub fn naval_movement_bonus(rules: &Ruleset, game: &Game, unit: UnitId) -> i32 {
    game.units
        .get(unit)
        .map_or(0, |unit| naval_movement_bonus_for(rules, game, unit))
}

pub(crate) fn naval_movement_bonus_for(
    rules: &Ruleset,
    game: &Game,
    u: &crate::model::Unit,
) -> i32 {
    naval_movement_dedication(
        game,
        u.owner,
        u.embarked
            || rules
                .units
                .get(u.kind)
                .is_some_and(|d| d.domain == crate::rules::Domain::Sea),
    )
}

pub(crate) fn naval_movement_dedication(game: &Game, owner: PlayerId, at_sea: bool) -> i32 {
    2 * i32::from(at_sea && golden_dedication(game, owner, Dedication::HicSuntDracones))
}
pub fn foreign_continent_loyalty(game: &Game, city: CityId) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    if !golden_dedication(game, c.owner, Dedication::HicSuntDracones) {
        return 0;
    }
    let city_continent = crate::geography::continent(game, c.plot);
    {
        let has_capital = game
            .players
            .get(c.owner)
            .and_then(|player| player.capital)
            .is_some_and(|capital| game.cities.get(capital).is_some());
        let home = crate::geography::city_home_continent(game, c.owner);
        // A missing continent compares as the game's invalid continent ID.
        return 2 * i32::from(has_capital && city_continent != home);
    }
}
/// Stockpile increments apply to improved resource deposits on the owner's turn.
pub fn resource_extraction_bonus(game: &Game, actor: PlayerId, resource: ResourceKind) -> i32 {
    if resource == ResourceKind::Aluminum && golden_dedication(game, actor, Dedication::SkyAndStars)
    {
        2
    } else if resource == ResourceKind::Uranium
        && golden_dedication(game, actor, Dedication::AutomatonWarfare)
    {
        1
    } else {
        0
    }
}

fn dedication_score(
    game: &mut Game,
    actor: PlayerId,
    dedication: Dedication,
    key: MilestoneKey,
    points: i32,
) {
    let georgia = game
        .players
        .get(actor)
        .is_some_and(|p| p.major_civilization() == Some(CivilizationKind::Georgia));
    let Some(e) = game.systems.environment.eras.get_mut(&actor) else {
        return;
    };
    if (matches!(e.age, Age::Normal | Age::Dark) || georgia)
        && e.dedications.contains(&dedication)
        && e.milestones.insert(key.clone())
    {
        award_era_score(game, actor, points, &key.to_string());
    }
}
pub fn research_boosted(game: &mut Game, actor: PlayerId, key: &ResearchKey, civic: bool) {
    let dedication = if civic {
        Dedication::PenBrushVoice
    } else {
        Dedication::FreeInquiry
    };
    dedication_score(
        game,
        actor,
        dedication,
        MilestoneKey::research_boost(*key),
        1,
    );
}

pub(super) fn building_era(rules: &Ruleset, key: BuildingKind) -> Era {
    let Some(d) = rules.buildings.get(key) else {
        return Era::Ancient;
    };
    d.requirements
        .technology
        .as_ref()
        .and_then(|t| rules.technologies.get(&(*t).into()))
        .or_else(|| {
            d.requirements
                .civic
                .as_ref()
                .and_then(|t| rules.civics.get(&(*t).into()))
        })
        .map_or(Era::Ancient, |d| d.era)
}

fn unit_reward_definition<'r>(
    rules: &'r Ruleset,
    kind: UnitKind,
) -> Option<&'r crate::rules::UnitDef> {
    if kind != AUTOMATON_WARFARE_REWARD {
        return None;
    }
    rules.units.get(kind)
}

fn reward_capital(game: &Game, actor: PlayerId) -> Option<PlotId> {
    game.players
        .get(actor)
        .and_then(|p| p.capital)
        .and_then(|id| game.cities.get(id))
        .map(|city| city.plot)
}

fn reward_plot_available(rules: &Ruleset, game: &Game, actor: PlayerId, plot: PlotId) -> bool {
    game.board
        .get(plot)
        .is_some_and(|tile| reward_terrain_allows(actor, tile))
        && !game
            .units
            .iter()
            .any(|(_, u)| u.plot == plot && reward_occupant_blocks(rules, actor, u.owner, u.kind))
}

pub(crate) fn reward_terrain_allows(actor: PlayerId, tile: &Plot) -> bool {
    query::is_passable_land(tile) && tile.owner.is_none_or(|owner| owner == actor)
}

pub(crate) fn reward_occupant_blocks(
    rules: &Ruleset,
    actor: PlayerId,
    owner: PlayerId,
    kind: UnitKind,
) -> bool {
    use crate::rules::UnitClass::{Civilian, Religious, Support};

    owner != actor
        || rules
            .units
            .get(kind)
            .is_some_and(|d| !matches!(d.class, Civilian | Religious | Support))
}

pub(crate) fn reward_family(commands: Vec<Command>) -> Option<crate::action_space::Family> {
    use crate::action_space::{ActionFamily, Availability, Family};

    (!commands.is_empty()).then(|| Family {
        choices: ActionFamily::Environment(commands),
        availability: Availability::Conditional {
            reason: "Reward placement may meet a concealed occupant".into(),
        },
        resolves: vec![],
    })
}

/// The owned capital and disclosed blockers are sufficient to assess a reward attempt.
pub(crate) struct UnitRewardOptions<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
    player: &'a Player,
    capital: PlotId,
    sightings: Option<&'a crate::visibility::intelligence::PlayerEntityKnowledge>,
}

impl<'a> UnitRewardOptions<'a> {
    pub(crate) fn new(
        rules: &'a Ruleset,
        game: &'a Game,
        actor: PlayerId,
        player: &'a Player,
        published_sightings: bool,
    ) -> Option<Self> {
        let rewards = game.systems.environment.pending_unit_rewards.get(&actor)?;
        if !rewards.iter().any(|kind| *kind == AUTOMATON_WARFARE_REWARD) {
            return None;
        }
        unit_reward_definition(rules, AUTOMATON_WARFARE_REWARD)?;
        Some(Self {
            rules,
            game,
            actor,
            player,
            capital: reward_capital(game, actor)?,
            sightings: published_sightings
                .then(|| game.systems.entity_knowledge.for_player(actor))
                .flatten(),
        })
    }

    pub(crate) fn allows(&self, kind: UnitKind, plot: PlotId) -> bool {
        let mut neighbors = [PlotId(0); 6];
        kind == AUTOMATON_WARFARE_REWARD
            && (plot == self.capital
                || self
                    .game
                    .board
                    .neighbors_into(self.capital, &mut neighbors)
                    .contains(&plot))
            && self.disclosed_plot_available(plot)
    }

    pub(crate) fn family(&self) -> Option<crate::action_space::Family> {
        let mut neighbors = [PlotId(0); 6];
        reward_family(
            std::iter::once(self.capital)
                .chain(
                    self.game
                        .board
                        .neighbors_into(self.capital, &mut neighbors)
                        .iter()
                        .copied(),
                )
                .filter(|&plot| self.disclosed_plot_available(plot))
                .map(|plot| Command::ClaimUnitReward {
                    kind: AUTOMATON_WARFARE_REWARD,
                    plot,
                })
                .collect(),
        )
    }

    fn disclosed_plot_available(&self, plot: PlotId) -> bool {
        self.player
            .known_plots
            .get(&plot)
            .is_none_or(|tile| reward_terrain_allows(self.actor, tile))
            && !self.player.units.iter().any(|&id| {
                self.game.units.get(id).is_some_and(|unit| {
                    unit.owner == self.actor
                        && unit.plot == plot
                        && reward_occupant_blocks(self.rules, self.actor, unit.owner, unit.kind)
                })
            })
            && !self.known_foreign_occupant(plot)
    }

    fn known_foreign_occupant(&self, plot: PlotId) -> bool {
        self.player.visible.contains(&plot)
            && match self.sightings {
                Some(sightings) => sightings.current_units_at(plot).next().is_some(),
                None => self.game.units.iter().any(|(id, unit)| {
                    unit.owner != self.actor
                        && unit.plot == plot
                        && crate::visibility::unit_visible(self.rules, self.game, self.actor, id)
                }),
            }
    }
}

pub fn unit_reward_plots(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    kind: UnitKind,
) -> Vec<PlotId> {
    if unit_reward_definition(rules, kind).is_none() {
        return vec![];
    }
    let Some(capital) = reward_capital(game, actor) else {
        return vec![];
    };
    let mut neighbors = [PlotId(0); 6];
    std::iter::once(capital)
        .chain(
            game.board
                .neighbors_into(capital, &mut neighbors)
                .iter()
                .copied(),
        )
        .filter(|&plot| reward_plot_available(rules, game, actor, plot))
        .collect()
}

pub(super) struct UnitRewardClaim<'r> {
    index: usize,
    plot: PlotId,
    definition: &'r crate::rules::UnitDef,
}

impl<'r> UnitRewardClaim<'r> {
    pub(super) fn prepare(
        rules: &'r Ruleset,
        game: &Game,
        actor: PlayerId,
        kind: UnitKind,
        plot: PlotId,
    ) -> Result<Self, String> {
        let index = game
            .systems
            .environment
            .pending_unit_rewards
            .get(&actor)
            .and_then(|rewards| rewards.iter().position(|reward| *reward == kind))
            .ok_or("unit reward is not pending")?;
        let definition =
            unit_reward_definition(rules, kind).ok_or("reward placement is not available")?;
        let capital = reward_capital(game, actor).ok_or("reward placement is not available")?;
        let mut neighbors = [PlotId(0); 6];
        if (plot != capital
            && !game
                .board
                .neighbors_into(capital, &mut neighbors)
                .contains(&plot))
            || !reward_plot_available(rules, game, actor, plot)
        {
            return Err("reward placement is not available".into());
        }
        Ok(Self {
            index,
            plot,
            definition,
        })
    }

    pub(super) fn apply(self, game: &mut Game, actor: PlayerId) -> Vec<String> {
        let kind = game
            .systems
            .environment
            .pending_unit_rewards
            .get_mut(&actor)
            .expect("prepared unit reward must be pending")
            .remove(self.index);
        let event = format!("claimed {kind} reward");
        crate::lifecycle::insert_unit(
            game,
            Unit {
                owner: actor,
                kind,
                plot: self.plot,
                hp: 100,
                movement: crate::MovementPoints::from_whole(self.definition.movement),
                attacks_remaining: 1,
                ..Default::default()
            },
        );
        vec![event]
    }
}
