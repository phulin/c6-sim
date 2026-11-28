//! Attacker modifiers, hidden city security and mission clocks.
use super::*;
use crate::model::DistrictKind;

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

/// Select the guard and its contribution to the mission's needed roll.
pub(super) fn counterspy(rules: &Ruleset, game: &Game, op: &Operation) -> Option<(UnitId, i32)> {
    if rules.id != crate::content::STOCK_RULESET_ID {
        return authored_counterspy(game, op.city, op.district);
    }
    let plot = target_plot(game, op.city, op.district)?;
    let owner = game.board.get(plot)?.owner?;
    game.units
        .units_for_owner_in_slot_order_including_held(owner)
        .find_map(|(id, unit, held)| {
            if held.is_some() || unit.owner != owner || unit.kind != "spy" || unit.hp <= 0 {
                return None;
            }
            let spy = game.systems.espionage.spies.get(&id)?;
            let MissionState::Active {
                city,
                owner: host,
                mission: Mission::Counterspy,
                district,
                ..
            } = spy.status
            else {
                return None;
            };
            if spy.owner != owner || host != owner {
                return None;
            }
            // An active order keeps covering its plot until it finishes on the owner's turn.
            let guarded = target_plot(game, city, district)?;
            let adjacent = game.board.distance(plot, guarded)? < 2;
            let surveillance = spy.promotions.contains(&Promotion::Surveillance);
            if !adjacent && !(surveillance && city == op.city) {
                return None;
            }
            let seduction = matches!(
                op.mission,
                Mission::DisruptRocketry
                    | Mission::GreatWorkHeist
                    | Mission::RecruitPartisans
                    | Mission::SabotageProduction
                    | Mission::SiphonFunds
                    | Mission::StealTechBoost
            ) && spy.promotions.contains(&Promotion::Seduction);
            let strength = if op.mission == Mission::FabricateScandal {
                0
            } else {
                3 + i32::from(spy.level)
                    + i32::from(adjacent && surveillance)
                    + 2 * i32::from(seduction)
            };
            Some((id, strength))
        })
}

fn authored_counterspy(
    game: &Game,
    city: CityId,
    target: Option<DistrictId>,
) -> Option<(UnitId, i32)> {
    let plot = target_plot(game, city, target)?;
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
        .max_by_key(|&(id, level)| (level, std::cmp::Reverse(id)))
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
        d.kind == DistrictKind::DiplomaticQuarter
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stock_counterspy_promotion_levels_depend_on_distance_and_target_mission() {
        let rules = crate::content::stock_ruleset();
        let mut game = crate::setup::new_game(&rules, Default::default()).unwrap();
        let defender = PlayerId(0);
        let plot = PlotId(3);
        let city = game.cities.insert(City {
            owner: defender,
            plot,
            ..Default::default()
        });
        game.board.get_mut(plot).unwrap().owner = Some(defender);
        let adjacent = game.board.neighbors(plot)[0];
        let distant = game
            .board
            .ids()
            .find(|&other| game.board.distance(plot, other) == Some(2))
            .unwrap();
        let district = game.districts.insert(District {
            city,
            plot: distant,
            pillaged: true,
            ..Default::default()
        });
        let guard = game.units.insert(Unit {
            owner: defender,
            kind: "spy".into(),
            hp: 100,
            ..Default::default()
        });
        let mut spy = fresh(defender);
        spy.level = 2;
        spy.promotions = [Promotion::Seduction, Promotion::Surveillance].into();
        spy.status = MissionState::Active {
            city,
            owner: defender,
            mission: Mission::Counterspy,
            district: Some(district),
            due: game.turn,
        };
        game.systems.espionage.spies.insert(guard, spy);
        let mut op = Operation {
            city,
            owner: defender,
            mission: Mission::SiphonFunds,
            district: None,
        };
        assert_eq!(counterspy(&rules, &game, &op), Some((guard, 7)));
        game.districts.get_mut(district).unwrap().plot = adjacent;
        assert_eq!(counterspy(&rules, &game, &op), Some((guard, 8)));
        op.mission = Mission::FomentUnrest;
        assert_eq!(counterspy(&rules, &game, &op), Some((guard, 6)));
        let other_city = game.cities.insert(City {
            owner: defender,
            plot: distant,
            ..Default::default()
        });
        game.districts.get_mut(district).unwrap().city = other_city;
        if let MissionState::Active { city, .. } =
            &mut game.systems.espionage.spies.get_mut(&guard).unwrap().status
        {
            *city = other_city;
        }
        assert_eq!(counterspy(&rules, &game, &op), Some((guard, 6)));
        game.districts.get_mut(district).unwrap().plot = distant;
        assert_eq!(counterspy(&rules, &game, &op), None);
    }
}
