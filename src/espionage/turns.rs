use super::*;
pub(super) fn kill(game: &mut Game, id: UnitId) {
    if let Some(u) = game.units.remove(id)
        && let Some(p) = game.players.get_mut(u.owner)
    {
        p.units.retain(|u| *u != id);
    }
    game.systems.espionage.spies.remove(&id);
}
fn promote(s: &mut Spy) {
    if s.level < 3 {
        s.level += 1;
        s.promotion_pending = true;
    }
}
/// Remove destroyed agents and cancel missions after control changes without choosing new missions.
pub fn reconcile(_rules: &Ruleset, game: &mut Game) {
    let ids: Vec<_> = game.systems.espionage.spies.keys().copied().collect();
    for id in ids {
        let s = &game.systems.espionage.spies[&id];
        if !own_spy(game, s.owner, id) || game.players.get(s.owner).is_none_or(|p| !p.alive) {
            kill(game, id);
            continue;
        }
        let invalid = location(&s.status).is_some_and(|(c, p)| {
            game.cities.get(c).is_none_or(|c| c.owner != p)
                || game.players.get(p).is_none_or(|p| !p.alive)
        });
        let invalid_escape = matches!(s.status, MissionState::EscapeChoice{city,captor} if game.cities.get(city).is_none_or(|c| c.owner != captor));
        let invalid_district = matches!(s.status, MissionState::Active{city,district:Some(d),..} if game.districts.get(d).is_none_or(|d|d.city!=city));
        let invalid_captor = match s.status {
            MissionState::Captured { captor } | MissionState::EscapeChoice { captor, .. } => {
                game.players.get(captor).is_none_or(|p| !p.alive)
            }
            _ => false,
        };
        if invalid || invalid_captor || invalid_escape || invalid_district {
            let s = game.systems.espionage.spies.get_mut(&id).unwrap();
            s.status = MissionState::Home;
            s.intel.clear();
            s.sources_until = 0;
        }
    }
    let valid: BTreeSet<_> = game.districts.ids().collect();
    for s in game.systems.espionage.spies.values_mut() {
        s.intel.retain(|d| valid.contains(&d.district));
    }
}
fn refresh(game: &mut Game, id: UnitId, city: CityId) {
    let intel = game
        .districts
        .iter()
        .filter(|(_, d)| d.city == city && crate::production::district_operational(d))
        .map(|(district, d)| DistrictIntel {
            district,
            kind: d.kind.clone(),
        })
        .collect();
    game.systems.espionage.spies.get_mut(&id).unwrap().intel = intel;
}
fn defenders(game: &Game, city: CityId, target: Option<DistrictId>) -> Vec<UnitId> {
    game.systems
        .espionage
        .spies
        .iter()
        .filter_map(|(&id, s)| match s.status {
            MissionState::Active {
                city: c,
                owner,
                mission: Mission::Counterspy,
                district: Some(d),
                due,
            } if c == city && owner == s.owner && due > game.turn => {
                let protects = target
                    .and_then(|t| game.districts.get(t))
                    .zip(game.districts.get(d))
                    .is_some_and(|(a, b)| {
                        game.board.distance(a.plot, b.plot).is_some_and(|d| d <= 1)
                    });
                protects.then_some(id)
            }
            _ => None,
        })
        .collect()
}
/// Advertised estimate excludes undisclosed enemy counterspies.
pub fn success_probability(
    game: &Game,
    id: UnitId,
    mission: Mission,
    district: Option<DistrictId>,
) -> u8 {
    let Some(spy) = game.systems.espionage.spies.get(&id) else {
        return 0;
    };
    let mut view = game.clone();
    view.systems
        .espionage
        .spies
        .retain(|_, s| s.owner == spy.owner);
    resolution_probability(&view, id, mission, district)
}
fn resolution_probability(
    game: &Game,
    id: UnitId,
    mission: Mission,
    district: Option<DistrictId>,
) -> u8 {
    let Some(s) = game.systems.espionage.spies.get(&id) else {
        return 0;
    };
    if mission_def(mission).base_success == 100 {
        return 100;
    }
    let Some((city, _)) = location(&s.status) else {
        return 0;
    };
    let security = defenders(game, city, district)
        .iter()
        .map(|id| {
            let s = &game.systems.espionage.spies[id];
            1 + i32::from(s.level) + i32::from(s.promotions.contains(&Promotion::Seduction)) * 2
        })
        .max()
        .unwrap_or(0);
    let bonus = match mission {
        Mission::SiphonFunds => Promotion::ConArtist,
        Mission::StealTechBoost => Promotion::Technologist,
        Mission::GreatWorkHeist => Promotion::CatBurglar,
        Mission::DisruptRocketry => Promotion::RocketScientist,
        Mission::BreachDam | Mission::SabotageProduction => Promotion::Demolitions,
        Mission::RecruitPartisans => Promotion::GuerillaLeader,
        _ => Promotion::Demolitions,
    };
    let sources = if s.sources_until > game.turn { 2 } else { 0 };
    let quarter = game.systems.espionage.spies.values().any(|q| {
        q.owner == s.owner
            && q.promotions.contains(&Promotion::Quartermaster)
            && matches!(
                q.status,
                MissionState::Active {
                    mission: Mission::Counterspy,
                    ..
                }
            )
    });
    (i32::from(mission_def(mission).base_success)
        + 12 * (i32::from(s.level)
            + sources
            + 2 * i32::from(s.promotions.contains(&bonus))
            + i32::from(quarter)
            - security))
        .clamp(5, 95) as u8
}
fn effect(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    city: CityId,
    owner: PlayerId,
    m: Mission,
    district: Option<DistrictId>,
) -> bool {
    let valid = district.is_none_or(|d| {
        game.districts.get(d).is_some_and(|d| {
            d.city == city
                && crate::production::district_operational(d)
                && mission_def(m).district.is_none_or(|kind| kind == d.kind)
        })
    });
    if !valid {
        return false;
    }
    match m {
        Mission::SiphonFunds => {
            let gold = game.players.get(owner).unwrap().gold.clamp(0, 10000);
            if gold == 0 {
                return false;
            }
            game.players.get_mut(owner).unwrap().gold -= gold;
            game.players.get_mut(actor).unwrap().gold =
                game.players.get(actor).unwrap().gold.saturating_add(gold);
        }
        Mission::StealTechBoost => {
            let p = game.players.get(actor).unwrap();
            let victim = game.players.get(owner).unwrap();
            let candidates: Vec<_> = victim
                .technologies
                .iter()
                .filter(|k| {
                    rules.technologies.contains_key(*k)
                        && !p.technologies.contains(*k)
                        && !p.boosted_techs.contains(*k)
                })
                .cloned()
                .collect();
            if candidates.is_empty() {
                return false;
            }
            let i = game.rng.gameplay.below(candidates.len() as u32).unwrap() as usize;
            crate::research::grant_boost(
                rules,
                game,
                actor,
                &candidates[i],
                crate::research::ResearchKind::Technology,
            )
            .expect("eligible stolen Eureka");
        }
        Mission::GreatWorkHeist => {
            // Select deterministically at resolution; target inventory never appears in legal queries.
            let mut chosen = None;
            for (i, w) in game
                .systems
                .culture
                .works
                .iter()
                .enumerate()
                .filter(|(_, w)| w.location.city == city)
            {
                for (home, c) in game.cities.iter().filter(|(_, c)| c.owner == actor) {
                    let _ = c;
                    for slot in crate::culture::slots(game, home) {
                        let accepts = match slot.building.as_str() {
                            "palace" => true,
                            "hermitage" | "art_museum" => {
                                matches!(w.kind, crate::culture::WorkKind::Art(_))
                            }
                            "amphitheater" | "oxford_university" => {
                                w.kind == crate::culture::WorkKind::Writing
                            }
                            "broadcast_center" => w.kind == crate::culture::WorkKind::Music,
                            "temple" => w.kind == crate::culture::WorkKind::Relic,
                            _ => false,
                        };
                        if accepts
                            && !game
                                .systems
                                .culture
                                .works
                                .iter()
                                .any(|w| w.location == slot)
                        {
                            chosen = Some((i, slot));
                            break;
                        }
                    }
                    if chosen.is_some() {
                        break;
                    }
                }
                if chosen.is_some() {
                    break;
                }
            }
            let Some((i, slot)) = chosen else {
                return false;
            };
            game.systems.culture.works[i].location = slot;
        }
        Mission::DisruptRocketry | Mission::SabotageProduction | Mission::BreachDam => {
            game.districts.get_mut(district.unwrap()).unwrap().pillaged = true;
            if m == Mission::DisruptRocketry || m == Mission::SabotageProduction {
                crate::production::sabotage(game, city);
            }
            if m == Mission::BreachDam {
                let c = game.cities.get_mut(city).unwrap();
                c.population = c.population.saturating_sub(1).max(1);
                c.food = 0;
                c.hp = (c.hp - 50).max(1);
                let center = c.plot;
                for p in game.board.neighbors(center) {
                    if let Some(p) = game.board.get_mut(p)
                        && let Some(i) = &mut p.improvement
                    {
                        i.pillaged = true;
                    }
                }
            }
        }
        Mission::RecruitPartisans => {
            let Some(barbarian) = game
                .players
                .iter()
                .find(|(_, p)| p.kind == PlayerKind::Barbarian && p.alive)
                .map(|(id, _)| id)
            else {
                return false;
            };
            let plot = game.districts.get(district.unwrap()).unwrap().plot;
            let kind = if rules.units.contains_key("musketman") {
                "musketman"
            } else {
                "warrior"
            };
            let Some(def) = rules.units.get(kind) else {
                return false;
            };
            let before = game.units.len();
            for plot in game
                .board
                .neighbors(plot)
                .into_iter()
                .filter(|p| {
                    game.board.get(*p).is_some_and(|p| {
                        !matches!(
                            p.terrain,
                            Terrain::Mountain | Terrain::Ocean | Terrain::Coast
                        ) && p.city.is_none()
                    })
                })
                .take(2)
                .collect::<Vec<_>>()
            {
                let id = game.units.insert(Unit {
                    owner: barbarian,
                    kind: kind.into(),
                    plot,
                    hp: 100,
                    movement: def.movement,
                    attacks_remaining: 1,
                    ..Unit::default()
                });
                game.players.get_mut(barbarian).unwrap().units.push(id);
            }
            if game.units.len() == before {
                return false;
            }
        }
        _ => return false,
    }
    true
}
pub fn on_player_turn(rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Vec<String> {
    reconcile(rules, game);
    let ids: Vec<_> = game
        .systems
        .espionage
        .spies
        .iter()
        .filter(|(_, s)| s.owner == actor)
        .map(|(&id, _)| id)
        .collect();
    let mut events = vec![];
    for id in ids {
        let status = game.systems.espionage.spies[&id].status.clone();
        match status {
            MissionState::Traveling { city, owner, due } if due <= game.turn => {
                game.systems.espionage.spies.get_mut(&id).unwrap().status =
                    MissionState::Ready { city, owner };
                refresh(game, id, city);
                events.push(format!("spy {} established", id.0));
            }
            MissionState::Ready { city, .. } => refresh(game, id, city),
            MissionState::Active {
                city,
                owner,
                mission,
                district,
                due,
            } if due <= game.turn => {
                if matches!(
                    mission,
                    Mission::GainSources | Mission::ListeningPost | Mission::Counterspy
                ) {
                    let s = game.systems.espionage.spies.get_mut(&id).unwrap();
                    if mission == Mission::GainSources {
                        s.sources_until = game.turn + 24;
                    }
                    s.status = MissionState::Ready { city, owner };
                    events.push(format!("spy {} completed {mission:?}", id.0));
                    refresh(game, id, city);
                    continue;
                }
                let chance = resolution_probability(game, id, mission, district);
                let passed = game.rng.gameplay.below(100).unwrap() < u32::from(chance);
                let succeeded =
                    passed && effect(rules, game, actor, city, owner, mission, district);
                if succeeded {
                    crate::research_boosts::record(
                        game,
                        actor,
                        crate::research_boosts::Event::Occurred(
                            crate::research_boosts::Historical::SpySucceeded,
                        ),
                    );
                }
                let guards = defenders(game, city, district);
                let detection = (if succeeded { 20 } else { 45 }) + 15 * guards.len().min(3) as u32;
                let detected = game.rng.gameplay.below(100).unwrap() < detection;
                let s = game.systems.espionage.spies.get_mut(&id).unwrap();
                if succeeded {
                    promote(s);
                }
                s.status = if detected {
                    MissionState::EscapeChoice {
                        city,
                        captor: owner,
                    }
                } else {
                    MissionState::Ready { city, owner }
                };
                if detected {
                    for guard in guards {
                        if let Some(s) = game.systems.espionage.spies.get_mut(&guard) {
                            promote(s);
                        }
                    }
                    game.diplomacy.relation_mut(actor, owner).grievances += 25;
                }
                events.push(format!(
                    "spy {} {mission:?}: success={succeeded}, detected={detected}",
                    id.0
                ));
            }
            MissionState::Active { city, .. } => refresh(game, id, city),
            _ => {}
        }
    }
    events
}
pub fn on_round(rules: &Ruleset, game: &mut Game) -> Vec<String> {
    reconcile(rules, game);
    vec![]
}
pub fn validate_state(_rules: &Ruleset, game: &Game) -> Result<(), String> {
    for (&id, s) in &game.systems.espionage.spies {
        if !own_spy(game, s.owner, id)
            || s.level > 3
            || s.promotions.len() > 3
            || s.promotions.len() > usize::from(s.level)
        {
            return Err("invalid spy roster or rank".into());
        }
        if let Some((city, owner)) = location(&s.status)
            && game.cities.get(city).is_none_or(|c| c.owner != owner)
        {
            return Err("invalid espionage city reference".into());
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
        if let MissionState::EscapeChoice { city, .. } = s.status
            && !game.cities.contains(city)
        {
            return Err("invalid escape city".into());
        }
        for intel in &s.intel {
            if !game.districts.contains(intel.district) {
                return Err("invalid reconnaissance district".into());
            }
        }
    }
    Ok(())
}
