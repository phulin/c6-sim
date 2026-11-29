//! Structural validation at snapshot boundaries, independent of decision legality.
use crate::model::DistrictKind;
use crate::{
    ids::*,
    model::*,
    modifier::{
        Condition, Effect, Modifier, Operation, RecipientCondition, RecipientKind, Rule, Target,
        TradeRouteCondition, TradeRouteEndpoint, Value,
    },
    rules::{Domain, Requirements, Ruleset},
    yields::Yields,
};
use std::collections::BTreeSet;

fn require(valid: bool, message: impl Into<String>) -> Result<(), String> {
    if valid { Ok(()) } else { Err(message.into()) }
}

/// Checks owned state and references before imported state reaches engine indexing.
/// Historical fog-of-war plot copies may retain references to removed objects.
pub fn validate_game(rules: &Ruleset, game: &Game) -> Result<(), String> {
    require(
        game.schema_version == crate::engine::SNAPSHOT_VERSION,
        "unsupported game schema",
    )?;
    require(
        game.max_religions != Some(0),
        "religion limit must be positive",
    )?;
    validate_rules(rules)?;
    crate::research::layout::validate(rules, game)?;
    validate_board(rules, game)?;
    require(
        game.board.plots.iter().all(crate::vegetation::valid),
        "intact vegetation history mismatches current feature",
    )?;
    validate_players(rules, game)?;
    require(
        game.flow.revived_players.iter().all(|&id| {
            game.players
                .get(id)
                .is_some_and(|p| matches!(p.kind, PlayerKind::Major | PlayerKind::CityState))
        }),
        "invalid revived player activation state",
    )?;
    require(
        game.units
            .owner_rosters_valid(|owner| game.players.contains(owner)),
        "invalid owner-local unit roster",
    )?;
    for owner in game.players.ids() {
        for (id, unit) in game.units.owner_roster(owner) {
            match unit {
                OwnerRosterUnit::Placed(unit, Some(_)) => require(
                    rules.units.contains_key(unit.kind) && game.board.get(unit.plot).is_some(),
                    "invalid held owner-local unit",
                )?,
                OwnerRosterUnit::Unplaced(unit, held) => {
                    let kind = unit.kind;
                    let aircraft = unit.formation == UnitFormation::Single
                        && rules
                            .units
                            .get(kind)
                            .is_some_and(|def| def.domain == Domain::Air);
                    let air_upgrade = aircraft && unit.upgrade.is_some();
                    let air_training = aircraft
                        && unit.upgrade.is_none()
                        && unit.readiness.is_some()
                        && (held || game.systems.air.aircraft.contains_key(&id));
                    let valid = if unit.religion.is_some() {
                        (crate::religion::religious_kind(kind) || kind == UnitKind::WarriorMonk)
                            && unit.formation == UnitFormation::Single
                            && rules.units.contains_key(kind)
                    } else {
                        air_upgrade
                            || air_training
                            || (crate::query::construction::uses_stock_surface_recruitment(
                                rules, kind,
                            ) && (unit.formation == UnitFormation::Single
                                || crate::formation_production::eligible(&rules.units[kind])))
                    };
                    require(valid, "invalid unplaced unit registration")?;
                    require(
                        unit.training.is_empty()
                            || (unit.upgrade.is_none()
                                && (air_training
                                    || crate::formation_production::eligible(&rules.units[kind]))
                                && (unit.religion.is_none()
                                    || (kind == UnitKind::WarriorMonk
                                        && unit.training.experience_percent == 0
                                        && unit.training.movement_bonus == 0
                                        && unit.training.permanent_abilities.is_empty()))),
                        "invalid unplaced unit training",
                    )?;
                    require(
                        unit.upgrade.as_ref().is_none_or(|progress| {
                            unit.religion.is_none()
                                && (air_upgrade
                                    || (crate::tactics::military_kind(rules, kind)
                                        && matches!(
                                            rules.units[kind].domain,
                                            Domain::Land | Domain::Sea
                                        )))
                                && (1..=100).contains(&progress.hp)
                        }),
                        "invalid unplaced upgrade progress",
                    )?;
                    require(
                        unit.promotion_progress().is_none_or(|progress| {
                            crate::tactics::promotion_level_valid(
                                rules,
                                &unit.kind,
                                &progress.promotions,
                                unit.formation.size(),
                                progress.promotion_level,
                            )
                        }),
                        "invalid unplaced promotion progress",
                    )?;
                }
                OwnerRosterUnit::Placed(_, None) => {}
            }
        }
    }
    crate::movement::portals::validate(rules, game)?;
    validate_entities(rules, game)?;
    require(
        game.district_owner_slots_valid(),
        "invalid owner-local district roster",
    )?;
    crate::ordinary_content::validate_plaza_state(rules, game)?;
    validate_world(rules, game)?;
    crate::npc::validate_state(game)?;
    crate::production::validate_state(rules, game)?;
    crate::captured_infrastructure::validate_automatic_transfer_state(rules, game)?;
    crate::canals::validate_state(rules, game)?;
    crate::bridges::validate_state(rules, game)?;
    crate::formation_production::validate(rules, game)?;
    crate::unit_economy::adapter::validate_stocks(rules, game)?;
    crate::resources::validate_luxury_amenities(rules, game)?;
    crate::unit_economy::validate(rules, game)?;
    crate::bankruptcy::validate_state(game)?;
    for (&city, pending) in &game.systems.pending_captures {
        require(
            game.cities
                .get(city)
                .is_some_and(|c| c.owner == pending.captor)
                && game
                    .players
                    .get(pending.captor)
                    .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
                && game.players.contains(pending.previous_owner),
            "invalid pending city capture",
        )?;
    }
    crate::trade::validate_state(game)?;
    crate::geography::validate_state(rules, game)?;
    crate::diplomacy::validate_state(rules, game)?;
    crate::environment::validate_state(rules, game)?;
    crate::religion::validate_state(rules, game)?;
    crate::tactics::validate_state(rules, game)?;
    crate::air::validate_state(rules, game)?;
    crate::model::improvement_ownership::validate(game)?;
    crate::congress::validate_state(rules, game)?;
    crate::espionage::validate_state(rules, game)?;
    crate::city_economy::validate_state(rules, game)?;
    require(
        game.systems
            .research_boosts
            .players
            .keys()
            .all(|p| game.players.contains(*p)),
        "invalid research history player",
    )?;
    let errors = crate::culture::validate_state(game);
    require(errors.is_empty(), errors.join("; "))?;
    require(
        game.person_plot_entries_valid(),
        "invalid Great Person plot entry",
    )?;
    crate::district_pricing::validate_against(rules, game)?;
    Ok(())
}

fn validate_board(rules: &Ruleset, game: &Game) -> Result<(), String> {
    let b = &game.board;
    let area = b
        .width
        .checked_mul(b.height)
        .ok_or("board area overflows plot IDs")?;
    require(
        b.width > 0
            && b.height > 0
            && b.width <= i32::MAX as u32
            && b.height <= i32::MAX as u32
            && area as usize == b.plots.len(),
        "invalid board dimensions or plot count",
    )?;
    for &(a, b) in &b.cliff_edges {
        require(
            a < b && crate::cliffs::physical_shoreline(&game.board, a, b),
            "cliff edge must be a canonical shared land/water boundary",
        )?;
    }
    let mut river_plots = BTreeSet::new();
    for &(a, z) in &b.river_edges {
        require(
            a < z && b.get(a).is_some() && b.get(z).is_some() && b.neighbors(a).contains(&z),
            "river edge must be canonical and adjacent",
        )?;
        river_plots.insert(a);
        river_plots.insert(z);
    }
    let mut river_ids = BTreeSet::new();
    for (id, members) in b.rivers() {
        let mut seen = BTreeSet::new();
        require(
            river_ids.insert(id)
                && members
                    .iter()
                    .all(|&plot| b.get(plot).is_some() && seen.insert(plot)),
            "river instance must have a unique ID and unique valid Floodplains plots",
        )?;
    }
    let mut registered_river_edges = BTreeSet::new();
    let mut registered_native_river_edges = BTreeSet::new();
    for &registration in b.river_registrations() {
        use crate::hex::{RiverFlow, RiverRegistration, RiverSide};
        let valid = match registration {
            RiverRegistration::Shared(edge, id) => {
                b.river_edges.contains(&edge)
                    && registered_river_edges.insert(edge)
                    && river_ids.contains(&id)
            }
            RiverRegistration::Directed { edge, flow, river } => {
                b.get(edge.owner).is_some()
                    && matches!(
                        (edge.side, flow),
                        (RiverSide::East, RiverFlow::North | RiverFlow::South)
                            | (
                                RiverSide::Southeast,
                                RiverFlow::Northeast | RiverFlow::Southwest
                            )
                            | (
                                RiverSide::Southwest,
                                RiverFlow::Southeast | RiverFlow::Northwest
                            )
                    )
                    && registered_native_river_edges.insert((edge, river))
                    && river_ids.contains(&river)
            }
        };
        require(valid, "invalid or duplicate river edge registration")?;
    }
    let native_edges: BTreeSet<_> = registered_native_river_edges
        .into_iter()
        .map(|(edge, _)| edge)
        .collect();
    for &edge in b.native_river_flags() {
        require(
            native_edges.contains(&edge),
            "live native river flag is unregistered",
        )?;
        if let Some(other) = edge.opposite(b)
            && !crate::query::is_water(b.get(edge.owner).unwrap())
            && !crate::query::is_water(b.get(other).unwrap())
        {
            require(
                b.is_river_crossing(edge.owner, other),
                "live native river flag lacks its land crossing",
            )?;
        }
    }
    let mut placed_wonders = BTreeSet::new();
    for (i, plot) in b.plots.iter().enumerate() {
        let id = PlotId(i as u32);
        require(
            plot.river == (river_plots.contains(&id) || b.has_border_river(id)),
            format!("plot {i}: inconsistent river flag"),
        )?;
        if let Some(owner) = plot.owner {
            require(
                game.players.contains(owner),
                format!("plot {i}: missing owner"),
            )?;
        }
        if let Some(city) = plot.city {
            require(
                game.cities
                    .get(city)
                    .is_some_and(|c| c.plot == id && Some(c.owner) == plot.owner),
                format!("plot {i}: invalid city link"),
            )?;
        }
        if let Some(district) = plot.district {
            require(
                game.districts.get(district).is_some_and(|d| d.plot == id),
                format!("plot {i}: invalid district link"),
            )?;
        }
        validate_plot_keys(rules, plot)?;
        if let Some(kind) = &plot.wonder {
            require(
                placed_wonders.insert(*kind),
                format!("duplicate placed wonder {kind}"),
            )?;
            let city = game
                .world
                .wonders
                .get(kind)
                .and_then(|id| game.cities.get(*id));
            require(
                city.is_some_and(|c| plot.owner == Some(c.owner) && c.territory.contains(&id)),
                format!("wonder {kind}: missing owning city or inconsistent territory"),
            )?;
        }
    }
    require(
        placed_wonders.len() == game.world.wonders.len(),
        "world wonder missing from board",
    )
}
fn validate_plot_keys(rules: &Ruleset, plot: &Plot) -> Result<(), String> {
    if plot.feature == Some(Feature::Ice) {
        require(
            crate::query::is_water(plot)
                && !plot.hills
                && plot.resource.is_none()
                && plot.city.is_none()
                && plot.district.is_none()
                && plot.improvement.is_none()
                && plot.wonder.is_none()
                && !plot.road.exists(),
            "Ice requires water without resources or infrastructure",
        )?;
    }
    if let Some(kind) = &plot.wonder {
        require(
            rules.wonders.contains_key(*kind),
            format!("unknown wonder {kind}"),
        )?;
    }
    if let Some(k) = plot.resource {
        require(
            rules
                .resources
                .get(k)
                .is_some_and(|d| d.acquisition == crate::rules::ResourceAcquisition::Map),
            format!("unknown or grant-only map resource {k}"),
        )?;
    }
    if let Some(i) = &plot.improvement {
        require(
            rules.improvements.contains_key(i.kind),
            format!("unknown improvement {}", i.kind),
        )?;
    }
    Ok(())
}
fn has_historical_stock_winner(_rules: &Ruleset, game: &Game) -> bool {
    game.phase == Phase::Finished && game.world.winner.is_some()
}

fn validate_players(rules: &Ruleset, game: &Game) -> Result<(), String> {
    require(game.turn > 0, "turn must be positive")?;
    require(
        game.world.finite_turn_limit().is_some()
            || !game.world.victory_conditions.is_enabled(VictoryKind::Score),
        "No Turn Limit requires Score Victory to be disabled",
    )?;
    let active_player = game
        .players
        .get(game.active_player)
        .ok_or("active player must exist")?;
    let has_alive_major = game
        .players
        .iter()
        .any(|(_, p)| p.alive && p.kind == PlayerKind::Major);
    let major_extinction = !has_alive_major && game.world.winner.is_none();
    require(
        active_player.alive
            || (game.phase == Phase::Finished && major_extinction)
            || has_historical_stock_winner(rules, game),
        "active player must be alive outside a settled terminal activation or major extinction",
    )?;
    let phase_valid = match game.phase {
        Phase::Decisions | Phase::WorldCongress(_) => {
            game.world.winner.is_none() && has_alive_major
        }
        Phase::Finished => {
            game.world.winner.is_some()
                || !has_alive_major
                || game.world.turn_limit_reached_without_score(game.turn)
        }
    };
    require(
        phase_valid,
        "phase inconsistent with winner, surviving major players, or turn limit",
    )?;
    let mut cities = BTreeSet::new();
    let mut units = BTreeSet::new();
    let expedition_destination = crate::space_race::expedition_destination(game);
    for (id, p) in game.players.iter() {
        require(
            p.opening_traders == 0
                || p.kind == PlayerKind::Major
                    && p.opening_traders <= game.world.start_era.opening_traders(),
            "invalid starting Trader awards",
        )?;
        if p.kind == PlayerKind::Major {
            let civilization = p.major_civilization().ok_or("missing major civilization")?;
            let leader = p.leader.ok_or("missing major leader")?;
            crate::civilization::validate_selection_keys(rules, civilization, leader)?;
        }
        for &city in &p.cities {
            require(
                cities.insert(city) && game.cities.get(city).is_some_and(|c| c.owner == id),
                format!("player {}: duplicate or invalid city membership", id.0),
            )?;
        }
        let city_slot_count = p.cities.len() + p.free_city_slots.len();
        let mut free_city_slots = BTreeSet::new();
        require(
            p.free_city_slots
                .iter()
                .all(|&slot| (slot as usize) < city_slot_count && free_city_slots.insert(slot)),
            format!("player {}: duplicate or invalid free city slot", id.0),
        )?;
        for &unit in &p.units {
            require(
                units.insert(unit) && game.units.get(unit).is_some_and(|u| u.owner == id),
                format!("player {}: duplicate or invalid unit membership", id.0),
            )?;
        }
        if let Some(city) = p.capital {
            require(p.cities.contains(&city), "current capital must be owned")?;
        }
        if let Some(identity) = p.capital_identity {
            require(
                game.board.get(identity.first_founded_plot).is_some(),
                "invalid first capital plot",
            )?;
            require(
                game.cities.contains(identity.domination_city)
                    || (p.kind != PlayerKind::Major
                        && game.cities.is_tombstone(identity.domination_city)),
                "missing domination capital",
            )?;
        }
        require(
            crate::government::can_lack_government(rules, p)
                || p.government
                    .is_some_and(|kind| rules.governments.contains_key(kind)),
            "unknown player government",
        )?;
        crate::government::validate(rules, p, game.turn)?;
        crate::ordinary_content::validate_policy_slot_grants(rules, game, id, p)?;
        crate::research::validate_player(rules, game, p)?;
        crate::space_race::validate_player(rules, p, expedition_destination)?;
        for k in p.technologies.iter().chain(p.boosted_techs.iter()) {
            require(
                rules.technologies.contains_key(&(*k).into()),
                format!("unknown technology {k}"),
            )?;
        }
        for k in p.civics.iter().chain(p.boosted_civics.iter()) {
            require(
                rules.civics.contains_key(&(*k).into()),
                format!("unknown civic {k}"),
            )?;
        }
        for k in &p.policies {
            require(
                rules.policies.contains_key(k),
                format!("unknown policy {k}"),
            )?;
        }
        for &(a, b) in p.known_cliff_edges.keys() {
            require(
                a < b
                    && game.board.neighbors(a).contains(&b)
                    && p.known_plots.contains_key(&a)
                    && p.known_plots.contains_key(&b),
                "invalid remembered cliff edge",
            )?;
        }
        for (&plot, remembered) in &p.known_plots {
            require(game.board.get(plot).is_some(), "invalid remembered plot ID")?;
            validate_plot_keys(rules, remembered)?;
        }
        for plot in p.discovered.iter().chain(p.visible.iter()) {
            require(game.board.get(plot).is_some(), "invalid visibility plot ID")?;
        }
        for &player in p.met.iter().chain(p.envoys.keys()) {
            require(
                game.players.contains(player),
                "missing player contact or envoy target",
            )?;
        }
        for k in p.resources.keys() {
            require(
                rules.resources.contains_key(k),
                format!("unknown stock resource {k}"),
            )?;
        }
        require(
            p.resources.values().all(|n| *n >= 0)
                && p.great_people_points.values().all(|n| *n >= 0),
            "negative player progress or stock",
        )?;
        if let Some(r) = p.religion {
            require(game.world.religions.contains(r), "missing player religion")?;
        }
        for governor in &p.governors {
            if let Some(city) = governor.city {
                require(game.cities.contains(city), "missing governor city")?;
            }
        }
        validate_modifiers(rules, &p.modifiers, format_args!("player {}", id.0))?;
        validate_adjacency_modifiers(
            rules,
            &p.district_adjacency_modifiers,
            format_args!("player {}", id.0),
        )?;
    }
    require(
        cities.len() == game.cities.len() && units.len() == game.units.len(),
        "city or unit absent from owner membership",
    )
}
fn validate_entities(rules: &Ruleset, game: &Game) -> Result<(), String> {
    let mut districts = BTreeSet::new();
    let mut centers = BTreeSet::new();
    for (id, c) in game.cities.iter() {
        require(
            game.players.contains(c.owner) && game.players.contains(c.founder),
            "missing city owner or founder",
        )?;
        require(
            c.owner_before_occupation
                .is_none_or(|owner| game.players.contains(owner)),
            "missing city owner before occupation",
        )?;
        require(
            c.capture_grievance_penalties
                .as_ref()
                .is_none_or(|penalties| {
                    penalties.keys().all(|&observer| {
                        game.players
                            .get(observer)
                            .is_some_and(|player| player.kind == PlayerKind::Major)
                    })
                }),
            "invalid city capture Grievances observer",
        )?;
        require(
            c.liberator
                .is_none_or(|liberator| game.players.contains(liberator)),
            "missing city liberator",
        )?;
        require(
            centers.insert(c.plot)
                && game
                    .board
                    .get(c.plot)
                    .is_some_and(|p| p.city == Some(id) && p.owner == Some(c.owner)),
            "invalid city center link",
        )?;
        require(
            c.population > 0
                && c.population <= i32::MAX as u32
                && (0..=200).contains(&c.hp)
                && c.outer_defense
                    .last_damage_turn
                    .is_none_or(|t| t <= game.turn)
                && c.food.raw_q8() >= 0,
            "invalid city population or health",
        )?;
        // Older integer snapshots could contain negative Loyalty after a combat loss.
        require(
            (c.loyalty >= 0 || c.loyalty_fraction == 0)
                && c.loyalty_units() <= City::MAX_LOYALTY_UNITS,
            "invalid city Loyalty",
        )?;
        require(
            c.territory.contains(&c.plot),
            "city center absent from territory",
        )?;
        for &plot in &c.territory {
            require(
                game.board
                    .get(plot)
                    .is_some_and(|p| p.owner == Some(c.owner)),
                "city territory has invalid plot or owner",
            )?;
        }
        require(
            (c.workforce.is_some()) || c.worked_plots.len() <= c.population as usize,
            "more worked plots than citizens",
        )?;
        for &plot in &c.worked_plots {
            require(
                plot != c.plot
                    && c.territory.contains(&plot)
                    && game
                        .board
                        .get(plot)
                        .is_some_and(|p| p.feature != Some(Feature::Ice))
                    && game.board.distance(c.plot, plot).is_some_and(|d| d <= 3),
                "invalid worked plot assignment",
            )?;
        }
        for &district in &c.districts {
            require(
                districts.insert(district)
                    && game.districts.get(district).is_some_and(|d| d.city == id),
                "duplicate or invalid city district membership",
            )?;
        }
        require(
            c.districts.iter().any(|d| {
                game.districts
                    .get(*d)
                    .is_some_and(|d| d.kind == DistrictKind::CityCenter && d.plot == c.plot)
            }),
            "city missing center district",
        )?;
        for r in c
            .religion_followers
            .keys()
            .chain(c.religious_pressure.keys())
        {
            require(game.world.religions.contains(*r), "missing city religion")?;
        }
        for k in c.completed_projects.keys() {
            require(rules.projects.contains_key(*k), "unknown completed project")?;
        }
        if let Some(p) = &c.production {
            validate_production(rules, game, id, c, p)?;
        }
        validate_modifiers(rules, &c.modifiers, format_args!("city {}", id.0))?;
        validate_adjacency_modifiers(
            rules,
            &c.district_adjacency_modifiers,
            format_args!("city {}", id.0),
        )?;
    }
    require(
        districts.len() == game.districts.len(),
        "district absent from city membership",
    )?;
    for (id, d) in game.districts.iter() {
        require(
            d.fortification.is_some()
                == rules
                    .districts
                    .get(d.kind)
                    .is_some_and(|def| def.defensible),
            "district fortification role missing or unexpected",
        )?;
        if let Some(f) = &d.fortification {
            require(
                (0..=100).contains(&f.inner_hp)
                    && f.outer.last_damage_turn.is_none_or(|t| t <= game.turn)
                    && f.shots_used <= 1,
                "invalid district fortification",
            )?;
        }

        let city = game.cities.get(d.city).ok_or("missing district city")?;
        require(
            rules.districts.contains_key(d.kind)
                && d.construction_cost >= 0
                && (d.kind != DistrictKind::CityCenter || crate::production::district_completed(d))
                && city.territory.contains(&d.plot)
                && game
                    .board
                    .get(d.plot)
                    .is_some_and(|p| p.district == Some(id)),
            "invalid district kind or plot link",
        )?;
        let valid_fixed_cost = d.kind != DistrictKind::CityCenter
            && if crate::district_pricing::uses_late_start_prices(game.world.start_era) {
                d.construction_cost == crate::district_pricing::LATE_START_CONSTRUCTION_COST
            } else {
                d.construction_cost > 0 && d.construction_cost % 100 == 0
            };
        require(
            !d.construction_cost_is_fixed || valid_fixed_cost,
            "invalid fixed district construction cost",
        )?;
        for k in d.buildings.installed() {
            require(
                rules
                    .buildings
                    .get(k)
                    .is_some_and(|b| crate::civilization::is_district(rules, d.kind, b.district)),
                "unknown or mismatched district building",
            )?;
        }
    }
    for person in &game.systems.culture.people {
        if let Some((plot, _)) = person.on_map() {
            require(
                game.board
                    .get(plot)
                    .is_some_and(|p| p.feature != Some(Feature::Ice)),
                "invalid Great Person plot",
            )?;
        }
    }
    for (_, u) in game.units.iter() {
        require(
            game.players.contains(u.owner)
                && game
                    .board
                    .get(u.plot)
                    .is_some_and(|p| p.feature != Some(Feature::Ice))
                && rules.units.contains_key(u.kind),
            "invalid unit owner, plot or kind",
        )?;
        if let Some(player) = u.opening_settler_for {
            require(
                game.world.start_era.opening_traders() > 0
                    && rules.units[u.kind].can_found
                    && game
                        .players
                        .get(player)
                        .is_some_and(|p| p.kind == PlayerKind::Major),
                "invalid starting Settler grant",
            )?;
        }
        require(
            (1..=100).contains(&u.hp) && u.religious_strength >= 0,
            "invalid unit health, movement or religious strength",
        )?;
        if u.standing_order.automates_movement() {
            require(
                crate::unit_orders::has_route_domain(rules, u),
                "unit cannot have a movement automation order",
            )?;
        }
        if let crate::model::StandingOrder::MoveTo { destination, .. } = u.standing_order {
            require(
                game.board.get(destination).is_some() && destination != u.plot,
                "invalid Move To standing order",
            )?;
        }
        if let Some(r) = u.religion {
            require(game.world.religions.contains(r), "missing unit religion")?;
        }
    }
    Ok(())
}
fn validate_production(
    rules: &Ruleset,
    game: &Game,
    city_id: CityId,
    city: &City,
    p: &Production,
) -> Result<(), String> {
    match p {
        Production::Repair(target) => crate::tactics::validate_repair(rules, game, city_id, target),
        Production::Unit(k) => require(
            rules.units.get(k.kind).is_some_and(|d| {
                k.formation == UnitFormation::Single || crate::formation_production::eligible(d)
            }),
            "unknown or invalid production unit formation",
        ),
        Production::Building(k) => require(
            rules.buildings.get(*k).is_some_and(|b| {
                city.districts.iter().any(|id| {
                    game.districts.get(*id).is_some_and(|d| {
                        d.city == city_id
                            && crate::civilization::is_district(rules, d.kind, b.district)
                    })
                })
            }),
            "unknown production building or missing district",
        ),
        Production::District { kind, plot, .. } => require(
            rules.districts.contains_key(*kind) && city.territory.contains(plot),
            "invalid district production kind or plot",
        ),
        Production::Wonder { kind, plot, .. } => require(
            rules.wonders.contains_key(*kind) && city.territory.contains(plot),
            "invalid wonder production kind or plot",
        ),
        Production::Project(k) => require(
            rules.projects.contains_key(*k),
            "unknown production project",
        ),
    }
}
fn validate_pair(game: &Game, key: u64) -> Result<(), String> {
    let a = PlayerId((key >> 32) as u32);
    let b = PlayerId(key as u32);
    require(
        a < b && game.players.contains(a) && game.players.contains(b),
        "invalid canonical diplomacy pair",
    )
}
fn validate_world(rules: &Ruleset, game: &Game) -> Result<(), String> {
    require(
        game.world.era >= game.world.start_era.era(),
        "World Era precedes the Start Era",
    )?;
    if let Some(settings) = game.world.difficulty {
        require(
            game.players
                .get(settings.human_player)
                .is_some_and(|p| p.kind == PlayerKind::Major),
            "Game Difficulty human seat must be a major player",
        )?;
    }
    for &actor in game.world.king_builder_grants.keys() {
        require(
            crate::setup::game_difficulty::opponent_level(game, actor)
                == Some(crate::setup::GameDifficulty::King),
            "invalid King Game Difficulty Builder grant",
        )?;
    }
    if let Some(w) = &game.world.winner {
        require(
            game.players.get(w.player).is_some_and(|p| {
                if has_historical_stock_winner(rules, game) {
                    p.kind == PlayerKind::Major
                } else {
                    p.alive
                }
            }) && w.turn <= game.turn,
            "invalid winner player or turn",
        )?;
        require(
            game.world.victory_conditions.is_enabled(w.kind),
            "winner uses a disabled victory condition",
        )?;
        require(
            w.kind != VictoryKind::Score || game.world.turn_limit_reached(w.turn),
            "Score Victory requires reaching the turn limit",
        )?;
    }
    for &key in game.diplomacy.relations.keys() {
        validate_pair(game, key)?;
    }
    for (_, r) in game.trade_routes.iter() {
        require(
            game.players.contains(r.owner)
                && game
                    .cities
                    .get(r.origin)
                    .is_some_and(|c| c.owner == r.owner)
                && game.cities.contains(r.destination)
                && r.origin != r.destination
                && r.path.iter().all(|&plot| {
                    game.board
                        .get(plot)
                        .is_some_and(|p| p.feature != Some(Feature::Ice))
                }),
            "invalid trade route references",
        )?;
    }
    for (_, r) in game.world.religions.iter() {
        require(
            game.players.contains(r.founder) && r.holy_city.is_none_or(|c| game.cities.contains(c)),
            "invalid religion founder or holy city",
        )?;
        for k in r.beliefs.iter() {
            require(rules.beliefs.contains_key(k), "unknown religion belief")?;
        }
    }
    for (k, &city) in &game.world.wonders {
        require(
            rules.wonders.contains_key(*k) && game.cities.contains(city),
            "invalid world wonder",
        )?;
    }
    for (key, units) in &game.systems.ordinary_content.builder_charged_units {
        let source_exists = rules
            .wonders
            .get(*key)
            .and_then(crate::ordinary_content::wonder_builder_charges)
            .is_some();
        require(
            source_exists && units.iter().all(|&unit| game.units.contains(unit)),
            "invalid wonder builder-charge record",
        )?;
    }
    Ok(())
}
pub(crate) fn validate_modifier_condition(
    rules: &Ruleset,
    condition: &Condition,
) -> Result<(), String> {
    match condition {
        Condition::HasTechnology(k) => require(
            rules.technologies.contains_key(&(*k).into()),
            "unknown modifier technology",
        ),
        Condition::HasCivic(k) => require(
            rules.civics.contains_key(&(*k).into()),
            "unknown modifier civic",
        ),
        Condition::District(k) => require(
            rules.districts.contains_key(*k),
            "unknown modifier district",
        ),
        _ => Ok(()),
    }
}
fn validate_modifiers(
    rules: &Ruleset,
    modifiers: &[Modifier],
    source: std::fmt::Arguments<'_>,
) -> Result<(), String> {
    for (index, modifier) in modifiers.iter().enumerate() {
        validate_modifier(rules, modifier, source, index)?;
    }
    Ok(())
}

fn validate_adjacency_modifiers(
    rules: &Ruleset,
    modifiers: &[crate::modifier::recipient::DistrictAdjacencyAdjustment],
    source: std::fmt::Arguments<'_>,
) -> Result<(), String> {
    for (index, modifier) in modifiers.iter().enumerate() {
        require(
            crate::modifier::valid_adjacency_adjustment(rules, modifier),
            format!("{source} district adjacency modifier [{index}]: invalid condition"),
        )?;
    }
    Ok(())
}

fn validate_modifier(
    rules: &Ruleset,
    m: &Modifier,
    source: std::fmt::Arguments<'_>,
    index: usize,
) -> Result<(), String> {
    validate_modifier_condition(rules, &m.condition)
        .map_err(|error| format!("{source} modifier [{index}]: {error}"))?;
    // Match the supported recipients in the city, unit, trade and recurring Science queries.
    let guidance = match (m.target, &m.effect) {
        (Target::Player, Effect::TradeCapacity(_))
        | (
            Target::City,
            Effect::FlatYields(_)
            | Effect::YieldPercent(_)
            | Effect::Amenities(_)
            | Effect::Housing(_)
            | Effect::ProductionPercent(_),
        )
        | (
            Target::Unit,
            Effect::CombatStrength(_) | Effect::Movement(_) | Effect::ReligiousStrength(_),
        ) => return Ok(()),
        (Target::Player, Effect::YieldPercent(yields))
            if (Yields {
                science: 0,
                ..*yields
            }) == Yields::ZERO =>
        {
            return Ok(());
        }
        (Target::Player, _) => {
            "Player supports TradeCapacity and YieldPercent for recurring Science only. Use City for local yield effects."
        }
        (Target::City, _) => {
            "City supports FlatYields, YieldPercent, Amenities, Housing, and ProductionPercent."
        }
        (Target::Plot, _) => {
            "Use WonderDef::modifier_rules with a typed Rule and RecipientKind::Plot for wonder tile yields, or use a typed improvement effect."
        }
        (Target::Unit, _) => {
            "Unit supports CombatStrength, Movement and ReligiousStrength. Use UnitDef::support_modifier for a unit support aura."
        }
    };
    Err(format!(
        "{source} modifier [{index}]: unsupported legacy modifier target {:?} with effect {:?}. {guidance}",
        m.target, m.effect
    ))
}

fn validate_city_or_plot_condition(
    rules: &Ruleset,
    recipient: RecipientKind,
    condition: &RecipientCondition,
) -> Result<(), String> {
    match condition {
        RecipientCondition::OperatingImprovement(kind) => require(
            rules.improvements.contains_key(*kind),
            "unknown modifier improvement",
        ),
        RecipientCondition::NoImprovement
        | RecipientCondition::Freshwater
        | RecipientCondition::ResourceClass(_) => require(
            matches!(
                recipient,
                RecipientKind::Plot | RecipientKind::PlotInCityContext | RecipientKind::OwnedPlot
            ),
            "modifier condition requires a plot recipient",
        ),
        RecipientCondition::LoyaltyAtLeast(minimum) => require(
            (0..=100).contains(minimum),
            "modifier Loyalty threshold must be 0 to 100",
        ),
        RecipientCondition::AppealAtLeast(_) => require(
            recipient == RecipientKind::District,
            "modifier Appeal threshold requires a district recipient",
        ),
        RecipientCondition::ExtractingResourceClass(_)
        | RecipientCondition::VolcanicSoil
        | RecipientCondition::AnyOf(_) => {
            Err("modifier condition requires a Pantheon plot rule".into())
        }
        RecipientCondition::CityOperatingDistrictOnRiver(_)
        | RecipientCondition::CityPlacedSpecialtyDistricts(_) => {
            Err("modifier condition requires a supported city belief rule".into())
        }
        RecipientCondition::DistrictFamily(_) => {
            Err("district family condition requires a supported Follower Belief rule".into())
        }
        RecipientCondition::SourceCityPowered => {
            Err("source city Power condition requires a supported building modifier".into())
        }
        RecipientCondition::OtherUnit
        | RecipientCondition::UnitDomain(_)
        | RecipientCondition::UnitClass(_)
        | RecipientCondition::UnitKind(_)
        | RecipientCondition::LandTraining(_)
        | RecipientCondition::UnitCanImprove
        | RecipientCondition::Fact(Condition::UnitClass(_)) => {
            Err("modifier condition requires a unit recipient".into())
        }
        RecipientCondition::Fact(condition) => validate_modifier_condition(rules, condition),
        RecipientCondition::City(condition) => require(
            recipient == RecipientKind::City
                && crate::ordinary_content::city_condition_references_valid(rules, condition),
            "modifier condition requires a city recipient and known district and building keys",
        ),
        RecipientCondition::NoCompletedSpecialtyDistrict => require(
            recipient == RecipientKind::City,
            "specialty district condition requires a city recipient",
        ),
        RecipientCondition::CityTerritoryTerrain { minimum, .. } => require(
            recipient == RecipientKind::City && *minimum > 0,
            "modifier territory terrain condition requires a city recipient and a positive minimum",
        ),
        RecipientCondition::TradeRoute(_) | RecipientCondition::TradeRouteDistrictFamily(_) => {
            Err("modifier condition requires a Trade Route recipient".into())
        }
        RecipientCondition::OwnerSuzerainties { .. } => {
            Err("Suzerainty modifier conditions require a scoped wonder rule".into())
        }
        _ => Ok(()),
    }
}

fn validate_additive_city_or_plot_yield_rule(rules: &Ruleset, rule: &Rule) -> Result<(), String> {
    require(
        matches!(
            rule.recipient,
            RecipientKind::City | RecipientKind::Plot | RecipientKind::PlotInCityContext
        ) && !rule.operations.is_empty()
            && rule
                .operations
                .iter()
                .all(|operation| matches!(operation, Operation::Add(value) if value.is_yield())),
        "modifier requires additive city or plot yields",
    )?;
    rule.conditions
        .iter()
        .try_for_each(|condition| validate_city_or_plot_condition(rules, rule.recipient, condition))
}

fn validate_building_modifier(rules: &Ruleset, rule: &Rule) -> Result<(), String> {
    if rule.uses_district_adjacency_copy() {
        return require(
            rule.host_district_adjacency().is_some(),
            "host district adjacency modifier requires a city, SameCity and one additive adjacency copy",
        );
    }
    if rule.recipient == RecipientKind::TrainedUnit {
        return require(
            !rule.operations.is_empty()
                && rule.operations.iter().all(|operation| {
                    matches!(operation, Operation::AddPercent(Value::Experience(_)))
                })
                && rule.conditions.iter().all(|condition| match condition {
                    RecipientCondition::SameCity
                    | RecipientCondition::SameOwner
                    | RecipientCondition::UnitDomain(_)
                    | RecipientCondition::UnitClass(_)
                    | RecipientCondition::LandTraining(_) => true,
                    RecipientCondition::UnitKind(key) => rules.units.contains_key(*key),
                    _ => false,
                }),
            "trained unit modifier requires percentage Experience operations and local or unit definition conditions",
        );
    }
    if rule.operations.iter().any(|operation| {
        matches!(
            operation,
            Operation::Add(Value::Amenities(_)) | Operation::AddPercent(Value::Amenities(_))
        )
    }) {
        return require(
            rule.regional_building_value().is_some() || rule.powered_building_value().is_some(),
            "building Amenity modifier requires a city and one additive Amenities operation, with SameOwner and WithinRadius (optionally SourceCityPowered), or SameCity and SourceCityPowered",
        );
    }
    if rule
        .conditions
        .contains(&RecipientCondition::SourceCityPowered)
    {
        return require(
            rule.local_powered_building_yields().is_some(),
            "powered building yield modifier requires a city and additive yields, with SameOwner, SameCity and SourceCityPowered",
        );
    }
    require(
        !rule.conditions.iter().any(|condition| {
            matches!(
                condition,
                RecipientCondition::DifferentOwner | RecipientCondition::OtherCity
            )
        }),
        "building yield modifier requires recipients in its own city context",
    )?;
    validate_additive_city_or_plot_yield_rule(rules, rule)
}

fn validate_follower_modifier(rules: &Ruleset, rule: &Rule) -> Result<(), String> {
    use RecipientCondition::TradeRoute;
    use TradeRouteCondition::{International, OriginIsSourceCity};

    if rule.recipient == RecipientKind::CityPerOperatingBuilding {
        return require(
            rule.operating_building_family()
                .is_some_and(|key| rules.buildings.contains_key(key))
                && !rule.operations.is_empty()
                && rule.operations.iter().all(|operation| {
                    matches!(
                        operation,
                        Operation::Add(Value::IntrinsicBuildingYield { .. })
                    )
                }),
            "follower belief operating building modifier requires one known BuildingFamily and intrinsic yield operations",
        );
    }
    if rule.recipient == RecipientKind::CityPerCompletedWonder {
        return require(
            rule.conditions.is_empty()
                && !rule.operations.is_empty()
                && rule.operations.iter().all(
                    |operation| matches!(operation, Operation::Add(value) if value.is_yield()),
                ),
            "follower belief completed Wonder modifier requires additive yields and no conditions",
        );
    }
    if rule.recipient == RecipientKind::District {
        use crate::civilization::infrastructure;
        return require(
            rule.follower_district_adjacency_copy()
                .is_some_and(|(family, _)| {
                    infrastructure::district_root(rules, family) == Ok(family)
                }),
            "follower belief district modifier requires one known district family and one additive adjacency yield copy",
        );
    }
    if rule.counts_trade_route_infrastructure() {
        return require(
            rule.conditions.len() == 3
                && rule.conditions.contains(&TradeRoute(OriginIsSourceCity))
                && rule.conditions.contains(&TradeRoute(International))
                && rule
                    .trade_route_district_family()
                    .is_some_and(|family| has_district_key(rules, family))
                && !rule.operations.is_empty()
                && rule
                    .operations
                    .iter()
                    .all(|operation| matches!(operation, Operation::Add(Value::Gold(_)))),
            "follower belief Trade Route modifier requires an international origin source, one known district family and additive Gold",
        );
    }
    if let (RecipientKind::City, [RecipientCondition::CityPlacedSpecialtyDistricts(minimum)]) =
        (rule.recipient, rule.conditions.as_slice())
    {
        return require(
            *minimum > 0
                && !rule.operations.is_empty()
                && rule
                    .operations
                    .iter()
                    .all(|operation| matches!(operation, Operation::Add(Value::Amenities(_)))),
            "follower belief specialty district modifier requires a positive threshold and additive Amenities",
        );
    }
    require(
        rule.follower_building()
            .is_some_and(|building| rules.buildings.contains_key(building)),
        "follower belief modifier requires a city recipient and one known Building condition",
    )?;
    require(
        !rule.operations.is_empty()
            && rule.operations.iter().all(|operation| {
                matches!(operation, Operation::Add(value) if value.is_yield() || matches!(value, Value::Housing(_)))
            }),
        "follower belief modifier requires additive yields or Housing",
    )
}

fn validate_pantheon_plot_condition(
    rules: &Ruleset,
    condition: &RecipientCondition,
) -> Result<(), String> {
    use RecipientCondition::*;
    match condition {
        AnyOf(alternatives) => {
            require(
                !alternatives.is_empty() && alternatives.iter().all(|branch| !branch.is_empty()),
                "Pantheon plot alternatives must contain at least one condition each",
            )?;
            alternatives
                .iter()
                .flatten()
                .try_for_each(|condition| validate_pantheon_plot_condition(rules, condition))
        }
        OperatingImprovement(kind) => require(
            rules.improvements.contains_key(*kind),
            "unknown modifier improvement",
        ),
        HasFeature(_)
        | ExcludesFeature(_)
        | Lake
        | NoImprovement
        | Freshwater
        | ResourceClass(_)
        | ExtractingResourceClass(_)
        | VolcanicSoil
        | AppealAtLeast(_)
        | Fact(Condition::Terrain(_)) => Ok(()),
        _ => Err("unsupported Pantheon plot condition".into()),
    }
}

fn validate_pantheon_item_production_modifier(
    rules: &Ruleset,
    modifier: &crate::modifier::recipient::ProductionOrderModifier,
) -> Result<(), String> {
    use crate::modifier::recipient::ProductionOrderSelector;
    require(
        !matches!(modifier.selector, ProductionOrderSelector::Units(_))
            && modifier.is_valid(rules, false),
        "Pantheon item production requires a valid item selector and supported city conditions",
    )
}

fn validate_pantheon_modifier(rules: &Ruleset, rule: &Rule) -> Result<(), String> {
    if rule.recipient == RecipientKind::City {
        use crate::ordinary_content::CityCondition::{Building, District};
        use RecipientCondition::{City, CityOperatingDistrictOnRiver};

        return match rule.conditions.as_slice() {
            [CityOperatingDistrictOnRiver(kind)] => require(
                has_district_key(rules, *kind)
                    && !rule.operations.is_empty()
                    && rule.operations.iter().all(|operation| {
                        matches!(
                            operation,
                            Operation::Add(Value::Housing(_) | Value::Amenities(_))
                        )
                    }),
                "riverside district Pantheon modifier requires a known district and additive Housing or Amenities",
            ),
            [City(condition @ (District(_) | Building(_)))] => require(
                crate::ordinary_content::city_condition_references_valid(rules, condition)
                    && !rule.operations.is_empty()
                    && rule
                        .operations
                        .iter()
                        .all(|operation| operation.great_person_points().is_some()),
                "district or building Pantheon modifier requires a known key and additive Great Person Points",
            ),
            _ => Err("unsupported city Pantheon condition".into()),
        };
    }
    require(
        rule.recipient == RecipientKind::OwnedPlot
            && !rule.operations.is_empty()
            && rule
                .operations
                .iter()
                .all(|operation| matches!(operation, Operation::Add(value) if value.is_yield())),
        "Pantheon modifier requires an owned plot and additive yields",
    )?;
    rule.conditions
        .iter()
        .try_for_each(|condition| validate_pantheon_plot_condition(rules, condition))
}

fn validate_wonder_modifier(rules: &Ruleset, rule: &Rule) -> Result<(), String> {
    use RecipientCondition::TradeRoute;
    use TradeRouteCondition::{
        DestinationIsSourceCity, Domestic, International, OriginIsSourceCity,
    };

    let source = match rule.recipient {
        RecipientKind::TradeRoute(_) => Some(TradeRoute(DestinationIsSourceCity)),
        RecipientKind::TradeRouteOriginPerResource(_) => Some(TradeRoute(OriginIsSourceCity)),
        RecipientKind::TradeRouteOriginPerDestinationSpecialtyDistrict => {
            return Err(
                "destination specialty district Trade Route modifier requires a Dedication".into(),
            );
        }
        _ => None,
    };
    if let Some(source) = source {
        let requires_international =
            rule.recipient == RecipientKind::TradeRoute(TradeRouteEndpoint::Origin);
        let counts_resources = matches!(
            rule.recipient,
            RecipientKind::TradeRouteOriginPerResource(_)
        );
        let has_supported_conditions = match rule.conditions.as_slice() {
            [condition] => *condition == source && !requires_international,
            [
                condition,
                TradeRoute(relationship @ (Domestic | International)),
            ]
            | [
                TradeRoute(relationship @ (Domestic | International)),
                condition,
            ] => {
                *condition == source && (!requires_international || *relationship == International)
            }
            _ => false,
        };
        return require(
            has_supported_conditions
                && !rule.operations.is_empty()
                && rule.operations.iter().all(|operation| {
                    matches!(operation, Operation::Add(value) if value.is_yield()
                        && (!counts_resources || matches!(value, Value::Gold(_))))
                }),
            "wonder Trade Route modifier requires a destination source with additive yields (international for origin payouts), or an origin source with additive Gold per resource",
        );
    }
    if rule.has_suzerainty_condition() && rule.recipient == RecipientKind::City {
        return require(
            rule.matches_owner_scope(true, |_| u32::MAX)
                && !rule.operations.is_empty()
                && rule.operations.iter().all(|operation| {
                    matches!(operation, Operation::AddPercent(value) if value.is_yield())
                }),
            "wonder suzerainty modifier requires a scoped city, positive minimums and percentage yields",
        );
    }
    if rule.operations.iter().any(|operation| {
        matches!(
            operation,
            Operation::Add(Value::RenewablePower(_))
                | Operation::AddPercent(Value::RenewablePower(_))
        )
    }) {
        return require(
            rule.owner_renewable_power_percent().count() == rule.operations.len(),
            "wonder renewable Power modifier requires Player, SameOwner and percentage RenewablePower operations",
        );
    }
    if rule.operations.iter().any(|operation| {
        matches!(
            operation,
            Operation::Add(Value::Tourism { .. }) | Operation::AddPercent(Value::Tourism { .. })
        )
    }) {
        return require(
            rule.wonder_tourism_percent().count() == rule.operations.len(),
            "wonder Tourism modifier requires percentage operations for National Parks, improvements or Religious Tourism with City and SameCity, or Seaside Resorts with Player and SameOwner",
        );
    }
    if rule.recipient == RecipientKind::Player {
        if rule.owner_science_percents().next().is_some() {
            return require(
                rule.matches_owner_scope(false, |_| u32::MAX)
                    && rule.owner_science_percents().count() == rule.operations.len(),
                "wonder recurring Science modifier requires SameOwner and percentage Science",
            );
        }
        return require(
            !rule.operations.is_empty()
                && rule.owner_trade_capacity().count() == rule.operations.len(),
            "wonder player modifier requires SameOwner and additive TradeCapacity",
        );
    }
    if rule.recipient == RecipientKind::Unit {
        if !rule.operations.is_empty()
            && rule.owner_builder_charges().count() == rule.operations.len()
        {
            return Ok(());
        }
        return require(
            rule.is_unit_movement_rule(rules)
                && rule
                    .conditions
                    .contains(&RecipientCondition::UnitDomain(Domain::Sea)),
            "wonder unit modifier requires additive BuildCharges with SameOwner and UnitCanImprove, or additive Movement with an explicit Sea domain and supported recipient conditions",
        );
    }
    require(
        !matches!(
            rule.recipient,
            RecipientKind::District
                | RecipientKind::TrainedUnit
                | RecipientKind::CityPerOperatingBuilding
                | RecipientKind::CityPerCompletedWonder
        ) && !rule.counts_trade_route_infrastructure()
            && !rule.operations.is_empty(),
        "wonder modifier requires a city or plot recipient and at least one operation",
    )?;
    if rule.recipient == RecipientKind::OwnedPlot {
        require(
            rule.operations
                .iter()
                .all(|op| matches!(op, Operation::Add(Value::Appeal(_))))
                && rule.conditions.iter().all(|condition| {
                    matches!(
                        condition,
                        RecipientCondition::SameOwner
                            | RecipientCondition::WithinRadius(_)
                            | RecipientCondition::ExcludesFeature(_)
                            | RecipientCondition::HasFeature(_)
                            | RecipientCondition::Lake
                            | RecipientCondition::OperatingImprovement(_)
                            | RecipientCondition::NoImprovement
                            | RecipientCondition::Freshwater
                            | RecipientCondition::ResourceClass(_)
                            | RecipientCondition::Fact(
                                Condition::Always
                                    | Condition::Terrain(_)
                                    | Condition::HasTechnology(_)
                                    | Condition::HasCivic(_)
                                    | Condition::AtWar
                                    | Condition::District(_)
                            )
                    )
                }),
            "owned plot wonder modifiers require flat Appeal and conditions independent of city assignment",
        )?;
    }
    let plot_amenities = rule.recipient == RecipientKind::Plot
        && rule.conditions.contains(&RecipientCondition::SameOwner)
        || rule.uses_wonder_amenity_neighborhood()
            && rule
                .operations
                .iter()
                .all(|op| matches!(op, Operation::Add(Value::Amenities(_))));
    for operation in &rule.operations {
        let (Operation::Add(value) | Operation::AddPercent(value)) = operation;
        require(
            value.is_yield()
                || rule.recipient == RecipientKind::City
                    && (matches!(value, Value::Amenities(_) | Value::Loyalty(_))
                        || matches!(
                            operation,
                            Operation::Add(Value::Housing(_) | Value::GreatPersonPoints { .. })
                        )
                        || matches!(operation, Operation::AddPercent(Value::Growth(_))))
                || plot_amenities && matches!(operation, Operation::Add(Value::Amenities(_)))
                || matches!(operation, Operation::Add(Value::Appeal(_)))
                    && matches!(
                        rule.recipient,
                        RecipientKind::Plot | RecipientKind::OwnedPlot
                    )
                    && rule.conditions.contains(&RecipientCondition::SameOwner),
            "wonder modifier value is invalid for its recipient",
        )?;
    }
    rule.conditions
        .iter()
        .try_for_each(|condition| validate_city_or_plot_condition(rules, rule.recipient, condition))
}

fn validate_unit_support_modifier(key: &str, rule: &Rule) -> Result<(), String> {
    require(
        rule.recipient == RecipientKind::Unit
            && !rule.operations.is_empty()
            && rule.operations.iter().all(|operation| {
                matches!(
                    operation,
                    Operation::Add(
                        Value::CombatStrength(_)
                            | Value::ReligiousStrength(_)
                            | Value::Healing(_)
                            | Value::SiegeRange(_)
                            | Value::SiegeStrength(_)
                            | Value::StartMovement(_)
                    )
                )
            }),
        format!(
            "unit support modifier requires additive unit strength, healing, siege range or start Movement: {key}"
        ),
    )?;
    if rule
        .operations
        .iter()
        .any(|operation| matches!(operation, Operation::Add(Value::StartMovement(_))))
    {
        require(
            rule.unit_start_movement_bonus().is_some(),
            format!(
                "unit support modifier with start Movement requires only SameOwner and WithinRadius(1) conditions and one positive start Movement operation: {key}"
            ),
        )?;
    }
    let grants_strength = rule.operations.iter().any(|operation| {
        matches!(
            operation,
            Operation::Add(Value::CombatStrength(_) | Value::ReligiousStrength(_))
        )
    });
    require(
        rule.conditions.contains(&RecipientCondition::SameOwner)
            && (!grants_strength || rule.conditions.contains(&RecipientCondition::OtherUnit))
            && rule
                .conditions
                .iter()
                .any(|condition| matches!(condition, RecipientCondition::WithinRadius(_)))
            && rule.conditions.iter().all(|condition| {
                matches!(
                    condition,
                    RecipientCondition::SameOwner
                        | RecipientCondition::OtherUnit
                        | RecipientCondition::WithinRadius(_)
                        | RecipientCondition::UnitDomain(_)
                        | RecipientCondition::UnitClass(_)
                )
            }),
        format!("invalid unit support modifier conditions: {key}"),
    )
}

fn validate_requirements(rules: &Ruleset, r: &Requirements) -> Result<(), String> {
    require(
        r.technology
            .as_ref()
            .is_none_or(|k| rules.technologies.contains_key(&(*k).into()))
            && r.civic
                .as_ref()
                .is_none_or(|k| rules.civics.contains_key(&(*k).into()))
            && r.resource
                .as_ref()
                .is_none_or(|k| rules.resources.contains_key(*k)),
        "unknown rules requirement",
    )
}
fn validate_rules(rules: &Ruleset) -> Result<(), String> {
    crate::unit_economy::validate_registry(rules)?;
    require(
        rules.units.contains_key(UnitKind::Settler)
            && rules.units.contains_key(UnitKind::Warrior)
            && rules.districts.contains_key(DistrictKind::CityCenter)
            && rules
                .governments
                .contains_key(crate::model::GovernmentKind::Chiefdom),
        "rules missing required starting definitions",
    )?;
    crate::research::layout::validate_config(rules)?;
    for kind in crate::research::ResearchKind::ALL {
        let map = kind.definitions(rules);
        for (key, def) in map {
            require(
                key.kind() == kind
                    && def.cost > 0
                    && def.prerequisites.iter().all(|key| key.kind() == kind)
                    && (rules.future_layout.contains(kind, key)
                        || def
                            .prerequisites
                            .iter()
                            .all(|p| p != key && map.contains_key(p))),
                "invalid research cost or prerequisite",
            )?;
        }
    }
    for (key, d) in rules.units.iter() {
        if let Some(rule) = &d.support_modifier {
            validate_unit_support_modifier(key.as_str(), rule)?;
        }
        require(
            d.obsolete_technology
                .as_ref()
                .is_none_or(|k| rules.technologies.contains_key(&(*k).into()))
                && d.obsolete_civic
                    .as_ref()
                    .is_none_or(|k| rules.civics.contains_key(&(*k).into())),
            format!("invalid unit obsolescence research: {key}"),
        )?;
        require(
            d.required_local_building
                .as_ref()
                .is_none_or(|k| rules.buildings.contains_key(*k)),
            format!("invalid unit recruitment building: {key}"),
        )?;
        require(
            d.start_movement_bonus.is_none_or(|bonus| {
                let domain = match bonus.condition {
                    crate::rules::StartMovementCondition::CoastalWaters => {
                        crate::rules::Domain::Sea
                    }
                    crate::rules::StartMovementCondition::OpenTerrain
                    | crate::rules::StartMovementCondition::EnemyTerritory => {
                        crate::rules::Domain::Land
                    }
                };
                d.domain == domain
                    && bonus.amount > 0
                    && d.movement.checked_add(bonus.amount).is_some()
            }),
            format!("invalid unit start movement bonus: {key}"),
        )?;
        require(
            d.attack_modes
                .iter()
                .enumerate()
                .all(|(index, mode)| !d.attack_modes[..index].contains(mode)),
            format!("duplicate unit attack mode: {key}"),
        )?;
        require(
            d.cost >= 0
                && (d.movement > 0 || key == UnitKind::Spy && d.movement == 0)
                && d.maintenance >= 0
                && d.upgrades_to
                    .as_ref()
                    .is_none_or(|k| rules.units.contains_key(*k)),
            format!("invalid unit definition: {key}"),
        )?;
        validate_requirements(rules, &d.requirements)?;
    }
    for (key, d) in rules.districts.iter() {
        require(d.cost >= 0, "negative district cost")?;
        require(
            d.maintenance >= 0,
            format!("negative district maintenance: {key}"),
        )?;
        validate_requirements(rules, &d.requirements)?;
        for rule in &d.adjacency_rules {
            use crate::rules::DistrictAdjacencySource;
            let installed = match &rule.source {
                DistrictAdjacencySource::DistrictFamily(family) => has_district_key(rules, *family),
                DistrictAdjacencySource::Improvement(improvement) => {
                    rules.improvements.contains_key(*improvement)
                }
                _ => true,
            };
            require(
                installed,
                format!("unknown adjacency source for district: {key}"),
            )?;
        }
    }
    for (key, d) in rules.buildings.iter() {
        require(
            d.cost >= 0
                && d.maintenance >= 0
                && rules.districts.contains_key(d.district)
                && d.prerequisite_building
                    .as_ref()
                    .is_none_or(|k| rules.buildings.contains_key(*k)),
            format!("invalid building definition: {key}"),
        )?;
        require(
            d.prerequisite_building_any
                .iter()
                .chain(&d.mutually_exclusive_buildings)
                .all(|k| rules.buildings.contains_key(*k)),
            format!("invalid building dependency: {key}"),
        )?;
        validate_requirements(rules, &d.requirements)?;
        validate_modifiers(rules, &d.modifiers, format_args!("building {key:?}"))?;
        validate_adjacency_modifiers(
            rules,
            &d.district_adjacency_modifiers,
            format_args!("building {key:?}"),
        )?;
        for rule in &d.modifier_rules {
            validate_building_modifier(rules, rule)
                .map_err(|error| format!("invalid building modifier: {key}: {error}"))?;
        }
    }
    for d in rules.improvements.values() {
        validate_requirements(rules, &d.requirements)?;
        for effect in &d.effects {
            if let crate::rules::ImprovementEffect::CivicYields { civic, .. } = effect {
                require(
                    rules.civics.contains_key(&(*civic).into()),
                    "unknown improvement effect civic",
                )?;
            }
        }
        for effect in &d.adjacency_effects {
            match &effect.source {
                crate::rules::ImprovementAdjacencySource::Improvement(key) => require(
                    rules.improvements.contains_key(*key),
                    "unknown adjacency improvement",
                )?,
                crate::rules::ImprovementAdjacencySource::District(key) => require(
                    rules.districts.contains_key(*key),
                    "unknown adjacency district",
                )?,
                crate::rules::ImprovementAdjacencySource::Feature(_) => {}
            }
        }
        for k in &d.valid_resources {
            require(
                rules.resources.contains_key(*k),
                "unknown improvement resource",
            )?;
        }
    }
    for d in rules.resources.values() {
        require(
            (match d.acquisition {
                crate::rules::ResourceAcquisition::Map => d
                    .improvement
                    .is_some_and(|kind| rules.improvements.contains_key(kind)),
                crate::rules::ResourceAcquisition::Granted => {
                    d.improvement.is_none() && d.valid_terrains.is_empty() && d.placement.is_empty()
                }
            }) && d
                .reveal_technology
                .as_ref()
                .is_none_or(|k| rules.technologies.contains_key(&(*k).into())),
            "invalid resource definition",
        )?;
        require(
            d.placement.iter().all(|branch| {
                !branch.terrains.is_empty()
                    && branch
                        .terrains
                        .iter()
                        .all(|terrain| d.valid_terrains.contains(terrain))
            }),
            "invalid resource placement definition",
        )?;
        require(
            d.harvest.as_ref().is_none_or(|harvest| {
                d.class == crate::rules::ResourceClass::Bonus
                    && d.acquisition == crate::rules::ResourceAcquisition::Map
                    && harvest.base_yield > 0
                    && rules.technologies.contains_key(&harvest.technology.into())
            }),
            "invalid resource harvest definition",
        )?;
    }
    for (key, d) in rules.governments.iter() {
        require(d.tier <= 4, "government tier outside 0–4")?;
        let a = &d.abilities;
        require(
            (0..=100).contains(&a.gold_purchase_discount)
                && (0..=100).contains(&a.faith_purchase_discount)
                && a.favor_per_turn >= 0
                && a.renaissance_walls_favor >= 0
                && a.production_districts
                    .iter()
                    .all(|k| rules.districts.contains_key(*k))
                && a.unit_combat.as_ref().is_none_or(|combat| {
                    combat
                        .excluded_units
                        .iter()
                        .all(|k| rules.units.contains_key(*k))
                }),
            "invalid government abilities",
        )?;
        validate_requirements(rules, &d.requirements)?;
        validate_modifiers(rules, &d.modifiers, format_args!("government {key:?}"))?;
        validate_adjacency_modifiers(
            rules,
            &d.district_adjacency_modifiers,
            format_args!("government {key:?}"),
        )?;
    }
    for (key, policy) in rules.policies.iter() {
        validate_requirements(rules, &policy.requirements)?;
        for (index, modifier) in policy.modifiers.iter().enumerate() {
            use crate::modifier::recipient::{
                ActivationMovementCondition, BuildingCondition, BuildingModifier, CityModifier,
                DistrictModifier, Modifier as RecipientModifier, PlayerModifier,
                PlayerTourismSource, PlotCondition, PlotModifier, UnitCombatCondition,
                UnitModifier,
            };
            let valid = match modifier {
                RecipientModifier::City(CityModifier::ProductionOrderPercent(modifier)) => {
                    modifier.is_valid(rules, false)
                }
                RecipientModifier::City(
                    CityModifier::FlatYields(adjustment)
                    | CityModifier::FlatYieldsPerCitizen(adjustment)
                    | CityModifier::FlatYieldsPerCompletedWonder(adjustment)
                    | CityModifier::FlatYieldsPerSuzerainty(adjustment)
                    | CityModifier::YieldPercentPerSuzerainty(adjustment)
                    | CityModifier::YieldPercent(adjustment),
                ) => adjustment
                    .conditions
                    .iter()
                    .all(|condition| condition.is_valid(rules, false)),
                RecipientModifier::City(
                    CityModifier::Amenities(adjustment)
                    | CityModifier::DiplomaticFavorPerTurn(adjustment)
                    | CityModifier::Housing(adjustment)
                    | CityModifier::Loyalty(adjustment)
                    | CityModifier::GrowthPercent(adjustment)
                    | CityModifier::DefenseStrength(adjustment)
                    | CityModifier::RangedStrikeStrength(adjustment)
                    | CityModifier::ForeignSpyDefense(adjustment)
                    | CityModifier::TourismPercent { adjustment, .. },
                ) => adjustment
                    .conditions
                    .iter()
                    .all(|condition| condition.is_valid(rules, false)),
                RecipientModifier::City(
                    CityModifier::LoyaltyPerGovernorPromotion(_)
                    | CityModifier::ProductionYieldPercentWhileTrainingUnits(_)
                    | CityModifier::SpaceportResourcesAndPower,
                ) => true,
                RecipientModifier::City(CityModifier::BorderTileGoldDiscountPercent(adjustment)) => {
                    (0..=100).contains(&adjustment.value)
                        && adjustment.conditions.iter().all(|condition| condition.is_valid(rules, false))
                }
                RecipientModifier::City(CityModifier::RegionalBuildingAmenities {
                    building,
                    ..
                }) => rules.buildings.contains_key(*building),
                RecipientModifier::Building(
                    BuildingModifier::FlatYields(crate::modifier::recipient::Adjustment {
                        conditions,
                        ..
                    })
                    | BuildingModifier::GreatPersonPoints(crate::modifier::recipient::Adjustment {
                        conditions,
                        ..
                    }),
                ) => conditions
                    .iter()
                    .all(|condition| match condition {
                        BuildingCondition::Family(kind) => rules.buildings.contains_key(*kind),
                        BuildingCondition::DistrictFamily(kind) => {
                            rules.districts.contains_key(*kind)
                        }
                        BuildingCondition::City(condition) => {
                            crate::ordinary_content::city_condition_references_valid(
                                rules, condition,
                            )
                        }
                    }),
                RecipientModifier::Building(BuildingModifier::FlatYieldsPerGovernmentBuilding(
                    _,
                )) => true,
                RecipientModifier::Building(BuildingModifier::WallHousing { wall, .. }) => {
                    rules.buildings.contains_key(*wall)
                        && matches!(
                            wall,
                            BuildingKind::AncientWalls
                                | BuildingKind::MedievalWalls
                                | BuildingKind::RenaissanceWalls
                        )
                }
                RecipientModifier::District(DistrictModifier::FlatYields(adjustment)) => adjustment
                    .conditions
                    .iter()
                    .all(|&condition| crate::modifier::valid_district_condition(rules, condition)),
                RecipientModifier::District(DistrictModifier::CopyAdjacencyYield {
                    family,
                    ..
                }) => rules
                    .districts
                    .keys()
                    .any(|kind| rules.district_family(kind) == *family),
                RecipientModifier::District(DistrictModifier::AdjacencyPercent(adjustment)) => {
                    crate::modifier::valid_adjacency_adjustment(rules, adjustment)
                }
                RecipientModifier::Building(BuildingModifier::YieldPercent {
                    district,
                    condition,
                    ..
                }) => crate::modifier::valid_building_yield_condition(rules, *district, *condition),
                RecipientModifier::Plot(PlotModifier::FlatYields(adjustment)) => {
                    adjustment
                        .conditions
                        .iter()
                        .filter(|condition| {
                            matches!(condition, PlotCondition::OperatingImprovement(_))
                        })
                        .count()
                        == 1
                        && adjustment
                            .conditions
                            .iter()
                            .all(|condition| condition.is_valid_for_policy(rules))
                }
                RecipientModifier::Player(
                    PlayerModifier::RecurringSciencePercent(adjustment)
                    | PlayerModifier::RecurringCulturePercent(adjustment)
                    | PlayerModifier::GreatPersonPointsPercent(adjustment)
                    | PlayerModifier::InfluencePerTurn(adjustment)
                    | PlayerModifier::DiplomaticFavorPerTurn(adjustment)
                    | PlayerModifier::AlliancePointsPerTurn(adjustment)
                    | PlayerModifier::WarWearinessPercent(adjustment)
                    | PlayerModifier::NuclearMaintenanceDiscountPercent(adjustment),
                ) => adjustment
                    .conditions
                    .iter()
                    .all(|condition| condition.references_valid(rules)),
                RecipientModifier::Player(PlayerModifier::GreatPersonPoints(adjustment)
                ) => adjustment
                    .conditions
                    .iter()
                    .all(|condition| condition.references_valid(rules)),
                RecipientModifier::Player(
                    PlayerModifier::CityStateYields(_)
                        | PlayerModifier::GreatPersonMovement { .. }
                        | PlayerModifier::HomeWarWearinessImmune
                        | PlayerModifier::InfluenceDisabled
                        | PlayerModifier::CityFoundingProhibited
                        | PlayerModifier::SettlerRecruitmentProhibited
                        | PlayerModifier::GovernorsDisabled
                        | PlayerModifier::GrievanceDecayDisabled
                        | PlayerModifier::DoubleFirstEnvoy
                        | PlayerModifier::DoubleEnvoysAgainstDifferentGovernment
                        | PlayerModifier::OpenCityStateBorders
                        | PlayerModifier::ForeignRockBandsProhibited
                        | PlayerModifier::FaithCivilianPurchase
                        | PlayerModifier::FaithEntertainmentPurchase
                        | PlayerModifier::DiplomaticVictoryOppositionFavorRefundPercent(_),
                ) => true,
                RecipientModifier::Player(PlayerModifier::InquisitionLaunchChargeCost(charges)) => {
                    *charges > 0
                }
                RecipientModifier::Player(PlayerModifier::TourismPercent { scope, .. }) => {
                    matches!(
                        scope,
                        PlayerTourismSource::TradePartners
                            | PlayerTourismSource::OutboundTradePartners
                            | PlayerTourismSource::IncomingFromRivals
                            | PlayerTourismSource::PeacefulConcerts
                    )
                }
                RecipientModifier::Player(PlayerModifier::StrategicResourceIncome {
                    resources,
                    ..
                }) => crate::modifier::valid_strategic_resources(rules, resources),
                RecipientModifier::Unit(
                    UnitModifier::AcquiredBuildCharges(adjustment)
                    | UnitModifier::AcquiredReligiousCharges(adjustment),
                ) => adjustment
                    .conditions
                    .iter()
                    .all(|condition| condition.is_valid(rules)),
                RecipientModifier::Unit(
                    UnitModifier::GoldMaintenanceReduction(adjustment)
                    | UnitModifier::GoldMaintenanceSurcharge(adjustment),
                ) => adjustment.value >= 0 &&
                    matches!(adjustment.conditions.as_slice(),
                        [] | [crate::modifier::recipient::UnitMaintenanceCondition::MilitaryCombatUnit]
                    ),
                RecipientModifier::Unit(UnitModifier::UpgradeCostDiscountPercent { percent, .. }) => {
                    (0..=100).contains(percent)
                }
                RecipientModifier::Unit(
                    UnitModifier::OffensiveSpyRank(_)
                    | UnitModifier::SpyMissionDurationPercent(_)
                    | UnitModifier::ExtraUndetectedTechBoost
                    | UnitModifier::AllSpyPromotions
                    | UnitModifier::HealingRequiresFriendlyTerritory
                    | UnitModifier::TraderPlunderImmune
                    | UnitModifier::AllRockBandPromotions
                    | UnitModifier::BuilderPurchaseDiscountPercent(_)
                    | UnitModifier::NonRockBandPurchaseSurchargePercent(_)
                    | UnitModifier::LandProductionCostPercent(_)
                    | UnitModifier::TilePillageYieldPercent(_)
                    | UnitModifier::EarlierEraKillGoldPercent(_),
                ) => true,
                RecipientModifier::Unit(UnitModifier::CombatStrength(adjustment)) => adjustment
                    .conditions
                    .iter()
                    .all(|condition| match condition {
                        UnitCombatCondition::Unit(condition) => {
                            condition.valid_for_owned_unit_policy(rules)
                        }
                        UnitCombatCondition::Encounter(condition) => condition.is_valid(),
                    }),
                RecipientModifier::Unit(
                    UnitModifier::ReligiousStrength(adjustment)
                    | UnitModifier::Healing(adjustment)
                    | UnitModifier::CombatRange(adjustment)
                    | UnitModifier::InjuryPenaltyReductionPercent(adjustment)
                    | UnitModifier::CombatExperiencePercent(adjustment)
                    | UnitModifier::ReconDiscoveryExperiencePercent { adjustment, .. },
                ) => adjustment
                    .conditions
                    .iter()
                    .all(|condition| condition.valid_for_owned_unit_policy(rules)),
                RecipientModifier::Unit(UnitModifier::Movement(adjustment)) => adjustment
                    .conditions
                    .iter()
                    .all(|condition| condition.valid_for_policy_movement(rules)),
                RecipientModifier::Unit(UnitModifier::ActivationMovement(adjustment)) => adjustment
                    .conditions
                    .iter()
                    .all(|condition| match condition {
                        ActivationMovementCondition::Unit(condition) => {
                            condition.valid_for_policy_movement(rules)
                        }
                        ActivationMovementCondition::FriendlyTerritory
                        | ActivationMovementCondition::EnemyTerritory => true,
                    }),
                RecipientModifier::TradeRoute(modifier) => modifier.is_valid_for_policy(rules),
                _ => false,
            };
            require(
                valid,
                format!(
                    "policy {key:?} modifier [{index}]: invalid or unsupported recipient modifier"
                ),
            )?;
        }
        crate::ordinary_content::validate_policy_definition(rules, key, policy)?;
    }
    require(
        rules.unit_production_rules.iter().all(|rule| {
            !matches!(
                rule.source,
                crate::production_rules::ProductionRuleSource::Policy(_)
                    | crate::production_rules::ProductionRuleSource::Wonder(_)
            )
        }),
        "policy and wonder production rules belong in their definitions",
    )?;
    for (key, d) in rules.wonders.iter() {
        require(d.cost > 0, "invalid wonder cost")?;
        validate_requirements(rules, &d.requirements)?;
        validate_modifiers(rules, &d.modifiers, format_args!("wonder {key:?}"))?;
        validate_adjacency_modifiers(
            rules,
            &d.district_adjacency_modifiers,
            format_args!("wonder {key:?}"),
        )?;
        for modifier in &d.modifier_rules {
            validate_wonder_modifier(rules, modifier)?;
        }
        require(
            d.production_modifiers
                .iter()
                .all(|modifier| modifier.is_valid(rules, true)),
            "invalid wonder production modifier selector or condition",
        )?;
        use crate::ordinary_content::{
            WonderEffect, WonderGrant, WonderPlacement, city_condition_references_valid,
        };
        for placement in &d.placement {
            let valid = match placement {
                WonderPlacement::AdjacentDistrict(key) => rules.districts.contains_key(*key),
                WonderPlacement::AdjacentBuilding(key) => rules.buildings.contains_key(*key),
                WonderPlacement::AdjacentBuildingEither(a, b) => {
                    rules.buildings.contains_key(*a) && rules.buildings.contains_key(*b)
                }
                WonderPlacement::AdjacentDistrictWithBuilding(district, building) => {
                    rules.districts.contains_key(*district)
                        && rules.buildings.contains_key(*building)
                }
                WonderPlacement::AdjacentResource(key) => rules.resources.contains_key(*key),
                WonderPlacement::AdjacentImprovement(key) => rules.improvements.contains_key(*key),
                _ => true,
            };
            require(valid, "invalid wonder placement reference")?;
        }
        for effect in &d.effects {
            let valid = match effect {
                WonderEffect::ReligiousUnitPurchaseDiscount(key, _) => {
                    rules.units.contains_key(*key)
                }
                WonderEffect::Resource(key, _) => rules.resources.contains_key(*key),
                WonderEffect::PlotYields { improvement, .. } => improvement
                    .as_ref()
                    .is_none_or(|key| rules.improvements.contains_key(*key)),
                WonderEffect::ImprovementAmenities { kinds, .. } => kinds
                    .iter()
                    .all(|key| rules.improvements.contains_key(*key)),
                WonderEffect::CityYields(condition, _)
                | WonderEffect::CityYieldPercent(condition, _) => {
                    city_condition_references_valid(rules, condition)
                }
                _ => true,
            };
            require(valid, "invalid wonder effect reference")?;
        }
        for grant in &d.grants {
            if let WonderGrant::Unit(key, _)
            | WonderGrant::ReligiousUnit(key, _)
            | WonderGrant::QueuedReligiousUnit(key, _) = grant
            {
                require(rules.units.contains_key(*key), "invalid wonder unit grant")?;
            }
        }
    }
    for (key, d) in rules.projects.iter() {
        if d.recovery.is_some() {
            require(
                d.process.is_none()
                    && d.cost == 0
                    && d.district == Some(DistrictKind::CityCenter)
                    && d.start_resource.is_none()
                    && d.completion_yields == crate::yields::Yields::ZERO
                    && d.great_person_class.is_none()
                    && d.great_person_points == 0,
                "outer recovery cannot combine a continuous process, flat cost, payment or completion reward",
            )?;
        }
        require(
            (if d.process.is_some() || d.recovery.is_some() {
                d.cost == 0
            } else {
                d.cost > 0
            }) && d
                .district
                .as_ref()
                .is_none_or(|k| rules.districts.contains_key(*k)),
            "invalid project cost or district",
        )?;
        if crate::space_race::SpaceProject::from_kind(key).is_some() {
            require(
                d.process.is_none() && d.district == Some(DistrictKind::Spaceport),
                "invalid Space Race project definition",
            )?;
        }
        if let Some(payment) = &d.start_resource {
            require(
                d.process.is_none()
                    && payment.amount > 0
                    && rules
                        .resources
                        .get(payment.resource)
                        .is_some_and(|def| def.class == crate::rules::ResourceClass::Strategic),
                "invalid project strategic start payment",
            )?;
        }
        validate_requirements(rules, &d.requirements)?;
    }
    for (key, d) in rules.beliefs.iter() {
        validate_modifiers(rules, &d.modifiers, format_args!("belief {key:?}"))?;
        validate_adjacency_modifiers(
            rules,
            &d.district_adjacency_modifiers,
            format_args!("belief {key:?}"),
        )?;
        if !d.founder_yield_modifiers.is_empty() {
            require(
                key.category() == crate::religion::Category::Founder,
                format!("belief {key:?} founder yield modifiers require a catalog Founder Belief"),
            )?;
            for (index, modifier) in d.founder_yield_modifiers.iter().enumerate() {
                require(
                    modifier.is_valid(rules),
                    format!(
                        "belief {key:?} founder yield modifier [{index}] requires additive Gold, Science, Culture, or Faith and any named district to exist"
                    ),
                )?;
            }
        }
        if !d.modifier_rules.is_empty() {
            let validate_modifier = match key.category() {
                crate::religion::Category::Follower => validate_follower_modifier,
                crate::religion::Category::Pantheon => validate_pantheon_modifier,
                _ => {
                    return Err(format!(
                        "belief {key:?} modifier rules require a catalog Follower Belief or Pantheon"
                    ));
                }
            };
            for (index, rule) in d.modifier_rules.iter().enumerate() {
                validate_modifier(rules, rule)
                    .map_err(|error| format!("belief {key:?} modifier rule [{index}]: {error}"))?;
            }
        }
        if !d.item_production_modifiers.is_empty() {
            require(
                key.category() == crate::religion::Category::Pantheon,
                format!("belief {key:?} item production modifiers require a catalog Pantheon"),
            )?;
            for (index, modifier) in d.item_production_modifiers.iter().enumerate() {
                validate_pantheon_item_production_modifier(rules, modifier).map_err(|error| {
                    format!("belief {key:?} item production modifier [{index}]: {error}")
                })?;
            }
        }
        if !d.adjacency_modifiers.is_empty() {
            require(
                key.category() == crate::religion::Category::Pantheon,
                format!("belief {key:?} adjacency modifiers require a catalog Pantheon"),
            )?;
            for (index, modifier) in d.adjacency_modifiers.iter().enumerate() {
                require(
                    modifier.is_valid(rules),
                    format!("belief {key:?} invalid adjacency modifier [{index}]"),
                )?;
            }
        }
    }
    for (key, c) in rules.civilizations.iter() {
        let leader = c
            .default_leader
            .ok_or_else(|| format!("missing default leader for {key}"))?;
        crate::civilization::validate_selection_keys(rules, key, leader)?;
        validate_modifiers(rules, &c.modifiers, format_args!("civilization {key:?}"))?;
        validate_adjacency_modifiers(
            rules,
            &c.district_adjacency_modifiers,
            format_args!("civilization {key:?}"),
        )?;
    }
    for (key, l) in rules.leaders.iter() {
        validate_modifiers(rules, &l.modifiers, format_args!("leader {key:?}"))?;
        validate_adjacency_modifiers(
            rules,
            &l.district_adjacency_modifiers,
            format_args!("leader {key:?}"),
        )?;
    }
    crate::civilization::infrastructure::validate_rules(rules)?;
    for (key, u) in rules.unique_content.items.iter() {
        require(
            rules.units.contains_key(key)
                && u.replaces
                    .as_ref()
                    .is_none_or(|base| rules.units.contains_key(*base)),
            "unique content definition missing",
        )?;
        require(
            u.civilization
                .is_none_or(|c| rules.civilizations.contains_key(c))
                && u.leader.is_none_or(|l| rules.leaders.contains_key(l)),
            "unique content owner missing",
        )?;
    }
    for unique in rules.unique_content.buildings.values() {
        require(
            unique
                .civilization
                .is_none_or(|owner| rules.civilizations.contains_key(owner))
                && unique
                    .leader
                    .is_none_or(|owner| rules.leaders.contains_key(owner)),
            "unique content owner missing",
        )?;
    }

    for (kind, unique) in rules.unique_content.improvements.iter() {
        require(
            rules.improvements.contains_key(kind)
                && unique
                    .replaces
                    .is_none_or(|base| rules.improvements.contains_key(base)),
            "unique improvement definition missing",
        )?;
        require(
            unique
                .civilization
                .is_none_or(|key| rules.civilizations.contains_key(key))
                && unique
                    .leader
                    .is_none_or(|key| rules.leaders.contains_key(key)),
            "unique improvement owner missing",
        )?;
    }
    Ok(())
}

fn has_district_key(rules: &Ruleset, kind: DistrictKind) -> bool {
    rules.districts.contains_key(kind)
}
