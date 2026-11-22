use super::*;

const Q8: i64 = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
enum Fuel {
    Coal,
    Oil,
    Uranium,
}

impl Fuel {
    fn from_key(key: &str) -> Option<Self> {
        match key {
            "coal" => Some(Self::Coal),
            "oil" => Some(Self::Oil),
            "uranium" => Some(Self::Uranium),
            _ => None,
        }
    }

    fn carbon_weight(self) -> i64 {
        match self {
            Self::Coal => 3280,
            Self::Oil => 1960,
            Self::Uranium => 768,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CarbonUsage {
    Building,
    Project,
    Route,
    Unit,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct FuelConsumption {
    raw_q8: i64,
    weighted_q8: i64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
struct PlayerCarbon {
    fuel: BTreeMap<Fuel, FuelConsumption>,
    sequestered: i64,
    /// The pre-ledger raw balance of a legacy or authored game.
    #[serde(default, skip_serializing_if = "is_zero")]
    legacy_raw: i32,
}

fn is_zero(amount: &i32) -> bool {
    *amount == 0
}

impl PlayerCarbon {
    fn footprint(&self, speed: u32) -> i64 {
        let weighted: i128 = self
            .fuel
            .iter()
            .map(|(&fuel, amount)| {
                i128::from(amount.weighted_q8 / Q8) * i128::from(fuel.carbon_weight())
            })
            .sum();
        let net = (weighted + i128::from(self.legacy_raw)) / i128::from(speed) * 100
            - i128::from(self.sequestered);
        (net / 1000).clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64
    }

    fn compatibility_raw(&self) -> i128 {
        let weighted: i128 = self
            .fuel
            .iter()
            .map(|(&fuel, amount)| {
                i128::from(amount.weighted_q8) * i128::from(fuel.carbon_weight())
            })
            .sum();
        weighted / i128::from(Q8) - i128::from(self.sequestered)
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct CarbonLedger {
    players: BTreeMap<PlayerId, PlayerCarbon>,
    sampled_footprints: BTreeMap<PlayerId, i64>,
    sample: Option<CarbonRoundSample>,
}

impl CarbonLedger {
    pub(super) fn is_empty(&self) -> bool {
        self.players.is_empty() && self.sample.is_none()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CarbonRoundSample {
    pub turn: u32,
    pub changes: BTreeMap<PlayerId, i64>,
    pub mean: i64,
}

/// Signed cumulative whole CO₂ after game speed and sequestration.
pub fn cumulative_carbon_footprint(game: &Game, actor: PlayerId) -> i64 {
    let state = &game.systems.environment;
    let speed = speed_percent(game);
    state.carbon.players.get(&actor).map_or_else(
        || {
            let authored = i64::from(state.emissions.get(&actor).copied().unwrap_or_default());
            (authored / i64::from(speed) * 100) / 1000
        },
        |carbon| carbon.footprint(speed),
    )
}

/// The last published global round's carbon changes and living-major mean.
pub fn carbon_round_sample(game: &Game) -> Option<&CarbonRoundSample> {
    game.systems.environment.carbon.sample.as_ref()
}

pub(crate) fn sample_carbon_round(game: &mut Game) {
    if carbon_round_sample(game).is_some_and(|sample| sample.turn == game.turn) {
        return;
    }
    let footprints: Vec<_> = living_majors(game)
        .map(|(actor, _)| (actor, cumulative_carbon_footprint(game, actor)))
        .collect();
    let ledger = &mut game.systems.environment.carbon;
    let changes: BTreeMap<_, _> = footprints
        .into_iter()
        .map(|(actor, current)| {
            let previous = ledger
                .sampled_footprints
                .insert(actor, current)
                .unwrap_or(0);
            (actor, current.saturating_sub(previous))
        })
        .collect();
    let mean = mean_carbon_change(&changes);
    ledger.sample = Some(CarbonRoundSample {
        turn: game.turn,
        changes,
        mean,
    });
}

fn mean_carbon_change(changes: &BTreeMap<PlayerId, i64>) -> i64 {
    let total: i128 = changes.values().copied().map(i128::from).sum();
    total.checked_div(changes.len() as i128).unwrap_or(0) as i64
}

/// Record a successful debit after the paying mechanic has settled the stockpile.
pub(crate) fn record_carbon_use(
    game: &mut Game,
    actor: PlayerId,
    resource: &str,
    amount: i32,
    usage: CarbonUsage,
) {
    let Some(fuel) = Fuel::from_key(resource).filter(|_| amount > 0) else {
        return;
    };
    let Some(player) = game
        .players
        .get(actor)
        .filter(|p| p.kind == PlayerKind::Major)
    else {
        return;
    };
    let mut raw_q8 = i64::from(amount) * Q8;
    let mut weighted_q8 = raw_q8;
    if usage == CarbonUsage::Unit {
        weighted_q8 /= 2;
        if player.technologies.contains("advanced_power_cells") {
            raw_q8 /= 2;
            weighted_q8 /= 2;
        }
    }
    update_carbon(game, actor, |carbon| {
        let consumption = carbon.fuel.entry(fuel).or_default();
        consumption.raw_q8 = consumption.raw_q8.saturating_add(raw_q8);
        consumption.weighted_q8 = consumption.weighted_q8.saturating_add(weighted_q8);
    });
}

pub(crate) fn is_carbon_fuel(resource: &str) -> bool {
    Fuel::from_key(resource).is_some()
}

pub(crate) fn record_carbon_payment(
    game: &mut Game,
    actor: PlayerId,
    payment: Option<&crate::unit_economy::ResourcePayment>,
    usage: CarbonUsage,
) {
    if let Some(payment) = payment {
        record_carbon_use(game, actor, &payment.resource, payment.amount, usage);
    }
}

pub(super) fn sequester_carbon(game: &mut Game, actor: PlayerId, amount: i32) {
    if game
        .players
        .get(actor)
        .is_some_and(|p| p.kind == PlayerKind::Major)
    {
        update_carbon(game, actor, |carbon| {
            carbon.sequestered = carbon.sequestered.saturating_add(i64::from(amount));
        });
    }
}

fn update_carbon(game: &mut Game, actor: PlayerId, update: impl FnOnce(&mut PlayerCarbon)) {
    let state = &mut game.systems.environment;
    let projection = state.emissions.entry(actor).or_default();
    let carbon = state
        .carbon
        .players
        .entry(actor)
        .or_insert_with(|| PlayerCarbon {
            legacy_raw: *projection,
            ..PlayerCarbon::default()
        });
    let before = carbon.compatibility_raw();
    update(carbon);
    let change = carbon.compatibility_raw() - before;
    let add_projection =
        |old| (i128::from(old) + change).clamp(i128::from(i32::MIN), i128::from(i32::MAX)) as i32;
    *projection = add_projection(*projection);
    game.world.co2 = add_projection(game.world.co2);
}

pub(super) fn validate_carbon(game: &Game) -> Result<(), String> {
    let carbon = &game.systems.environment.carbon;
    let is_major = |id| {
        game.players
            .get(id)
            .is_some_and(|p| p.kind == PlayerKind::Major)
    };
    if carbon.players.iter().any(|(&id, carbon)| {
        !is_major(id)
            || carbon
                .fuel
                .values()
                .any(|fuel| fuel.weighted_q8 <= 0 || fuel.weighted_q8 > fuel.raw_q8)
    }) || carbon.sampled_footprints.keys().any(|&id| !is_major(id))
        || carbon.sample.as_ref().is_some_and(|sample| {
            sample.turn > game.turn
                || sample.mean != mean_carbon_change(&sample.changes)
                || sample
                    .changes
                    .keys()
                    .any(|id| !carbon.sampled_footprints.contains_key(id))
        })
        || (carbon.sample.is_none() && !carbon.sampled_footprints.is_empty())
    {
        return Err("invalid cumulative carbon accounting".into());
    }
    Ok(())
}
