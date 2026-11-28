use super::*;
use crate::model::DistrictKind;
use crate::{engine::GameEvent, environment::HistoricMoment};

pub(crate) struct PantheonPlan {
    actor: PlayerId,
    belief: BeliefId,
    cost: i32,
    reward: Option<PantheonReward>,
}

struct PantheonReward {
    kind: &'static str,
    city: CityId,
    plot: PlotId,
}

pub(super) fn pantheon_reward_kind(belief: BeliefId) -> Option<&'static str> {
    match belief {
        BeliefId::ReligiousSettlements => Some("settler"),
        BeliefId::FertilityRites => Some("builder"),
        _ => None,
    }
}

pub(super) fn pantheon_ready(player: &Player, cost: i32) -> bool {
    player.pantheon.is_none() && player.faith.can_afford(cost)
}

pub(super) fn can_found(rules: &Ruleset, game: &Game, actor: PlayerId, player: &Player) -> bool {
    player.pantheon.is_some()
        && player.religion.is_none()
        && game.world.religions.len() < religion_limit(game)
        && crate::civilization::complete::can_found_religion(rules, game, actor)
}

pub(super) fn on_founding_site(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    city_state: &City,
    prophet_plot: PlotId,
) -> bool {
    wonder_founding_site(rules, game, city, prophet_plot)
        || city_state.districts.iter().any(|id| {
            game.districts.get(*id).is_some_and(|district| {
                district_is(rules, district.kind, DistrictKind::HolySite)
                    && crate::production::district_operational(district)
                    && district.plot == prophet_plot
            })
        })
}

impl PantheonPlan {
    pub(crate) fn prepare(
        rules: &Ruleset,
        game: &Game,
        actor: PlayerId,
        belief: &str,
    ) -> Result<Self, String> {
        let player = living_major(game, actor)?;
        let belief = BeliefId::from_key(belief);
        let reward = if let Some(kind) = belief.and_then(pantheon_reward_kind) {
            let city = player.capital.ok_or("pantheon reward requires a capital")?;
            let plot = crate::query::deployment_plot(rules, game, city, kind)
                .ok_or("no legal capital deployment for pantheon reward")?;
            Some(PantheonReward { kind, city, plot })
        } else {
            None
        };
        let cost = pantheon_faith_cost(crate::environment::speed_percent(game));
        let belief = belief
            .filter(|&belief| {
                pantheon_ready(player, cost) && available(rules, game, belief, Category::Pantheon)
            })
            .ok_or_else(|| {
                format!(
                    "pantheon requires {} Faith and an unclaimed supported pantheon",
                    cost / 100
                )
            })?;
        Ok(Self {
            actor,
            belief,
            cost,
            reward,
        })
    }

    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        let Self {
            actor,
            belief,
            cost,
            reward,
        } = self;
        if let Some(PantheonReward { kind, city, plot }) = reward {
            crate::engine::create_unit_in_city(rules, game, actor, kind, plot, city);
        }
        let player = game.players.get_mut(actor).unwrap();
        player.faith.spend(cost);
        player.pantheon = Some(belief.into());
        crate::engine::emit_game_event(game, GameEvent::PantheonFounded { actor });
        crate::environment::historic_moment(game, actor, HistoricMoment::PantheonFounded);
        vec!["religion command completed".into()]
    }
}

struct FoundingSelection<'a> {
    prophet: UnitId,
    prophet_plot: PlotId,
    city: CityId,
    name: &'a str,
    symbol: Option<ReligionSymbol>,
    pantheon: &'a BeliefKey,
    additional_belief: BeliefId,
    follower: BeliefId,
}

fn assess_founding<'a>(
    rules: &Ruleset,
    game: &'a Game,
    actor: PlayerId,
    command: &'a Command,
) -> Result<FoundingSelection<'a>, String> {
    let (Command::Found {
        prophet,
        city,
        additional_belief,
        follower,
        ..
    }
    | Command::FoundWithSymbol {
        prophet,
        city,
        additional_belief,
        follower,
        ..
    }) = command
    else {
        unreachable!("religion founding requires its founding command");
    };
    let player = living_major(game, actor)?;
    let prophet_plot = unit(game, actor, *prophet, Some("great_prophet"))?.plot;
    let city_state = game
        .cities
        .get(*city)
        .filter(|city| city.owner == actor)
        .ok_or("owned city required")?;
    let requirements = "founding requires prophet at Holy Site, pantheon, religion slot, follower and an additional unclaimed founder/worship/enhancer belief";
    let pantheon = player.pantheon.as_ref().ok_or(requirements)?;
    let additional_belief = BeliefId::from_key(additional_belief).ok_or(requirements)?;
    let follower = BeliefId::from_key(follower).ok_or(requirements)?;
    if !can_found(rules, game, actor, player)
        || !on_founding_site(rules, game, *city, city_state, prophet_plot)
        || !matches!(
            additional_belief.category(),
            Category::Founder | Category::Worship | Category::Enhancer
        )
        || !available(rules, game, additional_belief, additional_belief.category())
        || !available(rules, game, follower, Category::Follower)
    {
        return Err(requirements.into());
    }
    let (name, symbol) = match command {
        Command::Found { name, .. } => {
            if name.trim().is_empty()
                || name.len() > 80
                || game.world.religions.iter().any(|(_, r)| r.name == *name)
            {
                return Err(requirements.into());
            }
            (name.as_str(), None)
        }
        Command::FoundWithSymbol { choice, .. } => {
            if rules.id != crate::content::STOCK_RULESET_ID {
                return Err("religion symbols require the stock ruleset".into());
            }
            let symbol = choice.symbol();
            if symbols::symbol_is_claimed(game, symbol) {
                return Err("this religion symbol was already founded".into());
            }
            let name = choice
                .checked_display_name()
                .ok_or("invalid custom religion name")?;
            (name, Some(symbol))
        }
        _ => unreachable!("religion founding requires its founding command"),
    };
    Ok(FoundingSelection {
        prophet: *prophet,
        prophet_plot,
        city: *city,
        name,
        symbol,
        pantheon,
        additional_belief,
        follower,
    })
}

pub(super) fn validate_founding(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    command: &Command,
) -> Result<(), String> {
    assess_founding(rules, game, actor, command).map(|_| ())
}

pub(crate) struct FoundReligionPlan {
    actor: PlayerId,
    prophet: UnitId,
    prophet_plot: PlotId,
    city: CityId,
    name: String,
    symbol: Option<ReligionSymbol>,
    beliefs: BeliefSet,
    conversions: Vec<CityId>,
}

impl FoundReligionPlan {
    pub(crate) fn prepare(
        rules: &Ruleset,
        game: &Game,
        actor: PlayerId,
        command: &Command,
    ) -> Result<Self, String> {
        let selection = assess_founding(rules, game, actor, command)?;
        let conversions = if game.ruleset_id == crate::content::STOCK_RULESET_ID {
            game.players
                .get(actor)
                .unwrap()
                .cities
                .iter()
                .copied()
                .filter(|&id| {
                    game.cities.get(id).is_some_and(|city| {
                        city.owner == actor
                            && (has_completed_holy_site(rules, game, city)
                                || has_prophet_founding_wonder(rules, game, id, true))
                    })
                })
                .collect()
        } else {
            game.cities
                .iter()
                .filter(|(id, city)| {
                    city.owner == actor && (*id == selection.city || holy_site(rules, game, *id))
                })
                .map(|(id, _)| id)
                .collect()
        };
        let mut beliefs = BeliefSet::default();
        beliefs.insert_key(selection.pantheon.clone());
        beliefs.insert_id(selection.additional_belief);
        beliefs.insert_id(selection.follower);
        Ok(Self {
            actor,
            prophet: selection.prophet,
            prophet_plot: selection.prophet_plot,
            city: selection.city,
            name: selection.name.into(),
            symbol: selection.symbol,
            beliefs,
            conversions,
        })
    }

    pub(crate) fn apply(self, rules: &Ruleset, game: &mut Game) -> Vec<String> {
        let Self {
            actor,
            prophet,
            prophet_plot,
            city,
            name,
            symbol,
            beliefs,
            conversions,
        } = self;
        let religion = game.world.religions.insert(Religion {
            founder: actor,
            name,
            beliefs,
            holy_city: Some(city),
        });
        if let Some(symbol) = symbol {
            game.systems
                .religion
                .religion_symbols
                .insert(religion, symbol);
        }
        game.players.get_mut(actor).unwrap().religion = Some(religion);
        let stock = game.ruleset_id == crate::content::STOCK_RULESET_ID;
        for city in conversions {
            if stock {
                establish_founded_religion(game, city, religion);
            } else {
                force_majority(game, city, religion);
            }
        }
        remove_unit(rules, game, prophet);
        crate::culture::on_person_expenditure(rules, game, actor, prophet_plot);
        crate::engine::emit_game_event(
            game,
            GameEvent::ReligionFounded {
                actor,
                religion,
                city,
            },
        );
        crate::environment::historic_moment(game, actor, HistoricMoment::ReligionFounded);
        vec!["religion command completed".into()]
    }
}

fn establish_founded_religion(game: &mut Game, city: CityId, religion: ReligionId) {
    initialize_population(game, city);
    let secular = game.systems.religion.secular_pressure[&city];
    let state = game.cities.get_mut(city).unwrap();
    let before = majority(state);
    evict_competing_pressure(state, religion, 100, true);
    let population = i64::from(state.population);
    if population > 0 {
        let existing = pressure_raw(state, religion);
        let total = secular_pressure_raw(state, secular) + existing;
        // Twice the rounded-up half is the population plus one for odd populations.
        let threshold = total + (population % 2) * (total / population) + PRESSURE_SCALE;
        let added = (200 * population * PRESSURE_SCALE).max(threshold - existing);
        set_pressure_raw(state, religion, existing + added);
    }
    clear_competing_pressure_carry(game, city, religion);
    recompute_city_followers(game, city, secular, before);
    notify_majority_changed(game, city, before);
}
