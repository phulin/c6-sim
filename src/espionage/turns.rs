use super::*;
use crate::model::DistrictKind;

pub(super) fn kill(rules: &Ruleset, game: &mut Game, id: UnitId) {
    crate::lifecycle::remove_unit(rules, game, id);
}

pub(crate) fn unit_removed(game: &mut Game, id: UnitId) {
    game.systems.espionage.spies.remove(&id);
    game.systems.espionage.forget_stock_deployment(id);
    game.systems
        .espionage
        .pursuit
        .retain(|&spy, pursuit| spy != id && pursuit.retain_counterspy(|guard| guard != id));
    game.systems.espionage.siphon_estimates.remove(&id);
    game.systems.espionage.stock_escape_plots.remove(&id);
    game.systems.espionage.stock_experience.remove(&id);
}

fn stock_keeps_deployment_on_defeat(game: &Game, id: UnitId) -> bool {
    game.systems
        .espionage
        .spies
        .get(&id)
        .is_some_and(|spy| matches!(spy.status, MissionState::Traveling { .. }))
        && game
            .units
            .detached_owner_units()
            .is_some_and(|ids| ids.contains(&id))
}

pub(crate) fn stock_player_defeated(rules: &Ruleset, game: &mut Game, owner: PlayerId) {
    let prisoners: Vec<_> = game
        .systems
        .espionage
        .spies
        .iter()
        .filter_map(|(&id, spy)| match spy.status {
            MissionState::Captured { captor } if spy.owner == owner || captor == owner => {
                Some((id, spy.owner))
            }
            _ => None,
        })
        .collect();
    for (id, home) in prisoners {
        let Some(unit) = game.units.get(id) else {
            continue;
        };
        // The home record remains off map after the captor's custody ends,
        // including when the captor's defeat creates a Spy at the home capital.
        let state = &mut game.systems.espionage;
        state
            .stock_spies_without_return
            .push(StockSpyWithoutReturn {
                source: id,
                unit: unit.clone(),
                spy: state.spies[&id].clone(),
                experience: state.stock_experience.get(&id).copied(),
            });
        if game.players.get(home).is_some_and(|player| player.alive)
            && current_capital(game, home).is_some()
        {
            return_home(game, id);
        } else {
            crate::lifecycle::remove_unit(rules, game, id);
        }
    }
}

fn siphon_target(spy: &Spy) -> Option<PlayerId> {
    match spy.status {
        MissionState::Active {
            owner,
            mission: Mission::SiphonFunds,
            district: Some(_),
            ..
        } if owner != spy.owner => Some(owner),
        _ => None,
    }
}

fn siphon_owner_valid(player: &Player) -> bool {
    player.alive && player.kind == PlayerKind::Major
}

/// Return this activation's Siphon Funds deduction in whole Gold.
pub(crate) fn settle_siphoned_city_gold(
    game: &mut Game,
    owner: PlayerId,
    city: CityId,
    whole_gold: i32,
) -> i64 {
    if whole_gold == 0 {
        return 0;
    }
    let state = &mut game.systems.espionage;
    let std::collections::btree_map::Entry::Occupied(mut entry) = state.siphon_debt.entry(city)
    else {
        return 0;
    };
    let debt = entry.get_mut();
    if debt.owner != owner {
        return 0;
    }
    // Stock takes the signed minimum even when a custom rule yields negative Gold.
    let withheld = debt.gold.min(i64::from(whole_gold));
    debt.gold = debt.gold.saturating_sub(withheld);
    if debt.gold == 0 {
        entry.remove();
    }
    withheld
}

fn sample_siphon(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    owner: PlayerId,
    district: DistrictId,
) {
    let Some(target) = game.districts.get(district) else {
        return;
    };
    let spy = &game.systems.espionage.spies[&id];
    let turns = mission_duration(rules, game, spy, Mission::SiphonFunds, owner);
    let gold = crate::query::city_yields(rules, game, target.city).gold;
    let estimates = &mut game.systems.espionage.siphon_estimates;
    let prior = estimates.get(&id).copied().unwrap_or_default();
    if let Some(estimate) = updated_siphon_estimate(gold, turns, prior) {
        estimates.insert(id, estimate);
    }
}

fn preserve_legacy_sources(game: &mut Game, id: UnitId) {
    let state = &mut game.systems.espionage;
    let Some(spy) = state.spies.get_mut(&id) else {
        return;
    };
    if spy.sources_until == 0 {
        return;
    }
    if let Some((city, host)) = location(&spy.status) {
        let source = state
            .sources
            .entry(spy.owner)
            .or_default()
            .entry(city)
            .or_insert(Sources { host, until: 0 });
        source.until = source.until.max(spy.sources_until);
    }
    spy.sources_until = 0;
}

fn current_capital(game: &Game, owner: PlayerId) -> Option<(CityId, PlotId)> {
    let capital = game.players.get(owner)?.capital?;
    let city = game.cities.get(capital)?;
    (city.owner == owner).then_some((capital, city.plot))
}

fn plot_site_city(game: &Game, tile: &Plot) -> Option<CityId> {
    tile.city.or_else(|| {
        tile.district
            .and_then(|id| game.districts.get(id))
            .map(|district| district.city)
    })
}

fn plot_belongs_to_city_of(game: &Game, plot: PlotId, owner: PlayerId) -> bool {
    let Some(tile) = game.board.get(plot) else {
        return false;
    };
    if let Some(city) = plot_site_city(game, tile) {
        return game
            .cities
            .get(city)
            .is_some_and(|city| city.owner == owner);
    }
    game.cities
        .iter()
        .any(|(_, city)| city.owner == owner && city.territory.contains(&plot))
}

fn stock_spy_plot(game: &Game, id: UnitId, unit: &Unit) -> Option<PlotId> {
    if unit.kind != "spy" || unit.hp <= 0 {
        return None;
    }
    match game.systems.espionage.spies.get(&id).map(|s| &s.status) {
        Some(status) if off_map_status(status) => None,
        Some(MissionState::Home) | None => Some(unit.plot),
        _ => deployed_plot(game, id),
    }
}

fn park_stock_spy(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    owner: PlayerId,
    from: PlotId,
    (city, plot): (CityId, PlotId),
) {
    initialize(rules, game, id, owner);
    return_home(game, id);
    game.systems.espionage.spies.get_mut(&id).unwrap().status = MissionState::Ready { city, owner };
    // A stationed Spy's stored plot can still be its training city.
    let unit = if from != plot {
        game.units.place(id, plot)
    } else {
        game.units.relocate(id, plot)
    }
    .unwrap();
    unit.embarked = false;
    unit.resume_attention();
}

/// Remember mission positions before district removal can cancel operations.
pub(crate) fn stock_stationed_spy_positions(game: &Game) -> BTreeMap<UnitId, PlotId> {
    game.systems
        .espionage
        .spies
        .keys()
        .filter_map(|&id| deployed_plot(game, id).map(|plot| (id, plot)))
        .collect()
}

/// Displace Spies from the transferred city's rebuilt territory.
pub(crate) fn stock_city_transferred(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    positions: BTreeMap<UnitId, PlotId>,
) {
    let affected: Vec<_> = {
        let game = &*game;
        let transferred = game.cities.get(city).unwrap();
        let positions = &positions;
        game.players
            .iter()
            .filter(|(_, player)| player.alive && player.kind == PlayerKind::Major)
            .flat_map(|(owner, _)| {
                game.units
                    .ids_for_owner_in_slot_order(owner)
                    .filter_map(move |id| {
                        let current = stock_spy_plot(game, id, game.units.get(id)?)?;
                        let plot = positions.get(&id).copied().unwrap_or(current);
                        let tile = game.board.get(plot)?;
                        let in_city = plot_site_city(game, tile).map_or_else(
                            || {
                                tile.owner == Some(transferred.owner)
                                    && transferred.territory.contains(&plot)
                            },
                            |site| site == city,
                        );
                        in_city.then_some((owner, id, plot))
                    })
            })
            .collect()
    };
    for (owner, id, plot) in affected {
        preserve_legacy_sources(game, id);
        let Some(capital) = current_capital(game, owner) else {
            crate::lifecycle::remove_unit_with_delayed_owner_slot(rules, game, id);
            continue;
        };
        park_stock_spy(rules, game, id, owner, plot, capital);
    }
}

/// Apply the stock relocation immediately when a pair's typed Alliance changes.
pub(crate) fn stock_alliance_type_changed(
    rules: &Ruleset,
    game: &mut Game,
    a: PlayerId,
    b: PlayerId,
) {
    let affected: Vec<_> = game
        .units
        .iter()
        .filter_map(|(id, unit)| {
            let host = match unit.owner {
                owner if owner == a => b,
                owner if owner == b => a,
                _ => return None,
            };
            let plot = stock_spy_plot(game, id, unit)?;
            plot_belongs_to_city_of(game, plot, host).then_some((id, unit.owner, unit.plot))
        })
        .collect();
    for (id, owner, from) in affected {
        preserve_legacy_sources(game, id);
        let Some(capital) = current_capital(game, owner) else {
            kill(rules, game, id);
            continue;
        };
        park_stock_spy(rules, game, id, owner, from, capital);
    }
}

fn allowed_current_host(rules: &Ruleset, game: &Game, actor: PlayerId, host: PlayerId) -> bool {
    // The typed Alliance callback handles stock major hosts when the relationship changes.
    travel::stock(rules)
        && game
            .players
            .get(host)
            .is_some_and(|player| player.alive && player.kind == PlayerKind::Major)
        || allowed_host(game, actor, host)
}

/// Reconcile obsolete references without selecting missions, promotions or escape routes.
pub fn reconcile(rules: &Ruleset, game: &mut Game) {
    let ids: Vec<_> = game.systems.espionage.spies.keys().copied().collect();
    for id in ids {
        let s = &game.systems.espionage.spies[&id];
        if !valid_spy_registration(game, s, id) {
            unit_removed(game, id);
            continue;
        }
        if game.players.get(s.owner).is_none_or(|p| !p.alive) {
            if !travel::stock(rules) || !stock_keeps_deployment_on_defeat(game, id) {
                kill(rules, game, id);
            }
            continue;
        }
        let invalid = location(&s.status).is_some_and(|(city, host)| {
            if game.cities.get(city).is_none_or(|city| city.owner != host) {
                // The stock opening checkpoint redirects this Spy.
                !travel::stock(rules) || stock_deployment(s).is_none()
            } else {
                !allowed_current_host(rules, game, s.owner, host)
            }
        });
        let invalid_escape = matches!(s.status, MissionState::EscapeChoice{city,captor}
            if game.cities.get(city).is_none_or(|c| c.owner != captor));
        let invalid_district = matches!(s.status, MissionState::Active{city,district:Some(d),..}
            if game.districts.get(d).is_none_or(|d| d.city != city));
        let invalid_captor = match s.status {
            MissionState::Captured { captor } | MissionState::EscapeChoice { captor, .. } => {
                game.players.get(captor).is_none_or(|p| !p.alive)
            }
            _ => false,
        };
        if invalid || invalid_captor || invalid_escape || invalid_district {
            return_home(game, id);
            continue;
        }
        let forbidden_operation = match s.status {
            MissionState::Active {
                city,
                owner,
                mission,
                ..
            } if !crate::congress::mission_allowed(game, mission) => Some((city, owner)),
            _ => None,
        };
        preserve_legacy_sources(game, id);
        if let Some((city, owner)) = forbidden_operation {
            game.systems.espionage.spies.get_mut(&id).unwrap().status =
                MissionState::Ready { city, owner };
        }
    }
    let state = &mut game.systems.espionage;
    state.sources.retain(|actor, cities| {
        cities.retain(|city, source| {
            source.until > game.turn
                && game
                    .cities
                    .get(*city)
                    .is_some_and(|c| c.owner == source.host)
        });
        game.players.get(*actor).is_some_and(|p| p.alive) && !cities.is_empty()
    });
    state.pursuit.retain(|spy, pursuit| {
        state.spies.contains_key(spy)
            && pursuit.retain_counterspy(|guard| state.spies.contains_key(&guard))
    });
    state
        .siphon_estimates
        .retain(|spy, _| state.spies.get(spy).and_then(siphon_target).is_some());
    state.siphon_debt.retain(|city, debt| {
        game.cities
            .get(*city)
            .is_some_and(|c| c.owner == debt.owner)
            && game.players.get(debt.owner).is_some_and(siphon_owner_valid)
    });
    let valid: BTreeSet<_> = game.districts.ids().collect();
    for s in state.spies.values_mut() {
        s.intel.retain(|d| valid.contains(&d.district));
    }
}

fn refresh(rules: &Ruleset, game: &mut Game, id: UnitId, city: CityId) {
    let neighborhood = |district: &District| {
        crate::civilization::is_kind(
            rules,
            crate::civilization::ContentKind::District,
            district.kind.as_str(),
            DistrictKind::Neighborhood.as_str(),
        )
    };
    let neighborhood_pillaged = game.cities.get(city).is_some_and(|city| {
        city.districts.iter().any(|&id| {
            game.districts.get(id).is_some_and(|district| {
                district.pillaged
                    && crate::production::district_completed(district)
                    && neighborhood(district)
            })
        })
    });
    let escaping = matches!(
        game.systems.espionage.spies[&id].status,
        MissionState::EscapeChoice { .. }
    );
    let intel = game
        .districts
        .iter()
        .filter(|(_, d)| d.city == city)
        .filter_map(|(district, d)| {
            let kind = if escaping && travel::stock(rules) {
                crate::production::district_completed(d).then_some(d.kind)?
            } else if !escaping && completed_commercial_hub(rules, d) {
                DistrictKind::CommercialHub
            } else if !crate::production::district_operational(d) {
                return None;
            } else if neighborhood(d) {
                if neighborhood_pillaged {
                    return None;
                }
                DistrictKind::Neighborhood
            } else {
                rules
                    .unique_content
                    .get(d.kind.as_str())
                    .and_then(|u| u.replaces.as_deref())
                    .and_then(DistrictKind::from_key)
                    .unwrap_or(d.kind)
            };
            Some(DistrictIntel { district, kind })
        })
        .collect();
    let s = game.systems.espionage.spies.get_mut(&id).unwrap();
    s.intel = intel;
}

/// Estimate using the owner's own modifiers and public law; opposing security is hidden.
pub fn success_probability(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    mission: Mission,
    district: Option<DistrictId>,
) -> u8 {
    let Some(spy) = game.systems.espionage.spies.get(&id) else {
        return 0;
    };
    let Some((city, owner)) = location(&spy.status) else {
        return 0;
    };
    let op = Operation {
        city,
        owner,
        mission,
        district,
    };
    let context = offensive_context(rules, game, id, spy, &op);
    outcome_table(spy, mission, context).map_or(100, |odds| odds.success_percent())
}

fn resolve_offense(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    op: Operation,
) -> (bool, MissionOutcome) {
    let spy = &game.systems.espionage.spies[&id];
    let actor = spy.owner;
    let guard = counterspy(rules, game, &op);
    let stock = rules.id == crate::content::STOCK_RULESET_ID;
    let mut context = offensive_context(rules, game, id, spy, &op);
    context.defensive_levels = actual_defense(rules, game, actor, &op);
    context.counterspy_levels = guard.map_or(0, |(_, level)| level);
    let outcome = outcome_table(spy, op.mission, context)
        .expect("offensive mission with a chance of failure")
        .draw(&mut game.rng.gameplay);
    let passed = outcome.succeeds();
    let detected = outcome.detected();
    let output = passed.then(|| crate::query::city_yields(rules, game, op.city));
    // Choose any loot now, so resolving the chase cannot reroll the reward.
    let effect = passed.then(|| op.effect(rules, game, id)).flatten();
    let succeeded = effect.is_some();
    game.systems.espionage.siphon_estimates.remove(&id);
    let counterspy = guard.filter(|_| !stock).map(|(id, _)| id);
    let (pursuit, reward_delivered) = match effect {
        Some(OperationEffect::Loot(reward)) if detected => {
            (Some(Pursuit::Loot { counterspy, reward }), false)
        }
        Some(OperationEffect::Loot(reward)) => {
            (None, reward.deliver(rules, game, actor, op.city, op.owner))
        }
        Some(OperationEffect::Applied) => (counterspy.map(Pursuit::Counterspy), true),
        None => (counterspy.map(Pursuit::Counterspy), false),
    };
    if succeeded {
        if op.mission == Mission::StealTechBoost
            && !detected
            && crate::ordinary_content::spy_extra_boost(rules, game, actor)
            && let Some(key) = choose_stolen_eureka(rules, game, actor, op.owner)
        {
            Loot::Eureka(key).deliver(rules, game, actor, op.city, op.owner);
        }
        crate::civilization::complete::spy_mission_succeeded_yields(
            rules,
            game,
            actor,
            output.unwrap(),
        );
        crate::research_boosts::record(
            game,
            actor,
            crate::research_boosts::Event::Occurred(
                crate::research_boosts::Historical::SpySucceeded,
            ),
        );
        if if stock {
            reward_delivered
        } else {
            op.mission != Mission::SiphonFunds || !detected
        } {
            award_experience(rules, game, id);
        }
    }
    if detected {
        if let Some(pursuit) = pursuit {
            game.systems.espionage.pursuit.insert(id, pursuit);
        }
        if game
            .players
            .get(op.owner)
            .is_some_and(|p| p.kind == PlayerKind::Major)
        {
            crate::diplomacy::add_grievances(game, op.owner, actor, 25, "spy detected");
            crate::diplomacy::record_diplomatic_incident(
                game,
                actor,
                op.owner,
                crate::diplomacy::PromiseKind::StopSpying,
            );
        }
        if stock
            && !outcome.intercepted()
            && let Some(plot) = target_plot(game, op.city, op.district)
        {
            game.systems.espionage.stock_escape_plots.insert(id, plot);
        }
    }
    if outcome.intercepted() {
        capture_or_kill(rules, game, id, op.owner, outcome == MissionOutcome::Killed);
        if stock && let Some((guard, _)) = guard {
            reward_counterspy(rules, game, guard);
        }
    } else {
        let spy = game.systems.espionage.spies.get_mut(&id).unwrap();
        spy.status = if detected {
            MissionState::EscapeChoice {
                city: op.city,
                captor: op.owner,
            }
        } else {
            MissionState::Ready {
                city: op.city,
                owner: op.owner,
            }
        };
    }
    (succeeded, outcome)
}

fn reward_counterspy(rules: &Ruleset, game: &mut Game, id: UnitId) {
    let Some(&MissionState::Active {
        city,
        owner,
        mission: Mission::Counterspy,
        ..
    }) = game.systems.espionage.spies.get(&id).map(|spy| &spy.status)
    else {
        return;
    };
    award_experience(rules, game, id);
    game.systems.espionage.spies.get_mut(&id).unwrap().status = MissionState::Ready { city, owner };
}

pub fn on_player_turn(rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Vec<String> {
    if !travel::stock(rules) {
        return advance_spies(rules, game, actor, false, |_| true);
    }
    let mut events = settle_opening_deployments(rules, game, actor);
    events.extend(settle_opening_operations(rules, game, actor));
    events.extend(settle_closing_spies(rules, game, actor));
    events
}

pub(crate) fn settle_opening_deployments(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
) -> Vec<String> {
    if !travel::stock(rules) || game.players.get(actor).is_none_or(|player| !player.alive) {
        return vec![];
    }
    let state = &game.systems.espionage;
    let recorded: BTreeSet<_> = state.stock_deployment_order.iter().copied().collect();
    // An older snapshot's departures precede any departures recorded after loading it.
    let deployments: Vec<_> = state
        .spies
        .keys()
        .filter(|id| !recorded.contains(id))
        .chain(&state.stock_deployment_order)
        .filter_map(|&id| {
            let spy = state.spies.get(&id)?;
            let deployment = stock_deployment(spy)?;
            (spy.owner == actor && own_spy(game, actor, id)).then_some((id, deployment))
        })
        .collect();
    let mut events = vec![];
    for (id, (city, host, due)) in deployments {
        if game.cities.get(city).is_none_or(|city| city.owner != host) {
            if let Some((capital, _)) = current_capital(game, actor) {
                establish(rules, game, id, capital, actor, &mut events);
            } else {
                kill(rules, game, id);
            }
        } else if !allowed_current_host(rules, game, actor, host) {
            return_home(game, id);
        } else if due <= game.turn {
            establish(rules, game, id, city, host, &mut events);
        }
    }
    events
}

fn establish(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    city: CityId,
    owner: PlayerId,
    events: &mut Vec<String>,
) {
    if travel::stock(rules)
        && matches!(
            game.systems.espionage.spies[&id].status,
            MissionState::Traveling { .. }
        )
    {
        restore_stock_selections(game, id);
    }
    game.units.reattach_owner_slot(id);
    game.systems.espionage.forget_stock_deployment(id);
    game.systems.espionage.spies.get_mut(&id).unwrap().status = MissionState::Ready { city, owner };
    refresh(rules, game, id, city);
    events.push(format!("spy {} established", id.0));
}

fn is_opening_operation(rules: &Ruleset, spy: &Spy) -> bool {
    if travel::stock(rules) {
        matches!(spy.status, MissionState::Active { .. })
    } else {
        siphon_target(spy).is_some()
    }
}

pub(crate) fn settle_opening_operations(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
) -> Vec<String> {
    let opening_operation = |spy: &Spy| is_opening_operation(rules, spy);
    if !game
        .systems
        .espionage
        .spies
        .values()
        .any(|spy| spy.owner == actor && opening_operation(spy))
    {
        return vec![];
    }
    advance_spies(rules, game, actor, travel::stock(rules), opening_operation)
}

pub(crate) fn settle_closing_spies(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
) -> Vec<String> {
    let stock = travel::stock(rules);
    advance_spies(rules, game, actor, false, |spy| {
        !is_opening_operation(rules, spy) && (!stock || stock_deployment(spy).is_none())
    })
}

fn advance_spies(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    owner_slot_order: bool,
    include: impl Fn(&Spy) -> bool,
) -> Vec<String> {
    reconcile(rules, game);
    if travel::stock(rules) && game.players.get(actor).is_none_or(|player| !player.alive) {
        return vec![];
    }
    let units: Vec<_> = if owner_slot_order {
        game.units
            .ids_for_owner_in_slot_order(actor)
            .filter(|&id| own_spy(game, actor, id))
            .collect()
    } else {
        game.units
            .iter()
            .filter(|(_, u)| u.owner == actor && u.kind == "spy")
            .map(|(id, _)| id)
            .collect()
    };
    let mut events = vec![];
    for id in units {
        initialize(rules, game, id, actor);
        let spy = &game.systems.espionage.spies[&id];
        if !include(spy) {
            continue;
        }
        match spy.status.clone() {
            MissionState::Traveling {
                city,
                owner,
                due,
                journey: None | Some(Journey::WithArrival { .. }),
            }
            | MissionState::Establishing {
                city, owner, due, ..
            } if due <= game.turn => {
                establish(rules, game, id, city, owner, &mut events);
            }
            MissionState::Traveling {
                city,
                owner,
                due,
                journey: Some(journey @ Journey::WithArrival { arrival_turn, .. }),
            } if arrival_turn <= game.turn => {
                game.units.reattach_owner_slot(id);
                game.systems.espionage.spies.get_mut(&id).unwrap().status =
                    MissionState::Establishing {
                        city,
                        owner,
                        due,
                        journey,
                    };
            }
            MissionState::Ready { city, .. } => refresh(rules, game, id, city),
            MissionState::Active {
                city,
                owner,
                mission,
                district,
                due,
            } if due <= game.turn => {
                if mission_def(mission).base_success == 100 {
                    if mission == Mission::GainSources {
                        let until = game
                            .turn
                            .saturating_add(duration(24, crate::environment::speed_percent(game)));
                        game.systems
                            .espionage
                            .sources
                            .entry(actor)
                            .or_default()
                            .insert(city, Sources { host: owner, until });
                    }
                    game.systems.espionage.spies.get_mut(&id).unwrap().status =
                        MissionState::Ready { city, owner };
                    events.push(format!("spy {} completed {mission:?}", id.0));
                } else {
                    let (succeeded, outcome) = resolve_offense(
                        rules,
                        game,
                        id,
                        Operation {
                            city,
                            owner,
                            mission,
                            district,
                        },
                    );
                    let detected = outcome.detected();
                    events.push(format!(
                        "spy {} {mission:?}: success={succeeded}, detected={detected}",
                        id.0
                    ));
                    if !game.players.get(actor).unwrap().alive {
                        break;
                    }
                    if outcome.intercepted() {
                        continue;
                    }
                }
                refresh(rules, game, id, city);
            }
            MissionState::Active {
                city,
                owner,
                mission,
                district,
                ..
            } => {
                if mission == Mission::SiphonFunds
                    && let Some(district) = district
                {
                    sample_siphon(rules, game, id, owner, district);
                }
                refresh(rules, game, id, city);
            }
            _ => {}
        }
    }
    crate::culture::reconcile_archaeologists(rules, game);
    events
}

pub fn on_round(rules: &Ruleset, game: &mut Game) -> Vec<String> {
    reconcile(rules, game);
    vec![]
}

pub fn validate_state(rules: &Ruleset, game: &Game) -> Result<(), String> {
    let state = &game.systems.espionage;
    if state.stock_spies_without_return.iter().any(|record| {
        !travel::stock(rules)
            || !matches!(record.spy.status, MissionState::Captured { captor }
                if captor != record.spy.owner && game.players.contains(captor))
            || record.spy.owner != record.unit.owner
            || record.unit.kind != "spy"
            || !game.players.contains(record.spy.owner)
    }) {
        return Err("invalid Spy without a scheduled return".into());
    }
    let mut deployments = BTreeSet::new();
    if state.stock_deployment_order.iter().any(|&id| {
        !travel::stock(rules)
            || !deployments.insert(id)
            || state.spies.get(&id).and_then(stock_deployment).is_none()
    }) {
        return Err("invalid stock Spy deployment order".into());
    }
    let detached = game.units.detached_owner_units();
    if detached.is_some_and(|ids| {
        ids.iter().any(|id| {
            !travel::stock(rules)
                || state
                    .spies
                    .get(id)
                    .is_none_or(|spy| !off_map_status(&spy.status))
        })
    }) {
        return Err("invalid off-map Spy roster".into());
    }
    for (&id, s) in &state.spies {
        if travel::stock(rules)
            && detached.is_some_and(|ids| ids.contains(&id) != off_map_status(&s.status))
        {
            return Err("invalid off-map Spy roster".into());
        }
        if !valid_spy_registration(game, s, id)
            || s.level > 3
            || s.promotions.len() > usize::from(s.level)
            || s.promotion_offers.len()
                > if travel::stock(rules) {
                    PROMOTIONS.len()
                } else {
                    3
                }
            || s.promotion_offers
                .iter()
                .copied()
                .collect::<BTreeSet<_>>()
                .len()
                != s.promotion_offers.len()
            || !travel::stock(rules) && s.promotion_offers.iter().any(|p| s.promotions.contains(p))
            || !s.promotion_pending && !s.promotion_offers.is_empty()
        {
            return Err("invalid spy roster or rank".into());
        }
        if let Some((city, owner)) = location(&s.status) {
            let valid = if travel::stock(rules) && stock_deployment(s).is_some() {
                // An in-progress destination may have been transferred or removed.
                game.players.contains(owner)
                    && (game.cities.contains(city) || game.cities.is_tombstone(city))
            } else {
                game.cities.get(city).is_some_and(|c| c.owner == owner)
            };
            if !valid {
                return Err("invalid espionage city reference".into());
            }
        }
        let invalid_journey = match s.status {
            MissionState::Traveling {
                owner,
                due,
                journey: Some(Journey::WithArrival { arrival_turn, .. }),
                ..
            } => {
                arrival_turn == 0 || arrival_turn > due || (owner == s.owner && arrival_turn != due)
            }
            MissionState::Traveling {
                journey: Some(Journey::StockDeployment),
                ..
            } => !travel::stock(rules),
            MissionState::Establishing {
                owner,
                due,
                journey: Journey::WithArrival { arrival_turn, .. },
                ..
            } => {
                owner == s.owner
                    || arrival_turn == 0
                    || arrival_turn >= due
                    || arrival_turn > game.turn
            }
            MissionState::Establishing { .. } => true,
            _ => false,
        };
        if invalid_journey {
            return Err("invalid spy journey timing".into());
        }
        if let MissionState::Active {
            city,
            district: Some(id),
            ..
        } = s.status
            && game.districts.get(id).is_none_or(|d| d.city != city)
        {
            return Err("invalid mission district".into());
        }
        if let MissionState::Captured { captor } | MissionState::EscapeChoice { captor, .. } =
            s.status
            && (game.players.get(captor).is_none_or(|p| !p.alive) || captor == s.owner)
        {
            return Err("invalid spy captor".into());
        }
        if let MissionState::EscapeChoice { city, captor } = s.status
            && game.cities.get(city).is_none_or(|c| c.owner != captor)
        {
            return Err("invalid escape city".into());
        }
        for intel in &s.intel {
            if !game.districts.contains(intel.district) {
                return Err("invalid reconnaissance district".into());
            }
        }
    }
    if state.stock_escape_plots.iter().any(|(id, &plot)| {
        !travel::stock(rules)
            || game.board.get(plot).is_none()
            || state
                .spies
                .get(id)
                .is_none_or(|spy| !matches!(spy.status, MissionState::EscapeChoice { .. }))
    }) || state.stock_experience.iter().any(|(id, &experience)| {
        !travel::stock(rules)
            || state.spies.get(id).is_none_or(|spy| {
                if spy.promotion_pending {
                    spy.level >= 3 || experience != next_threshold(spy.level)
                } else {
                    spy.level == 0 || experience != next_threshold(spy.level - 1)
                }
            })
    }) {
        return Err("invalid stock Spy progression or escape location".into());
    }
    for (actor, cities) in &state.sources {
        if !game.players.contains(*actor)
            || cities.iter().any(|(city, source)| {
                game.cities
                    .get(*city)
                    .is_none_or(|c| c.owner != source.host)
            })
        {
            return Err("invalid source network".into());
        }
    }
    for (spy, pursuit) in &state.pursuit {
        let Some(MissionState::EscapeChoice { captor, .. }) =
            state.spies.get(spy).map(|s| &s.status)
        else {
            return Err("invalid spy pursuit".into());
        };
        if pursuit
            .counterspy()
            .is_some_and(|guard| state.spies.get(&guard).is_none_or(|g| g.owner != *captor))
        {
            return Err("invalid counterspy pursuit".into());
        }
        if let Pursuit::Loot { reward, .. } = pursuit {
            let valid = match reward {
                Loot::Gold(gold) => *gold >= 0,
                Loot::Eureka(key) => rules.technologies.contains_key(key),
                Loot::GreatWork(id) => travel::stock(rules) && *id != u32::MAX,
            };
            if !valid {
                return Err("invalid loot awaiting spy escape".into());
            }
        }
    }
    for (&spy, &estimate) in &state.siphon_estimates {
        if estimate < 2
            || state
                .spies
                .get(&spy)
                .and_then(siphon_target)
                .is_none_or(|owner| !game.players.get(owner).is_some_and(siphon_owner_valid))
        {
            return Err("invalid Siphon Funds estimate".into());
        }
    }
    for (&city, debt) in &state.siphon_debt {
        if game.cities.get(city).is_none_or(|c| c.owner != debt.owner)
            || !game.players.get(debt.owner).is_some_and(siphon_owner_valid)
            || debt.gold <= 0
        {
            return Err("invalid Siphon Funds debt".into());
        }
    }
    Ok(())
}
