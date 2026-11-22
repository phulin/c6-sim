use super::*;

pub(super) fn kill(rules: &Ruleset, game: &mut Game, id: UnitId) {
    crate::lifecycle::remove_unit(rules, game, id);
}

pub(crate) fn unit_removed(game: &mut Game, id: UnitId) {
    game.systems.espionage.spies.remove(&id);
    game.systems
        .espionage
        .pursuit
        .retain(|&spy, pursuit| spy != id && pursuit.retain_counterspy(|guard| guard != id));
    game.systems.espionage.siphon_income.remove(&id);
}

fn siphon_target(spy: &Spy) -> Option<(CityId, PlayerId)> {
    match spy.status {
        MissionState::Active {
            city,
            owner,
            mission: Mission::SiphonFunds,
            district: Some(_),
            ..
        } if owner != spy.owner => Some((city, owner)),
        _ => None,
    }
}

fn siphon_owner_valid(player: &Player) -> bool {
    player.alive && player.kind == PlayerKind::Major
}

pub(crate) struct SiphonAssignments {
    owner: PlayerId,
    spies_by_city: BTreeMap<CityId, Vec<UnitId>>,
}

impl SiphonAssignments {
    pub(crate) fn for_owner(game: &Game, owner: PlayerId) -> Self {
        let mut spies_by_city = BTreeMap::<_, Vec<_>>::new();
        for (&id, spy) in &game.systems.espionage.spies {
            if let Some((city, host)) = siphon_target(spy)
                && host == owner
            {
                spies_by_city.entry(city).or_default().push(id);
            }
        }
        Self {
            owner,
            spies_by_city,
        }
    }

    /// Record the frozen city Gold entering the owner's economy. Return the share
    /// withheld for completed missions. Spies still working see the gross yield.
    pub(crate) fn settle_city_gold(&self, game: &mut Game, city: CityId, gold: i32) -> u32 {
        let state = &mut game.systems.espionage;
        if gold <= 0 || (self.spies_by_city.is_empty() && state.siphon_losses.is_empty()) {
            return 0;
        }
        if let Some(spies) = self.spies_by_city.get(&city) {
            for &id in spies {
                let amount = state.siphon_income.entry(id).or_default();
                *amount = amount.saturating_add(i64::from(gold));
            }
        }
        withhold_city_gold(state, self.owner, city, game.turn, gold)
    }
}

fn withhold_city_gold(
    state: &mut State,
    owner: PlayerId,
    city: CityId,
    turn: u32,
    gold: i32,
) -> u32 {
    let std::collections::btree_map::Entry::Occupied(mut entry) = state.siphon_losses.entry(city)
    else {
        return 0;
    };
    let losses = entry.get_mut();
    if losses.owner != owner {
        return 0;
    }
    let mut available = gold;
    while available > 0 {
        let Some(mut oldest) = losses.by_completion_turn.first_entry() else {
            break;
        };
        // Start on the following numbered round for either activation order.
        if *oldest.key() >= turn {
            break;
        }
        let withheld = (*oldest.get()).min(i64::from(available)) as i32;
        available -= withheld;
        *oldest.get_mut() -= i64::from(withheld);
        if *oldest.get() == 0 {
            oldest.remove();
        }
    }
    if losses.by_completion_turn.is_empty() {
        entry.remove();
    }
    (gold - available) as u32
}

/// Reconcile obsolete references without selecting missions, promotions or escape routes.
pub fn reconcile(rules: &Ruleset, game: &mut Game) {
    let ids: Vec<_> = game.systems.espionage.spies.keys().copied().collect();
    for id in ids {
        let s = &game.systems.espionage.spies[&id];
        if !own_spy(game, s.owner, id) || game.players.get(s.owner).is_none_or(|p| !p.alive) {
            if own_spy(game, s.owner, id) {
                kill(rules, game, id);
            } else {
                game.systems.espionage.spies.remove(&id);
            }
            continue;
        }
        let invalid = location(&s.status).is_some_and(|(city, host)| {
            game.cities.get(city).is_none_or(|c| c.owner != host)
                || !allowed_host(game, s.owner, host)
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
        if s.sources_until != 0 {
            if let Some((city, host)) = location(&s.status) {
                let source = game
                    .systems
                    .espionage
                    .sources
                    .entry(s.owner)
                    .or_default()
                    .entry(city)
                    .or_insert(Sources { host, until: 0 });
                source.until = source.until.max(s.sources_until);
            }
            game.systems
                .espionage
                .spies
                .get_mut(&id)
                .unwrap()
                .sources_until = 0;
        }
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
        .siphon_income
        .retain(|spy, _| state.spies.get(spy).and_then(siphon_target).is_some());
    state.siphon_losses.retain(|city, losses| {
        game.cities
            .get(*city)
            .is_some_and(|c| c.owner == losses.owner)
            && game
                .players
                .get(losses.owner)
                .is_some_and(siphon_owner_valid)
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
            &district.kind,
            "neighborhood",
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
    let intel = game
        .districts
        .iter()
        .filter(|(_, d)| d.city == city && crate::production::district_operational(d))
        .filter_map(|(district, d)| {
            let kind = if neighborhood(d) {
                if neighborhood_pillaged {
                    return None;
                }
                "neighborhood"
            } else {
                rules
                    .unique_content
                    .get(&d.kind)
                    .and_then(|u| u.replaces.as_ref())
                    .unwrap_or(&d.kind)
            };
            Some(DistrictIntel {
                district,
                kind: kind.into(),
            })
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
    let guards = covering_counterspies(game, op.city, op.district);
    let strongest = guards
        .iter()
        .copied()
        .max_by_key(|&(id, level)| (level, std::cmp::Reverse(id)));
    let mut context = offensive_context(rules, game, id, spy, &op);
    context.defensive_levels = actual_defense(rules, game, actor, &op);
    context.counterspy_levels = strongest.map_or(0, |(_, level)| level);
    let outcome = outcome_table(spy, op.mission, context)
        .expect("offensive mission with a chance of failure")
        .draw(&mut game.rng.gameplay);
    let passed = outcome.succeeds();
    let detected = outcome.detected();
    let output = passed.then(|| crate::query::city_yields(rules, game, op.city));
    // Choose any loot now, so resolving the chase cannot reroll the reward.
    let effect = passed.then(|| op.effect(rules, game, id)).flatten();
    let succeeded = effect.is_some();
    game.systems.espionage.siphon_income.remove(&id);
    let counterspy = strongest.map(|(guard, _)| guard);
    let pursuit = match effect {
        Some(OperationEffect::Loot(reward)) if detected => {
            Some(Pursuit::Loot { counterspy, reward })
        }
        Some(OperationEffect::Loot(reward)) => {
            reward.deliver(rules, game, actor, op.city, op.owner);
            None
        }
        _ if detected => counterspy.map(Pursuit::Counterspy),
        _ => None,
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
        award_experience(game, id);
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
    }
    if outcome.intercepted() {
        capture_or_kill(rules, game, id, op.owner, outcome == MissionOutcome::Killed);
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

pub fn on_player_turn(rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Vec<String> {
    reconcile(rules, game);
    let units: Vec<_> = game
        .units
        .iter()
        .filter(|(_, u)| u.owner == actor && u.kind == "spy")
        .map(|(id, _)| id)
        .collect();
    let mut events = vec![];
    for id in units {
        initialize(game, id, actor);
        let status = game.systems.espionage.spies[&id].status.clone();
        match status {
            MissionState::Traveling {
                city, owner, due, ..
            }
            | MissionState::Establishing {
                city, owner, due, ..
            } if due <= game.turn => {
                game.systems.espionage.spies.get_mut(&id).unwrap().status =
                    MissionState::Ready { city, owner };
                refresh(rules, game, id, city);
                events.push(format!("spy {} established", id.0));
            }
            MissionState::Traveling {
                city,
                owner,
                due,
                journey: Some(journey),
            } if journey.arrival_turn <= game.turn => {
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
                    if outcome.intercepted() {
                        continue;
                    }
                }
                refresh(rules, game, id, city);
            }
            MissionState::Active { city, .. } => refresh(rules, game, id, city),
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
    for (&id, s) in &state.spies {
        if !own_spy(game, s.owner, id)
            || s.level > 3
            || s.promotions.len() > usize::from(s.level)
            || s.promotion_offers.len() > 3
            || !s.promotion_offers.is_disjoint(&s.promotions)
            || !s.promotion_pending && !s.promotion_offers.is_empty()
        {
            return Err("invalid spy roster or rank".into());
        }
        if let Some((city, owner)) = location(&s.status)
            && game.cities.get(city).is_none_or(|c| c.owner != owner)
        {
            return Err("invalid espionage city reference".into());
        }
        let invalid_journey = match s.status {
            MissionState::Traveling {
                owner,
                due,
                journey: Some(journey),
                ..
            } => {
                journey.arrival_turn == 0
                    || journey.arrival_turn > due
                    || (owner == s.owner && journey.arrival_turn != due)
            }
            MissionState::Establishing {
                owner,
                due,
                journey,
                ..
            } => {
                owner == s.owner
                    || journey.arrival_turn == 0
                    || journey.arrival_turn >= due
                    || journey.arrival_turn > game.turn
            }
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
                Loot::Gold(gold) => (1..=i64::from(u32::MAX)).contains(gold),
                Loot::Eureka(key) => rules.technologies.contains_key(key),
            };
            if !valid {
                return Err("invalid loot awaiting spy escape".into());
            }
        }
    }
    for (&spy, &income) in &state.siphon_income {
        if income <= 0
            || state
                .spies
                .get(&spy)
                .and_then(siphon_target)
                .is_none_or(|(_, owner)| !game.players.get(owner).is_some_and(siphon_owner_valid))
        {
            return Err("invalid accumulated Siphon Funds income".into());
        }
    }
    for (&city, losses) in &state.siphon_losses {
        if game
            .cities
            .get(city)
            .is_none_or(|c| c.owner != losses.owner)
            || !game
                .players
                .get(losses.owner)
                .is_some_and(siphon_owner_valid)
            || losses.by_completion_turn.is_empty()
            || losses
                .by_completion_turn
                .iter()
                .any(|(&turn, &loss)| turn > game.turn || loss <= 0)
        {
            return Err("invalid pending Siphon Funds loss".into());
        }
    }
    Ok(())
}
