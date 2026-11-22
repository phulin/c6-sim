//! Attacker modifiers, hidden city security and mission clocks.
use super::*;

fn home_agent(s: &Spy) -> bool {
    matches!(s.status, MissionState::Home)
        || matches!(s.status, MissionState::Ready { owner, .. } | MissionState::Active { owner, .. } if owner == s.owner)
}

fn has_home_promotion(game: &Game, actor: PlayerId, promotion: Promotion, except: UnitId) -> bool {
    game.systems.espionage.spies.iter().any(|(&id, spy)| {
        id != except && spy.owner == actor && spy.promotions.contains(&promotion) && home_agent(spy)
    })
}

pub(super) fn offensive_context(
    rules: &Ruleset,
    game: &Game,
    id: UnitId,
    spy: &Spy,
    op: &Operation,
) -> SecurityContext {
    let quartermaster = has_home_promotion(game, spy.owner, Promotion::Quartermaster, id);
    SecurityContext {
        offensive_levels: i32::from(quartermaster)
            + i32::from(crate::civilization::complete::offensive_spy_level_bonus(
                game, spy.owner,
            ))
            + crate::ordinary_content::spy_offensive_levels(rules, game, spy.owner)
            + crate::ordinary_content::spy_building_offense(game, spy.owner)
            + crate::congress::mission_levels(game, op.mission),
        sources: spy.sources_until > game.turn
            || game
                .systems
                .espionage
                .sources
                .get(&spy.owner)
                .and_then(|cities| cities.get(&op.city))
                .is_some_and(|sources| sources.until > game.turn),
        ..SecurityContext::default()
    }
}

pub(super) fn mission_duration(
    rules: &Ruleset,
    game: &Game,
    spy: &Spy,
    mission: Mission,
    target: PlayerId,
) -> u32 {
    let offensive = mission != Mission::Counterspy;
    let percent = crate::environment::spy_time_percent(game, spy.owner, offensive) as i32
        + crate::ordinary_content::spy_duration_percent(rules, game, spy.owner)
        - 25 * i32::from(spy.promotions.contains(&Promotion::Linguist))
        - 50 * i32::from(
            offensive && crate::culture::culturally_dominates(game, spy.owner, target),
        );
    let base = mission_def(mission).duration;
    // Finish the whole-turn reduction at Standard speed before scaling the clock.
    let standard_turns = base * percent.clamp(0, 100) as u32 / 100;
    let speed = crate::environment::speed_percent(game);
    (u64::from(standard_turns) * u64::from(speed) / 100) as u32
}

pub(super) fn target_plot(game: &Game, city: CityId, target: Option<DistrictId>) -> Option<PlotId> {
    match target {
        Some(id) => game
            .districts
            .get(id)
            .filter(|d| d.city == city)
            .map(|d| d.plot),
        None => game.cities.get(city).map(|c| c.plot),
    }
}

/// All operational guards that cover the target, in stable unit order, with their effective rank.
pub(super) fn covering_counterspies(
    game: &Game,
    city: CityId,
    target: Option<DistrictId>,
) -> Vec<(UnitId, i32)> {
    let Some(plot) = target_plot(game, city, target) else {
        return vec![];
    };
    game.systems
        .espionage
        .spies
        .iter()
        .filter_map(|(&id, spy)| {
            let MissionState::Active {
                city: home,
                owner,
                mission: Mission::Counterspy,
                district,
                due,
            } = spy.status
            else {
                return None;
            };
            if home != city
                || owner != spy.owner
                || due <= game.turn
                || game.cities.get(city)?.owner != owner
            {
                return None;
            }
            if let Some(d) = district
                && !game
                    .districts
                    .get(d)
                    .is_some_and(crate::production::district_operational)
            {
                return None;
            }
            let guarded = target_plot(game, home, district)?;
            let adjacent = game.board.distance(plot, guarded).is_some_and(|n| n <= 1);
            let surveillance = spy.promotions.contains(&Promotion::Surveillance);
            if !adjacent && !surveillance {
                return None;
            }
            let strength = 1
                + i32::from(spy.level)
                + 2 * i32::from(spy.promotions.contains(&Promotion::Seduction))
                + i32::from(adjacent && surveillance);
            Some((id, strength))
        })
        .collect()
}

pub(super) fn actual_defense(rules: &Ruleset, game: &Game, actor: PlayerId, op: &Operation) -> i32 {
    let Operation {
        city,
        owner,
        district,
        mission,
    } = *op;
    if mission == Mission::Counterspy
        || owner == actor
        || game.cities.get(city).is_none_or(|c| c.owner != owner)
    {
        return 0;
    }
    let polygraph = game.systems.espionage.spies.values().any(|spy| {
        spy.owner == owner && spy.promotions.contains(&Promotion::Polygraph) && home_agent(spy)
    });
    let plot = target_plot(game, city, district);
    let quarter = game.districts.iter().any(|(_, d)| {
        d.kind == "diplomatic_quarter"
            && crate::production::district_operational(d)
            && game.cities.get(d.city).is_some_and(|c| c.owner == owner)
            && plot.is_some_and(|p| game.board.distance(p, d.plot).is_some_and(|n| n <= 1))
    });
    i32::from(polygraph)
        + 2 * i32::from(quarter)
        + crate::ordinary_content::spy_city_security_with_rules(rules, game, city)
        + crate::ordinary_content::spy_defensive_levels(rules, game, owner)
        + crate::diplomacy::spy_defense_levels(game, city)
}
