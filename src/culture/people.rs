//! Public-reference Great People effects. Numerical values use hundredths of yields.
use super::*;
use crate::MovementPoints;
use crate::civilization::{self, ContentKind};
use crate::diplomacy::{SuzerainAbility, has_suzerain_ability};
use crate::model::BuildingKind;
use crate::model::DistrictKind;
use crate::model::ImprovementKind;
use crate::query::{self, OccupancyLayer, construction::GreatPersonPlacement};
use crate::research::{ResearchKey, membership::TechnologyId};
use crate::resources::ResourceBalances;
use crate::{
    modifier::recipient::PlayerModifier, ordinary_content::active_player_policy_modifiers,
};

mod last_prophet;
pub(crate) use last_prophet::check_last_prophet;

pub(super) const PERSON_BASE_MOVEMENT: MovementPoints = MovementPoints::from_quarters(16);
const STANDALONE_PERSON_MAX_HP: i32 = 100;
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum EmpireBonusKind {
    WarWearinessReduction,
    LandHealing,
    CityStateTradeFaith,
    NavalSight,
    NavalOcean,
    NavalStrength,
    NavalRangedProduction,
    SeaPlunder,
    DomesticDistrictGold,
    HappinessYields,
    IndustrialCultureBomb,
    NavalFlanking,
    NavalRaiderProduction,
    TradeStrategicGold,
    DiplomaticVisibility,
    SpaceProduction,
    TradeTourism,
    MilitaryProduction,
    LandFlanking,
    ArtifactTourism,
    CampusTourism,
    IndustrialTourism,
    FreePeoplePoints,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum CityBonusKind {
    ForeignTradeGold,
    ExtraDistricts,
    Appeal,
    Loyalty,
    MediciBankSlots,
    AdjacencyTourism,
    /// Ends when the original City Center is replaced during a transfer.
    AethelflaedLoyalty,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum DistrictBonusKind {
    FaithAdjacencyScience,
    AirSlots,
    RegionalRange,
    RegionalProduction,
    RegionalAmenities,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum PersonEffect {
    Boost {
        technology: TechnologyId,
        complete_if_boosted: bool,
    },
    RandomResearch {
        count: u32,
        first: Era,
        last: Era,
        civic: bool,
        complete: bool,
    },
    Building(BuildingKind),
    BuildingYield {
        building: BuildingKind,
        yields: Yields,
    },
    Yield(Yields),
    AdjacentScience {
        feature: ScienceFeature,
        amount: i32,
    },
    WonderProduction {
        amount: i32,
        early_double: bool,
    },
    TreasuryWonder,
    ProjectProduction(i32),
    Promotion {
        experience_percent: i32,
    },
    Formation(crate::tactics::Formation),
    Spawn {
        unit: crate::model::UnitKind,
        promoted: bool,
        movement: i32,
    },
    NavalMelee,
    ConvertBarbarians,
    Musketmen,
    ExtraDistrict,
    Housing(i32),
    Amenities(i32),
    GovernorTitle,
    Envoys(u32),
    Resource {
        key: ResourceKind,
        copies: i32,
    },
    TileLuxury,
    AnnexTile,
    CityStateEnvoys(u32),
    CityStateSuzerain,
    AbsorbCityState,
    CityBonus {
        key: CityBonusKind,
        value: i32,
    },
    DistrictBonus {
        key: DistrictBonusKind,
        value: i32,
    },
    EmpireBonus {
        key: EmpireBonusKind,
        value: i32,
    },
    ResourcePerTurn {
        key: ResourceKind,
        copies: i32,
    },
    TradeCapacity(u32),
    Reveal(ResourceKind),
    Relic,
    /// Standard-speed recruitment credit in hundredths of a point.
    FreePeoplePoints(i32),
    /// Grant the owner's replacement, if one exists, with XP for its next promotion.
    SpawnWithPromotionExperience(UnitKind),
}

impl PersonEffect {
    pub(super) fn spawn_allowed(
        &self,
        rules: &Ruleset,
        player: &Player,
        tile: Option<&Plot>,
    ) -> bool {
        let unit = match self {
            Self::Spawn { unit, .. } => *unit,
            Self::SpawnWithPromotionExperience(unit) => {
                civilization::replacement_for(rules, player, ContentKind::Unit, *unit)
            }
            _ => return false,
        };
        tile.zip(rules.units.get(unit))
            .is_some_and(|(tile, definition)| {
                tile.feature != Some(Feature::Ice)
                    && definition.domain
                        == if query::is_water(tile) {
                            Domain::Sea
                        } else {
                            Domain::Land
                        }
            })
    }
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub enum ScienceFeature {
    Mountain,
    NaturalWonder,
    Rainforest,
    Artifact,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PeopleState {
    #[serde(default)]
    pub resource_income: BTreeMap<PlayerId, ResourceBalances>,
    #[serde(default)]
    pub revealed_resources: BTreeMap<PlayerId, BTreeSet<ResourceKind>>,
    #[serde(default)]
    pub races: BTreeMap<Class, Race>,
    /// The opening stock draw has run, including for classes with no eligible individual.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stock_timeline_initialized: bool,
    /// Missing on older saves. An initialized empty set has no guarantees left to check.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_prophet_pending: Option<BTreeSet<PlayerId>>,
    /// Assigned starting plots for archaeology and cityless Great Person recruitment.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub starting_plots: BTreeMap<PlayerId, PlotId>,
    #[serde(default)]
    pub pass_discounts: PersonPassDiscounts,
    /// Recurring and one-time earnings since this owner's last Faith settlement.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub points_earned_since_activation: BTreeMap<PlayerId, BTreeMap<Class, i32>>,
    pub empire: BTreeMap<PlayerId, BTreeMap<EmpireBonusKind, i32>>,
    pub cities: BTreeMap<CityId, BTreeMap<CityBonusKind, i32>>,
    pub districts: BTreeMap<DistrictId, BTreeMap<DistrictBonusKind, i32>>,
    pub unit_experience_percent: BTreeMap<UnitId, i32>,
    pub unit_movement: BTreeMap<UnitId, i32>,
    /// Grants that differ from the base allowance, keyed by stable Person index.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub person_movement_start: BTreeMap<u32, MovementPoints>,
    /// Damage carried by live standalone Great People, keyed by stable Person index.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub person_damage: BTreeMap<u32, i32>,
    /// Standalone Great People whose actions blocked their current round's recovery.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub person_recovery_blocked: BTreeSet<u32>,
    /// Waiting activity for live standalone Great People, keyed by stable Person index.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub person_waiting: BTreeMap<u32, PersonWaiting>,
    pub building_yields: BTreeMap<PlayerId, BTreeMap<BuildingKind, Yields>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PersonWaiting {
    Hold,
    Sleep,
}

fn stock_standalone_person(_rules: &Ruleset, person: &Person) -> bool {
    person.charges > 0 && person.on_map().is_some() && person.definition().class != Class::Prophet
}

pub(super) struct PersonWaitPlan {
    person: u32,
    waiting: Option<PersonWaiting>,
}

impl PersonWaitPlan {
    pub(super) fn eligible(rules: &Ruleset, person: &Person) -> bool {
        stock_standalone_person(rules, person)
    }

    pub(super) fn prepare(
        rules: &Ruleset,
        game: &Game,
        actor: PlayerId,
        command: &Command,
    ) -> Result<Self, String> {
        Self::prepare_with_placement(rules, game, actor, command, |entry| {
            crate::unit_orders::hold_placement::person_overstacked(
                rules,
                game,
                entry,
                game.units.iter(),
                |_, _| true,
            )
        })
    }

    pub(super) fn prepare_with_placement(
        rules: &Ruleset,
        game: &Game,
        actor: PlayerId,
        command: &Command,
        overstacked: impl FnOnce(&Person) -> bool,
    ) -> Result<Self, String> {
        living_major(game, actor)?;
        let (person, waiting) = match *command {
            Command::SkipPerson { person } => (person, Some(PersonWaiting::Hold)),
            Command::SleepPerson { person } => (person, Some(PersonWaiting::Sleep)),
            Command::WakePerson { person } => (person, None),
            _ => unreachable!("only standalone Great Person waiting orders are prepared here"),
        };
        let state = &game.systems.culture;
        let entry = state
            .people
            .get(person as usize)
            .filter(|entry| entry.owner == actor && Self::eligible(rules, entry))
            .ok_or("a live owned standalone Great Person is required in the stock ruleset")?;
        match (state.people_effects.person_waiting.get(&person), waiting) {
            (Some(_), Some(_)) => {
                Err("wake the Great Person before issuing another waiting order".into())
            }
            (None, None) => Err("Great Person has no waiting order".into()),
            (None, Some(_)) if overstacked(entry) => {
                Err("an overstacked Great Person cannot use Skip Turn or Sleep".into())
            }
            _ => Ok(Self { person, waiting }),
        }
    }

    pub(super) fn apply(self, game: &mut Game) {
        let waiting = &mut game.systems.culture.people_effects.person_waiting;
        if let Some(activity) = self.waiting {
            waiting.insert(self.person, activity);
        } else {
            waiting.remove(&self.person);
        }
    }
}

pub(super) fn validate_person_disband(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    person: u32,
) -> Result<(), String> {
    living_major(game, actor)?;
    let entry = game
        .systems
        .culture
        .people
        .get(person as usize)
        .filter(|entry| entry.owner == actor && stock_standalone_person(rules, entry))
        .ok_or("a live owned standalone Great Person is required in the stock ruleset")?;
    if !entry
        .on_map()
        .is_some_and(|(plot, _)| game.board.get(plot).is_some())
    {
        return Err("Great Person must be on the map to use Delete Unit".into());
    }
    if standalone_person_hp(game, person) != STANDALONE_PERSON_MAX_HP {
        return Err("Delete Unit requires full health".into());
    }
    Ok(())
}

pub(crate) fn release_person_round_hold(game: &mut Game, owner: PlayerId) {
    let state = &mut game.systems.culture;
    state.people_effects.person_waiting.retain(|&id, activity| {
        *activity != PersonWaiting::Hold
            || state
                .people
                .get(id as usize)
                .is_some_and(|person| person.owner != owner)
    });
}

/// Pass discounts use roster IDs in play and lexical keys in saved games.
#[derive(Clone, Debug, Default)]
pub struct PersonPassDiscounts(BTreeMap<PersonDefId, i32>);

impl PersonPassDiscounts {
    pub fn get(&self, id: PersonDefId) -> Option<&i32> {
        self.0.get(&id)
    }

    pub fn insert(&mut self, id: PersonDefId, discount: i32) -> Option<i32> {
        self.0.insert(id, discount)
    }
}

impl Serialize for PersonPassDiscounts {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0
            .iter()
            .map(|(id, amount)| (id.key(), amount))
            .collect::<BTreeMap<_, _>>()
            .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for PersonPassDiscounts {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        BTreeMap::deserialize(deserializer).map(Self)
    }
}

pub fn empire_bonus(game: &Game, actor: PlayerId, key: EmpireBonusKind) -> i32 {
    game.systems
        .culture
        .people_effects
        .empire
        .get(&actor)
        .and_then(|m| m.get(&key))
        .copied()
        .unwrap_or(0)
}
pub fn city_bonus(game: &Game, city: CityId, key: CityBonusKind) -> i32 {
    let Some(bonuses) = game.systems.culture.people_effects.cities.get(&city) else {
        return 0;
    };
    let amount = bonuses.get(&key).copied().unwrap_or(0);
    if key == CityBonusKind::Loyalty {
        amount.saturating_add(
            bonuses
                .get(&CityBonusKind::AethelflaedLoyalty)
                .copied()
                .unwrap_or(0),
        )
    } else {
        amount
    }
}

pub(crate) fn stock_city_center_replaced(game: &mut Game, city: CityId) {
    let cities = &mut game.systems.culture.people_effects.cities;
    if let Some(bonuses) = cities.get_mut(&city)
        && bonuses.remove(&CityBonusKind::AethelflaedLoyalty).is_some()
        && bonuses.is_empty()
    {
        cities.remove(&city);
    }
}
pub fn district_bonus(game: &Game, district: DistrictId, key: DistrictBonusKind) -> i32 {
    game.systems
        .culture
        .people_effects
        .districts
        .get(&district)
        .and_then(|m| m.get(&key))
        .copied()
        .unwrap_or(0)
}
fn add_empire(game: &mut Game, actor: PlayerId, key: EmpireBonusKind, n: i32) {
    let bonus = game
        .systems
        .culture
        .people_effects
        .empire
        .entry(actor)
        .or_default()
        .entry(key)
        .or_default();
    let previous = *bonus;
    *bonus += n;
    if key == EmpireBonusKind::NavalSight && previous.max(0) != (*bonus).max(0) {
        crate::visibility::naval_sight_changed(game, actor);
    }
}
fn era_cost(era: Era) -> i32 {
    match era {
        Era::Ancient | Era::Classical => 6000,
        Era::Medieval => 12000,
        Era::Renaissance => 24000,
        Era::Industrial => 42000,
        Era::Modern => 66000,
        Era::Atomic => 96000,
        _ => 132000,
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Race {
    pub definition: PersonDefId,
    pub cost: i32,
    pub appearance_era: Era,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reservation: Option<PlayerId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grant_turn: Option<u32>,
}

fn unclaimed_person(game: &Game, id: PersonDefId) -> bool {
    !game.systems.culture.claimed.contains_id(id) && !game.systems.culture.skipped.contains_id(id)
}
pub(super) fn has_passed(game: &Game, actor: PlayerId, id: PersonDefId) -> bool {
    game.systems
        .culture
        .passed
        .get(&actor)
        .is_some_and(|people| people.contains_id(id))
}
pub(super) fn stock_race_base_cost(game: &Game, definition: &PersonDef) -> i32 {
    let mut cost = i64::from(era_cost(definition.era) / 100);
    if game.world.era != game.world.start_era.era() {
        let eras_ahead = (definition.era as i32 - game.world.era as i32).max(0);
        for _ in 0..eras_ahead {
            cost += cost * 30 * i64::from(eras_ahead) / 100;
        }
    }
    let speed = i64::from(crate::environment::speed_percent(game));
    let adjusted_whole = cost * speed / 100;
    (adjusted_whole / 5).min(i64::from(i32::MAX / 500)) as i32 * 500
}

fn active_race_candidate_id(game: &Game, class: Class) -> Option<PersonDefId> {
    let race = game.systems.culture.people_effects.races.get(&class)?;
    let id = race.definition;
    (id.definition().class == class && unclaimed_person(game, id)).then_some(id)
}
#[cfg(test)]
fn active_race_candidate(game: &Game, class: Class) -> Option<&'static PersonDef> {
    active_race_candidate_id(game, class).map(PersonDefId::definition)
}
/// An active candidate can outlast its era.
pub(crate) fn race_is_open(game: &Game, class: Class) -> bool {
    race_candidate_id(game, class).is_some()
}
pub(super) fn race_candidate(game: &Game, class: Class) -> Option<&'static PersonDef> {
    race_candidate_id(game, class).map(PersonDefId::definition)
}
pub(super) fn race_candidate_id(game: &Game, class: Class) -> Option<PersonDefId> {
    active_race_candidate_id(game, class)
}
/// Rules and retained history can permanently exclude a player from a class.
pub(crate) fn eligible_to_earn_person(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    class: Class,
) -> bool {
    game.players.get(actor).is_some_and(|player| {
        crate::civilization::complete::can_earn_person(rules, player, class)
            && (class != Class::Prophet
                || (player.religion.is_none()
                    && crate::civilization::complete::can_found_religion(rules, game, actor)
                    && !has_received_prophet(game, actor)
                    && game.world.religions.len() < crate::religion::religion_limit(game)))
    })
}

pub(super) fn points_convert_to_faith(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    class: Class,
) -> bool {
    !race_is_open(game, class)
        || game.players.get(actor).is_some_and(|player| {
            !crate::civilization::complete::can_earn_person(rules, player, class)
                || (class == Class::Prophet && has_received_prophet(game, actor))
        })
}

pub(super) fn has_received_prophet(game: &Game, actor: PlayerId) -> bool {
    game.systems
        .culture
        .people
        .iter()
        .any(|person| person.owner == actor && person.definition().class == Class::Prophet)
}

/// Draw each class's opening candidate once, in the same order as match setup.
pub fn initialize_people_races(rules: &Ruleset, game: &mut Game) {
    if game
        .systems
        .culture
        .people_effects
        .stock_timeline_initialized
    {
        return;
    }
    let start = game.world.start_era.era();
    for class in Class::ALL {
        draw_stock_candidate(rules, game, class, start);
    }
    game.systems
        .culture
        .people_effects
        .stock_timeline_initialized = true;
}

fn stock_prophet_limit(rules: &Ruleset, game: &Game) -> usize {
    crate::religion::religion_limit(game).min(prophet_belief_capacity(rules))
}

fn prophet_belief_capacity(rules: &Ruleset) -> usize {
    let (followers, other) = crate::religion::beliefs()
        .iter()
        .filter(|belief| rules.beliefs.contains_key(belief.id))
        .fold((0, 0), |(followers, other), belief| {
            if belief.category == crate::religion::Category::Follower {
                (followers + 1, other)
            } else {
                (followers, other + 1)
            }
        });
    followers.min(other)
}

fn stock_prophet_timeline_count(game: &Game) -> usize {
    let standing = active_race_candidate_id(game, Class::Prophet);
    super::roster::roster_ids()
        .filter(|&id| {
            id.definition().class == Class::Prophet
                && (!unclaimed_person(game, id) || standing == Some(id))
        })
        .count()
}

fn draw_stock_candidate(rules: &Ruleset, game: &mut Game, class: Class, first_era: Era) {
    if class == Class::Prophet
        && stock_prophet_timeline_count(game) >= stock_prophet_limit(rules, game)
    {
        return;
    }
    let standing = active_race_candidate_id(game, class);
    let mut available = super::roster::stock_timeline_ids(class).filter(|&id| {
        id.definition().era >= first_era && unclaimed_person(game, id) && standing != Some(id)
    });
    let Some(first) = available.next() else {
        return;
    };
    let mut pool = vec![first];
    let era = first.definition().era;
    pool.extend(available.take_while(|id| id.definition().era == era));
    let index = game.rng.gameplay.below(pool.len() as u32).unwrap() as usize;
    let id = pool[index];
    store_race(game, id, stock_race_base_cost(game, id.definition()));
}

fn replace_stock_candidate(rules: &Ruleset, game: &mut Game, removed: &PersonDef) {
    game.systems
        .culture
        .people_effects
        .races
        .remove(&removed.class);
    draw_stock_candidate(rules, game, removed.class, removed.era.max(game.world.era));
}

fn store_race(game: &mut Game, id: PersonDefId, cost: i32) {
    let race = Race {
        definition: id,
        cost,
        appearance_era: game.world.era,
        reservation: None,
        grant_turn: None,
    };
    game.systems
        .culture
        .people_effects
        .races
        .insert(id.definition().class, race);
}
/// The actor-adjusted points projection. Stock purchases use `RecruitmentQuote`
/// to compare the shared standing price with the player's effective balance.
pub fn recruitment_cost(game: &Game, actor: PlayerId, d: &PersonDef) -> i32 {
    let people = &game.systems.culture.people_effects;
    let cost = people
        .races
        .get(&d.class)
        .filter(|race| race.definition == d.id)
        .map(|r| r.cost)
        .unwrap_or_else(|| stock_race_base_cost(game, d));
    (cost
        - people.pass_discounts.get(d.id).copied().unwrap_or(0)
        - empire_bonus(game, actor, EmpireBonusKind::FreePeoplePoints))
    .saturating_sub(crate::congress::great_person_cost_credit(game, actor))
    .max(0)
}
pub fn remaining_prophets(game: &Game) -> usize {
    let cap = crate::religion::religion_limit(game);
    cap.saturating_sub(
        game.systems
            .culture
            .people
            .iter()
            .filter(|p| p.definition().class == Class::Prophet)
            .count(),
    )
}
pub fn definition_charges(d: &PersonDef) -> u32 {
    if let Ability::Works(works) = &d.ability {
        return works.len() as u32;
    }
    match d.id {
        PersonDefId::MarcusLiciniusCrassus | PersonDefId::JamesOfStGeorge => 3,
        PersonDefId::Imhotep
        | PersonDefId::IsidoreOfMiletus
        | PersonDefId::FilippoBrunelleschi
        | PersonDefId::GustaveEiffel
        | PersonDefId::Dandara
        | PersonDefId::JohnARoebling => 2,
        _ => 1,
    }
}
pub(super) fn on_recruit(game: &mut Game, actor: PlayerId, d: &PersonDef, points_cost: i32) {
    let stock_closed_classes = Some(
        Class::ALL
            .into_iter()
            .filter(|&class| !race_is_open(game, class))
            .collect(),
    );
    crate::engine::emit_game_event(
        game,
        crate::engine::GameEvent::GreatPersonRecruited {
            actor,
            person: d.id,
            class: d.class,
            points_cost,
            stock_closed_classes,
        },
    );
}

pub(crate) fn person_is_admiral(person: &Person) -> bool {
    person.definition().class == Class::Admiral
}
pub(super) fn stock_submerged_coast(game: &Game, plot: PlotId, tile: &Plot) -> bool {
    tile.terrain == Terrain::Coast
        && game
            .systems
            .environment
            .hazards
            .get(&plot)
            .is_some_and(|hazard| hazard.submerged)
}

/// Edge facts shared by current movement and observation-based choices.
#[derive(Clone, Copy)]
pub(super) struct PersonStepSurface {
    admiral: bool,
    embarked: bool,
    bridge: crate::bridges::Step,
    submerged_coast: bool,
}

impl PersonStepSurface {
    pub(super) fn new(
        game: &Game,
        from: PlotId,
        source: Option<&Plot>,
        admiral: bool,
        embarked: bool,
        bridge: crate::bridges::Step,
    ) -> Self {
        Self {
            admiral,
            embarked,
            bridge,
            submerged_coast: !admiral
                && !embarked
                && !bridge.stock()
                && source.is_some_and(|tile| stock_submerged_coast(game, from, tile)),
        }
    }

    fn truth(rules: &Ruleset, game: &Game, person: &Person, from: PlotId, to: PlotId) -> Self {
        Self::new(
            game,
            from,
            game.board.get(from),
            person_is_admiral(person),
            person.embarked(game),
            crate::bridges::step(rules, game, from, to),
        )
    }

    pub(super) fn cost(
        self,
        from: &Plot,
        to: &Plot,
        river: bool,
        facility: bool,
        shore_discount: bool,
    ) -> MovementPoints {
        let city_source = from.city.is_some();
        let city_destination = to.city.is_some();
        let river = river && !city_source && !city_destination;
        let cost = self.surface_cost(from, to, river, facility, shore_discount);
        if city_destination {
            cost.min(MovementPoints::ONE)
        } else {
            cost
        }
    }

    fn surface_cost(
        self,
        from: &Plot,
        to: &Plot,
        river: bool,
        facility: bool,
        shore_discount: bool,
    ) -> MovementPoints {
        if self.admiral {
            return MovementPoints::ONE;
        }
        if self.bridge.stock() {
            return query::movement::golden_gate_route_cost(from, to, self.bridge)
                .unwrap_or_else(|| person_step_cost(from, to, false));
        }
        if self.submerged_coast {
            if query::is_water(to) {
                return MovementPoints::ONE;
            }
            let shore_cost = if facility || shore_discount { 0 } else { 2 };
            return person_step_cost(from, to, false).with_whole_bonus(shore_cost);
        }
        let from_water = query::is_water(from) && self.embarked;
        let deck_edge = self.bridge.directional_connection(self.embarked);
        let to_water = query::is_water(to) && !deck_edge;
        if deck_edge {
            let route = |p: &Plot| {
                if query::is_water(p) {
                    crate::RouteTier::Modern
                } else {
                    p.operational_route()
                }
            };
            return route(from)
                .edge_cost(route(to), river)
                .unwrap_or(MovementPoints::ONE);
        }
        if from_water != to_water {
            return MovementPoints::from_whole(if facility || shore_discount { 1 } else { 3 });
        }
        if from_water || to_water {
            return MovementPoints::ONE;
        }
        person_step_cost(from, to, river)
    }

    fn truth_cost(
        self,
        rules: &Ruleset,
        game: &Game,
        actor: PlayerId,
        from: PlotId,
        to: PlotId,
    ) -> Option<MovementPoints> {
        let (a, b) = game.board.get(from).zip(game.board.get(to))?;
        let shore_discount = game.players.get(actor).is_some_and(|owner| {
            crate::civilization::traits::has(
                rules,
                owner,
                crate::civilization::traits::Trait::Knarr,
            )
        });
        Some(self.cost(
            a,
            b,
            game.board.is_river_crossing(from, to),
            query::movement::embark_facility(game, a) || query::movement::embark_facility(game, b),
            shore_discount,
        ))
    }

    pub(super) fn arrival_embarked(self, to: &Plot) -> bool {
        !self.admiral
            && self
                .bridge
                .land_arrives_embarked(self.embarked, query::is_water(to))
    }

    pub(super) fn terrain_allowed(
        self,
        game: &Game,
        actor: PlayerId,
        player: &Player,
        tile: &Plot,
    ) -> bool {
        if tile.terrain == Terrain::Mountain || tile.feature == Some(Feature::Ice) {
            return false;
        }
        if self.admiral {
            return person_terrain_access(game, actor, player, true, tile);
        }
        if !query::is_water(tile) {
            let can_embark = player
                .technologies
                .contains(&crate::research::membership::TechnologyId::Shipbuilding);
            return (!self.submerged_coast || can_embark)
                && self.bridge.dry_exit_allowed(can_embark, self.embarked);
        }
        self.bridge.directional_connection(self.embarked)
            || self.bridge.water_approach_to_stock()
            || person_terrain_access(game, actor, player, false, tile)
    }

    pub(super) fn cliff_surfaces(self, from: Option<&Plot>, to: &Plot) -> (bool, bool) {
        if self.bridge.stock() || self.submerged_coast {
            self.bridge.cliff_surfaces(
                self.embarked,
                from.is_some_and(query::is_water),
                query::is_water(to),
            )
        } else {
            (self.embarked, self.arrival_embarked(to))
        }
    }

    pub(super) fn can_step(
        self,
        to: &Plot,
        movement: MovementPoints,
        allowance: Option<&MovementPoints>,
        cost: MovementPoints,
    ) -> bool {
        let transition = !self.admiral
            && !self.bridge.stock()
            && !self.submerged_coast
            && self.embarked != self.arrival_embarked(to);
        (transition && !movement.is_empty())
            || movement.can_step(cost, allowance.copied().unwrap_or(PERSON_BASE_MOVEMENT))
    }
}

pub fn person_move_cost(
    rules: &Ruleset,
    game: &Game,
    index: u32,
    to: PlotId,
) -> crate::MovementPoints {
    let invalid = crate::MovementPoints::from_whole(i32::MAX);
    let Some(p) = game.systems.culture.people.get(index as usize) else {
        return invalid;
    };
    let Some((from, _)) = p.position(game) else {
        return invalid;
    };
    PersonStepSurface::truth(rules, game, p, from, to)
        .truth_cost(rules, game, p.owner, from, to)
        .unwrap_or(invalid)
}
/// Traversal retains deck versus underpass identity; teleportation is separate.
pub fn move_person_step(
    rules: &Ruleset,
    game: &mut Game,
    index: u32,
    to: PlotId,
    movement: crate::MovementPoints,
) {
    let p = &game.systems.culture.people[index as usize];
    let (from, _) = p.position(game).expect("mobile person");
    let surface = PersonStepSurface::truth(rules, game, p, from, to);
    let embarked = game
        .board
        .get(to)
        .is_some_and(|tile| surface.arrival_embarked(tile));
    move_person_on_surface(game, index, to, movement, embarked);
}

fn unit_blocks_person_destination(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    to: PlotId,
    surface: Option<bool>,
    visible_only: bool,
) -> bool {
    game.units.iter().any(|(id, unit)| {
        unit.plot == to
            && query::great_person_slot_blocks_unit(
                rules,
                unit.kind,
                unit.embarked,
                unit.owner == actor,
                surface,
            )
            && (!visible_only || crate::visibility::unit_visible(rules, game, actor, id))
    })
}

/// A visible step whose destination surface and remaining movement are fixed at admission.
pub(crate) struct PersonMove {
    actor: PlayerId,
    person: u32,
    to: PlotId,
    remaining: MovementPoints,
    embarked: bool,
    bridge_surface: Option<bool>,
}

impl PersonMove {
    pub(crate) fn prepare(
        rules: &Ruleset,
        game: &Game,
        actor: PlayerId,
        person: u32,
        to: PlotId,
    ) -> Result<Self, String> {
        let player = living_major(game, actor)?;
        Self::visible_step(rules, game, actor, player, person, to)
            .ok_or_else(|| COMMAND_PREREQUISITES.into())
    }

    fn visible_step(
        rules: &Ruleset,
        game: &Game,
        actor: PlayerId,
        player: &Player,
        person: u32,
        to: PlotId,
    ) -> Option<Self> {
        let state = &game.systems.culture;
        let p = state.people.get(person as usize)?;
        let (from, movement) = p.on_map()?;
        if p.owner != actor
            || p.charges == 0
            || movement.is_empty()
            || !player.visible.contains(&to)
            || !game.board.neighbors(from).contains(&to)
        {
            return None;
        }
        let tile = game.board.get(to)?;
        let step = PersonStepSurface::truth(rules, game, p, from, to);
        let embarked = step.arrival_embarked(tile);
        if step.admiral {
            if !crate::canals::naval_edge(rules, game, from, to)
                || (!query::is_water(tile)
                    && tile.city.is_none()
                    && !crate::canals::naval_passage(rules, game, to))
            {
                return None;
            }
        } else {
            let before = game.board.get(from);
            let (from_sea, to_sea) = step.cliff_surfaces(before, tile);
            if step.bridge.stock() {
                if game.board.has_cliff(from, to)
                    && crate::cliffs::shore_blocked(
                        game,
                        actor,
                        (from, to),
                        (before, Some(tile)),
                        step.bridge,
                        step.embarked,
                    )
                {
                    return None;
                }
            } else if crate::cliffs::surface_blocked(game, actor, from, to, from_sea, to_sea) {
                return None;
            }
        }
        if !step.terrain_allowed(game, actor, player, tile)
            || !tile.owner.is_none_or(|owner| {
                owner == actor
                    || matches!(
                        p.definition,
                        PersonDefId::MatthewPerry | PersonDefId::ZhouDaguan
                    )
                    || crate::diplomacy::has_open_borders(rules, game, owner, actor)
                    || crate::systems::is_at_war(game, actor, owner)
            })
        {
            return None;
        }
        let bridge_surface =
            crate::bridges::deck(rules, game, to).then_some(!step.admiral && !embarked);
        if query::great_person_occupants(game, |plot| plot == to)
            .any(|other| other.blocks(OccupancyLayer::Civilian, actor, bridge_surface))
            || unit_blocks_person_destination(rules, game, actor, to, bridge_surface, true)
        {
            return None;
        }
        let cost = step.truth_cost(rules, game, actor, from, to)?;
        if !step.can_step(
            tile,
            movement,
            state.people_effects.person_movement_start.get(&person),
            cost,
        ) {
            return None;
        }
        let budget = if step.submerged_coast && embarked {
            // Embarkation caps the existing budget using the destination's territory.
            let allowances = PersonMovementAllowances::new(rules, game, actor);
            movement.min(allowances.at_plot(rules, game, p, to, true))
        } else {
            movement
        };
        Some(Self {
            actor,
            person,
            to,
            remaining: budget.spend(cost),
            embarked,
            bridge_surface,
        })
    }

    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        let Self {
            actor,
            person,
            to,
            remaining,
            embarked,
            bridge_surface,
        } = self;
        // A concealed unit can stop the committed step without changing admission.
        if unit_blocks_person_destination(rules, game, actor, to, bridge_surface, false) {
            let PersonLocation::OnMap { movement, .. } =
                &mut game.systems.culture.people[person as usize].location
            else {
                unreachable!("prepared standalone Great Person");
            };
            *movement = MovementPoints::ZERO;
            block_person_recovery(game, person);
            return vec!["great person movement blocked".into()];
        }
        game.systems
            .culture
            .people_effects
            .person_waiting
            .remove(&person);
        move_person_on_surface(game, person, to, remaining, embarked);
        complete_action(rules, game)
    }
}

/// Forced loss of a land surface follows the existing bridge unit evacuation profile.
pub(crate) fn embark_people_at(game: &mut Game, plot: PlotId) {
    set_land_person_embarkation(game, plot, true);
}

pub(crate) fn clear_land_person_embarkation(game: &mut Game, plot: PlotId) {
    set_land_person_embarkation(game, plot, false);
}

fn set_land_person_embarkation(game: &mut Game, plot: PlotId, value: bool) {
    for person in &mut game.systems.culture.people {
        if !person_is_admiral(person)
            && let PersonLocation::OnMap {
                plot: at, embarked, ..
            } = &mut person.location
            && *at == plot
        {
            *embarked = value;
        }
    }
}

pub fn can_move(rules: &Ruleset, game: &Game, actor: PlayerId, person: u32, to: PlotId) -> bool {
    game.players.get(actor).is_some_and(|player| {
        PersonMove::visible_step(rules, game, actor, player, person, to).is_some()
    })
}
fn target_plot(game: &Game, t: &Target) -> Option<PlotId> {
    match t {
        Target::City(c) | Target::Slot(Slot { city: c, .. }) => game.cities.get(*c).map(|c| c.plot),
        Target::Unit(u) => game.units.get(*u).map(|u| u.plot),
        Target::Plot(p) => Some(*p),
        Target::District(d) => game.districts.get(*d).map(|d| d.plot),
    }
}
fn target_city(game: &Game, t: &Target) -> Option<CityId> {
    match t {
        Target::City(c) | Target::Slot(Slot { city: c, .. }) => Some(*c),
        Target::District(d) => game.districts.get(*d).map(|d| d.city),
        Target::Plot(p) => game
            .cities
            .iter()
            .find(|(_, c)| c.territory.contains(p))
            .map(|(id, _)| id),
        _ => None,
    }
}
/// The target's first operational district, of `kind` when one is named.
fn target_district(
    rules: &Ruleset,
    game: &Game,
    t: &Target,
    kind: Option<DistrictKind>,
) -> Option<DistrictId> {
    let matches = |d: &District| {
        crate::production::district_operational(d)
            && kind.is_none_or(|kind| civilization::is_district(rules, d.kind, kind))
    };
    if let Target::District(d) = t {
        return game.districts.get(*d).filter(|d| matches(d)).map(|_| *d);
    }
    target_city(game, t)
        .and_then(|c| game.cities.get(c))
        .and_then(|c| {
            c.districts
                .iter()
                .copied()
                .find(|id| game.districts.get(*id).is_some_and(matches))
        })
}
fn citystate(game: &Game, t: &Target) -> Option<PlayerId> {
    target_city(game, t)
        .and_then(|c| game.cities.get(c))
        .map(|c| c.owner)
        .filter(|p| {
            game.players
                .get(*p)
                .is_some_and(|p| p.kind == PlayerKind::CityState)
        })
}
/// Bounded owner-safe facts for the district physically underneath a person.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ActivationSiteContext {
    pub district: DistrictId,
    pub city: CityId,
    pub owner: PlayerId,
    pub plot: PlotId,
    pub family: DistrictKind,
    pub operational: bool,
    /// An owned tile and city with the listed district or the actor's replacement.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub owned_stock_or_replacement: bool,
    pub friendly_foreign: bool,
    /// Owned inventory only; foreign inventories are never observed here.
    pub artifacts: usize,
}
pub(super) fn activation_site_context(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    plot: PlotId,
) -> Option<ActivationSiteContext> {
    let tile = game.board.get(plot)?;
    let district = tile.district?;
    let d = game.districts.get(district).filter(|d| d.plot == plot)?;
    let owner = game.cities.get(d.city)?.owner;
    let family = civilization::infrastructure::district_root(rules, d.kind).ok()?;
    let relation = crate::territory::from_game(game, actor, Some(owner));
    let explicit_borders = crate::diplomacy::has_explicit_open_borders(game, owner, actor);
    Some(ActivationSiteContext {
        district,
        city: d.city,
        owner,
        plot,
        family,
        operational: crate::production::district_operational(d),
        owned_stock_or_replacement: matches!(
            family,
            DistrictKind::Harbor | DistrictKind::CityCenter
        ) && owner == actor
            && tile.owner == Some(actor)
            && (d.kind == family
                || game.players.get(actor).is_some_and(|player| {
                    d.kind == civilization::district_for(rules, player, family)
                })),
        friendly_foreign: owner != actor
            && relation != crate::territory::Territory::Hostile
            && (relation == crate::territory::Territory::Friendly || explicit_borders),
        artifacts: if owner == actor {
            city_artifacts(game, actor, d.city)
        } else {
            0
        },
    })
}
fn city_artifacts(game: &Game, actor: PlayerId, city: CityId) -> usize {
    if !owned(game, actor, city) {
        return 0;
    }
    let available_slots = slots(game, city);
    game.systems
        .culture
        .works
        .iter()
        .enumerate()
        .filter(|(index, work)| {
            work.location.city() == Some(city)
                && work.kind == WorkKind::Artifact
                && !game
                    .systems
                    .culture
                    .destroyed_works
                    .contains(&(*index as u32))
                && work
                    .location
                    .slot()
                    .is_some_and(|slot| available_slots.contains(slot) && accepts(slot, work.kind))
        })
        .count()
}
/// Shared by authoritative preflight and observation-only enumeration.
pub(super) fn contextual_site_allows(
    requirement: ActivationSite,
    actor: PlayerId,
    current: PlotId,
    target: &Target,
    site: Option<&ActivationSiteContext>,
) -> bool {
    let Some(site) = site else {
        return false;
    };
    if site.plot != current || !site.operational {
        return false;
    }
    let same_site = match target {
        Target::Plot(p) => *p == site.plot,
        Target::District(d) => *d == site.district,
        Target::City(c) => *c == site.city,
        _ => false,
    };
    same_site
        && match requirement {
            ActivationSite::FriendlyForeignCampus => {
                site.owner != actor && site.family == DistrictKind::Campus && site.friendly_foreign
            }
            ActivationSite::OwnedTheaterWithArtifacts => {
                site.owner == actor
                    && site.family == DistrictKind::TheaterSquare
                    && site.artifacts > 0
            }
            ActivationSite::OwnedHarbor => {
                site.owned_stock_or_replacement && site.family == DistrictKind::Harbor
            }
            ActivationSite::OwnedCityCenter => {
                site.owned_stock_or_replacement && site.family == DistrictKind::CityCenter
            }
            ActivationSite::Ordinary => false,
        }
}

pub fn required_district(d: &PersonDef) -> Option<DistrictKind> {
    match d.id {
        PersonDefId::JosephPaxton => return Some(DistrictKind::EntertainmentComplex),
        PersonDefId::HoratioNelson => return Some(DistrictKind::Harbor),
        PersonDefId::CarlSagan | PersonDefId::StephanieKwolek => {
            return Some(DistrictKind::Spaceport);
        }
        _ => {}
    }
    match d.class {
        Class::Scientist => match d.id {
            PersonDefId::HildegardOfBingen => Some(DistrictKind::HolySite),
            PersonDefId::GalileoGalilei
            | PersonDefId::CharlesDarwin
            | PersonDefId::JanakiAmmal
            | PersonDefId::MaryLeakey
            | PersonDefId::MargaretMead
            | PersonDefId::AbuAlQasimAlZahrawi => None,
            _ => Some(DistrictKind::Campus),
        },
        Class::Engineer => match d.id {
            PersonDefId::LeonardoDaVinci
            | PersonDefId::JamesWatt
            | PersonDefId::MimarSinan
            | PersonDefId::NikolaTesla => Some(DistrictKind::IndustrialZone),
            PersonDefId::RobertGoddard
            | PersonDefId::SergeiKorolev
            | PersonDefId::WernherVonBraun => Some(DistrictKind::Spaceport),
            _ => None,
        },
        Class::Merchant => match d.id {
            PersonDefId::Colaeus
            | PersonDefId::MarcusLiciniusCrassus
            | PersonDefId::ZhouDaguan
            | PersonDefId::StamfordRaffles => None,
            _ => Some(DistrictKind::CommercialHub),
        },
        _ => None,
    }
}
/// Single-use activation prepared against the current game.
pub(crate) struct PersonActivation {
    actor: PlayerId,
    person: u32,
    origin: PlotId,
    claim: Option<(CityId, u32)>,
    ability: PreparedAbility,
}

enum PreparedAbility {
    Work {
        definition: &'static PersonDef,
        work: &'static (String, WorkKind),
        slot: Slot,
    },
    Effects(EffectActivation),
}

struct EffectActivation {
    definition: &'static PersonDef,
    target: Target,
    plot: PlotId,
    city: Option<CityId>,
    site_artifacts: Option<usize>,
    effects: &'static [PersonEffect],
}

impl PersonActivation {
    pub(crate) fn prepare(
        rules: &Ruleset,
        game: &Game,
        actor: PlayerId,
        person: u32,
        target: &Target,
    ) -> Result<Self, String> {
        living_major(game, actor)?;
        let ready = game
            .systems
            .culture
            .people
            .get(person as usize)
            .filter(|p| p.owner == actor && p.charges > 0)
            .ok_or(COMMAND_PREREQUISITES)?;
        let (origin, _) = ready
            .on_map()
            .filter(|(_, movement)| !movement.is_empty())
            .ok_or(COMMAND_PREREQUISITES)?;
        let definition = ready.definition();

        let site = if definition.activation_site == ActivationSite::Ordinary {
            None
        } else {
            Some(
                activation_site_context(rules, game, actor, origin)
                    .filter(|site| {
                        contextual_site_allows(
                            definition.activation_site,
                            actor,
                            origin,
                            target,
                            Some(site),
                        )
                    })
                    .ok_or(COMMAND_PREREQUISITES)?,
            )
        };
        let plot = if let Some(site) = &site {
            site.plot
        } else {
            let plot =
                activation_plot(rules, game, definition, target).ok_or(COMMAND_PREREQUISITES)?;
            let allowed_distance = u32::from(matches!(target, Target::Unit(_)));
            if !game
                .board
                .distance(origin, plot)
                .is_some_and(|n| n <= allowed_distance)
            {
                return Err(COMMAND_PREREQUISITES.into());
            }
            plot
        };
        let ability = match &definition.ability {
            Ability::Works(works) => {
                let Target::Slot(slot) = target else {
                    return Err(COMMAND_PREREQUISITES.into());
                };
                let work = works
                    .get(ready.activations as usize)
                    .filter(|(_, kind)| slot_valid(game, actor, slot, *kind) && free(game, slot))
                    .ok_or(COMMAND_PREREQUISITES)?;
                PreparedAbility::Work {
                    definition,
                    work,
                    slot: slot.clone(),
                }
            }
            Ability::Effects(effects) if !effects.is_empty() => {
                let city = site
                    .as_ref()
                    .map(|site| site.city)
                    .or_else(|| target_city(game, target));
                let activation = EffectActivation {
                    definition,
                    target: target.clone(),
                    plot,
                    city,
                    site_artifacts: site.as_ref().map(|site| site.artifacts),
                    effects,
                };
                if site.is_none() && !activation.ordinary_allowed(rules, game, actor, definition) {
                    return Err(COMMAND_PREREQUISITES.into());
                }
                PreparedAbility::Effects(activation)
            }
            _ => return Err(COMMAND_PREREQUISITES.into()),
        };
        Ok(Self {
            actor,
            person,
            origin,
            claim: person_expenditure_city(rules, game, actor, origin),
            ability,
        })
    }

    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        let Self {
            actor,
            person,
            origin,
            claim,
            ability,
        } = self;
        match ability {
            PreparedAbility::Work {
                definition,
                work: (name, kind),
                slot,
            } => {
                let work = game.systems.culture.works.len() as u32;
                game.systems
                    .culture
                    .work_created_turn
                    .insert(work, game.turn);
                game.systems.culture.works.push(Work {
                    name: name.clone(),
                    kind: *kind,
                    creator: definition.id.key().into(),
                    era: definition.era,
                    origin: actor,
                    location: slot.into(),
                });
            }
            PreparedAbility::Effects(activation) => activation.apply(rules, game, actor),
        }
        crate::diplomacy::on_great_person_activated(rules, game, actor, origin);
        if let PersonLocation::OnMap { movement, .. } =
            &mut game.systems.culture.people[person as usize].location
        {
            *movement = crate::MovementPoints::ZERO;
        }
        spend_person_charge(rules, game, person, claim);
        complete_action(rules, game)
    }
}

impl EffectActivation {
    fn ordinary_allowed(
        &self,
        rules: &Ruleset,
        game: &Game,
        actor: PlayerId,
        d: &PersonDef,
    ) -> bool {
        let target = &self.target;
        let Self {
            plot,
            city,
            effects,
            ..
        } = *self;
        if let Some(kind) = required_district(d)
            && !target_district(rules, game, target, Some(kind))
                .and_then(|i| game.districts.get(i))
                .is_some_and(|x| {
                    crate::production::district_operational(x) && owned(game, actor, x.city)
                })
        {
            return false;
        }
        if effects
            .iter()
            .any(|e| matches!(e, PersonEffect::Promotion { .. }))
            && !matches!(target,Target::Unit(id) if game.units.get(*id).is_some_and(|u|!crate::tactics::promotion_choices(rules,u).is_empty()))
        {
            return false;
        }
        let mut pending_grants = Vec::new();
        effects.iter().all(|e|match e{
            PersonEffect::Promotion{..}=>matches!(target,Target::Unit(id) if game.units.get(*id).is_some_and(|u|u.owner==actor&&rules.units.get(u.kind).is_some_and(|u|u.melee>0&&u.domain==if d.class==Class::Admiral {Domain::Sea}else{Domain::Land}))),
            PersonEffect::Formation(n)=>matches!(target,Target::Unit(id) if game.units.get(*id).is_some_and(|u|u.owner==actor&&crate::tactics::formation(game,*id)<n.size()&&rules.units.get(u.kind).is_some_and(|u|u.melee>0&&u.class!=UnitClass::GiantDeathRobot&&u.domain==if d.class==Class::Admiral{Domain::Sea}else{Domain::Land}))),
            PersonEffect::WonderProduction{..}|PersonEffect::TreasuryWonder=>city.and_then(|c|game.cities.get(c)).is_some_and(|c|c.owner==actor&&matches!(c.production,Some(Production::Wonder{..}))),
            PersonEffect::ProjectProduction(_)=>city.and_then(|c|game.cities.get(c)).is_some_and(|c|c.owner==actor&&matches!(&c.production,Some(Production::Project(k)) if space_project(*k))),
            PersonEffect::CityStateEnvoys(_)|PersonEffect::CityStateSuzerain=>citystate(game,target).is_some(),
            PersonEffect::AbsorbCityState => citystate(game, target).is_some_and(|owner|
                game.players.get(owner).is_some_and(|p| p.cities.iter().all(|city|
                    crate::captured_infrastructure::prepare(rules, game, *city, actor).is_ok()))),
            PersonEffect::AnnexTile=>matches!(target,Target::Plot(id) if game.board.get(*id).is_some_and(|t|t.owner.is_none()&&t.city.is_none()&&t.district.is_none())&&game.players.get(actor).is_some_and(|p|p.cities.iter().any(|c|game.cities.get(*c).is_some_and(|c|game.board.distance(c.plot,*id).is_some_and(|n|n<=3))))),
            PersonEffect::TileLuxury=>game.board.get(plot).and_then(|t|t.resource).and_then(|r|rules.resources.get(r)).is_some_and(|r|r.class==ResourceClass::Luxury),
            PersonEffect::Building(base) => {
                let key = civilization::building_for(
                    rules,
                    game.players.get(actor).unwrap(),
                    *base,
                );
                let Some(city) = city.filter(|city| owned(game, actor, *city)) else {
                    return false;
                };
                if !rules.buildings.get(key).is_some_and(|definition| {
                    target_district(rules, game, target, Some(definition.district)).is_some()
                }) {
                    return false;
                }
                match crate::engine::prepare_building_grant(rules, game, city, key, &pending_grants) {
                    Ok(Some(plot)) => pending_grants.push((plot, key)),
                    Ok(None) => (),
                    Err(_) => return false,
                }
                true
            }
            PersonEffect::Spawn { .. } | PersonEffect::SpawnWithPromotionExperience(_) =>
                e.spawn_allowed(rules, game.players.get(actor).unwrap(), game.board.get(plot)),
            PersonEffect::NavalMelee=>game.board.get(plot).is_some_and(query::is_navigable_water)&&naval_melee_gift(rules, game.players.get(actor).unwrap()).is_some(),
            PersonEffect::Musketmen => {
                city.and_then(|id| game.cities.get(id)).is_some()
                    && rules.units.contains_key(UnitKind::Musketman)
            }
            PersonEffect::Relic=>game.systems.culture.works.iter().filter(|w|w.kind==WorkKind::Relic).count()<24&&matches!(target,Target::Slot(s) if slot_valid(game,actor,s,WorkKind::Relic)&&free(game,s)),
            PersonEffect::Housing(_)|PersonEffect::Amenities(_)|PersonEffect::ExtraDistrict|PersonEffect::CityBonus{..}=>city.is_some_and(|c|owned(game,actor,c)),
            PersonEffect::DistrictBonus{..}=>target_district(rules,game,target,None).is_some_and(|i|game.districts.get(i).is_some_and(|d|owned(game,actor,d.city))),
            _=>true,
        })
    }
}
fn grant_yields(rules: &Ruleset, game: &mut Game, actor: PlayerId, y: Yields) {
    let p = game.players.get_mut(actor).unwrap();
    p.add_generated_gold(y.gold);
    p.add_generated_faith(y.faith);
    crate::research::credit_yields(rules, game, actor, y.science, y.culture);
}
/// This simulator retains era-based gift progression: public Hanno descriptions
/// establish the class and movement grant, but not progression or tie breaking.
/// This is a free grant, so ordinary research and resource payment checks do not
/// apply. Installed civilization replacements still constrain the unit identity.
fn naval_melee_gift(rules: &Ruleset, player: &Player) -> Option<UnitKind> {
    rules
        .units
        .iter()
        .filter(|(key, unit)| {
            unit.class == UnitClass::NavalMelee
                && unit.domain == Domain::Sea
                && unit.era <= player.era
                && crate::civilization::content_available(
                    rules,
                    player,
                    crate::civilization::ContentKind::Unit,
                    *key,
                )
        })
        // BTreeMap key order explicitly resolves equal-era candidates; no RNG.
        .max_by_key(|(key, unit)| (unit.era, *key))
        .map(|(key, _)| key)
}
enum GrantPromotion {
    None,
    Free,
    Experience,
}

fn spawn(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    plot: PlotId,
    key: UnitKind,
    promotion: GrantPromotion,
    movement: i32,
) {
    let id = crate::engine::create_unit(rules, game, actor, key, plot);
    let u = game.units.get_mut(id).unwrap();
    u.reset_movement(u.movement.with_whole_bonus(movement));
    match promotion {
        GrantPromotion::None => (),
        GrantPromotion::Free => crate::tactics::grant_free_promotion(rules, game, id, 1)
            .expect("promotable granted military unit"),
        GrantPromotion::Experience => {
            crate::tactics::award_experience_to_next_promotion(rules, game, id);
        }
    }
    if movement != 0 {
        game.systems
            .culture
            .people_effects
            .unit_movement
            .insert(id, movement);
    }
    {
        crate::tactics::on_unit_created(rules, game, id);
    }
}
fn boost(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    key: ResearchKey,
    civic: bool,
    complete: bool,
) {
    if complete {
        crate::engine::grant_research(rules, game, actor, &key, civic)
            .expect("public GP research key");
        return;
    }
    crate::research::grant_boost(
        rules,
        game,
        actor,
        &key,
        crate::research::ResearchKind::from_civic(civic),
    )
    .expect("public GP boost key");
}

impl EffectActivation {
    fn apply(self, rules: &Ruleset, game: &mut Game, actor: PlayerId) {
        let Self {
            definition,
            target,
            plot,
            city,
            site_artifacts,
            effects,
        } = self;
        let mut production_credited = false;
        for effect in effects.iter().cloned() {
            match effect {
                PersonEffect::Boost {
                    technology,
                    complete_if_boosted,
                } => {
                    let complete = complete_if_boosted
                        && game
                            .players
                            .get(actor)
                            .unwrap()
                            .boosted_techs
                            .contains(&technology);
                    boost(rules, game, actor, technology.into(), false, complete);
                }
                PersonEffect::RandomResearch {
                    count,
                    first,
                    last,
                    civic,
                    complete,
                } => {
                    let p = game.players.get(actor).unwrap();
                    let kind = crate::research::ResearchKind::from_civic(civic);
                    let mut eligible: Vec<_> = kind
                        .definitions(rules)
                        .iter()
                        .filter(|(k, d)| {
                            d.era >= first
                                && d.era <= last
                                && if complete {
                                    !kind.completed(p, k)
                                        && d.prerequisites.iter().all(|k| kind.completed(p, k))
                                } else {
                                    kind.can_receive_boost(p, k)
                                }
                        })
                        .map(|(k, _)| k.clone())
                        .collect();
                    for _ in 0..count {
                        let Some(i) = game.rng.gameplay.below(eligible.len() as u32) else {
                            break;
                        };
                        let key = eligible.remove(i as usize);
                        boost(rules, game, actor, key, civic, complete);
                    }
                }
                PersonEffect::Building(key) => {
                    let key = crate::civilization::building_for(
                        rules,
                        game.players.get(actor).unwrap(),
                        key,
                    );
                    crate::engine::grant_building(rules, game, city.unwrap(), key)
                        .expect("validated free building grant");
                }
                PersonEffect::BuildingYield { building, yields } => {
                    *game
                        .systems
                        .culture
                        .people_effects
                        .building_yields
                        .entry(actor)
                        .or_default()
                        .entry(building)
                        .or_default() += yields
                }
                PersonEffect::Yield(y) => grant_yields(rules, game, actor, y),
                PersonEffect::AdjacentScience { feature, amount } => {
                    let count = match feature {
                        ScienceFeature::Artifact => site_artifacts
                            .unwrap_or_else(|| city.map_or(0, |c| city_artifacts(game, actor, c))),
                        _ => game
                            .board
                            .neighbors(plot)
                            .into_iter()
                            .chain(std::iter::once(plot))
                            .filter(|id| {
                                game.board.get(*id).is_some_and(|t| match feature {
                                    ScienceFeature::Mountain => {
                                        *id != plot && t.terrain == Terrain::Mountain
                                    }
                                    ScienceFeature::NaturalWonder => {
                                        crate::geography::natural_wonder_at(game, *id).is_some()
                                    }
                                    ScienceFeature::Rainforest => {
                                        t.feature == Some(Feature::Rainforest)
                                    }
                                    _ => false,
                                })
                            })
                            .count(),
                    };
                    grant_yields(
                        rules,
                        game,
                        actor,
                        Yields {
                            science: amount * count as i32,
                            ..Yields::ZERO
                        },
                    );
                }
                PersonEffect::WonderProduction {
                    amount,
                    early_double,
                } => {
                    production_credited = true;
                    let c = city.unwrap();
                    let double=early_double&&game.cities.get(c).and_then(|c|c.production.as_ref()).is_some_and(|p|matches!(p,Production::Wonder{kind,..} if rules.wonders.get(*kind).is_some_and(|w|w.requirements.technology.as_ref().and_then(|k|rules.technologies.get(&(*k).into())).is_none_or(|d|d.era<=Era::Classical)&&w.requirements.civic.as_ref().and_then(|k|rules.civics.get(&(*k).into())).is_none_or(|d|d.era<=Era::Classical))));
                    crate::production::add_great_person(
                        rules,
                        game,
                        c,
                        amount * if double { 2 } else { 1 },
                    )
                    .expect("validated wonder commitment");
                }
                PersonEffect::TreasuryWonder => {
                    production_credited = true;
                    let c = city.unwrap();
                    let max = game.players.get(actor).unwrap().gold.cents() / 2;
                    let remaining = game
                        .cities
                        .get(c)
                        .and_then(|city| city.production.as_ref())
                        .filter(|item| matches!(item, Production::Wonder { .. }))
                        .and_then(|item| {
                            crate::query::production_cost_in_city(rules, game, c, item)
                        })
                        .map_or(0, |cost| {
                            (cost - crate::production::progress(game, c)).max(0)
                        });
                    let n = max.min(remaining);
                    game.players.get_mut(actor).unwrap().gold.spend_cents(2 * n);
                    crate::production::add(rules, game, c, n).expect("validated wonder commitment");
                }
                PersonEffect::ProjectProduction(n) => {
                    production_credited = true;
                    crate::production::add_great_person(rules, game, city.unwrap(), n)
                        .expect("validated project commitment");
                }
                PersonEffect::Promotion { experience_percent } => {
                    let Target::Unit(id) = target else {
                        unreachable!()
                    };
                    crate::tactics::grant_free_promotion(rules, game, id, 1)
                        .expect("validated GP promotion");
                    use PermanentUnitAbility::*;
                    let ability = match definition.id {
                        PersonDefId::Himerios => Some(HimeriosExperience),
                        PersonDefId::Timur => Some(TimurExperience),
                        PersonDefId::LaskarinaBouboulina => Some(LaskarinaBouboulinaExperience),
                        PersonDefId::JohnMonash => Some(JohnMonashExperience),
                        PersonDefId::SergeyGorshkov => Some(SergeyGorshkovExperience),
                        PersonDefId::ClancyFernando => Some(ClancyFernandoExperience),
                        PersonDefId::VijayaWimalaratne => Some(VijayaWimalaratneExperience),
                        _ => None,
                    };
                    if let Some(ability) = ability {
                        game.units
                            .get_mut(id)
                            .unwrap()
                            .permanent_abilities
                            .entry(ability)
                            .or_insert(experience_percent);
                    } else if experience_percent != 0 {
                        *game
                            .systems
                            .culture
                            .people_effects
                            .unit_experience_percent
                            .entry(id)
                            .or_default() += experience_percent;
                    }
                }
                PersonEffect::Formation(n) => {
                    let Target::Unit(id) = target else {
                        unreachable!()
                    };
                    crate::tactics::grant_formation(rules, game, id, n)
                        .expect("validated GP formation");
                }
                PersonEffect::Spawn {
                    unit,
                    promoted,
                    movement,
                } => {
                    let promotion = if promoted {
                        GrantPromotion::Free
                    } else {
                        GrantPromotion::None
                    };
                    spawn(rules, game, actor, plot, unit, promotion, movement);
                }
                PersonEffect::SpawnWithPromotionExperience(unit) => {
                    let key = civilization::replacement_for(
                        rules,
                        game.players.get(actor).unwrap(),
                        ContentKind::Unit,
                        unit,
                    );
                    spawn(rules, game, actor, plot, key, GrantPromotion::Experience, 0);
                }
                PersonEffect::NavalMelee => {
                    let key = naval_melee_gift(rules, game.players.get(actor).unwrap())
                        .expect("validated civilization-available naval melee gift")
                        .to_owned();
                    spawn(rules, game, actor, plot, key, GrantPromotion::None, 2);
                }
                PersonEffect::ConvertBarbarians => {
                    let units: Vec<_> = game
                        .units
                        .iter()
                        .filter(|(_, u)| {
                            game.players
                                .get(u.owner)
                                .is_some_and(|p| p.kind == PlayerKind::Barbarian)
                                && game.board.distance(plot, u.plot).is_some_and(|d| d <= 1)
                        })
                        .map(|(id, _)| id)
                        .collect();
                    for id in units {
                        crate::lifecycle::transfer_unit(
                            rules,
                            game,
                            id,
                            actor,
                            crate::lifecycle::UnitTransfer::Preserve,
                        )
                        .expect("validated conversion actors and units exist");
                    }
                }
                PersonEffect::Musketmen => {
                    let plots: Vec<_> = game
                        .cities
                        .get(city.unwrap())
                        .unwrap()
                        .districts
                        .iter()
                        .filter_map(|id| game.districts.get(*id))
                        .filter(|d| {
                            crate::production::district_operational(d)
                                && d.kind != DistrictKind::Encampment
                                && d.kind != DistrictKind::CityCenter
                                && !game.units.iter().any(|(_, u)| u.plot == d.plot)
                        })
                        .map(|d| d.plot)
                        .collect();
                    let unit = {
                        civilization::replacement_for(
                            rules,
                            game.players.get(actor).unwrap(),
                            ContentKind::Unit,
                            UnitKind::Musketman,
                        )
                    };
                    for p in plots {
                        spawn(rules, game, actor, p, unit, GrantPromotion::None, 0);
                    }
                }
                PersonEffect::ExtraDistrict => {
                    *game
                        .systems
                        .culture
                        .people_effects
                        .cities
                        .entry(city.unwrap())
                        .or_default()
                        .entry(CityBonusKind::ExtraDistricts)
                        .or_default() += 1
                }
                PersonEffect::Housing(n) => {
                    game.cities.get_mut(city.unwrap()).unwrap().housing_bonus += n
                }
                PersonEffect::Amenities(n) => {
                    game.cities.get_mut(city.unwrap()).unwrap().amenities_bonus += n
                }
                PersonEffect::GovernorTitle => game
                    .players
                    .get_mut(actor)
                    .unwrap()
                    .grant_governor_titles(rules, 1),
                PersonEffect::Envoys(n) => {
                    game.players.get_mut(actor).unwrap().unassigned_envoys += n
                }
                PersonEffect::Resource { key, copies } => {
                    *game
                        .players
                        .get_mut(actor)
                        .unwrap()
                        .resources
                        .amount_mut(key) += copies;
                    crate::resources::note_resource_owner_change(game, actor);
                    crate::resources::reconcile_luxury_amenities(rules, game);
                }
                PersonEffect::TileLuxury => {
                    let key = game.board.get(plot).unwrap().resource.unwrap();
                    *game
                        .players
                        .get_mut(actor)
                        .unwrap()
                        .resources
                        .amount_mut(key) += 1;
                    crate::resources::note_resource_owner_change(game, actor);
                    crate::resources::reconcile_luxury_amenities(rules, game);
                }
                PersonEffect::AnnexTile => {
                    let c = game
                        .players
                        .get(actor)
                        .unwrap()
                        .cities
                        .iter()
                        .copied()
                        .min_by_key(|c| {
                            game.cities
                                .get(*c)
                                .and_then(|c| game.board.distance(c.plot, plot))
                        })
                        .unwrap();
                    crate::lifecycle::set_plot_owner(game, plot, Some(actor));
                    game.cities.get_mut(c).unwrap().territory.insert(plot);
                }
                PersonEffect::CityStateEnvoys(n) => {
                    let cs = citystate(game, &target).unwrap();
                    crate::diplomacy::grant_envoys(rules, game, actor, cs, n);
                }
                PersonEffect::CityStateSuzerain => {
                    let cs = citystate(game, &target).unwrap();
                    crate::diplomacy::replace_city_state_envoys(rules, game, actor, cs);
                }
                PersonEffect::AbsorbCityState => {
                    let cs = citystate(game, &target).unwrap();
                    let cities = game.players.get(cs).unwrap().cities.clone();
                    for c in cities {
                        crate::engine::transfer_city(rules, game, c, actor).unwrap();
                        *game
                            .systems
                            .culture
                            .people_effects
                            .cities
                            .entry(c)
                            .or_default()
                            .entry(CityBonusKind::Loyalty)
                            .or_default() += 10;
                    }
                    game.players.get_mut(cs).unwrap().alive = false;
                    crate::systems::retest_victory_after_player_change(game, cs);
                }
                PersonEffect::CityBonus { key, value } => {
                    *game
                        .systems
                        .culture
                        .people_effects
                        .cities
                        .entry(city.unwrap())
                        .or_default()
                        .entry(key)
                        .or_default() += value;
                    if key == CityBonusKind::Appeal {
                        let plots = game.cities.get(city.unwrap()).unwrap().territory.clone();
                        for p in plots {
                            game.board.get_mut(p).unwrap().appeal += value as i16;
                        }
                    }
                }
                PersonEffect::DistrictBonus { key, value } => {
                    let id = target_district(rules, game, &target, None).unwrap();
                    *game
                        .systems
                        .culture
                        .people_effects
                        .districts
                        .entry(id)
                        .or_default()
                        .entry(key)
                        .or_default() += value;
                }
                PersonEffect::EmpireBonus { key, value } => add_empire(game, actor, key, value),
                PersonEffect::ResourcePerTurn { key, copies } => {
                    let grants = game
                        .systems
                        .culture
                        .people_effects
                        .resource_income
                        .entry(actor)
                        .or_default();
                    *grants.amount_mut(key) += copies;
                }
                PersonEffect::TradeCapacity(n) => {
                    *game
                        .systems
                        .culture
                        .trade_capacity
                        .entry(actor)
                        .or_default() += n
                }
                PersonEffect::Reveal(key) => {
                    let granted = game
                        .systems
                        .culture
                        .people_effects
                        .revealed_resources
                        .entry(actor)
                        .or_default()
                        .insert(key.clone());
                    if granted {
                        crate::visibility::resource_disclosure_granted(game, actor, key);
                        crate::resources::resolve_resource_revelation(rules, game, actor, key);
                    }
                }
                PersonEffect::Relic => {
                    let Target::Slot(location) = target.clone() else {
                        unreachable!()
                    };
                    assert!(
                        create_relic(game, actor, Some(location.city)),
                        "validated relic slot and remaining pool"
                    );
                    game.systems.culture.works.last_mut().unwrap().location = location.into();
                }
                PersonEffect::FreePeoplePoints(points) => {
                    let speed = i64::from(crate::environment::speed_percent(game));
                    let credit = (i64::from(points) * speed / 100) as i32;
                    add_empire(game, actor, EmpireBonusKind::FreePeoplePoints, credit);
                }
            }
        }
        if let Some(city) = city.filter(|_| production_credited) {
            let mut trace = vec![];
            crate::engine::complete_city_production(rules, game, city, &mut trace);
        }
    }
}
impl PersonDef {
    fn commander_recipient_domain(&self) -> Option<Domain> {
        match self.class {
            Class::General => Some(Domain::Land),
            Class::Admiral => Some(Domain::Sea),
            _ => None,
        }
    }
}

/// Live Strength and Movement from the strongest eligible Great General or Great Admiral.
pub fn military_aura(rules: &Ruleset, game: &Game, id: UnitId) -> (i32, i32) {
    use crate::{
        modifier::{Operation, RecipientCondition, RecipientLocation, Value},
        unit_auras::{UnitAuraRecipient, additive_amounts},
    };

    let Some((recipient, definition)) = UnitAuraRecipient::from_unit(rules, game, id) else {
        return (0, 0);
    };
    if definition.melee == 0
        || definition.class == UnitClass::GiantDeathRobot
        || !matches!(definition.domain, Domain::Land | Domain::Sea)
    {
        return (0, 0);
    }

    let conditions = [
        RecipientCondition::SameOwner,
        RecipientCondition::WithinRadius(2),
    ];
    let has_commander = game.systems.culture.people.iter().any(|person| {
        let Some((plot, _)) = person.on_map() else {
            return false;
        };
        let source = RecipientLocation {
            owner: person.owner,
            plot,
        };
        let commander = person.definition();
        person.charges > 0
            && recipient.matches(game, source, None, &conditions)
            && commander
                .commander_recipient_domain()
                .is_some_and(|domain| {
                    recipient.matches_unit_condition(None, &RecipientCondition::UnitDomain(domain))
                })
            && definition.era >= commander.era
            && definition.era as u32 <= commander.era as u32 + 1
    });
    if !has_commander {
        return (0, 0);
    }

    // All stock commanders grant the same bonuses, so the first match is strongest.
    let operations = [
        Operation::Add(Value::CombatStrength(5)),
        Operation::Add(Value::Movement(1)),
    ];
    let [strength, movement] = additive_amounts(&operations, |operation| match operation {
        Operation::Add(Value::CombatStrength(amount)) => Some([amount, 0]),
        Operation::Add(Value::Movement(amount)) => Some([0, amount]),
        _ => None,
    });
    (strength, movement)
}
pub fn person_city_yields(rules: &Ruleset, game: &Game, city: CityId) -> Yields {
    let Some(c) = game.cities.get(city) else {
        return Yields::ZERO;
    };
    let mut y = Yields::ZERO;
    if let Some(m) = game
        .systems
        .culture
        .people_effects
        .building_yields
        .get(&c.owner)
    {
        for (k, v) in m {
            for id in &c.districts {
                if game.districts.get(*id).is_some_and(|d| {
                    crate::production::district_operational(d)
                        && d.operating_buildings()
                            .any(|building| crate::civilization::is_building(rules, building, *k))
                }) {
                    y += *v;
                }
            }
        }
    }
    for id in &c.districts {
        if let Some(d) = game.districts.get(*id)
            && crate::production::district_operational(d)
            && district_bonus(game, *id, DistrictBonusKind::FaithAdjacencyScience) > 0
        {
            y.science += crate::query::district_adjacency(rules, game, d.plot, d.kind).faith;
        }
    }
    y.gold += city_bonus(game, city, CityBonusKind::ForeignTradeGold)
        * game
            .trade_routes
            .iter()
            .filter(|(_, r)| r.destination == city && r.owner != c.owner)
            .count() as i32;
    y.production += regional_bonuses(game, city).0;
    y
}
pub fn production_percent(
    _rules: &Ruleset,
    game: &Game,
    city: CityId,
    production: &Production,
) -> i32 {
    let Some(c) = game.cities.get(city) else {
        return 0;
    };
    match production {
        Production::Project(k) if space_project(*k) => {
            empire_bonus(game, c.owner, EmpireBonusKind::SpaceProduction)
        }
        _ => 0,
    }
}
pub fn turn_upkeep(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    refresh_people_charge_grants(rules, game, actor);
    let gold = monopoly_gold(rules, game, actor);
    game.players
        .get_mut(actor)
        .unwrap()
        .add_generated_gold(gold);
}

struct PersonMovementAllowances {
    policy_bonuses: [i64; Class::ALL.len()],
    embarked_base: MovementPoints,
}

impl PersonMovementAllowances {
    fn new(rules: &Ruleset, game: &Game, actor: PlayerId) -> Self {
        let mut policy_bonuses = [0; Class::ALL.len()];
        for modifier in active_player_policy_modifiers(rules, game, actor) {
            if let PlayerModifier::GreatPersonMovement { class, bonus } = *modifier {
                policy_bonuses[class as usize] += i64::from(bonus);
            }
        }
        let mut embarked_base = PERSON_BASE_MOVEMENT;
        if let Some(owner) = game.players.get(actor) {
            embarked_base =
                MovementPoints::from_whole(query::stock_embarked_base(game, actor, owner));
        }
        Self {
            policy_bonuses,
            embarked_base,
        }
    }

    fn for_person(&self, class: Class, embarked: bool) -> MovementPoints {
        let base = if embarked && class != Class::Admiral {
            self.embarked_base
        } else {
            PERSON_BASE_MOVEMENT
        };
        let bonus = self.policy_bonuses[class as usize];
        base.with_whole_bonus(bonus.clamp(i32::MIN.into(), i32::MAX.into()) as i32)
    }

    fn at_plot(
        &self,
        rules: &Ruleset,
        game: &Game,
        person: &Person,
        plot: PlotId,
        embarked: bool,
    ) -> MovementPoints {
        let allowance = self.for_person(person.definition().class, embarked);
        {
            allowance.with_whole_bonus(crate::modifier::territory_activation_movement_modifier(
                rules,
                game,
                person.owner,
                plot,
            ))
        }
    }
}

pub(super) fn reset_person_movement(state: &mut State, index: u32, allowance: MovementPoints) {
    let PersonLocation::OnMap { movement, .. } = &mut state.people[index as usize].location else {
        return;
    };
    *movement = allowance;
    if allowance == PERSON_BASE_MOVEMENT {
        state.people_effects.person_movement_start.remove(&index);
    } else {
        state
            .people_effects
            .person_movement_start
            .insert(index, allowance);
    }
}

/// Refresh standalone Great People when their owner begins an activation.
pub fn refresh_people_movement(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    let mut allowances = None;
    for index in 0..game.systems.culture.people.len() {
        let person = &game.systems.culture.people[index];
        if person.owner == actor
            && person.charges > 0
            && let PersonLocation::OnMap { plot, embarked, .. } = person.location
        {
            let allowance = allowances
                .get_or_insert_with(|| PersonMovementAllowances::new(rules, game, actor))
                .at_plot(rules, game, person, plot, embarked);
            reset_person_movement(&mut game.systems.culture, index as u32, allowance);
            game.systems
                .culture
                .people_effects
                .person_recovery_blocked
                .remove(&(index as u32));
        }
    }
}

pub fn unit_retirement_bonuses(rules: &Ruleset, game: &Game, id: UnitId) -> (i32, i32, i32) {
    let Some(u) = game.units.get(id) else {
        return (0, 0, 0);
    };
    let sea = rules
        .units
        .get(u.kind)
        .is_some_and(|d| d.domain == Domain::Sea);
    let state = &game.systems.culture.people_effects;
    let strength = if sea {
        empire_bonus(game, u.owner, EmpireBonusKind::NavalStrength)
    } else {
        0
    };
    (
        strength,
        state.unit_movement.get(&id).copied().unwrap_or(0),
        u.permanent_ability_total(
            PermanentAbilityEffect::RetirementExperience,
            i64::from(state.unit_experience_percent.get(&id).copied().unwrap_or(0)),
        ),
    )
}
/// Formations retain the stronger movement grant and one complete XP source.
/// The caller chooses the XP source using the combined tactical/civilization/GP bonus.
pub fn merge_unit_effects(
    game: &mut Game,
    survivor: UnitId,
    consumed: UnitId,
    keep_source_experience: bool,
) {
    if survivor == consumed {
        return;
    }
    let state = &mut game.systems.culture.people_effects;
    let source_movement = state.unit_movement.remove(&consumed).unwrap_or(0);
    let movement = state
        .unit_movement
        .get(&survivor)
        .copied()
        .unwrap_or(0)
        .max(source_movement);
    if movement != 0 {
        state.unit_movement.insert(survivor, movement);
    }
    let source_experience = state.unit_experience_percent.remove(&consumed).unwrap_or(0);
    if keep_source_experience {
        if source_experience == 0 {
            state.unit_experience_percent.remove(&survivor);
        } else {
            state
                .unit_experience_percent
                .insert(survivor, source_experience);
        }
    }
}
pub(super) fn complete_definition(d: &mut PersonDef) {
    use PersonEffect::*;
    d.activation_site = match d.id {
        PersonDefId::MargaretMead => ActivationSite::FriendlyForeignCampus,
        PersonDefId::MaryLeakey => ActivationSite::OwnedTheaterWithArtifacts,
        PersonDefId::TogoHeihachiro => ActivationSite::OwnedHarbor,
        PersonDefId::Aethelflaed | PersonDefId::Sudirman => ActivationSite::OwnedCityCenter,
        _ => ActivationSite::Ordinary,
    };
    let b = |technology| Boost {
        technology,
        complete_if_boosted: false,
    };
    let random = |count, first, last| RandomResearch {
        count,
        first,
        last,
        civic: false,
        complete: false,
    };
    let empire = |key: EmpireBonusKind, value| EmpireBonus { key, value };
    let city = |key: CityBonusKind, value| CityBonus { key, value };
    let district = |key: DistrictBonusKind, value| DistrictBonus { key, value };
    let building = Building;
    let by = |key: BuildingKind, yields| BuildingYield {
        building: key,
        yields,
    };
    let spawn = |unit: UnitKind, promoted| Spawn {
        unit: unit.into(),
        promoted,
        movement: 0,
    };
    let gold = |n| {
        Yield(Yields {
            gold: n,
            ..Yields::ZERO
        })
    };
    let faith = |n| {
        Yield(Yields {
            faith: n,
            ..Yields::ZERO
        })
    };
    let resources = |key, copies| Resource { key, copies };
    let wonder = |amount, early_double| WonderProduction {
        amount,
        early_double,
    };
    let promote = |experience_percent| Promotion { experience_percent };
    if let Ability::Works(works) = &mut d.ability {
        if d.class == Class::Artist {
            use ArtKind::*;
            let categories: &[ArtKind] = match d.id {
                PersonDefId::AndreyRublev | PersonDefId::HieronymusBosch => {
                    &[Religious, Religious, Religious]
                }
                PersonDefId::Michelangelo => &[Religious, Sculpture, Sculpture],
                PersonDefId::Donatello
                | PersonDefId::EdmoniaLewis
                | PersonDefId::MarieAnneCollot
                | PersonDefId::BorisOrlovsky => &[Sculpture, Sculpture, Sculpture],
                PersonDefId::KamalUdDinBehzad => &[Landscape, Landscape, Portrait],
                PersonDefId::RembrandtVanRijn => &[Portrait, Portrait, Religious],
                PersonDefId::ElGreco => &[Religious, Religious, Landscape],
                PersonDefId::Titian => &[Religious, Religious, Portrait],
                PersonDefId::GustavKlimt => &[Portrait, Landscape, Landscape],
                PersonDefId::WassilyKandinsky => &[Landscape, Portrait, Landscape],
                PersonDefId::SofonisbaAnguissola
                | PersonDefId::AngelicaKauffman
                | PersonDefId::AmritaSherGil
                | PersonDefId::MaryCassatt => &[Portrait, Portrait, Portrait],
                _ => &[Landscape, Landscape, Landscape],
            };
            for ((_, kind), category) in works.iter_mut().zip(categories) {
                *kind = WorkKind::Art(*category);
            }
        }
        d.limitations.clear();
        return;
    }
    if matches!(d.ability, Ability::FoundReligion) {
        d.limitations.clear();
        return;
    }
    let e = match d.id {
        PersonDefId::Artemisia => vec![promote(0)],
        PersonDefId::Aryabhata => vec![random(3, Era::Classical, Era::Medieval)],
        PersonDefId::Boudica => vec![ConvertBarbarians],
        PersonDefId::Colaeus => vec![TileLuxury, faith(10000)],
        PersonDefId::Euclid => vec![
            b(TechnologyId::Mathematics),
            random(1, Era::Medieval, Era::Medieval),
        ],
        PersonDefId::GaiusDuilius => vec![Formation(crate::tactics::Formation::CorpsOrFleet)],
        PersonDefId::HannibalBarca => vec![promote(0)],
        PersonDefId::HannoTheNavigator => vec![NavalMelee],
        PersonDefId::Hypatia => vec![
            building(BuildingKind::Library),
            by(
                BuildingKind::Library,
                Yields {
                    science: 100,
                    ..Yields::ZERO
                },
            ),
        ],
        PersonDefId::MarcusLiciniusCrassus => vec![AnnexTile, gold(6000)],
        PersonDefId::Themistocles => vec![
            spawn(UnitKind::Quadrireme, false),
            empire(EmpireBonusKind::NavalRangedProduction, 20),
        ],
        PersonDefId::TrungTrac => vec![empire(EmpireBonusKind::WarWearinessReduction, 25)],
        PersonDefId::ZhangHeng => vec![
            Boost {
                technology: TechnologyId::CelestialNavigation,
                complete_if_boosted: true,
            },
            Boost {
                technology: TechnologyId::Mathematics,
                complete_if_boosted: true,
            },
            Boost {
                technology: TechnologyId::Engineering,
                complete_if_boosted: true,
            },
        ],
        PersonDefId::ZhangQian => {
            vec![TradeCapacity(1), city(CityBonusKind::ForeignTradeGold, 200)]
        }
        PersonDefId::AbuAlQasimAlZahrawi => vec![
            random(1, Era::Medieval, Era::Renaissance),
            empire(EmpireBonusKind::LandHealing, 5),
        ],
        PersonDefId::Aethelflaed => vec![city(CityBonusKind::AethelflaedLoyalty, 2)],
        PersonDefId::BiSheng => vec![ExtraDistrict, b(TechnologyId::Printing)],
        PersonDefId::ElCid => vec![Formation(crate::tactics::Formation::CorpsOrFleet)],
        PersonDefId::HildegardOfBingen => vec![
            district(DistrictBonusKind::FaithAdjacencyScience, 1),
            faith(10000),
        ],
        PersonDefId::Himerios => vec![promote(25)],
        PersonDefId::IbnFadlan => vec![
            TradeCapacity(1),
            empire(EmpireBonusKind::CityStateTradeFaith, 200),
        ],
        PersonDefId::Imhotep => vec![wonder(17500, true)],
        PersonDefId::IreneOfAthens => vec![GovernorTitle],
        PersonDefId::IsidoreOfMiletus => vec![wonder(21500, false)],
        PersonDefId::JamesOfStGeorge => vec![
            building(BuildingKind::AncientWalls),
            building(BuildingKind::MedievalWalls),
        ],
        PersonDefId::LeifErikson => vec![
            empire(EmpireBonusKind::NavalSight, 1),
            empire(EmpireBonusKind::NavalOcean, 1),
        ],
        PersonDefId::MarcoPolo => vec![
            spawn(UnitKind::Trader, false),
            TradeCapacity(1),
            city(CityBonusKind::ForeignTradeGold, 200),
        ],
        PersonDefId::OmarKhayyam => vec![
            random(2, Era::Medieval, Era::Renaissance),
            RandomResearch {
                count: 1,
                first: Era::Medieval,
                last: Era::Renaissance,
                civic: true,
                complete: false,
            },
        ],
        PersonDefId::PieroDeBardi => vec![gold(20000), Envoys(1)],
        PersonDefId::RajendraChola => vec![empire(EmpireBonusKind::NavalStrength, 3)],
        PersonDefId::Timur => vec![promote(25)],
        PersonDefId::ZhengHe => vec![
            spawn(UnitKind::Trader, false),
            TradeCapacity(1),
            city(CityBonusKind::ForeignTradeGold, 200),
        ],
        PersonDefId::AnaNzinga => vec![Envoys(1)],
        PersonDefId::EmilieDuChatelet => vec![random(3, Era::Renaissance, Era::Industrial)],
        PersonDefId::FerdinandMagellan => vec![city(CityBonusKind::Loyalty, 4)],
        PersonDefId::FilippoBrunelleschi => vec![wonder(31500, false)],
        PersonDefId::FrancisDrake => vec![
            spawn(UnitKind::Privateer, true),
            empire(EmpireBonusKind::SeaPlunder, 50),
        ],
        PersonDefId::GalileoGalilei => vec![AdjacentScience {
            feature: ScienceFeature::Mountain,
            amount: 25000,
        }],
        PersonDefId::GiovanniDeMedici => vec![
            building(BuildingKind::Market),
            building(BuildingKind::Bank),
            city(CityBonusKind::MediciBankSlots, 2),
        ],
        PersonDefId::GustavusAdolphus => vec![spawn(UnitKind::Bombard, true)],
        PersonDefId::IbnKhaldun => vec![
            Housing(2),
            Amenities(1),
            empire(EmpireBonusKind::HappinessYields, 40),
        ],
        PersonDefId::IsaacNewton => vec![
            building(BuildingKind::Library),
            building(BuildingKind::University),
            by(
                BuildingKind::University,
                Yields {
                    science: 200,
                    ..Yields::ZERO
                },
            ),
        ],
        PersonDefId::JakobFugger => vec![gold(20000), Envoys(2)],
        PersonDefId::JoanOfArc => vec![Relic],
        PersonDefId::LeonardoDaVinci => vec![
            by(
                BuildingKind::Workshop,
                Yields {
                    culture: 300,
                    ..Yields::ZERO
                },
            ),
            random(1, Era::Modern, Era::Modern),
        ],
        PersonDefId::MimarSinan => vec![empire(EmpireBonusKind::IndustrialCultureBomb, 1)],
        PersonDefId::RajaTodarMal => {
            vec![Envoys(1), empire(EmpireBonusKind::DomesticDistrictGold, 50)]
        }
        PersonDefId::SantaCruz => vec![Formation(crate::tactics::Formation::ArmyOrArmada)],
        PersonDefId::YiSunSin => vec![
            spawn(UnitKind::Ironclad, true),
            ResourcePerTurn {
                key: ResourceKind::Coal,
                copies: 1,
            },
        ],
        PersonDefId::ZhouDaguan => vec![CityStateEnvoys(3)],
        PersonDefId::AdaLovelace => vec![ExtraDistrict, b(TechnologyId::Computers)],
        PersonDefId::AdamSmith => vec![GovernorTitle, gold(50000)],
        PersonDefId::CharlesDarwin => vec![AdjacentScience {
            feature: ScienceFeature::NaturalWonder,
            amount: 50000,
        }],
        PersonDefId::ChingShih => vec![gold(50000), empire(EmpireBonusKind::SeaPlunder, 60)],
        PersonDefId::Dandara => vec![spawn(UnitKind::WarriorMonk, true)],
        PersonDefId::DmitriMendeleev => {
            vec![
                b(TechnologyId::Chemistry),
                random(1, Era::Industrial, Era::Industrial),
            ]
        }
        PersonDefId::GustaveEiffel => vec![wonder(48000, false)],
        PersonDefId::HoratioNelson => vec![
            building(BuildingKind::Lighthouse),
            building(BuildingKind::Shipyard),
            empire(EmpireBonusKind::NavalFlanking, 50),
        ],
        PersonDefId::JamesWatt => vec![
            building(BuildingKind::Workshop),
            building(BuildingKind::Factory),
            by(
                BuildingKind::Factory,
                Yields {
                    production: 200,
                    ..Yields::ZERO
                },
            ),
        ],
        PersonDefId::JamesYoung => vec![
            Reveal(ResourceKind::Oil),
            random(2, Era::Industrial, Era::Modern),
        ],
        PersonDefId::JohnJacobAstor => vec![gold(50000), Envoys(2)],
        PersonDefId::JohnSpilsbury => vec![resources(ResourceKind::Toys, 1)],
        PersonDefId::LaskarinaBouboulina => vec![promote(50)],
        PersonDefId::NapoleonBonaparte => vec![Formation(crate::tactics::Formation::ArmyOrArmada)],
        PersonDefId::RaniLakshmibai => vec![spawn(UnitKind::Cavalry, true)],
        PersonDefId::SimonBolivar => vec![Envoys(4)],
        PersonDefId::AlanTuring => vec![
            b(TechnologyId::Computers),
            random(1, Era::Modern, Era::Modern),
        ],
        PersonDefId::AlbertEinstein => vec![
            by(
                BuildingKind::ResearchLab,
                Yields {
                    science: 400,
                    ..Yields::ZERO
                },
            ),
            random(1, Era::Modern, Era::Atomic),
        ],
        PersonDefId::AlfredNobel => {
            vec![random(1, Era::Modern, Era::Atomic), FreePeoplePoints(10000)]
        }
        PersonDefId::AlvarAalto => vec![city(CityBonusKind::Appeal, 1)],
        PersonDefId::FranzVonHipper => vec![
            spawn(UnitKind::Battleship, true),
            ResourcePerTurn {
                key: ResourceKind::Coal,
                copies: 1,
            },
        ],
        PersonDefId::JoaquimMarquesLisboa => {
            vec![empire(EmpireBonusKind::WarWearinessReduction, 25)]
        }
        PersonDefId::JohnMonash => vec![promote(75)],
        PersonDefId::JohnRockefeller => vec![
            ResourcePerTurn {
                key: ResourceKind::Oil,
                copies: 3,
            },
            empire(EmpireBonusKind::TradeStrategicGold, 200),
        ],
        PersonDefId::MarinaRaskova => vec![district(DistrictBonusKind::AirSlots, 1)],
        PersonDefId::MaryKatherineGoddard => vec![empire(EmpireBonusKind::DiplomaticVisibility, 1)],
        PersonDefId::MatthewPerry => vec![CityStateSuzerain],
        PersonDefId::NikolaTesla => vec![
            district(DistrictBonusKind::RegionalRange, 3),
            district(DistrictBonusKind::RegionalProduction, 200),
        ],
        PersonDefId::RobertGoddard => {
            vec![
                empire(EmpireBonusKind::SpaceProduction, 20),
                b(TechnologyId::Rocketry),
            ]
        }
        PersonDefId::SamoriTure => vec![SpawnWithPromotionExperience(UnitKind::SpecOps.into())],
        PersonDefId::SarahBreedlove => vec![empire(EmpireBonusKind::TradeTourism, 25)],
        PersonDefId::ShahJahan => vec![TreasuryWonder],
        PersonDefId::StamfordRaffles => vec![AbsorbCityState],
        PersonDefId::TogoHeihachiro => vec![city(CityBonusKind::Loyalty, 6)],
        PersonDefId::TupacAmaru => vec![Musketmen],
        PersonDefId::ChesterNimitz => vec![
            spawn(UnitKind::Submarine, true),
            ResourcePerTurn {
                key: ResourceKind::Oil,
                copies: 1,
            },
            empire(EmpireBonusKind::NavalRaiderProduction, 20),
        ],
        PersonDefId::DouglasMacarthur => vec![
            spawn(UnitKind::Tank, true),
            ResourcePerTurn {
                key: ResourceKind::Oil,
                copies: 1,
            },
        ],
        PersonDefId::DwightEisenhower => vec![empire(EmpireBonusKind::MilitaryProduction, 5)],
        PersonDefId::ErwinSchrodinger => vec![random(3, Era::Atomic, Era::Information)],
        PersonDefId::GeorgyZhukov => vec![empire(EmpireBonusKind::LandFlanking, 50)],
        PersonDefId::GraceHopper => vec![RandomResearch {
            count: 2,
            first: Era::Ancient,
            last: Era::Future,
            civic: false,
            complete: true,
        }],
        PersonDefId::HelenaRubinstein => vec![resources(ResourceKind::Cosmetics, 2)],
        PersonDefId::JanakiAmmal => vec![AdjacentScience {
            feature: ScienceFeature::Rainforest,
            amount: 40000,
        }],
        PersonDefId::JaneDrew => vec![Housing(4), Amenities(3)],
        PersonDefId::JohnARoebling => vec![Housing(2), Amenities(1)],
        PersonDefId::LeviStrauss => vec![resources(ResourceKind::Jeans, 2)],
        PersonDefId::MargaretMead => vec![Yield(Yields {
            science: 100000,
            culture: 100000,
            ..Yields::ZERO
        })],
        PersonDefId::MaryLeakey => vec![
            empire(EmpireBonusKind::ArtifactTourism, 200),
            AdjacentScience {
                feature: ScienceFeature::Artifact,
                amount: 35000,
            },
        ],
        PersonDefId::MelittaBentz => {
            vec![empire(EmpireBonusKind::TradeTourism, 25), TradeCapacity(1)]
        }
        PersonDefId::SergeiKorolev => vec![ProjectProduction(150000)],
        PersonDefId::SergeyGorshkov => vec![promote(100)],
        PersonDefId::Sudirman => vec![city(CityBonusKind::Loyalty, 6)],
        PersonDefId::AbdusSalam => vec![random(u32::MAX, Era::Information, Era::Information)],
        PersonDefId::AhmadShahMassoud => vec![spawn(UnitKind::ModernAt, true)],
        PersonDefId::CarlSagan => vec![ProjectProduction(300000)],
        PersonDefId::CharlesCorrea => vec![city(CityBonusKind::Appeal, 2)],
        PersonDefId::ClancyFernando => vec![promote(200)],
        PersonDefId::EsteeLauder => vec![resources(ResourceKind::Perfume, 2)],
        PersonDefId::JamsetjiTata => vec![empire(EmpireBonusKind::CampusTourism, 1000)],
        PersonDefId::JosephPaxton => vec![
            district(DistrictBonusKind::RegionalRange, 3),
            district(DistrictBonusKind::RegionalAmenities, 1),
        ],
        PersonDefId::KenzoTange => vec![city(CityBonusKind::AdjacencyTourism, 1)],
        PersonDefId::MasaruIbuka => vec![empire(EmpireBonusKind::IndustrialTourism, 1000)],
        PersonDefId::StephanieKwolek => vec![empire(EmpireBonusKind::SpaceProduction, 100)],
        PersonDefId::VijayaWimalaratne => vec![promote(100)],
        PersonDefId::WernherVonBraun => vec![empire(EmpireBonusKind::SpaceProduction, 100)],
        _ => return,
    };
    d.ability = Ability::Effects(e);
    d.limitations.clear();
}
/// Permanent route yield changes attached to the retirement city or empire.
pub fn person_trade_yields(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    _origin: CityId,
    destination: CityId,
) -> Yields {
    let Some(to) = game.cities.get(destination) else {
        return Yields::ZERO;
    };
    let mut y = Yields::ZERO;
    if to.owner == actor {
        let districts = to
            .districts
            .iter()
            .filter(|d| {
                game.districts
                    .get(**d)
                    .filter(|d| crate::production::district_completed(d))
                    .and_then(|d| rules.districts.get(d.kind))
                    .is_some_and(|d| d.specialty)
            })
            .count() as i32;
        y.gold += districts * empire_bonus(game, actor, EmpireBonusKind::DomesticDistrictGold);
    } else {
        y.gold += city_bonus(game, destination, CityBonusKind::ForeignTradeGold);
        if game
            .players
            .get(to.owner)
            .is_some_and(|p| p.kind == PlayerKind::CityState)
        {
            y.faith += empire_bonus(game, actor, EmpireBonusKind::CityStateTradeFaith);
        }
    }
    let strategic = to
        .territory
        .iter()
        .filter(|p| {
            game.board
                .get(**p)
                .and_then(|t| t.resource)
                .and_then(|k| rules.resources.get(k))
                .is_some_and(|r| r.class == ResourceClass::Strategic)
        })
        .count() as i32;
    y.gold += strategic * empire_bonus(game, actor, EmpireBonusKind::TradeStrategicGold);
    y
}
pub fn resource_revealed(game: &Game, actor: PlayerId, key: ResourceKind) -> bool {
    game.systems
        .culture
        .people_effects
        .revealed_resources
        .get(&actor)
        .is_some_and(|s| s.contains(&key))
}

pub(crate) fn all_people_sight_sources(
    game: &Game,
) -> impl Iterator<Item = (PlayerId, PlotId)> + '_ {
    game.systems
        .culture
        .people
        .iter()
        .filter(|p| p.charges > 0)
        .filter_map(|p| p.on_map().map(|(plot, _)| (p.owner, plot)))
}

pub fn people_sight_sources(game: &Game, actor: PlayerId) -> Vec<PlotId> {
    all_people_sight_sources(game)
        .filter(|&(owner, _)| owner == actor)
        .map(|(_, plot)| plot)
        .collect()
}
/// Regional effect range and value remain attached to the source district on capture.
pub fn regional_bonuses(game: &Game, city: CityId) -> (i32, i32) {
    let Some(c) = game.cities.get(city) else {
        return (0, 0);
    };
    let mut production = 0;
    let mut amenities = 0;
    // Only districts with a Great Person grant can increase either maximum.
    for (&id, grants) in &game.systems.culture.people_effects.districts {
        let production_grant = grants
            .get(&DistrictBonusKind::RegionalProduction)
            .copied()
            .unwrap_or(0);
        let amenity_grant = grants
            .get(&DistrictBonusKind::RegionalAmenities)
            .copied()
            .unwrap_or(0);
        if production_grant <= production && amenity_grant <= amenities {
            continue;
        }
        let Some(district) = game.districts.get(id) else {
            continue;
        };
        if !crate::production::district_operational(district)
            || game
                .cities
                .get(district.city)
                .is_none_or(|source| source.owner != c.owner)
        {
            continue;
        }
        let range = 6 + grants
            .get(&DistrictBonusKind::RegionalRange)
            .copied()
            .unwrap_or(0);
        if game
            .board
            .distance(c.plot, district.plot)
            .is_none_or(|n| n > range as u32)
        {
            continue;
        }
        if production_grant > production
            && (district.building_operational(BuildingKind::Factory)
                || district.building_operational(BuildingKind::NuclearPowerPlant)
                || district.building_operational(BuildingKind::OilPowerPlant)
                || district.building_operational(BuildingKind::CoalPowerPlant))
        {
            production = production_grant;
        }
        if amenity_grant > amenities
            && (district.building_operational(BuildingKind::Zoo)
                || district.building_operational(BuildingKind::Stadium)
                || district.building_operational(BuildingKind::Aquarium))
        {
            amenities = amenity_grant;
        }
    }
    (production, amenities)
}

#[cfg(test)]
#[path = "people/regional_bonus_tests.rs"]
mod regional_bonus_tests;

fn activation_plot(rules: &Ruleset, game: &Game, d: &PersonDef, target: &Target) -> Option<PlotId> {
    match target {
        Target::Slot(slot) => work_slot_plot(game, slot),
        Target::City(_) => required_district(d)
            .and_then(|kind| target_district(rules, game, target, Some(kind)))
            .and_then(|id| game.districts.get(id))
            .map(|d| d.plot)
            .or_else(|| target_plot(game, target)),
        _ => target_plot(game, target),
    }
}
pub fn patronage_available(game: &Game, _actor: PlayerId, d: &PersonDef) -> bool {
    can_patronize(game, d.id)
}

pub(super) fn can_patronize(game: &Game, id: PersonDefId) -> bool {
    game.systems
        .culture
        .people_effects
        .races
        .get(&id.definition().class)
        .is_some_and(|race| race.definition == id && race.reservation.is_none())
}

pub fn healing_bonus(rules: &Ruleset, game: &Game, id: UnitId) -> i32 {
    let Some(u) = game.units.get(id) else {
        return 0;
    };
    let land = rules
        .units
        .get(u.kind)
        .is_some_and(|definition| definition.domain == Domain::Land);
    healing_bonus_at(game, u.owner, u.plot, land)
}

pub(crate) fn healing_bonus_at(game: &Game, owner: PlayerId, plot: PlotId, land: bool) -> i32 {
    let mut bonus = if land {
        empire_bonus(game, owner, EmpireBonusKind::LandHealing)
    } else {
        0
    };
    if game.systems.culture.people.iter().any(|p| {
        p.owner == owner
            && p.charges > 0
            && p.definition == PersonDefId::AbuAlQasimAlZahrawi
            && p.on_map()
                .and_then(|(source, _)| game.board.distance(source, plot))
                .is_some_and(|n| n <= 1)
    }) {
        bonus += 20;
    }
    bonus
}
fn recruitment_eligible(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    player: &Player,
    id: PersonDefId,
) -> bool {
    let class = id.definition().class;
    eligible_to_earn_person(rules, game, actor, class)
        && (class != Class::Prophet
            || !player.units.iter().any(|id| {
                game.units
                    .get(*id)
                    .is_some_and(|u| u.kind == UnitKind::GreatProphet)
            }))
        && !has_passed(game, actor, id)
}

fn stock_shared_cost(game: &Game, id: PersonDefId) -> i32 {
    let state = &game.systems.culture.people_effects;
    let definition = id.definition();
    let race = &state.races[&definition.class];
    stock_cost_after_passes(state, race)
}

fn stock_cost_after_passes(state: &PeopleState, race: &Race) -> i32 {
    race.cost
        .saturating_sub(
            state
                .pass_discounts
                .get(race.definition)
                .copied()
                .unwrap_or(0),
        )
        .max(0)
}

pub(super) fn stock_candidate_cost(game: &Game, id: PersonDefId) -> Option<i32> {
    let people = &game.systems.culture.people_effects;
    let race = people
        .races
        .get(&id.definition().class)
        .filter(|race| race.definition == id)?;
    Some(stock_cost_after_passes(people, race))
}

pub(super) fn stock_person_points(
    game: &Game,
    actor: PlayerId,
    player: &Player,
    class: Class,
) -> i64 {
    let free = i64::from(empire_bonus(game, actor, EmpireBonusKind::FreePeoplePoints))
        + i64::from(crate::congress::free_great_person_points(game, actor));
    player.great_people_points.exact_balance(class) + free * GreatPersonPoints::UNITS_PER_HUNDREDTH
}

fn can_ever_earn_stock_candidate(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    player: &Player,
    definition: PersonDefId,
) -> bool {
    player.alive
        && player.kind == PlayerKind::Major
        && recruitment_eligible(rules, game, actor, player, definition)
        && recruitment_destination(rules, game, actor, definition.definition().class).is_some()
}

fn best_stock_claimant(rules: &Ruleset, game: &Game, id: PersonDefId) -> Option<PlayerId> {
    let definition = id.definition();
    let cost = i64::from(stock_shared_cost(game, id)) * GreatPersonPoints::UNITS_PER_HUNDREDTH;
    game.players
        .iter()
        .filter_map(|(actor, player)| {
            let points = stock_person_points(game, actor, player, definition.class);
            (points >= cost && can_ever_earn_stock_candidate(rules, game, actor, player, id))
                .then_some((actor, points))
        })
        .max_by_key(|&(actor, points)| (points, std::cmp::Reverse(actor)))
        .map(|(actor, _)| actor)
}

pub(super) fn stock_claimant(game: &Game, definition: &PersonDef) -> Option<PlayerId> {
    game.systems.culture.people_effects.races[&definition.class].reservation
}

pub(super) fn stock_can_recruit_with_points(
    game: &Game,
    actor: PlayerId,
    definition: &PersonDef,
    quote: &RecruitmentQuote,
) -> bool {
    stock_claimant(game, definition).is_none_or(|holder| holder == actor) && quote.can_pay_points()
}

fn reserve_stock_candidate(game: &mut Game, class: Class, holder: Option<PlayerId>) {
    if let Some(race) = game.systems.culture.people_effects.races.get_mut(&class) {
        race.reservation = holder;
    }
}

pub(super) fn on_person_points_changed(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    class: Class,
) {
    if !game
        .systems
        .culture
        .people_effects
        .stock_timeline_initialized
    {
        return;
    }
    if let Some(id) = active_race_candidate_id(game, class)
        && stock_claimant(game, id.definition()).is_none()
        && best_stock_claimant(rules, game, id) == Some(actor)
    {
        reserve_stock_candidate(game, class, Some(actor));
    }
}

pub(super) fn stock_can_pass(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    id: PersonDefId,
) -> bool {
    let definition = id.definition();
    let cost = stock_shared_cost(game, id);
    let sacrifice = i64::from(cost / 500) * GreatPersonPoints::UNITS_PER_POINT;
    cost > 0
        && stock_claimant(game, definition) == Some(actor)
        && game.players.get(actor).is_some_and(|player| {
            stock_person_points(game, actor, player, definition.class) >= sacrifice
                && can_ever_earn_stock_candidate(rules, game, actor, player, id)
        })
}

pub(crate) fn reserved_recruitments<'a>(
    rules: &'a Ruleset,
    game: &'a Game,
    actor: PlayerId,
) -> impl Iterator<Item = Class> + 'a {
    let people = &game.systems.culture.people_effects;
    people
        .races
        .iter()
        .filter(move |(_, race)| race.reservation == Some(actor))
        .filter_map(move |(&class, _)| {
            let id = active_race_candidate_id(game, class)?;
            (stock_can_pass(rules, game, actor, id)
                || prepare_recruitment(rules, game, actor, class, &Payment::Points).is_ok())
            .then_some(class)
        })
}

struct RecruitmentCharge {
    payment: Payment,
    cost: i32,
    points_after: Option<i64>,
}

impl RecruitmentCharge {
    fn paid(
        game: &Game,
        actor: PlayerId,
        player: &Player,
        payment: Payment,
        cost: i32,
        quote: &RecruitmentQuote,
    ) -> Self {
        let points_after = {
            let refund = crate::civilization::complete::stock_gp_recruitment_refund_q8(
                game,
                actor,
                quote.points / 100,
            ) * (GreatPersonPoints::UNITS_PER_POINT / 256);
            let balance = match payment {
                Payment::Points => {
                    player.great_people_points.exact_balance(quote.class)
                        - i64::from(quote.points) * GreatPersonPoints::UNITS_PER_HUNDREDTH
                }
                // Shared free points stay intact, while patronage keeps the fractional residue.
                Payment::Gold | Payment::Faith => {
                    quote.balance.rem_euclid(GreatPersonPoints::UNITS_PER_POINT)
                }
            };
            balance + refund
        };
        Self {
            payment,
            cost,
            points_after: Some(points_after),
        }
    }
}

/// A resolved pass carries the current candidate's shared price reduction.
pub(crate) struct PersonPass {
    actor: PlayerId,
    definition: PersonDefId,
    sacrifice: i32,
}

impl PersonPass {
    pub(crate) fn prepare(
        rules: &Ruleset,
        game: &Game,
        actor: PlayerId,
        class: Class,
    ) -> Result<Self, String> {
        living_major(game, actor)?;
        let id = race_candidate_id(game, class).ok_or(COMMAND_PREREQUISITES)?;
        if !stock_can_pass(rules, game, actor, id) {
            return Err(COMMAND_PREREQUISITES.into());
        }
        Ok(Self {
            actor,
            definition: id,
            sacrifice: stock_shared_cost(game, id) / 500 * 100,
        })
    }

    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        let Self {
            actor,
            definition: id,
            sacrifice,
        } = self;
        let definition = id.definition();
        let class = definition.class;
        let points = &mut game.players.get_mut(actor).unwrap().great_people_points;
        let state = &mut game.systems.culture;
        points.set_exact_balance(
            class,
            points.exact_balance(class)
                - i64::from(sacrifice) * GreatPersonPoints::UNITS_PER_HUNDREDTH,
        );
        *state.people_effects.pass_discounts.0.entry(id).or_default() += sacrifice;
        state.passed.entry(actor).or_default().insert_id(id);
        let next = best_stock_claimant(rules, game, id);
        reserve_stock_candidate(game, class, next);
        if next.is_none()
            && !game.players.iter().any(|(player_id, player)| {
                can_ever_earn_stock_candidate(rules, game, player_id, player, id)
            })
        {
            game.systems.culture.skipped.insert_id(id);
            replace_stock_candidate(rules, game, definition);
        }
        complete_action(rules, game)
    }
}

/// Resolved against the authoritative game before the current race is advanced.
pub(crate) struct RecruitmentPlan {
    actor: PlayerId,
    definition: PersonDefId,
    plot: PlotId,
    charge: RecruitmentCharge,
    points_cost: i32,
}

pub(crate) fn prepare_recruitment(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    class: Class,
    payment: &Payment,
) -> Result<RecruitmentPlan, String> {
    let player = game.players.get(actor).ok_or("unknown culture actor")?;
    if !player.alive || player.kind != PlayerKind::Major {
        return Err("living major required".into());
    }
    let id = race_candidate_id(game, class).ok_or(COMMAND_PREREQUISITES)?;
    let definition = id.definition();
    if !recruitment_eligible(rules, game, actor, player, id) {
        return Err(COMMAND_PREREQUISITES.into());
    }
    let quote = RecruitmentQuote::for_candidate(game, actor, id);
    let cost = quote.price(rules, game, actor, payment);
    let available = match payment {
        Payment::Points => stock_can_recruit_with_points(game, actor, definition, &quote),
        Payment::Gold | Payment::Faith => {
            can_patronize(game, id) && payment.can_afford(player, class, cost)
        }
    };
    if !available {
        return Err(COMMAND_PREREQUISITES.into());
    }
    let charge = RecruitmentCharge::paid(game, actor, player, payment.clone(), cost, &quote);
    RecruitmentPlan::at_destination(rules, game, actor, id, charge, quote.points)
        .ok_or_else(|| COMMAND_PREREQUISITES.into())
}

impl RecruitmentPlan {
    fn at_destination(
        rules: &Ruleset,
        game: &Game,
        actor: PlayerId,
        definition: PersonDefId,
        charge: RecruitmentCharge,
        points_cost: i32,
    ) -> Option<Self> {
        Some(Self {
            actor,
            definition,
            plot: recruitment_destination(rules, game, actor, definition.definition().class)?,
            charge,
            points_cost,
        })
    }

    pub(super) fn unchecked(
        rules: &Ruleset,
        game: &Game,
        actor: PlayerId,
        class: Class,
        payment: Payment,
    ) -> Self {
        // The low-level apply API retains its prevalidated-caller contract.
        let id = race_candidate_id(game, class).expect("recruitment candidate required");
        let quote = RecruitmentQuote::for_candidate(game, actor, id);
        let cost = quote.price(rules, game, actor, &payment);
        let player = game.players.get(actor).expect("recruiting player required");
        let charge = RecruitmentCharge::paid(game, actor, player, payment, cost, &quote);
        Self::at_destination(rules, game, actor, id, charge, quote.points)
            .expect("recruitment destination required")
    }

    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        let Self {
            actor,
            definition: id,
            plot,
            charge:
                RecruitmentCharge {
                    payment,
                    cost,
                    points_after,
                },
            points_cost,
        } = self;
        let class = id.definition().class;
        let player = game.players.get_mut(actor).unwrap();
        let points = &mut player.great_people_points;
        let old_points = points.exact_balance(class);
        if let Some(balance) = points_after {
            points.set_exact_balance(class, balance);
        }
        match payment {
            Payment::Points => {}
            Payment::Gold => player.gold.spend_cents(cost),
            Payment::Faith => player.faith.spend(cost),
        }
        let points_changed = points.exact_balance(class) != old_points;
        let placement = if class == Class::Prophet {
            last_prophet::stock_prophet_placement(rules, game, actor, plot)
        } else {
            Some(plot)
        };
        award_stock_person(rules, game, actor, id, placement, points_cost, true);
        if points_changed {
            on_person_points_changed(rules, game, actor, class);
        }
        reconcile_archaeologists(rules, game);
        vec!["culture action completed".into()]
    }
}

fn award_stock_person(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    id: PersonDefId,
    plot: Option<PlotId>,
    points_cost: i32,
    shared: bool,
) {
    game.systems.culture.claimed.insert_id(id);
    if shared {
        replace_stock_candidate(rules, game, id.definition());
    }
    record_person_grant(rules, game, actor, id, plot, points_cost);
    check_last_prophet(rules, game);
}

fn record_person_grant(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    id: PersonDefId,
    plot: Option<PlotId>,
    points_cost: i32,
) {
    let definition = id.definition();
    let class = definition.class;
    let charges = match &definition.ability {
        Ability::Works(works) => works.len() as u32,
        Ability::FoundReligion => 0,
        _ => definition_charges(definition),
    } + crate::civilization::complete::gp_extra_charges(game, actor, class);
    let location = if class == Class::Prophet
        && let Some(plot) = plot
    {
        let def = &rules.units[UnitKind::GreatProphet];
        let embarked = game
            .board
            .get(plot)
            .is_some_and(|tile| tile.city.is_none() && query::is_water(tile));
        let unit = crate::lifecycle::create_unit(
            rules,
            game,
            Unit {
                owner: actor,
                kind: UnitKind::GreatProphet,
                plot,
                embarked,
                hp: 100,
                movement: MovementPoints::from_whole(def.movement),
                charges: 1,
                ..Unit::default()
            },
        );
        PersonLocation::Unit(unit)
    } else if let Some(plot) = plot {
        PersonLocation::OnMap {
            embarked: false,
            plot,
            movement: MovementPoints::ZERO,
        }
    } else {
        PersonLocation::Unplaced
    };
    let index = game.systems.culture.people.len() as u32;
    if let PersonLocation::OnMap { plot, .. } = location {
        game.units.place_person(index, plot);
        block_person_recovery(game, index);
    }
    game.systems.culture.people.push(Person {
        definition: id,
        owner: actor,
        charges,
        location,
        activations: 0,
        charge_grants: BTreeMap::new(),
    });
    refresh_people_charge_grants(rules, game, actor);
    on_recruit(game, actor, definition, points_cost);
    if class != Class::Prophet {
        let allowance = PersonMovementAllowances::new(rules, game, actor).for_person(class, false);
        reset_person_movement(&mut game.systems.culture, index, allowance);
    }
}

/// A free grant still goes through the recruitment transition and never chooses beliefs.
pub fn grant_person(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    class: Class,
) -> Result<(), String> {
    grant_offered_person(rules, game, actor, class, true)
}

pub(crate) fn grant_competition_person(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    class: Class,
) -> Result<(), String> {
    grant_offered_person(rules, game, actor, class, false)
}

fn grant_offered_person(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    class: Class,
    check_recruitment: bool,
) -> Result<(), String> {
    let id = race_candidate_id(game, class).ok_or("no candidate")?;
    let player = game.players.get(actor).ok_or("unknown player")?;
    if !player.alive || player.kind != PlayerKind::Major {
        return Err("living major required".into());
    }
    if check_recruitment && !recruitment_eligible(rules, game, actor, player, id) {
        return Err(COMMAND_PREREQUISITES.into());
    }
    // Keep the banked points while using the race's points cost for recruitment effects.
    let points_cost = RecruitmentQuote::for_candidate(game, actor, id).points;
    let charge = RecruitmentCharge {
        payment: Payment::Points,
        cost: 0,
        points_after: None,
    };
    let plan = RecruitmentPlan::at_destination(rules, game, actor, id, charge, points_cost)
        .ok_or(COMMAND_PREREQUISITES)?;
    plan.apply(rules, game);
    Ok(())
}
pub(super) fn space_project(kind: ProjectKind) -> bool {
    crate::space_race::SpaceProject::from_kind(kind).is_some()
}

pub(super) fn recruitment_cities(player: &Player) -> Vec<CityId> {
    let mut cities = player.cities.clone();
    cities.sort_unstable_by_key(|id| (Some(*id) != player.capital, *id));
    cities
}

pub(super) fn recruitment_destination(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    class: Class,
) -> Option<PlotId> {
    let people = &game.systems.culture.people_effects;
    if class == Class::Prophet {
        rules
            .units
            .contains_key(UnitKind::GreatProphet)
            .then_some(())?;
        return last_prophet::stock_prophet_destination(game, actor);
    }
    let player = game.players.get(actor)?;
    let placement = GreatPersonPlacement::truth(rules, game);
    let city_destination = recruitment_cities(player).into_iter().find_map(|id| {
        let city = game.cities.get(id).filter(|city| city.owner == actor)?;
        placement.destination(rules, city, class == Class::Admiral, None)
    });
    city_destination.or_else(|| {
        if class == Class::Admiral {
            return None;
        }
        let start = City {
            owner: actor,
            plot: *people.starting_plots.get(&actor)?,
            ..City::default()
        };
        placement.destination(rules, &start, false, None)
    })
}

pub fn transfer_person_destination(
    rules: &Ruleset,
    game: &Game,
    person: u32,
    city: CityId,
) -> Option<PlotId> {
    let p = game.systems.culture.people.get(person as usize)?;
    person_transfer_destination(rules, game, p, city)
}

fn person_transfer_destination(
    rules: &Ruleset,
    game: &Game,
    p: &Person,
    city: CityId,
) -> Option<PlotId> {
    let c = game.cities.get(city)?;
    let (current, movement) = p.position(game)?;
    if c.owner != p.owner || !person_active(game, p) || movement.is_empty() {
        return None;
    }
    let origin = game
        .board
        .get(current)?
        .city
        .and_then(|id| game.cities.get(id))?;
    (origin.owner == p.owner && origin.plot == current).then_some(())?;
    GreatPersonPlacement::truth(rules, game).destination(
        rules,
        c,
        person_is_admiral(p),
        Some(current),
    )
}

pub(crate) struct PersonTransfer {
    person: u32,
    plot: PlotId,
    linked_unit: Option<UnitId>,
}

impl PersonTransfer {
    pub(crate) fn prepare(
        rules: &Ruleset,
        game: &Game,
        actor: PlayerId,
        person: u32,
        city: CityId,
    ) -> Result<Self, String> {
        living_major(game, actor)?;
        let p = game
            .systems
            .culture
            .people
            .get(person as usize)
            .filter(|p| p.owner == actor)
            .ok_or(COMMAND_PREREQUISITES)?;
        let plot =
            person_transfer_destination(rules, game, p, city).ok_or(COMMAND_PREREQUISITES)?;
        let linked_unit = match p.location {
            PersonLocation::Unit(unit) => Some(unit),
            _ => None,
        };
        Ok(Self {
            person,
            plot,
            linked_unit,
        })
    }

    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        if let Some(unit) = self.linked_unit {
            crate::tactics::detach_unit(rules, game, unit);
        }
        game.systems
            .culture
            .people_effects
            .person_waiting
            .remove(&self.person);
        move_person_to(game, self.person, self.plot, MovementPoints::ZERO);
        complete_action(rules, game)
    }
}

pub(crate) fn person_step_cost(from: &Plot, to: &Plot, river: bool) -> crate::MovementPoints {
    crate::query::movement::route_edge_cost(from, to, river).unwrap_or_else(|| {
        crate::MovementPoints::from_whole(
            1 + i32::from(to.hills)
                + i32::from(matches!(
                    to.feature,
                    Some(Feature::Woods | Feature::Rainforest | Feature::Marsh)
                ))
                + if river { 2 } else { 0 },
        )
    })
}

/// A successful activation/retirement, never recruitment, defeat or charge revocation.
/// Location is the expending person's tile, not a remote effect's target.
pub fn on_person_expenditure(rules: &Ruleset, game: &mut Game, actor: PlayerId, plot: PlotId) {
    let claim = person_expenditure_city(rules, game, actor, plot);
    finish_person_expenditure(rules, game, actor, claim);
}
/// Resolve before ability effects: annexing a neutral activation tile must not
/// retroactively turn an expenditure outside a city into one inside that city.
pub(super) fn person_expenditure_city(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    plot: PlotId,
) -> Option<(CityId, u32)> {
    if !game.board.get(plot).is_some_and(|p| p.owner == Some(actor)) {
        return None;
    }
    game.cities
        .iter()
        .filter(|(_, c)| c.owner == actor && c.territory.contains(&plot))
        .find_map(|(city, c)| {
            let count = c
                .districts
                .iter()
                .filter_map(|id| game.districts.get(*id))
                .filter(|d| d.city == city && crate::production::district_operational(d))
                .filter_map(|d| rules.districts.get(d.kind))
                .map(|d| d.great_person_expenditure_tiles)
                .max()
                .unwrap_or(0);
            (count > 0).then_some((city, count))
        })
}
fn finish_person_expenditure(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    claim: Option<(CityId, u32)>,
) {
    if let Some((city, count)) = claim
        && game.cities.get(city).is_some_and(|c| c.owner == actor)
    {
        crate::city_economy::grant_border_tiles(rules, game, city, count);
    }
}
/// Spend one successful activation charge and retire exactly once at zero.
pub(super) fn spend_person_charge(
    rules: &Ruleset,
    game: &mut Game,
    index: u32,
    claim: Option<(CityId, u32)>,
) {
    block_person_recovery(game, index);
    let p = &mut game.systems.culture.people[index as usize];
    let actor = p.owner;
    p.activations += 1;
    if p.charges == 1 {
        retire_person(rules, game, index as usize);
    } else {
        p.charges -= 1;
    }
    finish_person_expenditure(rules, game, actor, claim);
}

pub(super) fn retire_person(rules: &Ruleset, game: &mut Game, index: usize) {
    let p = &game.systems.culture.people[index];
    let owner = p.owner;
    let location = p.location;
    if location == PersonLocation::Retired {
        return;
    }

    let lost_standalone = living_standalone_person(game, index, p)
        && game.players.get(owner).is_some_and(|player| player.alive);
    mark_person_retired(game, index);
    if let PersonLocation::Unit(id) = location {
        if game.units.get(id).is_some_and(|unit| unit.owner == owner) {
            crate::engine::remove_unit(rules, game, id);
        }
    } else if lost_standalone {
        crate::engine::defeat::settle_stock_after_unit_loss(rules, game, owner);
    }
}

fn mark_person_retired(game: &mut Game, index: usize) {
    let p = &mut game.systems.culture.people[index];
    p.location = PersonLocation::Retired;
    p.charges = 0;
    game.units.remove_person_placement(index as u32);
    let effects = &mut game.systems.culture.people_effects;
    effects.person_movement_start.remove(&(index as u32));
    effects.person_damage.remove(&(index as u32));
    effects.person_recovery_blocked.remove(&(index as u32));
    effects.person_waiting.remove(&(index as u32));
}

pub(crate) fn retire_defeated_stock_people(game: &mut Game, owner: PlayerId) {
    for index in 0..game.systems.culture.people.len() {
        let p = &game.systems.culture.people[index];
        if p.owner == owner && p.location != PersonLocation::Retired {
            mark_person_retired(game, index);
        }
    }
}

pub(crate) fn has_living_standalone_person(game: &Game, owner: PlayerId) -> bool {
    game.systems
        .culture
        .people
        .iter()
        .enumerate()
        .any(|(index, p)| p.owner == owner && living_standalone_person(game, index, p))
}

fn living_standalone_person(game: &Game, index: usize, person: &Person) -> bool {
    match person.location {
        PersonLocation::OnMap { .. } => {
            person.charges > 0 && standalone_person_hp(game, index as u32) > 0
        }
        // A failed placement leaves a live registration, including zero-charge Prophets.
        PersonLocation::Unplaced => true,
        PersonLocation::Unit(_) | PersonLocation::Retired => false,
    }
}

/// Record an action that blocks round-close recovery.
pub(crate) fn block_person_recovery(game: &mut Game, index: u32) {
    {
        game.systems
            .culture
            .people_effects
            .person_recovery_blocked
            .insert(index);
    }
}

/// Current HP of a Great Person represented by `PersonLocation::OnMap`.
pub(crate) fn standalone_person_hp(game: &Game, index: u32) -> i32 {
    let damage = game
        .systems
        .culture
        .people_effects
        .person_damage
        .get(&index);
    STANDALONE_PERSON_MAX_HP - damage.copied().unwrap_or_default()
}

/// Apply combat damage, returning the prior HP and whether the victim was killed.
pub(crate) fn damage_standalone_person(
    rules: &Ruleset,
    game: &mut Game,
    index: u32,
    hit: i32,
) -> (i32, bool) {
    if game
        .systems
        .culture
        .people
        .get(index as usize)
        .and_then(Person::on_map)
        .is_none()
    {
        return (0, false);
    }
    let hp = standalone_person_hp(game, index);
    let remaining_hp = hp - hit;
    let killed = remaining_hp <= 0;
    if killed {
        retire_person(rules, game, index as usize);
    } else {
        game.systems
            .culture
            .people_effects
            .person_damage
            .insert(index, STANDALONE_PERSON_MAX_HP - remaining_hp);
    }
    (hp, killed)
}

/// Military entry displaces Great People, preserving ownership and recruited history.
/// With no available owned retreat site, remove the mobile actor.
pub fn on_hostile_person_entry(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    plot: PlotId,
) -> Vec<String> {
    on_hostile_person_entry_on_surface(rules, game, actor, plot, None)
}

/// Bridge water and deck occupants have separate military-entry callbacks.
pub fn on_hostile_person_entry_on_surface(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    plot: PlotId,
    surface: Option<bool>,
) -> Vec<String> {
    displace_people(rules, game, actor, plot, surface)
}

pub(crate) fn displace_abstract_city_garrison_people(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    plot: PlotId,
    events: &mut Vec<String>,
) {
    let defender = game.cities.get(city).unwrap().owner;
    // Standalone people have no unit plot-entry stamp. Use their saved order.
    let affected: Vec<_> = game
        .systems
        .culture
        .people
        .iter()
        .enumerate()
        .filter(|(_, p)| {
            p.owner == defender && p.charges > 0 && p.on_map().is_some_and(|(p, _)| p == plot)
        })
        .map(|(index, _)| index)
        .collect();
    for index in affected {
        if !try_retreat_person(rules, game, index, plot, Some(city), events) {
            retire_person(rules, game, index);
            events.push("great person removed: no city available for retreat".into());
        }
    }
}

pub(crate) fn retreat_city_garrison_unit(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    city: CityId,
    events: &mut Vec<String>,
) -> bool {
    {
        return try_retreat_stock_unit(rules, game, id, Some(city), events);
    }
}

fn displace_people(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    plot: PlotId,
    surface: Option<bool>,
) -> Vec<String> {
    // Standalone people retain their saved order and have no unit entry stamps.
    let affected: Vec<_> = game
        .systems
        .culture
        .people
        .iter()
        .enumerate()
        .filter(|(_, p)| {
            p.owner != actor
                && (p.on_map().is_some())
                && surface.is_none_or(|deck| match p.location {
                    PersonLocation::Unit(id) => game.units.get(id).is_some_and(|u| {
                        crate::bridges::deck_unit(rules, u.kind, u.embarked) == deck
                    }),
                    PersonLocation::OnMap { embarked, .. } => {
                        (!person_is_admiral(p) && !embarked) == deck
                    }
                    PersonLocation::Retired | PersonLocation::Unplaced => false,
                })
                && person_active(game, p)
                && p.position(game).is_some_and(|(current, _)| current == plot)
                && crate::systems::is_at_war(game, p.owner, actor)
        })
        .map(|(index, _)| index)
        .collect();
    let mut events = vec![];
    for index in affected {
        displace_hostile_person(rules, game, index, plot, &mut events);
    }
    {
        displace_stock_civilians(rules, game, actor, plot, surface, &mut events);
        return events;
    }
}

pub(crate) fn displace_hostile_person(
    rules: &Ruleset,
    game: &mut Game,
    index: usize,
    plot: PlotId,
    events: &mut Vec<String>,
) {
    if !try_retreat_person(rules, game, index, plot, None, events) {
        retire_person(rules, game, index);
        events.push("great person removed: no city available for retreat".into());
    }
}

fn displace_stock_civilians(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    plot: PlotId,
    surface: Option<bool>,
    events: &mut Vec<String>,
) {
    for id in game
        .units
        .ids_at_plot_in_entry_order(plot)
        .into_iter()
        .rev()
    {
        let eligible = game.units.get(id).is_some_and(|unit| {
            unit.hp > 0
                && crate::tactics::civilian_retreat::eligible_kind(rules, unit.kind)
                && surface.is_none_or(|deck| {
                    crate::bridges::deck_unit(rules, unit.kind, unit.embarked) == deck
                })
                && crate::systems::is_at_war(game, unit.owner, actor)
        });
        if eligible {
            displace_stock_civilian(rules, game, id, events);
        }
    }
}

pub(crate) fn displace_stock_civilian(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    events: &mut Vec<String>,
) {
    if !try_retreat_stock_unit(rules, game, id, None, events) {
        let unit = game.units.get(id).unwrap();
        events.push(format!(
            "{} removed: no district available for retreat",
            rules.units[unit.kind].name
        ));
        if unit.kind == UnitKind::GreatProphet {
            crate::lifecycle::destroy_unit_with_delayed_owner_slot(rules, game, id);
        } else {
            crate::lifecycle::remove_unit_with_delayed_owner_slot(rules, game, id);
        }
    }
}

fn try_retreat_stock_unit(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    excluded_city: Option<CityId>,
    events: &mut Vec<String>,
) -> bool {
    if !crate::tactics::civilian_retreat::try_retreat_unit(rules, game, id, excluded_city) {
        return false;
    }
    let unit = game.units.get(id).unwrap();
    let subject = game
        .systems
        .culture
        .people
        .iter()
        .find(|person| person.location == PersonLocation::Unit(id))
        .map_or_else(
            || rules.units[unit.kind].name.clone(),
            |person| format!("great person {}", person.definition),
        );
    events.push(format!("{subject} retreated"));
    true
}

pub(crate) fn try_retreat_person(
    rules: &Ruleset,
    game: &mut Game,
    index: usize,
    plot: PlotId,
    excluded_city: Option<CityId>,
    events: &mut Vec<String>,
) -> bool {
    let person = &game.systems.culture.people[index];
    let admiral = person_is_admiral(person);

    let to = {
        crate::tactics::civilian_retreat::destination(
            rules,
            game,
            person.owner,
            plot,
            if admiral { Domain::Sea } else { Domain::Land },
            excluded_city,
        )
    };
    let Some(to) = to else {
        return false;
    };
    if let PersonLocation::Unit(unit) = person.location {
        crate::tactics::detach_unit(rules, game, unit);
    }
    move_person_to(game, index as u32, to, crate::MovementPoints::ZERO);
    events.push(format!(
        "great person {} retreated",
        game.systems.culture.people[index].definition
    ));
    true
}

fn person_terrain_access(
    game: &Game,
    actor: PlayerId,
    owner: &Player,
    admiral: bool,
    t: &Plot,
) -> bool {
    if !crate::query::is_water(t) {
        return true;
    }
    (admiral
        || owner
            .technologies
            .contains(&crate::research::membership::TechnologyId::Shipbuilding))
        && (t.terrain != Terrain::Ocean
            || owner
                .technologies
                .contains(&crate::research::membership::TechnologyId::Cartography)
            || admiral && empire_bonus(game, actor, EmpireBonusKind::NavalOcean) > 0)
}
pub fn install_people_rules(rules: &mut Ruleset) {
    for (key, name, capacity) in [
        (ResourceKind::Toys, "Toys", 4),
        (ResourceKind::Cosmetics, "Cosmetics", 4),
        (ResourceKind::Jeans, "Jeans", 4),
        (ResourceKind::Perfume, "Perfume", 6),
    ] {
        rules.resources.insert(
            key,
            ResourceDef {
                name: name.into(),
                class: ResourceClass::Luxury,
                acquisition: ResourceAcquisition::Granted,
                amenity_cities: capacity,
                ..ResourceDef::default()
            },
        );
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum ChargeGrantSource {
    Mausoleum,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChargeGrantState {
    Active,
    Revoked,
}
/// Store the source and explicit revocation rather than deriving remaining charges in queries.
pub fn refresh_people_charge_grants(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    let owned =
        crate::ordinary_content::wonder_effects(rules, game, actor).any(|(_, _, effect)| {
            *effect == crate::ordinary_content::WonderEffect::EngineerChargeGrant
        });
    let state = &mut game.systems.culture;
    for (index, p) in state.people.iter_mut().enumerate() {
        if p.owner != actor || p.definition().class != Class::Engineer {
            continue;
        }
        let active =
            p.charge_grants.get(&ChargeGrantSource::Mausoleum) == Some(&ChargeGrantState::Active);
        if owned && !active && p.charges > 0 {
            p.charge_grants
                .insert(ChargeGrantSource::Mausoleum, ChargeGrantState::Active);
            p.charges += 1;
        }
        if !owned && active {
            p.charge_grants
                .insert(ChargeGrantSource::Mausoleum, ChargeGrantState::Revoked);
            p.charges = p.charges.saturating_sub(1);
            if p.charges == 0 {
                p.location = PersonLocation::Retired;
                game.units.remove_person_placement(index as u32);
                state
                    .people_effects
                    .person_movement_start
                    .remove(&(index as u32));
                state.people_effects.person_damage.remove(&(index as u32));
                state
                    .people_effects
                    .person_recovery_blocked
                    .remove(&(index as u32));
                state.people_effects.person_waiting.remove(&(index as u32));
            }
        }
    }
}

/// Reactions to one committed semantic fact; claim code never invokes these twice.
pub fn on_great_people_event(rules: &Ruleset, game: &mut Game, event: &crate::engine::GameEvent) {
    on_great_people_event_with_reports(rules, game, event);
}

pub(crate) fn on_great_people_event_with_reports(
    rules: &Ruleset,
    game: &mut Game,
    event: &crate::engine::GameEvent,
) -> Vec<String> {
    use crate::engine::GameEvent;
    match event {
        GameEvent::GreatPersonRecruited {
            actor,
            person,
            class,
            stock_closed_classes,
            ..
        } => {
            crate::civilization::complete::gp_recruit(game, *actor, *class);
            crate::diplomacy::settle_great_person_recruitment_quests(
                rules,
                game,
                *actor,
                *class,
                stock_closed_classes.as_deref(),
            );
            crate::environment::historic_moment(
                game,
                *actor,
                crate::environment::HistoricMoment::GreatPerson { person: *person },
            );
            use crate::research_boosts::{Event, Historical};
            let event = match class {
                Class::Scientist => Some(Historical::GreatScientistRecruited),
                Class::Artist => Some(Historical::GreatArtistRecruited),
                Class::Musician => Some(Historical::GreatMusicianRecruited),
                Class::Merchant => Some(Historical::GreatMerchantRecruited),
                Class::Prophet => Some(Historical::GreatProphetRecruited),
                _ => None,
            };
            if let Some(event) = event {
                crate::research_boosts::record(game, *actor, Event::Occurred(event));
            }
        }
        GameEvent::ProductionCompleted {
            actor,
            item: Production::District { kind, plot, .. },
            ..
        } if civilization::is_district(rules, *kind, DistrictKind::IndustrialZone)
            && empire_bonus(game, *actor, EmpireBonusKind::IndustrialCultureBomb) > 0 =>
        {
            return crate::civilization::complete::culture_bomb_with_reports(
                rules, game, *actor, *plot, true,
            );
        }
        GameEvent::ProductionCompleted {
            actor,
            item: Production::Wonder { kind, .. },
            ..
        } if rules.wonders.get(*kind).is_some_and(|w| {
            w.effects
                .contains(&crate::ordinary_content::WonderEffect::EngineerChargeGrant)
        }) =>
        {
            refresh_people_charge_grants(rules, game, *actor)
        }
        GameEvent::CityCaptured {
            actor,
            previous_owner,
            ..
        } => {
            refresh_people_charge_grants(rules, game, *actor);
            refresh_people_charge_grants(rules, game, *previous_owner);
        }
        GameEvent::CityLiberated { .. } => {
            let actors: Vec<_> = game.players.ids().collect();
            for actor in actors {
                refresh_people_charge_grants(rules, game, actor);
            }
        }
        _ => {}
    }
    Vec::new()
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PersonLocation {
    OnMap {
        plot: PlotId,
        movement: crate::MovementPoints,
        /// Land-person transport surface, retained even on bridge Coast tiles.
        /// Admirals are maritime units and always keep this false.
        embarked: bool,
    },
    Unit(UnitId),
    /// The awarded unit is registered without a plot after placement failed.
    Unplaced,
    Retired,
}
impl Person {
    pub fn definition(&self) -> &'static PersonDef {
        self.definition.definition()
    }

    pub fn embarked(&self, game: &Game) -> bool {
        match self.location {
            PersonLocation::OnMap { embarked, .. } => embarked,
            PersonLocation::Unit(id) => game.units.get(id).is_some_and(|u| u.embarked),
            PersonLocation::Retired | PersonLocation::Unplaced => false,
        }
    }
    pub fn on_map(&self) -> Option<(PlotId, crate::MovementPoints)> {
        match self.location {
            PersonLocation::OnMap { plot, movement, .. } => Some((plot, movement)),
            _ => None,
        }
    }
    pub fn position(&self, game: &Game) -> Option<(PlotId, crate::MovementPoints)> {
        match self.location {
            PersonLocation::OnMap { plot, movement, .. } => Some((plot, movement)),
            PersonLocation::Unit(id) => game.units.get(id).map(|u| (u.plot, u.movement)),
            PersonLocation::Retired | PersonLocation::Unplaced => None,
        }
    }
}
pub fn person_position(game: &Game, index: u32) -> Option<(PlotId, crate::MovementPoints)> {
    game.systems
        .culture
        .people
        .get(index as usize)?
        .position(game)
}
pub fn person_active(game: &Game, p: &Person) -> bool {
    match p.location {
        PersonLocation::OnMap { .. } => p.charges > 0,
        PersonLocation::Unit(id) => game.units.get(id).is_some_and(|u| u.charges > 0),
        PersonLocation::Retired | PersonLocation::Unplaced => false,
    }
}
pub fn move_person_to(game: &mut Game, index: u32, plot: PlotId, movement: crate::MovementPoints) {
    let embarked = !person_is_admiral(&game.systems.culture.people[index as usize])
        && game.board.get(plot).is_some_and(crate::query::is_water);
    move_person_on_surface(game, index, plot, movement, embarked);
}

fn move_person_on_surface(
    game: &mut Game,
    index: u32,
    plot: PlotId,
    movement: MovementPoints,
    embarked: bool,
) {
    match game.systems.culture.people[index as usize].location {
        PersonLocation::Unit(id) => {
            let u = game.units.place(id, plot).unwrap();
            u.mark_activity();
            u.embarked = embarked;
            u.movement = movement;
        }
        PersonLocation::OnMap { .. } => {
            block_person_recovery(game, index);
            game.units.place_person(index, plot);
            game.systems.culture.people[index as usize].location = PersonLocation::OnMap {
                plot,
                movement,
                embarked,
            }
        }
        PersonLocation::Retired | PersonLocation::Unplaced => {
            unreachable!("validated mobile person")
        }
    }
}
pub fn reconcile_people(rules: &Ruleset, game: &mut Game) {
    let mut engineer_owners: Vec<_> = game
        .systems
        .culture
        .people
        .iter()
        .filter(|person| person.definition().class == Class::Engineer)
        .map(|person| person.owner)
        .collect();
    engineer_owners.sort_unstable();
    engineer_owners.dedup();
    for owner in engineer_owners {
        if game.players.contains(owner) {
            refresh_people_charge_grants(rules, game, owner);
        }
    }
    let eliminated: Vec<_> = game
        .systems
        .culture
        .people
        .iter()
        .enumerate()
        .filter(|(_, p)| {
            !matches!(
                p.location,
                PersonLocation::Retired | PersonLocation::Unplaced
            ) && !game.players.get(p.owner).is_some_and(|owner| owner.alive)
        })
        .map(|(i, _)| i)
        .collect();
    for index in eliminated {
        retire_person(rules, game, index);
    }
    for (index, p) in game.systems.culture.people.iter_mut().enumerate() {
        match p.location {
            PersonLocation::OnMap { .. } if p.charges == 0 => {}
            PersonLocation::Unit(id) if !game.units.contains(id) => {}
            _ => continue,
        }
        p.location = PersonLocation::Retired;
        game.units.remove_person_placement(index as u32);
    }
    let effects = &mut game.systems.culture.people_effects;
    let on_map = |index: &u32| {
        game.systems
            .culture
            .people
            .get(*index as usize)
            .is_some_and(|person| person.on_map().is_some())
    };
    effects
        .person_movement_start
        .retain(|index, _| on_map(index));
    effects.person_damage.retain(|index, _| on_map(index));
    effects.person_recovery_blocked.retain(on_map);
    effects.person_waiting.retain(|index, _| on_map(index));
    effects
        .unit_movement
        .retain(|id, _| game.units.contains(*id));
    effects
        .unit_experience_percent
        .retain(|id, _| game.units.contains(*id));
}
/// Populate immutable point definitions after base and civilization content registration.
/// Values are public Civilopedia traits, not building-tier extrapolations.
pub fn finalize_people_metadata(rules: &mut Ruleset) {
    use Class::*;
    for (key, def) in rules.districts.iter_mut() {
        let base = Some(
            rules
                .unique_districts
                .get(key)
                .and_then(|u| u.replaces)
                .unwrap_or(key),
        );
        def.great_people_points = match key {
            DistrictKind::Lavra => vec![(Prophet, 200)],
            DistrictKind::RoyalNavyDockyard => vec![(Admiral, 200)],
            _ => match base {
                Some(DistrictKind::Campus) => vec![(Scientist, 100)],
                Some(DistrictKind::Encampment) => vec![(General, 100)],
                Some(DistrictKind::Harbor) => vec![(Admiral, 100)],
                Some(DistrictKind::IndustrialZone) => vec![(Engineer, 100)],
                Some(DistrictKind::CommercialHub) => vec![(Merchant, 100)],
                Some(DistrictKind::HolySite) => vec![(Prophet, 100)],
                Some(DistrictKind::TheaterSquare) => {
                    vec![(Writer, 100), (Artist, 100), (Musician, 100)]
                }
                _ => vec![],
            },
        };
    }
    for (key, def) in rules.buildings.iter_mut() {
        let base = rules
            .unique_content
            .buildings
            .get(key)
            .and_then(|u| u.replaces)
            .unwrap_or(key);
        def.great_people_points = match key {
            BuildingKind::Marae => vec![],
            BuildingKind::Tlachtli => vec![(General, 100)],
            BuildingKind::NavigationSchool => vec![(Scientist, 100), (Admiral, 100)],
            BuildingKind::QueensBibliotheque => vec![(Writer, 200), (Artist, 200), (Musician, 200)],
            _ => match base {
                BuildingKind::Library | BuildingKind::University | BuildingKind::ResearchLab => {
                    vec![(Scientist, 100)]
                }
                BuildingKind::Barracks
                | BuildingKind::Stable
                | BuildingKind::Armory
                | BuildingKind::MilitaryAcademy => vec![(General, 100)],
                BuildingKind::Lighthouse | BuildingKind::Shipyard | BuildingKind::Seaport => {
                    vec![(Admiral, 100)]
                }
                BuildingKind::Workshop
                | BuildingKind::Factory
                | BuildingKind::CoalPowerPlant
                | BuildingKind::OilPowerPlant
                | BuildingKind::NuclearPowerPlant => vec![(Engineer, 100)],
                BuildingKind::Market | BuildingKind::Bank | BuildingKind::StockExchange => {
                    vec![(Merchant, 100)]
                }
                BuildingKind::Shrine | BuildingKind::Temple => vec![(Prophet, 100)],
                BuildingKind::Amphitheater => vec![(Writer, 100)],
                BuildingKind::ArtMuseum | BuildingKind::ArchaeologicalMuseum => {
                    vec![(Writer, 100), (Artist, 200)]
                }
                BuildingKind::BroadcastCenter => vec![(Artist, 100), (Musician, 200)],
                _ => vec![],
            },
        };
    }
}
pub fn building_active(game: &Game, id: DistrictId, key: BuildingKind) -> bool {
    game.districts
        .get(id)
        .is_some_and(|d| d.building_operational(key))
}
/// A transient rate for each class, with presence tracked separately for policy-only forecasts.
#[derive(Default)]
pub(crate) struct GreatPersonPointRates {
    amounts: [i32; Class::ALL.len()],
    present: u16,
}

impl GreatPersonPointRates {
    const ALL_CLASSES: u16 = u16::MAX >> (u16::BITS as usize - Class::ALL.len());

    fn entry(&mut self, class: Class) -> &mut i32 {
        self.present |= 1 << class as usize;
        &mut self.amounts[class as usize]
    }

    pub(crate) fn add(&mut self, class: Class, amount: i32) {
        *self.entry(class) += amount;
    }

    pub(crate) fn amount(&self, class: Class) -> i32 {
        self.amounts[class as usize]
    }

    pub(super) fn iter(&self) -> impl Iterator<Item = (Class, i32)> + '_ {
        Class::ALL.into_iter().filter_map(|class| {
            (self.present & (1 << class as usize) != 0).then(|| (class, self.amount(class)))
        })
    }
}

/// Local sources receive local modifiers before the empire-wide class multiplier.
pub fn city_great_people_points(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
) -> BTreeMap<Class, i32> {
    let Some(c) = game.cities.get(city) else {
        return BTreeMap::new();
    };
    city_point_rates(
        rules,
        game,
        city,
        c,
        has_suzerain_ability(game, c.owner, SuzerainAbility::Bologna),
    )
    .iter()
    .collect()
}

fn city_point_rates(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    c: &City,
    has_bologna: bool,
) -> GreatPersonPointRates {
    let mut points = GreatPersonPointRates {
        present: GreatPersonPointRates::ALL_CLASSES,
        ..Default::default()
    };
    for (class, amount) in crate::modifier::wonder_great_person_points(rules, game, city) {
        points.add(class, amount);
    }
    let mut oracle = 0;
    for (_, id, effect) in crate::ordinary_content::wonder_effects(rules, game, c.owner) {
        if id == city
            && let crate::ordinary_content::WonderEffect::DistrictGreatPeople(amount) = effect
        {
            oracle += *amount;
        }
    }
    for id in &c.districts {
        let Some(d) = game.districts.get(*id) else {
            continue;
        };
        if crate::production::district_operational(d)
            && let Some(def) = rules.districts.get(d.kind)
        {
            for (class, n) in &def.great_people_points {
                points.add(*class, n + oracle);
            }
        }
        for key in d.intact_buildings() {
            if let Some(def) = rules.buildings.get(key) {
                for (class, n) in &def.great_people_points {
                    points.add(*class, *n);
                }
            }
        }
    }
    let bologna = has_bologna
        .then(|| crate::diplomacy::bologna_great_person_points(game, c))
        .unwrap_or_default();
    let civilization =
        crate::civilization::complete::city_great_person_bonuses(rules, game, city, c);
    for ((total, bologna), civilization) in points
        .amounts
        .iter_mut()
        .zip(bologna.amounts)
        .zip(civilization.amounts)
    {
        *total += bologna + civilization;
    }
    if game.systems.culture.corporations.enabled {
        let industries = c
            .territory
            .iter()
            .filter(|p| {
                game.board
                    .get(**p)
                    .and_then(|t| t.improvement.as_ref())
                    .is_some_and(|i| i.kind == ImprovementKind::Industry && !i.pillaged)
            })
            .count();
        points.add(Class::Merchant, industries as i32 * 100);
    }
    for (class, amount) in crate::religion::great_person_points(rules, game, city) {
        let total = points.entry(class);
        *total = total.saturating_add(amount);
    }
    let percent = 100 + crate::diplomacy::great_people_percent(game, city);
    for n in &mut points.amounts {
        *n = n.saturating_mul(percent) / 100;
    }
    points
}

pub fn great_people_points_per_turn(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
) -> BTreeMap<Class, i32> {
    player_great_person_point_rates(rules, game, actor)
        .iter()
        .collect()
}

pub(super) fn player_great_person_point_rates(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
) -> GreatPersonPointRates {
    let mut points = GreatPersonPointRates::default();
    let Some(p) = game.players.get(actor) else {
        return points;
    };
    let has_bologna =
        std::cell::LazyCell::new(|| has_suzerain_ability(game, actor, SuzerainAbility::Bologna));
    for &city in &p.cities {
        let Some(c) = game.cities.get(city) else {
            continue;
        };
        let bologna = if c.owner == actor {
            *has_bologna
        } else {
            has_suzerain_ability(game, c.owner, SuzerainAbility::Bologna)
        };
        let local = city_point_rates(rules, game, city, c, bologna);
        points.present |= local.present;
        for (total, amount) in points.amounts.iter_mut().zip(local.amounts) {
            *total += amount;
        }
    }
    let mut percent = 100
        + crate::government::abilities(rules, game, actor).map_or(0, |a| a.great_people_percent);
    crate::modifier::apply_great_person_point_policies(
        rules,
        game,
        actor,
        |class, amount| points.add(class, amount),
        &mut percent,
    );
    for class in Class::ALL {
        if points.present & (1 << class as usize) == 0 {
            continue;
        }
        let n = &mut points.amounts[class as usize];
        if crate::congress::great_person_points_blocked(game, class) {
            *n = 0;
            continue;
        }
        let class_percent =
            percent + crate::civilization::complete::gp_points_percent(game, actor, class) - 100
                + crate::congress::great_person_percent(game, class);
        *n = n.saturating_mul(class_percent.max(0)) / 100;
    }
    points
}

#[cfg(test)]
mod stock_timeline_tests {
    use super::*;
    use crate::{
        Simulator,
        rng::Rng,
        setup::{GameConfig, StartEra, new_game},
    };
    use std::sync::Arc;

    fn config(start_era: StartEra) -> GameConfig {
        GameConfig {
            start_era,
            major_players: 1,
            city_states: 0,
            barbarians: false,
            tribal_villages: false,
            ..GameConfig::default()
        }
    }

    fn opening_candidates(game: &Game) -> [Option<&'static str>; 9] {
        Class::ALL.map(|class| race_candidate(game, class).map(|d| d.id.key()))
    }

    #[test]
    fn pass_discounts_keep_lexical_save_keys() {
        let mut discounts = PersonPassDiscounts::default();
        discounts.insert(PersonDefId::Hypatia, 1200);
        discounts.insert(PersonDefId::Aethelflaed, 2400);
        let wire = r#"{"aethelflaed":2400,"hypatia":1200}"#;
        assert_eq!(serde_json::to_string(&discounts).unwrap(), wire);
        let restored: PersonPassDiscounts = serde_json::from_str(wire).unwrap();
        assert_eq!(restored.get(PersonDefId::Hypatia), Some(&1200));
        assert!(serde_json::from_str::<PersonPassDiscounts>(r#"{"unknown_person":100}"#).is_err());
    }

    #[test]
    fn stock_ancient_timeline_matches_native_choices_and_draws_once() {
        let rules = Ruleset::stock();
        let mut game = new_game(&rules, config(StartEra::Ancient)).unwrap();
        game.world.era = Era::Atomic;
        game.systems.culture.people_effects = PeopleState::default();
        game.rng.gameplay = Rng::stock_gameplay(798_475_381);
        let map = game.rng.map.clone();
        let policy = game.rng.policy.clone();

        initialize_people_races(&rules, &mut game);

        let expected = [
            "boudica",
            "gaius_duilius",
            "bi_sheng",
            "zhang_qian",
            "john_the_baptist",
            "hypatia",
            "qu_yuan",
            "hieronymus_bosch",
            "wolfgang_amadeus_mozart",
        ]
        .map(Some);
        assert_eq!(opening_candidates(&game), expected);
        assert_eq!(game.rng.gameplay, Rng::stock_gameplay(3_017_048_674));
        assert_eq!(game.rng.map, map);
        assert_eq!(game.rng.policy, policy);

        let initial = serde_json::to_string(&game).unwrap();
        initialize_people_races(&rules, &mut game);
        assert_eq!(opening_candidates(&game), expected);
        assert_eq!(serde_json::to_string(&game).unwrap(), initial);
    }

    #[test]
    fn stock_timeline_advances_past_an_era_with_no_eligible_individuals() {
        let rules = Ruleset::stock();
        let mut game = new_game(&rules, config(StartEra::Ancient)).unwrap();
        game.systems.culture.people_effects = PeopleState::default();
        game.systems
            .culture
            .claimed
            .extend([PersonDefId::Aryabhata, PersonDefId::Euclid]);
        game.systems.culture.skipped.insert_id(PersonDefId::Hypatia);
        let mut expected = game.rng.gameplay.clone();
        for size in [3, 3, 3, 3, 6, 3, 4, 4, 5] {
            expected.below(size).unwrap();
        }

        initialize_people_races(&rules, &mut game);

        assert_eq!(game.rng.gameplay, expected);
        assert_eq!(
            race_candidate(&game, Class::Scientist).unwrap().era,
            Era::Medieval
        );
    }

    #[test]
    fn stock_information_timeline_draws_singletons_and_preserves_empty_classes_on_save() {
        let rules = Arc::new(Ruleset::stock());
        let config = config(StartEra::Information);
        let participants = config.major_players + config.city_states + 2;
        let game = new_game(&rules, config).unwrap();
        let people = &game.systems.culture.people_effects;
        assert!(people.stock_timeline_initialized);
        assert_eq!(people.races.len(), 8);
        assert_eq!(race_candidate(&game, Class::Prophet).map(|d| d.era), None);
        assert!(!race_is_open(&game, Class::Prophet));
        assert_eq!(
            people.races[&Class::Admiral].definition,
            PersonDefId::ClancyFernando
        );
        assert_eq!(people.races[&Class::Writer].definition.key(), "karel_capek");
        assert!(Class::ALL.into_iter().all(|class| {
            race_candidate(&game, class).is_none_or(|d| d.era == Era::Information)
        }));

        let mut expected_rng = Rng::stock_gameplay(game.seed);
        // The stock catalog is shuffled once even with no City-States to seat.
        for size in (1..=crate::diplomacy::STOCK_CITY_STATES.len() as u32).rev() {
            expected_rng.below(size).unwrap();
        }
        crate::research::layout::generate(&rules, &mut expected_rng).unwrap();
        for _ in 0..participants * 128 {
            expected_rng.below(100).unwrap();
        }
        // Teddy's first Hidden Agenda and the Nationalism grant both precede these races.
        assert_eq!(expected_rng.below(20), Some(6));
        assert_eq!(expected_rng.below(38), Some(27));
        for size in [2, 1, 3, 3, 3, 1, 4, 2] {
            expected_rng.below(size).unwrap();
        }
        let named_volcanoes = game
            .systems
            .environment
            .volcano_sites
            .iter()
            .flatten()
            .filter(|site| site.name_ordinal.is_some())
            .count();
        for _ in 0..game.systems.geography.river_names.len() + named_volcanoes {
            expected_rng.next_u64();
        }
        // The Information Era start draws one era each for its six Antiquity
        // Sites and two Shipwrecks.
        for _ in 0..8 {
            expected_rng.next_u64();
        }
        assert_eq!(game.rng.gameplay, expected_rng);

        let simulator = Simulator::new(rules.clone(), game).unwrap();
        let expected = opening_candidates(&simulator.game);
        let saved = simulator.snapshot_json().unwrap();
        let mut loaded = Simulator::from_snapshot_json(rules.clone(), &saved).unwrap();
        initialize_people_races(&rules, &mut loaded.game);
        assert_eq!(opening_candidates(&loaded.game), expected);
        assert_eq!(loaded.snapshot_json().unwrap(), saved);

        loaded.game.world.era = Era::Renaissance;
        assert!(race_candidate(&loaded.game, Class::Prophet).is_none());
        assert!(!race_is_open(&loaded.game, Class::Prophet));
        assert_eq!(loaded.game.rng.gameplay, expected_rng);
    }

    fn person(key: &str) -> &'static PersonDef {
        PersonDefId::from_key(key).unwrap().definition()
    }

    fn system_command(command: Command) -> crate::Command {
        crate::Command::System(crate::systems::SystemCommand::Culture(command))
    }

    #[test]
    fn stock_recruit_and_patronage_use_the_removed_and_world_era_floors() {
        let rules = Arc::new(Ruleset::stock());
        let mut game = new_game(&rules, config(StartEra::Ancient)).unwrap();
        let class = Class::Scientist;
        let actor = PlayerId(0);
        let removed = person("isaac_newton");
        let removed_id = removed.id;
        let removed_cost = stock_race_base_cost(&game, removed);
        store_race(&mut game, removed_id, removed_cost);
        game.systems
            .culture
            .claimed
            .insert_id(PersonDefId::GalileoGalilei);
        let cost = stock_shared_cost(&game, removed_id);
        add_empire(
            &mut game,
            actor,
            EmpireBonusKind::FreePeoplePoints,
            cost - 123,
        );
        game.players
            .get_mut(actor)
            .unwrap()
            .great_people_points
            .insert_class(class, 123);
        let mut expected_rng = game.rng.gameplay.clone();
        expected_rng.below(1).unwrap();
        let map = game.rng.map.clone();
        let policy = game.rng.policy.clone();
        let mut sim = Simulator::new(rules.clone(), game).unwrap();

        sim.execute(
            actor,
            system_command(Command::Recruit {
                class,
                payment: Payment::Points,
            }),
        )
        .unwrap();

        assert!(sim.game.systems.culture.claimed.contains_id(removed.id));
        assert_eq!(
            race_candidate(&sim.game, class).unwrap().id,
            PersonDefId::EmilieDuChatelet
        );
        assert_eq!(sim.game.rng.gameplay, expected_rng);
        assert_eq!(
            sim.game.players.get(actor).unwrap().great_people_points[class],
            0
        );
        assert_eq!(
            empire_bonus(&sim.game, actor, EmpireBonusKind::FreePeoplePoints),
            cost - 123
        );
        let snapshot = sim.snapshot_json().unwrap();
        let mut sim = Simulator::from_snapshot_json(rules.clone(), &snapshot).unwrap();
        let next = PersonDefId::EmilieDuChatelet;
        let retained_price = stock_shared_cost(&sim.game, next);
        sim.game.world.era = Era::Industrial;
        assert_eq!(race_candidate_id(&sim.game, class), Some(next));
        assert_eq!(stock_shared_cost(&sim.game, next), retained_price);
        assert_eq!(sim.game.rng.gameplay, expected_rng);
        sim.game.players.get_mut(actor).unwrap().faith = 1_000_000.into();
        let pool = ["james_young", "charles_darwin", "dmitri_mendeleev"];
        let selected = pool[expected_rng.below(3).unwrap() as usize];
        sim.execute(
            actor,
            system_command(Command::Recruit {
                class,
                payment: Payment::Faith,
            }),
        )
        .unwrap();

        assert_eq!(race_candidate(&sim.game, class).unwrap().id.key(), selected);
        assert_eq!(sim.game.rng.gameplay, expected_rng);
        assert_eq!(sim.game.rng.map, map);
        assert_eq!(sim.game.rng.policy, policy);
    }

    #[test]
    fn stock_pass_hands_the_reservation_to_the_first_highest_affordable_rival() {
        let rules = Arc::new(Ruleset::stock());
        let mut game = new_game(
            &rules,
            GameConfig {
                major_players: 4,
                ..config(StartEra::Ancient)
            },
        )
        .unwrap();
        let class = Class::Scientist;
        let actor = PlayerId(0);
        let first_rival = PlayerId(1);
        let player = game.players.get_mut(actor).unwrap();
        player.research.selected = Some(crate::research::ResearchKey::Technology(
            crate::research::membership::TechnologyId::Pottery,
        ));
        player.civic_research.selected = Some(crate::research::ResearchKey::Civic(
            crate::research::membership::CivicId::CodeOfLaws,
        ));
        let id = race_candidate_id(&game, class).unwrap();
        let current = id.definition();
        let cost = stock_shared_cost(&game, id);
        let discounted = cost - cost / 500 * 100;
        assert!(!stock_can_pass(&rules, &game, actor, id));
        add_empire(&mut game, actor, EmpireBonusKind::FreePeoplePoints, cost);
        crate::culture::earn_person_points(&rules, &mut game, actor, class, 1);
        assert_eq!(stock_claimant(&game, current), Some(actor));
        for (rival, extra) in [(first_rival, 17), (PlayerId(2), 17), (PlayerId(3), 16)] {
            crate::culture::earn_person_points(&rules, &mut game, rival, class, discounted + extra);
        }
        let rng = game.rng.gameplay.clone();
        let mut sim = Simulator::new(rules.clone(), game).unwrap();
        let pass = system_command(Command::Pass { class });
        assert_eq!(
            sim.player_view().unwrap().obligations(),
            [crate::engine::Obligation::GreatPerson(class)]
        );
        assert!(sim.validate(actor, &crate::Command::EndTurn).is_err());
        assert!(
            sim.player_view()
                .unwrap()
                .action_space()
                .unwrap()
                .contains(&pass)
        );

        sim.execute(actor, pass.clone()).unwrap();

        assert_eq!(race_candidate(&sim.game, class).unwrap().id, current.id);
        assert_eq!(stock_shared_cost(&sim.game, id), discounted);
        assert_eq!(stock_claimant(&sim.game, current), Some(first_rival));
        assert_eq!(sim.game.rng.gameplay, rng);
        assert!(sim.game.systems.culture.people.is_empty());
        assert_eq!(
            sim.game.players.get(actor).unwrap().great_people_points[class],
            0
        );
        assert_eq!(
            empire_bonus(&sim.game, actor, EmpireBonusKind::FreePeoplePoints),
            cost
        );
        assert!(
            !sim.player_view()
                .unwrap()
                .action_space()
                .unwrap()
                .contains(&pass)
        );
        sim.game.active_player = first_rival;
        assert!(
            sim.player_view()
                .unwrap()
                .action_space()
                .unwrap()
                .contains(&pass)
        );
        assert!(
            sim.player_view()
                .unwrap()
                .obligations()
                .contains(&crate::engine::Obligation::GreatPerson(class))
        );
        for payment in [Payment::Gold, Payment::Faith] {
            assert!(prepare_recruitment(&rules, &sim.game, first_rival, class, &payment).is_err());
        }
        let saved = sim.snapshot_json().unwrap();
        let loaded = Simulator::from_snapshot_json(rules, &saved).unwrap();
        assert_eq!(stock_claimant(&loaded.game, current), Some(first_rival));
        assert_eq!(active_race_candidate_id(&loaded.game, class), Some(id));
        assert_eq!(stock_shared_cost(&loaded.game, id), discounted);
        assert_eq!(loaded.snapshot_json().unwrap(), saved);
    }

    #[test]
    fn stock_pass_out_counts_once_toward_the_prophet_cap_without_a_draw() {
        let rules = Ruleset::stock();
        let mut game = new_game(
            &rules,
            GameConfig {
                max_religions: Some(2),
                ..config(StartEra::Ancient)
            },
        )
        .unwrap();
        let actor = PlayerId(0);
        let class = Class::Prophet;
        let id = race_candidate_id(&game, class).unwrap();
        let current = id.definition();
        let past = super::super::roster::stock_timeline_definitions(class)
            .find(|person| person.id != current.id)
            .unwrap();
        game.systems.culture.claimed.insert_id(past.id);
        game.systems.culture.skipped.insert_id(past.id);
        assert_eq!(stock_prophet_timeline_count(&game), 2);
        let cost = stock_shared_cost(&game, id);
        crate::culture::earn_person_points(&rules, &mut game, actor, class, cost);
        let rng = game.rng.gameplay.clone();

        PersonPass::prepare(&rules, &game, actor, class)
            .unwrap()
            .apply(&rules, &mut game);

        assert!(game.systems.culture.skipped.contains_id(current.id));
        assert!(race_candidate(&game, class).is_none());
        assert_eq!(stock_prophet_timeline_count(&game), 2);
        assert_eq!(game.rng.gameplay, rng);
        game.world.era = Era::Renaissance;
        assert!(race_candidate(&game, class).is_none());
        assert_eq!(game.rng.gameplay, rng);
    }
}
