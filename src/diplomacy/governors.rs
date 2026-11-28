use super::*;
use crate::model::DistrictKind;
use crate::modifier::{
    Operation, Recipient, RecipientCondition, RecipientFacts, RecipientKind, Rule, Value,
};
use std::sync::LazyLock;

mod identity;
pub use identity::{GovernorIdentity, GovernorPromotionSet};

// The loaded stock promotion catalog includes a starting promotion for
// every Governor, including Ibrahim.
const STOCK_GOVERNOR_TITLE_CAP: u32 = (GovernorKind::ALL.len() + Promotion::ALL.len()) as u32;

impl Player {
    pub(crate) fn grant_governor_titles(&mut self, rules: &Ruleset, amount: u32) {
        if self.kind != PlayerKind::Major && rules.id == crate::content::STOCK_RULESET_ID {
            return;
        }
        let amount = match self.governor_titles_spent {
            Some(spent) => {
                let earned = self.governor_titles.saturating_add(spent);
                amount.min(STOCK_GOVERNOR_TITLE_CAP.saturating_sub(earned))
            }
            None => amount,
        };
        self.governor_titles = self.governor_titles.saturating_add(amount);
    }

    fn spend_governor_title(&mut self) {
        self.governor_titles -= 1;
        if let Some(spent) = &mut self.governor_titles_spent {
            *spent = spent.saturating_add(1);
        }
    }
}

impl Governor {
    /// Remaining owner activations to establish at this city under stock rules.
    /// Authored and older records quote the delay using their round-based clock.
    /// Unknown governor kinds have no defined delay. Eligibility and neutralization
    /// recovery must be checked separately. This query requires authoritative history:
    /// owner observations omit fogged foreign history, whose absence is not a full-delay quote.
    pub fn return_establishment_delay(&self, city: CityId, turn: u32) -> Option<u32> {
        let kind = self.kind.known()?;
        Some(self.return_delay_for_kind(city, turn, kind))
    }

    fn return_delay_for_kind(&self, city: CityId, turn: u32, kind: GovernorKind) -> u32 {
        let full_delay = kind.establishment();
        if let Some(establishment) = &self.stock_establishment {
            return full_delay
                .saturating_sub(establishment.tenure.get(&city).copied().unwrap_or(0));
        }
        if self.city == Some(city) {
            return self.established_turn.saturating_sub(turn);
        }
        let Some(&departure) = self.established_departures.get(&city) else {
            return full_delay;
        };
        let progress = match departure {
            GovernorDeparture::Established(_) => full_delay,
            GovernorDeparture::Partial { progress, .. } => progress,
        };
        let time_away = turn.saturating_sub(departure.turn());
        full_delay.saturating_sub(progress.saturating_sub(time_away))
    }

    pub fn is_established(&self, turn: u32) -> bool {
        let Some(city) = self.city else {
            return false;
        };
        if self.stock_establishment.is_none() {
            return self.established_turn <= turn;
        }
        self.return_establishment_delay(city, turn) == Some(0)
    }

    /// Remaining time after neutralization, measured in owner activations for stock rules.
    pub fn recovery_remaining(&self, turn: u32) -> u32 {
        if self.city.is_some() {
            return 0;
        }
        self.stock_establishment.as_ref().map_or_else(
            || self.established_turn.saturating_sub(turn),
            |establishment| establishment.recovery_remaining,
        )
    }

    fn begin_tracking_stock_establishment(&mut self, kind: GovernorKind, turn: u32) {
        if self.stock_establishment.is_some() {
            return;
        }
        let threshold = kind.establishment();
        let tenure = self
            .established_departures
            .keys()
            .copied()
            .chain(self.city)
            .filter_map(|city| {
                let progress =
                    threshold.saturating_sub(self.return_delay_for_kind(city, turn, kind));
                (progress > 0).then_some((city, progress))
            })
            .collect();
        self.stock_establishment = Some(StockGovernorEstablishment {
            tenure,
            recovery_remaining: self.recovery_remaining(turn),
        });
        self.established_departures.clear();
    }

    fn advance_stock_establishment(&mut self, kind: GovernorKind, turn: u32) -> Option<CityId> {
        let previous_turn = turn.saturating_sub(1);
        self.begin_tracking_stock_establishment(kind, previous_turn);
        let was_established = self.is_established(previous_turn);
        let establishment = self.stock_establishment.as_mut().unwrap();
        let threshold = kind.establishment();
        let assigned = self.city;
        establishment.tenure.retain(|&city, progress| {
            if Some(city) != assigned {
                *progress = progress.saturating_sub(1);
            }
            *progress != 0
        });
        if let Some(city) = assigned {
            let progress = establishment.tenure.entry(city).or_default();
            *progress = progress.saturating_add(1).min(threshold);
            if !was_established {
                self.established_turn = turn.saturating_add(threshold - *progress);
            }
            return (!was_established && *progress == threshold).then_some(city);
        }
        establishment.recovery_remaining = establishment.recovery_remaining.saturating_sub(1);
        self.established_turn = if establishment.recovery_remaining > 0 {
            turn.saturating_add(establishment.recovery_remaining)
        } else {
            0
        };
        None
    }
}

/// Owner-only Governor state with departure history limited to owned and visible known cities.
pub(crate) fn observed_governor(player: &Player, kind: GovernorKind) -> Option<Governor> {
    let mut governor = player
        .governors
        .iter()
        .find(|governor| governor.kind == kind)?
        .clone();
    let has_stock_departures = governor.stock_establishment.as_ref().is_some_and(|record| {
        record
            .tenure
            .keys()
            .any(|&city| governor.city != Some(city))
    });
    if !governor.established_departures.is_empty() || has_stock_departures {
        let known: BTreeSet<_> = player
            .cities
            .iter()
            .copied()
            .chain(
                player
                    .known_plots
                    .iter()
                    .filter(|(plot, _)| player.visible.contains(*plot))
                    .filter_map(|(_, plot)| plot.city),
            )
            .collect();
        governor
            .established_departures
            .retain(|city, _| known.contains(city));
        if let Some(establishment) = &mut governor.stock_establishment {
            establishment
                .tenure
                .retain(|city, _| governor.city == Some(*city) || known.contains(city));
        }
    }
    Some(governor)
}

/// Save progress earned in the current city, including credit carried into this stay.
fn depart_governor(governor: &mut Governor, turn: u32, stock: bool) -> Option<CityId> {
    let city = governor.city?;
    if stock && let Some(kind) = governor.kind.known() {
        governor.begin_tracking_stock_establishment(kind, turn);
        governor.city = None;
        governor.established_turn = 0;
        return Some(city);
    }
    governor.city = None;
    let remaining = governor.established_turn.saturating_sub(turn);
    let threshold = governor.kind.known().map_or(0, GovernorKind::establishment);
    let progress = threshold.saturating_sub(remaining);
    if remaining == 0 && threshold != 0 {
        governor
            .established_departures
            .insert(city, GovernorDeparture::Established(turn));
    } else if progress != 0 {
        governor
            .established_departures
            .insert(city, GovernorDeparture::Partial { turn, progress });
    } else {
        governor.established_departures.remove(&city);
    }
    governor.established_turn = 0;
    Some(city)
}

pub(super) fn validate_governor_memory_city(
    game: &Game,
    actor: PlayerId,
    player: &Player,
    kind: GovernorKind,
    city: CityId,
) -> Result<(), String> {
    let remembered = game
        .cities
        .get(city)
        .ok_or("missing remembered governor city")?;
    // War recalls a visitor. A change of city ownership clears the old city's tenure.
    if remembered.owner == actor
        || game.players.get(remembered.owner).is_some_and(|host| {
            (kind == GovernorKind::Amani && host.kind == PlayerKind::CityState)
                || (kind == GovernorKind::Ibrahim
                    && player.leader == "suleiman"
                    && host.kind == PlayerKind::Major)
        })
    {
        Ok(())
    } else {
        Err("invalid remembered governor city ownership".into())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum GovernorKind {
    Victor,
    Amani,
    Moksha,
    Magnus,
    Liang,
    Pingala,
    Reyna,
    Ibrahim,
}
impl GovernorKind {
    pub const ALL: [Self; 8] = [
        Self::Victor,
        Self::Amani,
        Self::Moksha,
        Self::Magnus,
        Self::Liang,
        Self::Pingala,
        Self::Reyna,
        Self::Ibrahim,
    ];
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.key() == key)
    }
    pub fn key(self) -> &'static str {
        match self {
            Self::Victor => "victor",
            Self::Amani => "amani",
            Self::Moksha => "moksha",
            Self::Magnus => "magnus",
            Self::Liang => "liang",
            Self::Pingala => "pingala",
            Self::Reyna => "reyna",
            Self::Ibrahim => "ibrahim",
        }
    }
    pub fn establishment(self) -> u32 {
        if matches!(self, Self::Victor | Self::Ibrahim) {
            3
        } else {
            5
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Promotion {
    GarrisonCommander,
    DefenseLogistics,
    Embrasure,
    AirDefenseInitiative,
    ArmsRaceProponent,
    Emissary,
    Affluence,
    LocalInformants,
    ForeignInvestor,
    Puppeteer,
    GrandInquisitor,
    LayingOnOfHands,
    CitadelOfGod,
    PatronSaint,
    DivineArchitect,
    SurplusLogistics,
    Provision,
    Industrialist,
    BlackMarketeer,
    VerticalIntegration,
    ZoningCommissioner,
    Aquaculture,
    ReinforcedMaterials,
    WaterWorks,
    ParksAndRecreation,
    Connoisseur,
    Researcher,
    Grants,
    Curator,
    SpaceInitiative,
    Harbormaster,
    ForestryManagement,
    TaxCollector,
    Contractor,
    RenewableSubsidizer,
    HeadFalconer,
    Serasker,
    KhassOdaBashi,
    CapouAgha,
    GrandVizier,
}
impl Promotion {
    pub const ALL: [Self; 40] = [
        Self::GarrisonCommander,
        Self::DefenseLogistics,
        Self::Embrasure,
        Self::AirDefenseInitiative,
        Self::ArmsRaceProponent,
        Self::Emissary,
        Self::Affluence,
        Self::LocalInformants,
        Self::ForeignInvestor,
        Self::Puppeteer,
        Self::GrandInquisitor,
        Self::LayingOnOfHands,
        Self::CitadelOfGod,
        Self::PatronSaint,
        Self::DivineArchitect,
        Self::SurplusLogistics,
        Self::Provision,
        Self::Industrialist,
        Self::BlackMarketeer,
        Self::VerticalIntegration,
        Self::ZoningCommissioner,
        Self::Aquaculture,
        Self::ReinforcedMaterials,
        Self::WaterWorks,
        Self::ParksAndRecreation,
        Self::Connoisseur,
        Self::Researcher,
        Self::Grants,
        Self::Curator,
        Self::SpaceInitiative,
        Self::Harbormaster,
        Self::ForestryManagement,
        Self::TaxCollector,
        Self::Contractor,
        Self::RenewableSubsidizer,
        Self::HeadFalconer,
        Self::Serasker,
        Self::KhassOdaBashi,
        Self::CapouAgha,
        Self::GrandVizier,
    ];
    pub fn kind(self) -> GovernorKind {
        match self {
            Self::HeadFalconer
            | Self::Serasker
            | Self::KhassOdaBashi
            | Self::CapouAgha
            | Self::GrandVizier => GovernorKind::Ibrahim,
            Self::GarrisonCommander
            | Self::DefenseLogistics
            | Self::Embrasure
            | Self::AirDefenseInitiative
            | Self::ArmsRaceProponent => GovernorKind::Victor,
            Self::Emissary
            | Self::Affluence
            | Self::LocalInformants
            | Self::ForeignInvestor
            | Self::Puppeteer => GovernorKind::Amani,
            Self::GrandInquisitor
            | Self::LayingOnOfHands
            | Self::CitadelOfGod
            | Self::PatronSaint
            | Self::DivineArchitect => GovernorKind::Moksha,
            Self::SurplusLogistics
            | Self::Provision
            | Self::Industrialist
            | Self::BlackMarketeer
            | Self::VerticalIntegration => GovernorKind::Magnus,
            Self::ZoningCommissioner
            | Self::Aquaculture
            | Self::ReinforcedMaterials
            | Self::WaterWorks
            | Self::ParksAndRecreation => GovernorKind::Liang,
            Self::Connoisseur
            | Self::Researcher
            | Self::Grants
            | Self::Curator
            | Self::SpaceInitiative => GovernorKind::Pingala,
            Self::Harbormaster
            | Self::ForestryManagement
            | Self::TaxCollector
            | Self::Contractor
            | Self::RenewableSubsidizer => GovernorKind::Reyna,
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Self::HeadFalconer => "head_falconer",
            Self::Serasker => "serasker",
            Self::KhassOdaBashi => "khass_oda_bashi",
            Self::CapouAgha => "capou_agha",
            Self::GrandVizier => "grand_vizier",
            Self::GarrisonCommander => "garrison_commander",
            Self::DefenseLogistics => "defense_logistics",
            Self::Embrasure => "embrasure",
            Self::AirDefenseInitiative => "air_defense_initiative",
            Self::ArmsRaceProponent => "arms_race_proponent",
            Self::Emissary => "emissary",
            Self::Affluence => "affluence",
            Self::LocalInformants => "local_informants",
            Self::ForeignInvestor => "foreign_investor",
            Self::Puppeteer => "puppeteer",
            Self::GrandInquisitor => "grand_inquisitor",
            Self::LayingOnOfHands => "laying_on_of_hands",
            Self::CitadelOfGod => "citadel_of_god",
            Self::PatronSaint => "patron_saint",
            Self::DivineArchitect => "divine_architect",
            Self::SurplusLogistics => "surplus_logistics",
            Self::Provision => "provision",
            Self::Industrialist => "industrialist",
            Self::BlackMarketeer => "black_marketeer",
            Self::VerticalIntegration => "vertical_integration",
            Self::ZoningCommissioner => "zoning_commissioner",
            Self::Aquaculture => "aquaculture",
            Self::ReinforcedMaterials => "reinforced_materials",
            Self::WaterWorks => "water_works",
            Self::ParksAndRecreation => "parks_and_recreation",
            Self::Connoisseur => "connoisseur",
            Self::Researcher => "researcher",
            Self::Grants => "grants",
            Self::Curator => "curator",
            Self::SpaceInitiative => "space_initiative",
            Self::Harbormaster => "harbormaster",
            Self::ForestryManagement => "forestry_management",
            Self::TaxCollector => "tax_collector",
            Self::Contractor => "contractor",
            Self::RenewableSubsidizer => "renewable_subsidizer",
        }
    }
    /// At least one listed parent is required; empty means an initial branch.
    pub fn prerequisites(self) -> &'static [Self] {
        use Promotion::*;
        match self {
            Embrasure => &[DefenseLogistics, GarrisonCommander],
            AirDefenseInitiative => &[Embrasure],
            ArmsRaceProponent => &[Embrasure],
            LocalInformants => &[Emissary],
            ForeignInvestor => &[Affluence],
            Puppeteer => &[LocalInformants, ForeignInvestor],
            CitadelOfGod => &[GrandInquisitor, LayingOnOfHands],
            PatronSaint => &[CitadelOfGod],
            DivineArchitect => &[CitadelOfGod],
            Industrialist => &[SurplusLogistics],
            BlackMarketeer => &[Provision],
            VerticalIntegration => &[Industrialist, BlackMarketeer],
            ReinforcedMaterials => &[ZoningCommissioner],
            WaterWorks => &[Aquaculture],
            ParksAndRecreation => &[ReinforcedMaterials, WaterWorks],
            Grants => &[Connoisseur, Researcher],
            Curator => &[Grants],
            SpaceInitiative => &[Grants],
            TaxCollector => &[Harbormaster, ForestryManagement],
            Contractor => &[TaxCollector],
            RenewableSubsidizer => &[TaxCollector],
            KhassOdaBashi => &[HeadFalconer],
            CapouAgha => &[Serasker],
            GrandVizier => &[KhassOdaBashi, CapouAgha],
            _ => &[],
        }
    }
}

static LOYALTY_PROMOTION_RULES: LazyLock<[(Promotion, Rule); 2]> = LazyLock::new(|| {
    use RecipientCondition::{DifferentOwner, OtherCity, SameOwner, WithinRadius};
    [
        (
            Promotion::GarrisonCommander,
            Rule {
                recipient: RecipientKind::City,
                conditions: vec![SameOwner, WithinRadius(9)],
                operations: vec![Operation::Add(Value::Loyalty(4))],
            },
        ),
        (
            Promotion::Emissary,
            Rule {
                recipient: RecipientKind::City,
                conditions: vec![DifferentOwner, OtherCity, WithinRadius(9)],
                operations: vec![Operation::Add(Value::Loyalty(-2))],
            },
        ),
    ]
});

fn loyalty_governors(
    game: &Game,
) -> impl Iterator<Item = (PlayerId, CityId, Promotion, &'static Rule)> {
    game.players
        .iter()
        .filter(|(_, player)| player.alive)
        .flat_map(move |(owner, player)| {
            LOYALTY_PROMOTION_RULES
                .iter()
                .filter_map(move |(promotion, rule)| {
                    let kind = promotion.kind();
                    let governor = player.governors.iter().find(|governor| {
                        governor.kind == kind
                            && governor.is_established(game.turn)
                            && governor.promotions.contains_id(*promotion)
                    })?;
                    let host = governor.city?;
                    valid_governor_city(game, owner, kind, host).ok()?;
                    Some((owner, host, *promotion, rule))
                })
        })
}

pub(super) fn governor_loyalty_auras(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    let Some(recipient) = RecipientFacts::resolve(rules, game, Recipient::City(city)) else {
        return 0;
    };
    loyalty_governors(game)
        .filter_map(|(owner, host, _, rule)| {
            recipient.assess(
                game,
                Some(host),
                owner,
                || game.cities.get(host).map(|city| city.plot),
                rule,
            )
        })
        .map(|adjustments| adjustments.add.loyalty)
        .sum()
}

pub(super) fn emissary_pressure_sources(
    game: &Game,
    target: CityId,
) -> impl Iterator<Item = PlayerId> {
    loyalty_governors(game).filter_map(move |(owner, host, promotion, _)| {
        let city = game.cities.get(target)?;
        let source = game.cities.get(host)?;
        (promotion == Promotion::Emissary
            && host != target
            && city.owner != owner
            && game
                .board
                .distance(city.plot, source.plot)
                .is_some_and(|distance| distance <= 10))
        .then_some(owner)
    })
}

pub(super) fn check_governor_leader(leader: &str, kind: GovernorKind) -> Result<(), &'static str> {
    if kind == GovernorKind::Ibrahim && leader != "suleiman" {
        return Err("Ibrahim requires Suleiman Kanuni");
    }
    Ok(())
}

pub(super) fn eligible_governor_destination(
    kind: GovernorKind,
    own: bool,
    known_peaceful_host: Option<(PlayerKind, bool)>,
) -> bool {
    own || matches!(
        (kind, known_peaceful_host),
        (GovernorKind::Amani, Some((PlayerKind::CityState, _)))
            | (GovernorKind::Ibrahim, Some((PlayerKind::Major, true)))
    )
}

pub(super) fn valid_governor_city(
    game: &Game,
    actor: PlayerId,
    kind: GovernorKind,
    city: CityId,
) -> Result<(), String> {
    let c = game.cities.get(city).ok_or("unknown governor city")?;
    let player = game.players.get(actor);
    check_governor_leader(player.map_or("", |p| &p.leader), kind)?;
    let own = c.owner == actor;
    let known_peaceful_host = if !own
        && matches!(kind, GovernorKind::Amani | GovernorKind::Ibrahim)
        && contact(game, actor, c.owner)
        && !is_at_war(game, actor, c.owner)
        && player
            .and_then(|p| p.known_plots.get(&c.plot))
            .is_some_and(|p| p.city == Some(city))
    {
        game.players
            .get(c.owner)
            .map(|host| (host.kind, host.capital == Some(city)))
    } else {
        None
    };
    if eligible_governor_destination(kind, own, known_peaceful_host) {
        Ok(())
    } else {
        Err("governor requires own city or known peaceful city-state for Amani".into())
    }
}

fn unassign_city_governor(game: &mut Game, actor: PlayerId, city: CityId, except: GovernorKind) {
    let stock = game.ruleset_id == crate::content::STOCK_RULESET_ID;
    if let Some(p) = game.players.get_mut(actor) {
        for g in &mut p.governors {
            if g.city == Some(city) && g.kind != except {
                depart_governor(g, game.turn, stock);
            }
        }
    }
    if let Some(c) = game.cities.get_mut(city)
        && c.owner == actor
    {
        c.governor = None;
    }
}

pub(super) fn check_appointment(titles: u32, appointed: bool) -> Result<(), &'static str> {
    if titles == 0 || appointed {
        Err("governor already appointed or no title available")
    } else {
        Ok(())
    }
}

pub(super) fn check_assignment(
    governor: &Governor,
    turn: u32,
    city: Option<CityId>,
) -> Result<(), &'static str> {
    if governor.recovery_remaining(turn) > 0 {
        return Err("governor is recovering from neutralization");
    }
    if governor.city == city {
        return Err("governor already has this assignment");
    }
    Ok(())
}

fn has_promotion_prerequisite(governor: &Governor, promotion: Promotion) -> bool {
    let parents = promotion.prerequisites();
    parents.is_empty() || parents.iter().any(|p| governor.promotions.contains_id(*p))
}

pub(super) fn check_promotion(
    governor: &Governor,
    titles: u32,
    promotion: Promotion,
) -> Result<(), &'static str> {
    if titles == 0
        || governor.kind != promotion.kind()
        || governor.promotions.contains_id(promotion)
    {
        return Err("invalid promotion or no title");
    }
    if !has_promotion_prerequisite(governor, promotion) {
        return Err("promotion prerequisite missing");
    }
    Ok(())
}

pub(crate) struct GovernorPlan {
    actor: PlayerId,
    kind: GovernorKind,
    change: GovernorChange,
}

enum GovernorChange {
    Appoint(GovernorPlacement),
    Assign {
        governor: usize,
        destination: Option<GovernorPlacement>,
    },
    Promote {
        governor: usize,
        promotion: Promotion,
    },
}

struct GovernorPlacement {
    city: CityId,
    established_turn: u32,
}

fn governor_index(player: &Player, kind: GovernorKind) -> Option<usize> {
    player.governors.iter().position(|g| g.kind == kind)
}

impl GovernorPlan {
    pub(crate) fn prepare(game: &Game, actor: PlayerId, command: &Command) -> Result<Self, String> {
        let player = diplomatic_actor(game, actor)?;
        require_diplomatic_actor_kind(player, false)?;
        let appointed = |kind| governor_index(player, kind).ok_or("governor not appointed");
        let (kind, change) = match *command {
            Command::AppointGovernor { kind, city } => {
                valid_governor_city(game, actor, kind, city)?;
                check_appointment(
                    player.governor_titles,
                    governor_index(player, kind).is_some(),
                )?;
                let destination = GovernorPlacement {
                    city,
                    established_turn: game.turn.saturating_add(kind.establishment()),
                };
                (kind, GovernorChange::Appoint(destination))
            }
            Command::AssignGovernor { kind, city } => {
                let governor = appointed(kind)?;
                let current = &player.governors[governor];
                check_assignment(current, game.turn, city)?;
                let destination = if let Some(city) = city {
                    valid_governor_city(game, actor, kind, city)?;
                    let delay = current.return_delay_for_kind(city, game.turn, kind);
                    Some(GovernorPlacement {
                        city,
                        established_turn: game.turn.saturating_add(delay),
                    })
                } else {
                    None
                };
                (
                    kind,
                    GovernorChange::Assign {
                        governor,
                        destination,
                    },
                )
            }
            Command::PromoteGovernor { kind, promotion } => {
                let governor = appointed(kind)?;
                check_promotion(
                    &player.governors[governor],
                    player.governor_titles,
                    promotion,
                )?;
                (
                    kind,
                    GovernorChange::Promote {
                        governor,
                        promotion,
                    },
                )
            }
            _ => unreachable!("governor preparation requires a governor command"),
        };
        Ok(Self {
            actor,
            kind,
            change,
        })
    }

    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        let Self {
            actor,
            kind,
            change,
        } = self;
        let stock = game.ruleset_id == crate::content::STOCK_RULESET_ID;
        let city_owner = |city| game.cities.get(city).map(|city| city.owner);
        let current_city =
            |governor: usize| game.players.get(actor).unwrap().governors[governor].city;
        let current_host = |governor: usize| current_city(governor).and_then(city_owner);
        let hosts = match &change {
            GovernorChange::Assign {
                governor,
                destination,
            } if kind == GovernorKind::Amani => [
                current_host(*governor),
                destination
                    .as_ref()
                    .and_then(|placement| city_owner(placement.city)),
            ],
            GovernorChange::Promote {
                governor,
                promotion: Promotion::Puppeteer,
            } => [current_host(*governor), None],
            _ => [None, None],
        };
        let power_cities = if stock {
            match &change {
                GovernorChange::Appoint(placement) => [Some(placement.city), None],
                GovernorChange::Assign {
                    governor,
                    destination,
                } => [
                    current_city(*governor),
                    destination.as_ref().map(|placement| placement.city),
                ],
                GovernorChange::Promote {
                    governor,
                    promotion: Promotion::RenewableSubsidizer,
                } => [current_city(*governor), None],
                _ => [None, None],
            }
        } else {
            [None, None]
        }
        .map(|city| city.map(|city| (city, has_renewable_subsidizer(game, city))));
        let previous = peaceful_suzerains(game, hosts.into_iter().flatten(), game.turn);
        match change {
            GovernorChange::Appoint(GovernorPlacement {
                city,
                established_turn,
            }) => {
                unassign_city_governor(game, actor, city, kind);
                let player = game.players.get_mut(actor).unwrap();
                player.spend_governor_title();
                player.governors.push(Governor {
                    kind: kind.into(),
                    city: Some(city),
                    established_turn,
                    stock_establishment: stock.then(StockGovernorEstablishment::default),
                    ..Governor::default()
                });
                mark_owned_governor_city(game, actor, kind, city);
                crate::congress::on_governor_changed(game, actor, kind.key());
            }
            GovernorChange::Assign {
                governor,
                destination,
            } => {
                apply_assignment(game, actor, kind, governor, destination);
            }
            GovernorChange::Promote {
                governor,
                promotion,
            } => {
                let player = game.players.get_mut(actor).unwrap();
                player.spend_governor_title();
                player.governors[governor].promotions.insert_id(promotion);
                crate::congress::on_governor_changed(game, actor, kind.key());
            }
        }
        let mut events = Vec::new();
        finish_action(rules, game, &mut events);
        let lost = lost_suzerainties(game, previous);
        expel_former_suzerains(rules, game, &lost, &mut events);
        if stock {
            for host in hosts.into_iter().flatten() {
                crate::environment::refresh_cardiff_power(rules, game, host);
            }
            for (city, had_bonus) in power_cities.into_iter().flatten() {
                if had_bonus != has_renewable_subsidizer(game, city) {
                    crate::environment::refresh_city_free_power(rules, game, city);
                }
            }
        }
        events
    }
}

pub(super) fn recall_governor(game: &mut Game, actor: PlayerId, kind: GovernorKind) {
    let governor = governor_index(game.players.get(actor).unwrap(), kind).unwrap();
    apply_assignment(game, actor, kind, governor, None);
}

fn apply_assignment(
    game: &mut Game,
    actor: PlayerId,
    kind: GovernorKind,
    governor: usize,
    destination: Option<GovernorPlacement>,
) {
    if let Some(placement) = &destination {
        unassign_city_governor(game, actor, placement.city, kind);
    }
    let stock = game.ruleset_id == crate::content::STOCK_RULESET_ID;
    let p = game.players.get_mut(actor).unwrap();
    let g = &mut p.governors[governor];
    if stock {
        g.begin_tracking_stock_establishment(kind, game.turn);
    }
    if let Some(old) = depart_governor(g, game.turn, stock).and_then(|id| game.cities.get_mut(id))
        && old.owner == actor
    {
        old.governor = None;
    }
    if let Some(GovernorPlacement {
        city,
        established_turn,
    }) = destination
    {
        g.established_departures.remove(&city);
        g.city = Some(city);
        g.established_turn = established_turn;
        mark_owned_governor_city(game, actor, kind, city);
    }
}

fn mark_owned_governor_city(game: &mut Game, actor: PlayerId, kind: GovernorKind, city: CityId) {
    if let Some(c) = game.cities.get_mut(city)
        && c.owner == actor
    {
        c.governor = Some(kind.key().into());
    }
}

/// Remove the city's own governor, retaining promotions and preventing reassignment during recovery.
pub(crate) fn neutralize_governor(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    turns: u32,
) -> bool {
    let Some(owner) = game.cities.get(city).map(|c| c.owner) else {
        return false;
    };
    let Some(kind) = neutralizable_governor(game, city).map(|g| g.kind.clone()) else {
        return false;
    };
    neutralize_assigned_governor(rules, game, owner, kind, turns)
}

pub(crate) fn neutralize_assigned_governor(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    kind: GovernorIdentity,
    turns: u32,
) -> bool {
    let stock = game.ruleset_id == crate::content::STOCK_RULESET_ID;
    let Some(governor) = game
        .players
        .get_mut(actor)
        .and_then(|player| player.governors.iter_mut().find(|g| g.kind == kind))
    else {
        return false;
    };
    let lost_renewable_bonus = stock
        && kind == GovernorKind::Reyna
        && governor.is_established(game.turn)
        && governor
            .promotions
            .contains_id(Promotion::RenewableSubsidizer);
    let Some(city) = depart_governor(governor, game.turn, stock) else {
        return false;
    };
    governor.established_turn = game.turn.saturating_add(turns);
    if let Some(establishment) = &mut governor.stock_establishment {
        establishment.recovery_remaining = turns;
    }
    if let Some(city) = game.cities.get_mut(city)
        && city.owner == actor
    {
        city.governor = None;
    }
    if lost_renewable_bonus {
        crate::environment::refresh_city_free_power(rules, game, city);
    }
    true
}

pub(super) fn has_renewable_subsidizer(game: &Game, city: CityId) -> bool {
    governor_has(
        game,
        city,
        GovernorKind::Reyna,
        Some(Promotion::RenewableSubsidizer),
    )
}

pub(crate) fn neutralizable_governor(game: &Game, city: CityId) -> Option<&Governor> {
    if game.ruleset_id != crate::content::STOCK_RULESET_ID {
        return established_governor(game, city);
    }
    let owner = game.cities.get(city)?.owner;
    game.players
        .get(owner)?
        .governors
        .iter()
        .find(|g| g.city == Some(city))
}

/// Reconstruct the stock clock at the saved round when loading a deadline-based game.
pub(crate) fn restore_legacy_stock_governor_establishment(game: &mut Game) {
    if game.ruleset_id != crate::content::STOCK_RULESET_ID {
        return;
    }
    for (_, player) in game.players.iter_mut() {
        for governor in &mut player.governors {
            if let Some(kind) = governor.kind.known() {
                governor.begin_tracking_stock_establishment(kind, game.turn);
            }
        }
    }
}

pub(super) fn advance_stock_governors(
    game: &mut Game,
    actor: PlayerId,
) -> Vec<(GovernorKind, CityId)> {
    let Some(player) = game.players.get_mut(actor).filter(|player| player.alive) else {
        return Vec::new();
    };
    player
        .governors
        .iter_mut()
        .filter_map(|governor| {
            let kind = governor.kind.known()?;
            let city = governor.advance_stock_establishment(kind, game.turn)?;
            Some((kind, city))
        })
        .collect()
}

pub fn established_governor(game: &Game, city: CityId) -> Option<&Governor> {
    let c = game.cities.get(city)?;
    game.players
        .get(c.owner)?
        .governors
        .iter()
        .find(|g| g.city == Some(city) && g.is_established(game.turn))
}
pub fn governor_has(
    game: &Game,
    city: CityId,
    kind: GovernorKind,
    promotion: Option<Promotion>,
) -> bool {
    established_governor(game, city)
        .is_some_and(|g| g.kind == kind && promotion.is_none_or(|p| g.promotions.contains_id(p)))
}
pub fn builder_charges(game: &Game, city: CityId) -> u32 {
    u32::from(governor_has(game, city, GovernorKind::Liang, None))
}
pub fn harvest_percent(game: &Game, city: CityId) -> i32 {
    if governor_has(game, city, GovernorKind::Magnus, None) {
        50
    } else {
        0
    }
}
pub fn settler_consumes_population(game: &Game, city: CityId) -> bool {
    !governor_has(game, city, GovernorKind::Magnus, Some(Promotion::Provision))
}
pub fn production_percent(game: &Game, city: CityId, production: &Production) -> i32 {
    if let Production::Project(key) = production
        && ((matches!(
            key.as_str(),
            "manhattan_project"
                | "operation_ivy"
                | "build_nuclear_device"
                | "build_thermonuclear_device"
        ) && governor_has(
            game,
            city,
            GovernorKind::Victor,
            Some(Promotion::ArmsRaceProponent),
        )) || (crate::space_race::SpaceProject::from_key(key).is_some()
            && governor_has(
                game,
                city,
                GovernorKind::Pingala,
                Some(Promotion::SpaceInitiative),
            )))
    {
        return 30;
    }
    if matches!(production, Production::District { .. })
        && governor_has(
            game,
            city,
            GovernorKind::Liang,
            Some(Promotion::ZoningCommissioner),
        )
    {
        20
    } else {
        0
    }
}
pub(crate) fn governor_housing_sources(
    evaluation: &mut crate::query::housing::HousingEvaluator<'_, '_>,
) {
    use crate::query::housing::{HousingEffect, HousingSource};
    let game = evaluation.game;
    let city = evaluation.city_id;
    if governor_has(game, city, GovernorKind::Liang, Some(Promotion::WaterWorks)) {
        evaluation.add(
            HousingSource::Governor(Promotion::WaterWorks),
            HousingEffect::WaterWorksDistricts(district_count(
                game,
                city,
                &[
                    DistrictKind::Neighborhood.as_str(),
                    DistrictKind::Aqueduct.as_str(),
                    DistrictKind::Bath.as_str(),
                    DistrictKind::Mbanza.as_str(),
                ],
            )),
        );
    }
}
pub fn city_housing(rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    crate::query::housing::subset_whole(rules, game, city, governor_housing_sources)
}
pub fn city_amenities(_rules: &Ruleset, game: &Game, city: CityId) -> i32 {
    if !governor_has(game, city, GovernorKind::Liang, Some(Promotion::WaterWorks)) {
        return 0;
    }
    district_count(
        game,
        city,
        &[DistrictKind::Canal.as_str(), DistrictKind::Dam.as_str()],
    )
}
fn district_count(game: &Game, city: CityId, kinds: &[&str]) -> i32 {
    game.cities.get(city).map_or(0, |c| {
        c.districts
            .iter()
            .filter(|&&id| {
                game.districts.get(id).is_some_and(|d| {
                    crate::production::district_operational(d) && kinds.contains(&d.kind.as_str())
                })
            })
            .count() as i32
    })
}
pub fn combat_bonus(game: &Game, city: CityId) -> i32 {
    if governor_has(game, city, GovernorKind::Victor, None) {
        5
    } else {
        0
    }
}
pub fn religious_strength_bonus(game: &Game, city: CityId) -> i32 {
    if governor_has(
        game,
        city,
        GovernorKind::Moksha,
        Some(Promotion::GrandInquisitor),
    ) {
        10
    } else {
        0
    }
}
pub fn religious_pressure_percent(game: &Game, city: CityId) -> i32 {
    if governor_has(game, city, GovernorKind::Moksha, None) {
        200
    } else {
        100
    }
}
pub fn city_yields(rules: &Ruleset, game: &Game, city: CityId) -> Yields {
    modify_city_yields(rules, game, city, Yields::ZERO)
}
/// Run once after ordinary city yields. Percentage effects include their own flat additions.
pub fn modify_city_yields(rules: &Ruleset, game: &Game, city: CityId, base: Yields) -> Yields {
    modify_city_yields_for_build(rules, game, city, base, false).0
}

#[derive(Default)]
pub(crate) struct CityYieldAdjustments {
    pub(crate) envoy_production: i32,
    pub(crate) stock_research_percent: Yields,
}

pub(crate) fn modify_city_yields_for_build(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    mut base: Yields,
    stock: bool,
) -> (Yields, CityYieldAdjustments) {
    let Some(c) = game.cities.get(city) else {
        return (base, CityYieldAdjustments::default());
    };
    let mut adjustments = CityYieldAdjustments::default();
    let mut envoy_yields = None;
    for (&cs, state) in &game.systems.diplomacy.city_states {
        let envoys = effective_envoys(game, c.owner, cs);
        if envoys == 0 || crate::systems::is_at_war(game, c.owner, cs) {
            continue;
        }
        use crate::tactics::RepairTarget;
        let field = match (state.category, &c.production) {
            (CityStateCategory::Scientific, _) => Some(&mut base.science),
            (CityStateCategory::Cultural, _) => Some(&mut base.culture),
            (CityStateCategory::Religious, _) => Some(&mut base.faith),
            (CityStateCategory::Trade, _) => Some(&mut base.gold),
            (CityStateCategory::Militaristic, Some(Production::Unit(_)))
            | (
                CityStateCategory::Industrial,
                Some(
                    Production::Building(_)
                    | Production::District { .. }
                    | Production::Wonder { .. },
                ),
            ) => Some(if stock {
                &mut adjustments.envoy_production
            } else {
                &mut base.production
            }),
            (
                CityStateCategory::Industrial,
                Some(Production::Repair(RepairTarget::Building { .. } | RepairTarget::Wonder(_))),
            ) if stock => Some(&mut adjustments.envoy_production),
            _ => None,
        };
        if let Some(field) = field {
            let bonus = envoy_yields
                .get_or_insert_with(|| EnvoyCityYields::new(rules, game, city, c))
                .amount(state.category, envoys);
            *field = field.saturating_add(bonus);
        }
        if state.identity.key() == "antananarivo" && suzerain(game, cs) == Some(c.owner) {
            let n = game
                .systems
                .culture
                .people
                .iter()
                .filter(|p| p.owner == c.owner)
                .count()
                .min(15) as i32;
            if stock {
                adjustments.stock_research_percent.culture += n * 2;
            } else {
                base.culture = base.culture.saturating_add(percent(base.culture, n * 2));
            }
        }
    }
    if let Some(g) = established_governor(game, city) {
        let pop = (c.population.min(i32::MAX as u32 / 100) as i32) * 100;
        match g.kind.known() {
            Some(GovernorKind::Pingala) => {
                if g.promotions.contains_id(Promotion::Connoisseur) {
                    base.culture = base.culture.saturating_add(pop);
                }
                if g.promotions.contains_id(Promotion::Researcher) {
                    base.science = base.science.saturating_add(pop);
                }
                if stock {
                    adjustments.stock_research_percent.culture += 15;
                    adjustments.stock_research_percent.science += 15;
                } else {
                    base.culture = base.culture.saturating_add(percent(base.culture, 15));
                    base.science = base.science.saturating_add(percent(base.science, 15));
                }
            }
            Some(GovernorKind::Moksha) => {
                base.faith = base.faith.saturating_add(
                    c.districts
                        .iter()
                        .filter(|&&id| {
                            game.districts.get(id).is_some_and(|d| {
                                crate::production::district_operational(d)
                                    && !matches!(
                                        d.kind,
                                        DistrictKind::CityCenter
                                            | DistrictKind::Aqueduct
                                            | DistrictKind::Dam
                                            | DistrictKind::Canal
                                            | DistrictKind::Neighborhood
                                    )
                            })
                        })
                        .count() as i32
                        * 200,
                )
            }
            Some(GovernorKind::Reyna) => {
                base.gold = base.gold.saturating_add(
                    game.trade_routes
                        .iter()
                        .filter(|(_, r)| r.owner != c.owner && r.destination == city)
                        .count() as i32
                        * 300,
                );
                if g.promotions.contains_id(Promotion::TaxCollector) {
                    base.gold = base.gold.saturating_add(pop.saturating_mul(2));
                }
                if g.promotions.contains_id(Promotion::ForestryManagement) {
                    base.gold = base.gold.saturating_add(
                        c.territory
                            .iter()
                            .filter(|&&id| {
                                game.board
                                    .get(id)
                                    .is_some_and(|p| p.feature.is_some() && p.improvement.is_none())
                            })
                            .count() as i32
                            * 200,
                    );
                }
            }
            _ => {}
        }
    }
    base.gold = base
        .gold
        .saturating_add(renewable_extra_power(game, city) as i32 * 100);
    if governor_has(
        game,
        city,
        GovernorKind::Magnus,
        Some(Promotion::Industrialist),
    ) {
        let plants = game
            .cities
            .get(city)
            .into_iter()
            .flat_map(|c| &c.districts)
            .filter_map(|&id| game.districts.get(id))
            .filter(|d| crate::production::district_operational(d))
            .map(|d| {
                d.operating_buildings()
                    .filter(|k| {
                        matches!(
                            k.as_str(),
                            "coal_power_plant" | "oil_power_plant" | "nuclear_power_plant"
                        )
                    })
                    .count()
            })
            .sum::<usize>();
        base.production = base.production.saturating_add(plants as i32 * 200);
    }
    (base, adjustments)
}

fn percent(value: i32, percentage: i32) -> i32 {
    (i64::from(value) * i64::from(percentage) / 100).clamp(i64::from(i32::MIN), i64::from(i32::MAX))
        as i32
}
/// Extra cultural border growth, excluding the base 100 percent.
pub fn border_growth_percent(game: &Game, city: CityId) -> i32 {
    if governor_has(game, city, GovernorKind::Reyna, None) {
        20
    } else {
        0
    }
}

/// Extra adjacency yields; caller adds this to the ordinary district adjacency.
pub fn adjacency_bonus(game: &Game, city: CityId, kind: &str, base: Yields) -> Yields {
    if matches!(
        DistrictKind::from_key(kind),
        Some(DistrictKind::CommercialHub | DistrictKind::Harbor)
    ) && governor_has(
        game,
        city,
        GovernorKind::Reyna,
        Some(Promotion::Harbormaster),
    ) {
        Yields {
            gold: base.gold,
            ..Yields::ZERO
        }
    } else {
        Yields::ZERO
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GovernorPurchaseCurrency {
    Gold,
    Faith,
}
pub fn district_purchase_currency(game: &Game, city: CityId) -> Option<GovernorPurchaseCurrency> {
    if governor_has(game, city, GovernorKind::Reyna, Some(Promotion::Contractor)) {
        Some(GovernorPurchaseCurrency::Gold)
    } else if governor_has(
        game,
        city,
        GovernorKind::Moksha,
        Some(Promotion::DivineArchitect),
    ) {
        Some(GovernorPurchaseCurrency::Faith)
    } else {
        None
    }
}
pub fn strategic_resource_requirement_percent(game: &Game, city: CityId) -> i32 {
    if governor_has(
        game,
        city,
        GovernorKind::Magnus,
        Some(Promotion::BlackMarketeer),
    ) {
        20
    } else {
        100
    }
}
pub fn trained_unit_experience(game: &Game, city: CityId) -> u32 {
    if governor_has(game, city, GovernorKind::Victor, Some(Promotion::Embrasure)) {
        15
    } else {
        0
    }
}
pub fn district_purchase_cost_percent(_game: &Game, _city: CityId) -> i32 {
    100
}
pub fn growth_percent(game: &Game, city: CityId) -> i32 {
    if governor_has(
        game,
        city,
        GovernorKind::Magnus,
        Some(Promotion::SurplusLogistics),
    ) {
        20
    } else {
        0
    }
}
pub fn incoming_domestic_route_food(game: &Game, city: CityId) -> i32 {
    if governor_has(
        game,
        city,
        GovernorKind::Magnus,
        Some(Promotion::SurplusLogistics),
    ) {
        200
    } else {
        0
    }
}
pub fn great_people_percent(game: &Game, city: CityId) -> i32 {
    if governor_has(game, city, GovernorKind::Pingala, Some(Promotion::Grants)) {
        100
    } else {
        0
    }
}
pub fn great_work_tourism_percent(
    game: &Game,
    city: CityId,
    kind: crate::culture::WorkKind,
) -> i32 {
    if matches!(
        kind,
        crate::culture::WorkKind::Art(_)
            | crate::culture::WorkKind::Writing
            | crate::culture::WorkKind::Music
    ) && governor_has(game, city, GovernorKind::Pingala, Some(Promotion::Curator))
    {
        100
    } else {
        0
    }
}
pub fn ignores_foreign_religious_pressure(game: &Game, city: CityId, religion: ReligionId) -> bool {
    governor_has(
        game,
        city,
        GovernorKind::Moksha,
        Some(Promotion::CitadelOfGod),
    ) && game
        .cities
        .get(city)
        .and_then(|c| game.players.get(c.owner))
        .and_then(|p| p.religion)
        .is_some_and(|own| own != religion)
}
pub fn religious_extra_promotions(game: &Game, city: CityId, kind: &str) -> u32 {
    u32::from(
        matches!(kind, "apostle" | "warrior_monk")
            && governor_has(
                game,
                city,
                GovernorKind::Moksha,
                Some(Promotion::PatronSaint),
            ),
    )
}
pub fn building_completion_faith(game: &Game, city: CityId, cost: i32) -> i32 {
    if governor_has(
        game,
        city,
        GovernorKind::Moksha,
        Some(Promotion::CitadelOfGod),
    ) {
        cost / 4
    } else {
        0
    }
}
pub fn environmental_damage_immune(game: &Game, city: CityId) -> bool {
    governor_has(
        game,
        city,
        GovernorKind::Liang,
        Some(Promotion::ReinforcedMaterials),
    )
}
pub fn allows_improvement(game: &Game, city: CityId, kind: &str) -> bool {
    match kind {
        "fishery" => governor_has(
            game,
            city,
            GovernorKind::Liang,
            Some(Promotion::Aquaculture),
        ),
        "city_park" => governor_has(
            game,
            city,
            GovernorKind::Liang,
            Some(Promotion::ParksAndRecreation),
        ),
        _ => false,
    }
}
pub fn defensive_unit_bonus(game: &Game, owner: PlayerId, plot: PlotId) -> i32 {
    game.cities
        .iter()
        .filter(|(id, c)| {
            c.owner == owner
                && c.territory.contains(&plot)
                && governor_has(
                    game,
                    *id,
                    GovernorKind::Victor,
                    Some(Promotion::GarrisonCommander),
                )
        })
        .map(|_| 5)
        .max()
        .unwrap_or(0)
}
pub fn extra_city_ranged_attacks(game: &Game, city: CityId) -> u32 {
    u32::from(governor_has(
        game,
        city,
        GovernorKind::Victor,
        Some(Promotion::Embrasure),
    ))
}
pub fn prevents_siege(game: &Game, city: CityId) -> bool {
    governor_has(
        game,
        city,
        GovernorKind::Victor,
        Some(Promotion::DefenseLogistics),
    )
}
pub fn anti_air_bonus(game: &Game, owner: PlayerId, plot: PlotId) -> i32 {
    game.cities
        .iter()
        .filter(|(id, c)| {
            c.owner == owner
                && c.territory.contains(&plot)
                && governor_has(
                    game,
                    *id,
                    GovernorKind::Victor,
                    Some(Promotion::AirDefenseInitiative),
                )
        })
        .map(|_| 25)
        .max()
        .unwrap_or(0)
}
pub fn spy_defense_levels(game: &Game, city: CityId) -> i32 {
    if governor_has(
        game,
        city,
        GovernorKind::Amani,
        Some(Promotion::LocalInformants),
    ) {
        3
    } else {
        0
    }
}
pub(crate) fn forestry_management_source_city(
    game: &Game,
    plot: PlotId,
    source: &Plot,
    is_natural_wonder: bool,
) -> Option<CityId> {
    if source.improvement.is_some() {
        return None;
    }
    let owner = source.owner?;
    let reyna = game.players.get(owner)?.governors.iter().find(|governor| {
        governor.kind == GovernorKind::Reyna
            && governor.is_established(game.turn)
            && governor
                .promotions
                .contains_id(Promotion::ForestryManagement)
    })?;
    let city = reyna.city?;
    game.cities
        .get(city)
        .filter(|city| city.owner == owner && city.territory.contains(&plot))?;
    forestry_management_source_feature(
        source,
        is_natural_wonder,
        game.systems.environment.hazards.get(&plot),
    )
    .then_some(city)
}

pub(crate) fn forestry_management_source_feature(
    source: &Plot,
    is_natural_wonder: bool,
    hazard: Option<&crate::environment::HazardMetadata>,
) -> bool {
    is_natural_wonder
        || source.feature.is_some()
        || hazard.is_some_and(|hazard| {
            !hazard.submerged
                && (hazard.volcano && source.terrain == Terrain::Mountain
                    || hazard.volcanic_soil && crate::query::is_passable_land(source))
        })
}

/// Appeal provided to `plot` by unimproved features in `city` with Forestry Management.
pub fn feature_appeal_bonus(game: &Game, city: CityId, plot: PlotId) -> i16 {
    if !governor_has(
        game,
        city,
        GovernorKind::Reyna,
        Some(Promotion::ForestryManagement),
    ) || game
        .board
        .get(plot)
        .is_none_or(|p| p.terrain == Terrain::Mountain)
        || crate::geography::natural_wonder_at(game, plot).is_some()
    {
        return 0;
    }
    let mut neighbor_ids = [PlotId(0); 6];
    game.board
        .neighbors_into(plot, &mut neighbor_ids)
        .iter()
        .filter(|&&neighbor| {
            let source = game.board.get(neighbor).unwrap();
            let is_natural_wonder = crate::geography::natural_wonder_at(game, neighbor).is_some();
            forestry_management_source_city(game, neighbor, source, is_natural_wonder) == Some(city)
        })
        .count() as i16
}
pub fn renewable_extra_power(game: &Game, city: CityId) -> u32 {
    if !governor_has(
        game,
        city,
        GovernorKind::Reyna,
        Some(Promotion::RenewableSubsidizer),
    ) {
        return 0;
    }
    2 * crate::environment::renewable_installations(game, city).count() as u32
}
pub fn industrialist_power_per_resource(game: &Game, city: CityId) -> u32 {
    u32::from(governor_has(
        game,
        city,
        GovernorKind::Magnus,
        Some(Promotion::Industrialist),
    ))
}
pub fn strategic_extraction_bonus(game: &Game, city: CityId) -> i32 {
    i32::from(governor_has(
        game,
        city,
        GovernorKind::Victor,
        Some(Promotion::DefenseLogistics),
    ))
}
pub fn regional_industrial_stacks(game: &Game, city: CityId) -> bool {
    governor_has(
        game,
        city,
        GovernorKind::Magnus,
        Some(Promotion::VerticalIntegration),
    )
}
pub fn validate_governor_promotions(governor: &Governor) -> Result<(), String> {
    let first_unknown = governor.promotions.first_unknown();
    for promotion in governor.promotions.known_in_key_order() {
        if governor.kind != promotion.kind()
            || first_unknown.is_some_and(|key| key < promotion.key())
        {
            return Err("invalid governor promotion".into());
        }
        if !has_promotion_prerequisite(governor, promotion) {
            return Err("persisted governor promotion prerequisite missing".into());
        }
    }
    if first_unknown.is_some() {
        return Err("invalid governor promotion".into());
    }
    Ok(())
}
fn foreign_ibrahim(game: &Game, actor: PlayerId, target: PlayerId, promotion: Promotion) -> bool {
    game.players.get(actor).is_some_and(|p| {
        p.governors.iter().any(|g| {
            g.kind == GovernorKind::Ibrahim
                && g.is_established(game.turn)
                && g.promotions.contains_id(promotion)
                && g.city.and_then(|id| game.cities.get(id)).is_some_and(|c| {
                    c.owner == target
                        && game
                            .players
                            .get(target)
                            .is_some_and(|p| p.capital == g.city)
                })
        })
    })
}
pub fn ibrahim_blocks_pressure(game: &Game, actor: PlayerId, source: PlayerId) -> bool {
    foreign_ibrahim(game, actor, source, Promotion::GrandVizier)
}
pub fn ibrahim_alliance_experience(game: &Game, actor: PlayerId, partner: PlayerId) -> u32 {
    if foreign_ibrahim(game, actor, partner, Promotion::KhassOdaBashi) {
        50
    } else {
        0
    }
}
pub fn ibrahim_grievance_decay(game: &Game, actor: PlayerId, victim: PlayerId) -> i32 {
    i32::from(foreign_ibrahim(game, actor, victim, Promotion::CapouAgha))
}
pub fn ibrahim_combat_bonus(
    game: &Game,
    actor: PlayerId,
    plot: PlotId,
    attacking_district: bool,
) -> i32 {
    let Some(p) = game.players.get(actor) else {
        return 0;
    };
    p.governors
        .iter()
        .filter(|g| g.kind == GovernorKind::Ibrahim && g.is_established(game.turn))
        .filter_map(|g| g.city.and_then(|id| game.cities.get(id)).map(|c| (g, c)))
        .map(|(g, c)| {
            let head = if c.territory.contains(&plot)
                && g.promotions.contains_id(Promotion::HeadFalconer)
            {
                5
            } else {
                0
            };
            let serasker = if attacking_district
                && g.promotions.contains_id(Promotion::Serasker)
                && game.board.distance(c.plot, plot).is_some_and(|d| d <= 10)
            {
                10
            } else {
                0
            };
            head + serasker
        })
        .max()
        .unwrap_or(0)
}
