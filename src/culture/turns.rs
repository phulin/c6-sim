use super::tourism::{adjacency_tourism, tourism_pressure};
use super::*;
pub fn on_player_turn(rules: &Ruleset, game: &mut Game, actor: PlayerId) -> Vec<String> {
    crate::culture::turn_upkeep(rules, game, actor);
    let Some(p) = game.players.get(actor).cloned() else {
        return vec![];
    };
    if !p.alive || p.kind != PlayerKind::Major {
        return vec![];
    }
    let points = great_people_points_per_turn(rules, game, actor);
    let sources = std::cell::OnceCell::new();
    let targets: Vec<_> = p
        .met
        .iter()
        .copied()
        .filter(|&id| {
            id != actor
                && game
                    .players
                    .get(id)
                    .is_some_and(|q| q.alive && q.kind == PlayerKind::Major)
        })
        .map(|target| {
            let pressure = tourism_pressure(rules, game, actor, target, || {
                *sources.get_or_init(|| {
                    (
                        tourism_sources(rules, game, actor),
                        adjacency_tourism(rules, game, actor),
                    )
                })
            });
            (target, pressure)
        })
        .collect();
    for (target, amount) in targets {
        accrue_tourism(game, actor, target, amount);
    }
    for (class, n) in points {
        earn_person_points(rules, game, actor, class.key(), n);
    }
    vec![]
}
/// Deterministic approximation: kind-specific sites appear at civic unlock/round boundaries.
pub fn on_round(_rules: &Ruleset, game: &mut Game) -> Vec<String> {
    let land = game
        .players
        .iter()
        .any(|(_, p)| p.civics.contains("natural_history"));
    let water = game
        .players
        .iter()
        .any(|(_, p)| p.civics.contains("cultural_heritage"));
    if !land && !water {
        return vec![];
    }
    let origins: Vec<_> = game
        .players
        .iter()
        .filter(|(_, p)| p.kind == PlayerKind::Major)
        .map(|(id, _)| id)
        .collect();
    for (i, p) in game.board.plots.iter().enumerate() {
        let id = PlotId(i as u32);
        let Some(kind) = site_kind_for_plot(p) else {
            continue;
        };
        if (if kind == SiteKind::Shipwreck {
            water
        } else {
            land
        }) && i % 37 == 11
            && !game.systems.culture.exhausted_sites.contains(&id)
            && p.city.is_none()
            && p.district.is_none()
            && p.improvement.is_none()
            && crate::geography::passable(game, id)
        {
            game.systems
                .culture
                .sites
                .entry(id)
                .or_insert_with(|| Site {
                    kind,
                    era: Era::Ancient,
                    civilizations: origins.clone(),
                });
        }
    }
    vec![]
}
pub(super) fn park_valid(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    unit: UnitId,
    city: CityId,
    plots: &[PlotId; 4],
) -> bool {
    if !owned(game, actor, city)
        || !game
            .players
            .get(actor)
            .is_some_and(|p| p.civics.contains("conservation"))
        || plots.iter().copied().collect::<BTreeSet<_>>().len() != 4
    {
        return false;
    }
    let Some(c) = game.cities.get(city) else {
        return false;
    };
    if !game.units.get(unit).is_some_and(|u| {
        u.owner == actor
            && rules
                .units
                .get(&u.kind)
                .is_some_and(|d| d.can_create_national_park)
            && u.charges > 0
            && !u.movement.is_empty()
            && plots.contains(&u.plot)
    }) {
        return false;
    }
    // Screen-vertical diamond on odd-row horizontal-offset hexes. The two middle
    // hexes share a horizontal edge; top and bottom are their shared neighbors.
    let vertical = plots.iter().any(|&left| {
        let Some(h) = game.board.hex(left) else {
            return false;
        };
        let shape = [
            Some(left),
            game.board.id_at(crate::hex::Hex { q: h.q + 1, r: h.r }),
            game.board.id_at(crate::hex::Hex {
                q: h.q + 1,
                r: h.r - 1,
            }),
            game.board.id_at(crate::hex::Hex { q: h.q, r: h.r + 1 }),
        ];
        shape
            .into_iter()
            .all(|p| p.is_some_and(|p| plots.contains(&p)))
    });
    vertical
        && plots.iter().all(|p| {
            c.territory.contains(p)
                && !crate::production::wonder_site_reserved(game, *p)
                && game.board.get(*p).is_some_and(|t| {
                    t.owner == Some(actor)
                        && crate::geography::appeal_value(game, *p) >= 2
                        && t.improvement.is_none()
                        && t.wonder.is_none()
                        && t.city.is_none()
                        && t.district.is_none()
                        && !matches!(t.terrain, Terrain::Coast | Terrain::Ocean)
                })
                && !game
                    .systems
                    .culture
                    .parks
                    .iter()
                    .any(|park| park.plots.contains(p))
        })
}
pub fn legal_commands(rules: &Ruleset, game: &Game, actor: PlayerId) -> Vec<Command> {
    let Some(p) = game.players.get(actor) else {
        return vec![];
    };
    let mut out = vec![];
    for &city in &p.cities {
        for to in p.cities.iter().flat_map(|city| slots(game, *city)) {
            out.push(Command::PlaceProduct { city, to });
        }
        out.push(Command::PurchaseNaturalist { city });
    }
    for class in Class::ALL {
        for payment in [Payment::Points, Payment::Gold, Payment::Faith] {
            out.push(Command::Recruit { class, payment });
        }
        out.push(Command::Pass { class });
    }
    let allslots: Vec<_> = p.cities.iter().flat_map(|&c| slots(game, c)).collect();
    for (i, person) in game
        .systems
        .culture
        .people
        .iter()
        .enumerate()
        .filter(|(_, x)| x.owner == actor && person_active(game, x))
    {
        let Some((current, _)) = person.position(game) else {
            continue;
        };
        out.push(Command::CreateCorporation {
            person: i as u32,
            plot: current,
        });
        for &city in &p.cities {
            out.push(Command::TransferPerson {
                person: i as u32,
                city,
            });
        }
        for to in game.board.neighbors(current) {
            out.push(Command::MovePerson {
                person: i as u32,
                to,
            });
        }
        for &plot in &p.visible {
            out.push(Command::Activate {
                person: i as u32,
                target: Target::Plot(plot),
            });
        }
        for (district, _) in game
            .districts
            .iter()
            .filter(|(_, d)| p.visible.contains(&d.plot))
        {
            out.push(Command::Activate {
                person: i as u32,
                target: Target::District(district),
            });
        }
        for (city, _) in game
            .cities
            .iter()
            .filter(|(_, c)| c.owner == actor || p.visible.contains(&c.plot))
        {
            out.push(Command::Activate {
                person: i as u32,
                target: Target::City(city),
            });
        }
        for slot in &allslots {
            out.push(Command::Activate {
                person: i as u32,
                target: Target::Slot(slot.clone()),
            });
        }
        for &unit in &p.units {
            out.push(Command::Activate {
                person: i as u32,
                target: Target::Unit(unit),
            });
        }
    }
    for (i, _) in game
        .systems
        .culture
        .works
        .iter()
        .enumerate()
        .filter(|(_, w)| w.location.owner(game) == Some(actor))
    {
        for to in &allslots {
            out.push(Command::MoveWork {
                work: i as u32,
                to: to.clone(),
            });
        }
        for j in i + 1..game.systems.culture.works.len() {
            out.push(Command::SwapWorks {
                first: i as u32,
                second: j as u32,
            });
        }
    }
    for &unit in &p.units {
        let Some(u) = game.units.get(unit) else {
            continue;
        };
        if u.kind == "builder" {
            out.push(Command::BuildIndustry { unit, plot: u.plot });
        }
        if u.kind == "archaeologist"
            && site_revealed(game, actor, u.plot)
            && let Some(site) = game.systems.culture.sites.get(&u.plot)
        {
            for &origin in &site.civilizations {
                for to in allslots
                    .iter()
                    .filter(|to| archaeologist_destination(game, unit, to))
                {
                    out.push(Command::Excavate {
                        unit,
                        site: u.plot,
                        origin,
                        to: to.clone(),
                    });
                }
            }
        }
        if rules
            .units
            .get(&u.kind)
            .is_some_and(|d| d.can_create_national_park)
        {
            for &city in &p.cities {
                for &a in &game.board.neighbors(u.plot) {
                    let neighbors = game.board.neighbors(a);
                    for &b in neighbors.iter().filter(|&&b| b != u.plot) {
                        for &c in game
                            .board
                            .neighbors(b)
                            .iter()
                            .filter(|&&c| c != u.plot && c != a)
                        {
                            out.push(Command::FoundPark {
                                unit,
                                city,
                                plots: [u.plot, a, b, c],
                            });
                        }
                    }
                }
            }
        }
    }
    out.retain(|c| validate(rules, game, actor, c).is_ok());
    out
}
pub fn validate_state(game: &Game) -> Vec<String> {
    let mut errors = validate_archaeologists(game);
    for (plot, site) in &game.systems.culture.sites {
        if game.board.get(*plot).and_then(site_kind_for_plot) != Some(site.kind)
            || !crate::geography::passable(game, *plot)
            || game.systems.culture.exhausted_sites.contains(plot)
            || site.civilizations.is_empty()
            || site
                .civilizations
                .iter()
                .any(|id| !game.players.contains(*id))
        {
            errors.push("invalid archaeology site kind, terrain, exhaustion or origins".into());
        }
    }
    if game
        .systems
        .culture
        .exhausted_sites
        .iter()
        .any(|plot| game.board.get(*plot).is_none())
    {
        errors.push("invalid exhausted archaeology site plot".into());
    }
    let mut used = BTreeSet::new();
    for (i, w) in game.systems.culture.works.iter().enumerate() {
        if game.systems.culture.destroyed_works.contains(&(i as u32)) {
            continue;
        }
        match &w.location {
            WorkLocation::Slotted(slot) => {
                if !used.insert(slot.clone()) {
                    errors.push("duplicate great work slot".into());
                }
                if !inventory_slots(game, slot.city).contains(slot) || !accepts(slot, w.kind) {
                    errors.push("invalid great work location".into());
                }
            }
            WorkLocation::Reserve { owner } => {
                if !game.players.contains(*owner) {
                    errors.push("invalid great work reserve owner".into());
                }
            }
        }
    }
    for (&index, &allowance) in &game.systems.culture.people_effects.person_movement_start {
        if !game
            .systems
            .culture
            .people
            .get(index as usize)
            .and_then(Person::on_map)
            .is_some_and(|(_, remaining)| remaining <= allowance)
        {
            errors.push("invalid Great Person movement grant".into());
        }
    }
    for person in &game.systems.culture.people {
        let valid = game.players.contains(person.owner)
            && roster()
                .iter()
                .find(|d| d.id == person.definition)
                .is_some_and(|d| {
                    let max = person
                        .charge_grants
                        .values()
                        .filter(|state| **state == ChargeGrantState::Active)
                        .count() as u32
                        + definition_charges(d)
                        + crate::civilization::complete::gp_extra_charges(
                            game,
                            person.owner,
                            d.class,
                        );
                    person.charges <= max
                        && (person.charge_grants.is_empty() || d.class == Class::Engineer)
                        && match person.location {
                            PersonLocation::OnMap { plot, embarked, .. } => {
                                person.charges > 0
                                    && game.board.get(plot).is_some_and(|tile| {
                                        if d.class == Class::Admiral {
                                            !embarked
                                        } else if embarked {
                                            crate::query::is_water(tile)
                                        } else {
                                            !crate::query::is_water(tile)
                                                || game.world.wonder_sites.get(&plot).is_some_and(|s| s.status == crate::production::ConstructionStatus::Complete && matches!(s.layout, WonderLayout::Bridge {..}))
                                        }
                                    })
                            }
                            PersonLocation::Unit(unit) => {
                                d.class == Class::Prophet
                                    && person.charges == 0
                                    && game.units.get(unit).is_some_and(|u| {
                                        u.owner == person.owner && u.kind == "great_prophet"
                                    })
                            }
                            PersonLocation::Retired => person.charges == 0,
                        }
                });
        if !valid {
            errors.push("invalid great person identity or charges".into());
        }
    }
    errors
}
pub fn install_rules(rules: &mut Ruleset) {
    crate::rock_bands::install_rules(rules);
    install_corporation_rules(rules);
    install_people_rules(rules);
    for (key, name, district, cost, req, prereq) in [
        (
            "amphitheater",
            "Amphitheater",
            "theater_square",
            15000,
            "drama_and_poetry",
            None,
        ),
        (
            "art_museum",
            "Art Museum",
            "theater_square",
            29000,
            "humanism",
            Some("amphitheater"),
        ),
        (
            "archaeological_museum",
            "Archaeological Museum",
            "theater_square",
            29000,
            "humanism",
            Some("amphitheater"),
        ),
        (
            "broadcast_center",
            "Broadcast Center",
            "theater_square",
            58000,
            "mass_media",
            None,
        ),
    ] {
        rules
            .buildings
            .entry(key.into())
            .or_insert_with(|| BuildingDef {
                name: name.into(),
                district: district.into(),
                cost,
                gold_cost: cost * 4,
                maintenance: 100,
                requirements: Requirements {
                    civic: Some(req.into()),
                    ..Requirements::default()
                },
                prerequisite_building: prereq.map(str::to_string),
                ..BuildingDef::default()
            });
    }
    for (key, civic, cost, faith, charges) in [
        ("archaeologist", "natural_history", 40000, 0, 3),
        ("naturalist", "conservation", 0, 60000, 1),
    ] {
        rules.units.entry(key.into()).or_insert_with(|| UnitDef {
            worker: Default::default(),
            name: key.into(),
            can_create_national_park: key == "naturalist",
            acquisition: if key == "naturalist" {
                UnitAcquisition::PurchaseOnly
            } else {
                UnitAcquisition::Trainable
            },
            class: UnitClass::Civilian,
            movement: 4,
            sight: 2,
            cost,
            faith_cost: faith,
            gold_cost: if cost > 0 { cost * 4 } else { 0 },
            charges,
            requirements: Requirements {
                civic: Some(civic.into()),
                ..Requirements::default()
            },
            ..UnitDef::default()
        });
    }
}

pub fn trade_capacity_bonus(game: &Game, actor: PlayerId) -> usize {
    game.systems
        .culture
        .trade_capacity
        .get(&actor)
        .copied()
        .unwrap_or(0) as usize
}

pub fn protected_plot(game: &Game, plot: PlotId) -> bool {
    game.systems
        .culture
        .parks
        .iter()
        .any(|park| park.plots.contains(&plot))
}
