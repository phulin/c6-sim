use super::*;
use crate::{
    civilization::{self, ContentKind},
    query,
    research_boosts::{self, Event as BoostEvent, Historical},
    rules::{Domain, PolicySlot, Requirements, Ruleset},
};
use std::collections::BTreeSet;

pub(super) fn requirements(game: &Game, actor: PlayerId, r: &Requirements) -> bool {
    let p = game.players.get(actor).unwrap();
    r.technology
        .as_ref()
        .is_none_or(|k| p.technologies.contains(k))
        && r.civic.as_ref().is_none_or(|k| p.civics.contains(k))
        && r.resource
            .as_ref()
            .is_none_or(|k| p.resources.get(k).copied().unwrap_or(0) > 0)
}
fn own_unit(game: &Game, actor: PlayerId, id: UnitId) -> Result<&Unit, String> {
    game.units
        .get(id)
        .filter(|u| {
            u.owner == actor
                && !crate::tactics::unit_pending(game, id)
                && !crate::trade::is_active_trader(game, id)
        })
        .ok_or("unit is not owned".into())
}
fn own_city(game: &Game, actor: PlayerId, id: CityId) -> Result<&City, String> {
    game.cities
        .get(id)
        .filter(|c| c.owner == actor)
        .ok_or("city is not owned".into())
}
fn require(ok: bool, message: &str) -> Result<(), String> {
    if ok { Ok(()) } else { Err(message.into()) }
}
fn builder<'a>(
    rules: &Ruleset,
    game: &'a Game,
    actor: PlayerId,
    id: UnitId,
) -> Result<&'a Unit, String> {
    let u = own_unit(game, actor, id)?;
    require(
        rules.units.get(&u.kind).is_some_and(|d| d.can_improve) && u.charges > 0 && u.movement > 0,
        "builder needs a charge and movement",
    )?;
    require(
        crate::geography::natural_wonder_at(game, u.plot).is_none(),
        "natural wonder cannot be improved",
    )?;
    require(
        !crate::air::fallout_at(game, u.plot),
        "clean fallout before builder work",
    )?;
    require(
        !crate::culture::protected_plot(game, u.plot),
        "national park plot protected",
    )?;
    require(
        game.board.get(u.plot).is_some_and(|p| {
            p.owner == Some(actor) && p.city.is_none() && p.district.is_none() && p.wonder.is_none()
        }),
        "builder must stand on an owned undeveloped plot",
    )?;
    Ok(u)
}
fn target_data(game: &Game, target: &AttackTarget) -> Result<(PlayerId, PlotId, i32), String> {
    match target {
        AttackTarget::Unit(id) => game.units.get(*id).map(|u| (u.owner, u.plot, u.hp)),
        AttackTarget::City(id) => game.cities.get(*id).map(|c| (c.owner, c.plot, c.hp)),
    }
    .ok_or("target does not exist".into())
}
pub(super) fn validate(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cmd: &Command,
) -> Result<(), String> {
    let p = game.players.get(actor).ok_or("player does not exist")?;
    let captures = game
        .systems
        .pending_captures
        .values()
        .any(|v| v.captor == actor);
    if captures
        && !matches!(
            cmd,
            Command::System(crate::systems::SystemCommand::ResolveCapturedCity { .. })
        )
    {
        return Err("resolve captured city disposition before other actions".into());
    }
    let civilian = game
        .systems
        .tactics
        .liberation
        .keys()
        .any(|id| game.units.get(*id).is_some_and(|u| u.owner == actor));
    if civilian
        && !matches!(
            cmd,
            Command::System(crate::systems::SystemCommand::Tactics(
                crate::tactics::Command::ResolveCivilian { .. }
            ))
        )
    {
        return Err("resolve captured civilian disposition before other actions".into());
    }
    match cmd {
        Command::MoveUnit { unit, to } => {
            let u = own_unit(game, actor, *unit)?;
            require(u.kind != "spy", "use Espionage commands for spies")?;
            require(
                rules.units[&u.kind].domain != Domain::Air,
                "use Air commands for aircraft",
            )?;
            require(u.movement > 0, "unit has no movement")?;
            require(
                game.board.neighbors(u.plot).contains(to),
                "move must be adjacent",
            )?;
            let cost = query::movement_cost(rules, game, *unit, *to)?;
            require(
                cost <= u.movement
                    || u.movement == query::unit_stats(rules, game, *unit).unwrap().movement,
                "insufficient movement for terrain",
            )?;
            crate::tactics::escort_destination(rules, game, *unit, *to).map(|_| ())
        }
        Command::Attack { attacker, target } => {
            let u = own_unit(game, actor, *attacker)?;
            let d = rules.units.get(&u.kind).ok_or("unknown attacker kind")?;
            require(u.kind != "spy", "use Espionage commands for spies")?;
            require(d.domain != Domain::Air, "use Air commands for aircraft")?;
            let (owner, plot, _) = target_data(game, target)?;
            require(
                owner != actor && query::at_war(game, actor, owner),
                "target must be at war",
            )?;
            require(p.visible.contains(&plot), "target is not visible")?;
            if let AttackTarget::Unit(t) = target {
                require(
                    game.units.get(*t).unwrap().kind != "spy",
                    "spies are covert",
                )?;
                require(
                    rules.units[&game.units.get(*t).unwrap().kind].domain != Domain::Air,
                    "aircraft require interception or base capture",
                )?;
                require(
                    !matches!(
                        rules.units[&game.units.get(*t).unwrap().kind].class,
                        crate::rules::UnitClass::Religious | crate::rules::UnitClass::Civilian
                    ),
                    "use CaptureCivilian for civilians or theological combat for religious units",
                )?;
            }
            require(
                u.movement > 0 && u.attacks_remaining > 0,
                "unit cannot attack",
            )?;
            let ranged = d.ranged.max(d.bombard) > 0;
            if ranged && query::unit_stats(rules, game, *attacker).unwrap().range <= 2 {
                require(
                    crate::geography::line_of_sight(game, u.plot, plot),
                    "ranged target obscured",
                )?;
            }
            require(
                crate::tactics::can_attack_after_moving(rules, game, *attacker),
                "unit cannot attack after moving",
            )?;
            require(d.melee > 0 || ranged, "civilian cannot attack")?;
            require(
                game.board.distance(u.plot, plot).is_some_and(|n| {
                    n <= if ranged {
                        query::unit_stats(rules, game, *attacker).unwrap().range
                    } else {
                        1
                    }
                }),
                "target out of range",
            )?;
            if matches!(target, AttackTarget::City(_)) && ranged {
                require(
                    target_data(game, target)?.2 > 1,
                    "ranged attacks cannot capture cities",
                )?;
            }
            Ok(())
        }
        Command::FoundCity { settler, name } => {
            require(
                !crate::ordinary_content::no_settlers(game, actor),
                "current policy forbids founding",
            )?;
            require(
                p.kind == PlayerKind::Major,
                "only major civilizations may found cities",
            )?;
            let u = own_unit(game, actor, *settler)?;
            require(
                rules.units.get(&u.kind).is_some_and(|d| d.can_found) && u.movement > 0,
                "unit cannot found a city",
            )?;
            require(
                crate::geography::natural_wonder_at(game, u.plot).is_none(),
                "natural wonder cannot host a city",
            )?;
            require(
                !crate::air::fallout_at(game, u.plot),
                "clean fallout before founding",
            )?;
            let plot = game.board.get(u.plot).ok_or("invalid plot")?;
            require(
                !matches!(
                    plot.terrain,
                    Terrain::Mountain | Terrain::Ocean | Terrain::Coast
                ) && plot.city.is_none()
                    && plot.district.is_none()
                    && plot.wonder.is_none()
                    && plot.owner.is_none_or(|o| o == actor),
                "invalid city location",
            )?;
            require(
                game.cities
                    .iter()
                    .all(|(_, c)| game.board.distance(c.plot, u.plot).unwrap_or(0) >= 4),
                "cities must be four hexes apart",
            )?;
            require(
                !name.trim().is_empty() && name.len() <= 128,
                "city name required (max 128 bytes)",
            )
        }
        Command::SkipUnit { unit } | Command::FortifyUnit { unit } => {
            let u = own_unit(game, actor, *unit)?;
            require(u.movement > 0, "unit has no movement")
        }
        Command::PromoteUnit { .. } => {
            Err("use Tactics::Promote with an explicit promotion".into())
        }
        Command::UpgradeUnit { unit } => {
            let u = own_unit(game, actor, *unit)?;
            let d = rules.units.get(&u.kind).ok_or("unknown unit")?;
            let upgrade = civilization::replacement_for(
                rules,
                p,
                ContentKind::Unit,
                d.upgrades_to.as_deref().ok_or("no upgrade")?,
            );
            let next = rules.units.get(upgrade).ok_or("unknown upgrade")?;
            require(
                u.movement > 0
                    && game
                        .board
                        .get(u.plot)
                        .is_some_and(|t| t.owner == Some(actor)),
                "upgrade requires movement and friendly territory",
            )?;
            require(
                requirements(game, actor, &next.requirements)
                    && p.gold >= upgrade_cost(d.cost, next.cost),
                "upgrade requirements or gold missing",
            )
        }
        Command::ImproveTile {
            builder: id,
            improvement,
        } => {
            let u = builder(rules, game, actor, *id)?;
            require(
                civilization::content_available(rules, p, ContentKind::Improvement, improvement),
                "improvement unavailable to this civilization",
            )?;
            let tile = game.board.get(u.plot).unwrap();
            let d = rules
                .improvements
                .get(improvement)
                .ok_or("unknown improvement")?;
            require(
                requirements(game, actor, &d.requirements),
                "improvement prerequisites missing",
            )?;
            crate::civilization::traits::validate_improvement(
                rules,
                game,
                actor,
                u.plot,
                improvement,
            )?;
            require(tile.improvement.is_none(), "plot already improved")?;
            require(
                crate::environment::improvement_allowed(game, u.plot, improvement),
                "improvement placement requirements unmet",
            )?;
            require(
                improvement != "lumber_mill" || tile.feature == Some(Feature::Woods),
                "lumber mill requires woods",
            )?;
            require(
                !d.requires_hills
                    || tile.hills
                    || tile
                        .resource
                        .as_ref()
                        .is_some_and(|r| d.valid_resources.contains(r)),
                "improvement requires hills",
            )?;
            require(
                d.valid_terrains.is_empty() || d.valid_terrains.contains(&tile.terrain),
                "invalid improvement terrain",
            )?;
            require(
                d.valid_resources.is_empty()
                    || matches!(improvement.as_str(), "farm" | "mine")
                    || tile
                        .resource
                        .as_ref()
                        .is_some_and(|r| d.valid_resources.contains(r)),
                "improvement requires matching resource",
            )
        }
        Command::RepairTile { builder: id } => {
            let u = builder(rules, game, actor, *id)?;
            let tile = game.board.get(u.plot).unwrap();
            require(
                tile.pillaged || tile.improvement.as_ref().is_some_and(|i| i.pillaged),
                "nothing to repair",
            )
        }
        Command::RemoveFeature { builder: id } => {
            let u = builder(rules, game, actor, *id)?;
            require(
                matches!(
                    game.board.get(u.plot).unwrap().feature,
                    Some(Feature::Woods | Feature::Rainforest | Feature::Marsh)
                ),
                "feature cannot be removed",
            )
        }
        Command::SetProduction { city, production } => {
            let c = own_city(game, actor, *city)?;
            require(
                c.production.as_ref() != Some(production),
                "production already selected",
            )?;
            query::can_produce(rules, game, *city, production)
        }
        Command::Purchase {
            city,
            item,
            currency,
        } => {
            own_city(game, actor, *city)?;
            require(
                !matches!(item, Production::Repair(_)),
                "repairs require city production",
            )?;
            query::can_purchase(rules, game, *city, item, *currency == Currency::Faith)?;
            if let Production::Unit(k) = item {
                require(
                    query::deployment_plot(rules, game, *city, k).is_some(),
                    "no room for purchased unit",
                )?;
            }
            if let Production::Unit(k) = item
                && rules.units[k].class == crate::rules::UnitClass::Religious
            {
                crate::religion::purchase_allowed(rules, game, actor, *city, k)?;
                return Err("use Religion::Purchase for religious units".into());
            }
            let cost = purchase_cost(rules, game, actor, *city, item, *currency)
                .ok_or("item cannot be purchased with this currency")?;
            require(
                match currency {
                    Currency::Gold => p.gold,
                    Currency::Faith => p.faith,
                } >= cost,
                "insufficient currency",
            )
        }
        Command::ChooseResearch { technology } => {
            let d = rules
                .technologies
                .get(technology)
                .ok_or("unknown technology")?;
            require(
                !p.technologies.contains(technology)
                    && p.researching.as_ref() != Some(technology)
                    && d.prerequisites.iter().all(|k| p.technologies.contains(k)),
                "technology unavailable",
            )
        }
        Command::ChooseCivic { civic } => {
            let d = rules.civics.get(civic).ok_or("unknown civic")?;
            require(
                !p.civics.contains(civic)
                    && p.civic.as_ref() != Some(civic)
                    && d.prerequisites.iter().all(|k| p.civics.contains(k)),
                "civic unavailable",
            )
        }
        Command::AssignCitizen { city, plot, worked } => crate::city_economy::validate(
            rules,
            game,
            actor,
            &crate::city_economy::Command::LockTile {
                city: *city,
                plot: *plot,
                locked: *worked,
            },
        ),
        Command::SetCitizenFocus { city, focus } => {
            let c = own_city(game, actor, *city)?;
            require(c.focus != *focus, "focus unchanged")
        }
        Command::SetGovernment { government } => {
            let d = rules
                .governments
                .get(government)
                .ok_or("unknown government")?;
            require(
                p.government != *government && requirements(game, actor, &d.requirements),
                "government unavailable",
            )
        }
        Command::SetPolicies { policies } => {
            let unique: BTreeSet<_> = policies.iter().collect();
            require(unique.len() == policies.len(), "duplicate policy")?;
            require(
                p.policies != policies.iter().cloned().collect(),
                "policies unchanged",
            )?;
            let gov = rules
                .governments
                .get(&p.government)
                .ok_or("unknown government")?;
            let extra = crate::civilization::traits::extra_policy_slots(rules, p);
            let mut slots = [
                gov.military_slots
                    + extra[0]
                    + crate::ordinary_content::policy_slot_bonus(game, actor, PolicySlot::Military),
                gov.economic_slots
                    + extra[1]
                    + crate::ordinary_content::policy_slot_bonus(game, actor, PolicySlot::Economic),
                gov.diplomatic_slots
                    + extra[2]
                    + crate::ordinary_content::policy_slot_bonus(
                        game,
                        actor,
                        PolicySlot::Diplomatic,
                    ),
            ];
            let mut wild = gov.wildcard_slots
                + extra[3]
                + crate::ordinary_content::policy_slot_bonus(game, actor, PolicySlot::Wildcard);
            if crate::civilization::traits::convert_military_slot(rules, p) && slots[0] > 0 {
                slots[0] -= 1;
            }
            if crate::civilization::traits::convert_diplomatic_slots(rules, p) {
                wild += slots[2];
                slots[2] = 0;
            }
            for key in policies {
                require(
                    crate::congress::policy_allowed(game, key),
                    "policy blocked by world congress",
                )?;
                crate::ordinary_content::policy_allowed(rules, game, actor, key)?;
                let d = rules.policies.get(key).ok_or("unknown policy")?;
                require(
                    requirements(game, actor, &d.requirements),
                    "policy unavailable",
                )?;
                let i = match d.slot {
                    PolicySlot::Military => Some(0),
                    PolicySlot::Economic => Some(1),
                    PolicySlot::Diplomatic => Some(2),
                    PolicySlot::Wildcard => None,
                };
                if let Some(i) = i.filter(|i| slots[*i] > 0) {
                    slots[i] -= 1;
                } else {
                    require(wild > 0, "government has no matching policy slot")?;
                    wild -= 1;
                }
            }
            Ok(())
        }
        Command::System(cmd) => crate::systems::validate(rules, game, actor, cmd),
        Command::EndTurn => require(
            obligations(rules, game, actor).is_empty(),
            "mandatory decisions remain",
        ),
    }
}
fn upgrade_cost(old: i32, new: i32) -> i32 {
    (new - old).max(0) * 2 + 1000
}
fn purchase_cost(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    city: CityId,
    item: &Production,
    currency: Currency,
) -> Option<i32> {
    query::purchase_cost(rules, game, actor, city, item, currency == Currency::Faith)
}
pub(super) fn obligations(rules: &Ruleset, game: &Game, actor: PlayerId) -> Vec<Obligation> {
    if game.phase == Phase::Finished {
        return vec![];
    }
    let Some(p) = game.players.get(actor) else {
        return vec![];
    };
    let mut out = Vec::new();
    if p.kind != PlayerKind::Major {
        return out;
    }
    for &unit in game.systems.tactics.liberation.keys() {
        if game.units.get(unit).is_some_and(|u| u.owner == actor) {
            out.push(Obligation::Civilian(unit));
        }
    }
    for (&city, capture) in &game.systems.pending_captures {
        if capture.captor == actor {
            out.push(Obligation::CapturedCity(city));
        }
    }
    for (&id, spy) in &game.systems.espionage.spies {
        if spy.owner == actor
            && matches!(
                spy.status,
                crate::espionage::MissionState::EscapeChoice { .. }
            )
        {
            out.push(Obligation::SpyEscape(id));
        }
    }
    if crate::congress::pending_decision(game, actor).is_some() {
        out.push(Obligation::Congress);
    }
    if game
        .systems
        .environment
        .eras
        .get(&actor)
        .is_some_and(|era| era.pending_dedication)
    {
        out.push(Obligation::Dedication);
    }
    if p.researching.is_none()
        && rules.technologies.iter().any(|(k, d)| {
            !p.technologies.contains(k)
                && d.prerequisites.iter().all(|x| p.technologies.contains(x))
        })
    {
        out.push(Obligation::Research);
    }
    if p.civic.is_none()
        && rules.civics.iter().any(|(k, d)| {
            !p.civics.contains(k) && d.prerequisites.iter().all(|x| p.civics.contains(x))
        })
    {
        out.push(Obligation::Civic);
    }
    for id in &p.cities {
        if game.cities.get(*id).is_some_and(|c| c.production.is_none()) {
            out.push(Obligation::Production(*id));
        }
    }
    out
}
pub(super) fn apply(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    cmd: Command,
) -> Vec<String> {
    let mut events = Vec::new();
    match cmd {
        Command::MoveUnit { unit, to } => {
            let from = game.units.get(unit).unwrap().plot;
            let mut cost = query::movement_cost(rules, game, unit, to).unwrap();
            let water = matches!(
                game.board.get(to).unwrap().terrain,
                Terrain::Ocean | Terrain::Coast
            );
            let escort = crate::tactics::escort_destination(rules, game, unit, to).unwrap();
            if let Some(other) = escort {
                cost = cost.max(query::movement_cost(rules, game, other, to).unwrap());
            }
            let u = game.units.get_mut(unit).unwrap();
            u.plot = to;
            u.movement = (u.movement - cost).max(0);
            u.fortified = false;
            u.fortified_turns = 0;
            u.asleep = false;
            u.embarked = water && rules.units[&u.kind].domain == Domain::Land;
            if let Some(other) = escort {
                crate::tactics::move_escort(rules, game, other, to, cost);
            }
            events.extend(crate::tactics::on_unit_enter(rules, game, unit));
            crate::geography::unit_moved(rules, game, unit);
            crate::religion::on_unit_moved(game);
            crate::culture::on_hostile_person_entry(
                game,
                actor,
                game.units.get(unit).map_or(to, |u| u.plot),
            );
            let actual_to = game.units.get(unit).map_or(to, |u| u.plot);
            emit_game_event(
                game,
                GameEvent::UnitMoved {
                    actor,
                    unit,
                    from,
                    to: actual_to,
                },
            );
            events.push(format!("Unit {} moved to {}", unit.0, to.0));
        }
        Command::Attack { attacker, target } => combat(rules, game, attacker, target, &mut events),
        Command::FoundCity { settler, name } => {
            let plot = game.units.get(settler).unwrap().plot;
            let capital = game.players.get(actor).unwrap().capital.is_none();
            let mut territory: BTreeSet<_> = game
                .board
                .neighbors(plot)
                .into_iter()
                .filter(|p| game.board.get(*p).unwrap().owner.is_none_or(|o| o == actor))
                .collect();
            territory.insert(plot);
            let extra = civilization::founding_extra_tiles(rules, game.players.get(actor).unwrap());
            let mut candidates: Vec<_> = game
                .board
                .ids()
                .filter(|p| {
                    !territory.contains(p)
                        && game.board.distance(plot, *p).is_some_and(|d| d <= 3)
                        && game.board.get(*p).unwrap().owner.is_none()
                })
                .collect();
            candidates.sort_by_key(|p| (game.board.distance(plot, *p).unwrap(), *p));
            territory.extend(candidates.into_iter().take(extra as usize));
            let city = game.cities.insert(City {
                owner: actor,
                founder: actor,
                name: name.clone(),
                plot,
                population: crate::civilization::traits::founding_population(
                    rules,
                    game.players.get(actor).unwrap(),
                ),
                hp: 200,
                loyalty: 100,
                capital,
                territory: territory.clone(),
                founded_turn: game.turn,
                ..City::default()
            });
            let district = game.districts.insert(District {
                city,
                kind: "city_center".into(),
                plot,
                buildings: civilization::founding_buildings(
                    rules,
                    game.players.get(actor).unwrap(),
                    capital,
                )
                .into_iter()
                .collect(),
                ..District::default()
            });
            game.cities.get_mut(city).unwrap().districts.push(district);
            for p in territory {
                game.board.get_mut(p).unwrap().owner = Some(actor);
            }
            let tile = game.board.get_mut(plot).unwrap();
            tile.city = Some(city);
            tile.district = Some(district);
            tile.improvement = None;
            tile.feature = None;
            let p = game.players.get_mut(actor).unwrap();
            p.cities.push(city);
            if capital {
                p.capital = Some(city);
            }
            remove_unit(game, settler);
            assign_citizens(rules, game, city);
            if game
                .board
                .neighbors(plot)
                .iter()
                .any(|p| game.board.get(*p).is_some_and(query::is_water))
            {
                research_boosts::record(
                    game,
                    actor,
                    BoostEvent::Occurred(Historical::CoastalCityFounded),
                );
            }
            crate::religion::on_city_founded(game, city);
            emit_game_event(game, GameEvent::CityFounded { actor, city });
            events.push(format!("Founded {name}"));
        }
        Command::SkipUnit { unit } => {
            game.units.get_mut(unit).unwrap().movement = 0;
        }
        Command::FortifyUnit { unit } => {
            let u = game.units.get_mut(unit).unwrap();
            u.fortified = true;
            u.movement = 0;
        }
        Command::PromoteUnit { unit } => {
            let u = game.units.get_mut(unit).unwrap();
            u.promotions
                .insert(format!("veteran_{}", u.promotions.len() + 1));
            u.hp = (u.hp + 50).min(100);
            u.movement = 0;
            events.push(format!("Unit {} promoted", unit.0));
        }
        Command::UpgradeUnit { unit } => {
            let old = rules.units[&game.units.get(unit).unwrap().kind].clone();
            let key = civilization::replacement_for(
                rules,
                game.players.get(actor).unwrap(),
                ContentKind::Unit,
                old.upgrades_to.as_deref().unwrap(),
            )
            .to_string();
            let d = &rules.units[&key];
            game.players.get_mut(actor).unwrap().gold -= upgrade_cost(old.cost, d.cost);
            let u = game.units.get_mut(unit).unwrap();
            u.kind = key;
            u.movement = 0;
            u.attacks_remaining = 0;
            crate::tactics::on_unit_created(rules, game, unit);
            events.push(format!("Unit {} upgraded", unit.0));
        }
        Command::ImproveTile {
            builder,
            improvement,
        } => {
            let plot = game.units.get(builder).unwrap().plot;
            game.board.get_mut(plot).unwrap().improvement = Some(Improvement {
                kind: improvement.clone(),
                pillaged: false,
            });
            let tile = game.board.get(plot).unwrap();
            if improvement == "mine" && tile.resource.is_some() {
                research_boosts::record(
                    game,
                    actor,
                    BoostEvent::Occurred(Historical::ResourceMineBuilt),
                );
            }
            let tile = game.board.get(plot).unwrap();
            let history = match improvement.as_str() {
                "farm" if tile.resource.is_some() => Some(Historical::ResourceFarmBuilt),
                "quarry" => Some(Historical::QuarryBuilt),
                "pasture" => Some(Historical::PastureBuilt),
                "fishing_boats" if tile.resource.is_some() => Some(Historical::SeaResourceImproved),
                "fort" => Some(Historical::FortBuilt),
                "oil_well" | "offshore_oil_rig" => Some(Historical::OilWellBuilt),
                "mine" if tile.resource.is_some() => match tile.resource.as_deref().unwrap() {
                    "iron" => Some(Historical::IronMineBuilt),
                    "niter" => Some(Historical::NiterMineBuilt),
                    "coal" => Some(Historical::CoalMineBuilt),
                    "aluminum" => Some(Historical::AluminumMineBuilt),
                    _ => None,
                },
                _ => None,
            };
            if let Some(h) = history {
                research_boosts::record(game, actor, BoostEvent::Occurred(h));
            }
            consume_charge(game, builder);
            emit_game_event(
                game,
                GameEvent::ImprovementBuilt {
                    actor,
                    plot,
                    kind: improvement.clone(),
                },
            );
            events.push(format!("Built {improvement}"));
        }
        Command::RepairTile { builder } => {
            let plot = game.units.get(builder).unwrap().plot;
            let t = game.board.get_mut(plot).unwrap();
            t.pillaged = false;
            if let Some(i) = &mut t.improvement {
                i.pillaged = false;
            }
            game.units.get_mut(builder).unwrap().movement = 0;
            events.push("Repaired plot".into());
        }
        Command::RemoveFeature { builder } => {
            let plot = game.units.get(builder).unwrap().plot;
            crate::environment::record_feature_cleared(game);
            game.board.get_mut(plot).unwrap().feature = None;
            let city = game
                .cities
                .iter()
                .find(|(_, c)| c.owner == actor && c.territory.contains(&plot))
                .map(|(id, _)| id);
            if let Some(id) = city {
                game.cities.get_mut(id).unwrap().production_progress +=
                    2000 * (100 + crate::diplomacy::harvest_percent(game, id)) / 100;
            }
            consume_charge(game, builder);
            events.push("Removed feature".into());
        }
        Command::SetProduction { city, production } => {
            let c = game.cities.get_mut(city).unwrap();
            c.production = Some(production);
            c.production_progress = 0;
        }
        Command::Purchase {
            city,
            item,
            currency,
        } => {
            let cost = purchase_cost(rules, game, actor, city, &item, currency).unwrap();
            let p = game.players.get_mut(actor).unwrap();
            match currency {
                Currency::Gold => p.gold -= cost,
                Currency::Faith => p.faith -= cost,
            };
            complete_production(
                rules,
                game,
                city,
                item,
                ProductionSource::Purchase,
                &mut events,
            );
        }
        Command::ChooseResearch { technology } => {
            game.players.get_mut(actor).unwrap().researching = Some(technology)
        }
        Command::ChooseCivic { civic } => game.players.get_mut(actor).unwrap().civic = Some(civic),
        Command::AssignCitizen { city, plot, worked } => events.extend(crate::city_economy::apply(
            rules,
            game,
            actor,
            crate::city_economy::Command::LockTile {
                city,
                plot,
                locked: worked,
            },
        )),
        Command::SetCitizenFocus { city, focus } => {
            game.cities.get_mut(city).unwrap().focus = focus;
            assign_citizens(rules, game, city);
        }
        Command::SetGovernment { government } => {
            let p = game.players.get_mut(actor).unwrap();
            p.government = government;
            p.policies.clear();
        }
        Command::SetPolicies { policies } => {
            if policies.len() >= 6 {
                research_boosts::record(
                    game,
                    actor,
                    BoostEvent::Occurred(Historical::GovernmentWithSixPolicies),
                );
            }
            game.players.get_mut(actor).unwrap().policies = policies.into_iter().collect()
        }
        Command::System(command) => {
            events.extend(crate::systems::apply(rules, game, actor, command))
        }
        Command::EndTurn => super::turn::end_turn(rules, game, actor, &mut events),
    }
    events
}
fn consume_charge(game: &mut Game, id: UnitId) {
    let u = game.units.get_mut(id).unwrap();
    u.charges -= 1;
    u.movement = 0;
    if u.charges == 0 {
        remove_unit(game, id);
    }
}
pub(super) fn remove_unit(game: &mut Game, id: UnitId) {
    crate::trade::unit_removed(game, id);
    game.systems.geography.unit_gifts.remove(&id);
    game.systems.geography.fjord_visits.remove(&id);
    if let Some(u) = game.units.remove(id)
        && let Some(p) = game.players.get_mut(u.owner)
    {
        p.units.retain(|x| *x != id);
    }
}
pub(super) fn spawn_unit(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    key: &str,
    plot: PlotId,
) -> UnitId {
    let home = game.board.get(plot).and_then(|p| p.city);
    spawn_unit_with_origin(rules, game, actor, key, plot, home, ProductionSource::Grant)
}
pub(super) fn spawn_unit_with_origin(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    key: &str,
    plot: PlotId,
    home: Option<CityId>,
    source: ProductionSource,
) -> UnitId {
    let d = &rules.units[key];
    let id = game.units.insert(Unit {
        owner: actor,
        kind: key.into(),
        plot,
        hp: 100,
        movement: d.movement,
        attacks_remaining: 1,
        charges: d
            .charges
            .saturating_add(civilization::unit_charge_bonus(
                rules,
                game.players.get(actor).unwrap(),
                key,
            ))
            .saturating_add(crate::environment::unit_charge_bonus(game, actor, key)),
        ..Unit::default()
    });
    game.players.get_mut(actor).unwrap().units.push(id);
    let allowance = query::unit_stats(rules, game, id)
        .expect("spawned unit has rule definition")
        .movement;
    let allowance = allowance + crate::ordinary_content::turn_start_movement_bonus(game, id);
    game.units.get_mut(id).unwrap().movement = allowance;
    crate::tactics::on_unit_created(rules, game, id);
    crate::civilization::complete::unit_created(rules, game, id, home, source);
    if rules.units[key].can_improve {
        let mut bonus = crate::ordinary_content::builder_charges(game, actor);
        if source != ProductionSource::Grant {
            bonus += crate::ordinary_content::trained_builder_charges(game, actor);
        }
        game.units.get_mut(id).unwrap().charges += bonus;
        crate::ordinary_content::record_builder_wonder_charge(game, id);
    }
    if let Some(city) = home {
        if rules.units[key].can_improve {
            game.units.get_mut(id).unwrap().charges +=
                crate::diplomacy::builder_charges(game, city);
        }
        if source != ProductionSource::Grant {
            let training = crate::tactics::training_experience_percent(rules, game, city, key);
            game.units.get_mut(id).unwrap().training_experience_percent += training;
            let credits = u32::from(crate::diplomacy::trained_unit_experience(game, city) > 0)
                + u32::from(crate::diplomacy::alliance_free_promotion(game, actor));
            if credits > 0
                && !crate::tactics::promotion_choices(rules, game.units.get(id).unwrap()).is_empty()
            {
                crate::tactics::grant_free_promotion(rules, game, id, credits)
                    .expect("promotion eligibility checked");
            }
        }
    }
    if let Some(city) = home {
        crate::religion::unit_created(game, id, city);
    }
    id
}
fn combat(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    target: AttackTarget,
    events: &mut Vec<String>,
) {
    let attacker = game.units.get(id).unwrap().clone();
    let def = query::unit_stats(rules, game, id).unwrap();
    let ranged = def.ranged.max(def.bombard) > 0;
    let (_, plot, _) = target_data(game, &target).unwrap();
    let opponent = match target {
        AttackTarget::Unit(t) => Some(t),
        _ => None,
    };
    let target_city = match target {
        AttackTarget::City(c) => Some(c),
        _ => None,
    };
    let attack_ctx = crate::tactics::CombatContext {
        attacking: true,
        ranged,
        target_city,
        opponent,
        from: attacker.plot,
        to: plot,
    };
    let mut attack = if ranged {
        def.ranged.max(def.bombard)
    } else {
        def.melee
    } + crate::tactics::combat_modifier(rules, game, id, &attack_ctx);
    if !ranged {
        attack += super::combat_context::flanking(rules, game, id, plot);
        if !crate::tactics::amphibious(game, id)
            && (game.board.is_river_crossing(attacker.plot, plot) || attacker.embarked)
        {
            attack -= if attacker.embarked { 10 } else { 5 };
        }
    }
    if let Some(enemy) = opponent {
        attack += super::combat_context::class_modifier(rules, game, id, enemy);
    }
    if target_city.is_some() && rules.units[&attacker.kind].class == crate::rules::UnitClass::Ranged
    {
        attack -= 17;
    }
    let (owner, plot, _) = target_data(game, &target).unwrap();
    let attack = attack
        + crate::diplomacy::visibility_combat_bonus(game, attacker.owner, owner)
        + crate::diplomacy::alliance_combat_bonus(game, attacker.owner, owner)
        + crate::religion::military_strength_bonus(game, &attacker, plot)
        + crate::civilization::complete::strength(rules, game, id, opponent, true, plot)
        + crate::geography::combat_bonus_at(game, id, plot);
    let defense = match &target {
        AttackTarget::Unit(t) => {
            let u = game.units.get(*t).unwrap();
            query::unit_stats(rules, game, *t).unwrap().melee
                + crate::tactics::combat_modifier(
                    rules,
                    game,
                    *t,
                    &crate::tactics::CombatContext {
                        attacking: false,
                        ranged,
                        target_city: None,
                        opponent: Some(id),
                        from: attacker.plot,
                        to: plot,
                    },
                )
                + crate::diplomacy::visibility_combat_bonus(game, u.owner, attacker.owner)
                + crate::diplomacy::alliance_combat_bonus(game, u.owner, attacker.owner)
                + crate::diplomacy::defensive_unit_bonus(game, u.owner, u.plot)
                + crate::religion::military_strength_bonus(game, u, attacker.plot)
                + crate::civilization::complete::strength(
                    rules,
                    game,
                    *t,
                    Some(id),
                    false,
                    attacker.plot,
                )
                + crate::geography::combat_bonus_at(game, *t, u.plot)
                + crate::geography::defense_bonus(game, u.plot)
                + super::combat_context::terrain_defense(game, u.plot)
                + super::combat_context::support(rules, game, *t)
                + super::combat_context::class_modifier(rules, game, *t, id)
                + crate::tactics::fortification_bonus(game, *t)
                + crate::tactics::fort_defense_bonus(game, u.plot)
                + crate::diplomacy::special_improvement_defense(game, u.plot)
        }
        AttackTarget::City(c) => crate::tactics::city_defense_strength(rules, game, *c),
    };
    // Approximate Civ-style exponential damage; one independent gameplay draw per damage roll.
    let roll = 24 + game.rng.gameplay.below(13).unwrap() as i32;
    let damage = crate::tactics::combat_damage(attack - defense, roll as u32);
    let retaliation = if ranged {
        0
    } else {
        let roll = 24 + game.rng.gameplay.below(13).unwrap() as i32;
        crate::tactics::combat_damage(defense - attack, roll as u32)
    };
    let expert_extra = crate::tactics::has(game, id, "expert_marksman")
        && attacker.attacks_remaining > 1
        && attacker.movement == def.movement;
    let moves_after = crate::tactics::moves_after_attacking(game, id);

    let foreign = game
        .board
        .get(plot)
        .is_some_and(|p| p.owner != Some(attacker.owner));
    let victim_lost = match target {
        AttackTarget::Unit(t) => game.units.get(t).is_some_and(|u| u.hp <= damage),
        _ => false,
    };
    crate::diplomacy::record_combat(
        game,
        attacker.owner,
        owner,
        foreign,
        attacker.hp <= retaliation,
    );
    crate::diplomacy::record_combat(
        game,
        owner,
        attacker.owner,
        game.board.get(plot).is_some_and(|p| p.owner != Some(owner)),
        victim_lost,
    );
    let npc = |owner| {
        game.players
            .get(owner)
            .is_some_and(|p| matches!(p.kind, PlayerKind::Barbarian | PlayerKind::FreeCities))
    };
    let attacker_xp = match target {
        AttackTarget::Unit(_) => crate::tactics::experience_gain(
            rules,
            game,
            id,
            crate::tactics::Experience::Unit {
                own_strength: attack,
                enemy_strength: defense,
                ranged,
                initiated: true,
                defeated_enemy: victim_lost,
                barbarian_or_free_city: npc(owner),
            },
        ),
        _ => 0,
    };
    let defender_xp = opponent
        .map(|other| {
            crate::tactics::experience_gain(
                rules,
                game,
                other,
                crate::tactics::Experience::Unit {
                    own_strength: defense,
                    enemy_strength: attack,
                    ranged,
                    initiated: false,
                    defeated_enemy: attacker.hp <= retaliation,
                    barbarian_or_free_city: npc(attacker.owner),
                },
            )
        })
        .unwrap_or(0);
    let u = game.units.get_mut(id).unwrap();
    u.hp -= retaliation;
    u.movement = if expert_extra {
        attacker.movement
    } else if moves_after {
        (attacker.movement - 1).max(0)
    } else {
        0
    };
    u.attacks_remaining -= 1;
    u.fortified = false;
    u.fortified_turns = 0;
    u.experience = u.experience.saturating_add(attacker_xp);
    let mut won = false;
    match target {
        AttackTarget::Unit(t) => {
            let u = game.units.get_mut(t).unwrap();
            u.hp -= damage;
            u.experience = u.experience.saturating_add(defender_xp);
            if u.hp <= 0 {
                let defeated_strength = rules.units[&u.kind].melee;
                let victim_kind = u.kind.clone();
                let victim_class = rules.units[&u.kind].class;
                let reward = civilization::kill_yields(
                    rules,
                    game.players.get(attacker.owner).unwrap(),
                    defeated_strength,
                );
                let player = game.players.get_mut(attacker.owner).unwrap();
                player.gold += reward.gold;
                player.faith += reward.faith;
                player.science_progress += reward.science;
                player.culture_progress += reward.culture;
                research_boosts::record(
                    game,
                    attacker.owner,
                    BoostEvent::CombatKill {
                        attacker_kind: attacker.kind.clone(),
                        attacker_class: rules.units[&attacker.kind].class,
                        victim_kind,
                        victim_class,
                        victim_barbarian: game
                            .players
                            .get(owner)
                            .is_some_and(|p| p.kind == PlayerKind::Barbarian),
                    },
                );
                let victim = game.units.get(t).unwrap().clone();
                crate::religion::on_military_kill(rules, game, &attacker, &victim);
                crate::tactics::on_kill(rules, game, id, &victim);
                emit_game_event(
                    game,
                    GameEvent::UnitKilled {
                        actor: attacker.owner,
                        attacker: Some(id),
                        victim_owner: victim.owner,
                        victim_kind: victim.kind.clone(),
                        victim_strength: defeated_strength,
                        plot: victim.plot,
                    },
                );
                remove_unit(game, t);
                won = true;
            }
        }
        AttackTarget::City(c) => {
            let already_zero = game.cities.get(c).unwrap().hp <= 0;
            let bypass = crate::tactics::bypasses_walls(rules, game, id, c);
            let wall_percent = crate::tactics::siege_wall_multiplier(rules, game, id, c);
            let city = game.cities.get_mut(c).unwrap();
            let absorbed = if bypass {
                0
            } else {
                (damage * wall_percent / 100).max(1).min(city.walls)
            };
            let hp_damage = if city.walls > 0 && !bypass {
                (damage * 15 / 100).max(1)
            } else {
                damage
            };
            city.walls -= absorbed;
            city.hp = (city.hp - hp_damage).max(if ranged { 1 } else { 0 });
            let reduced_to_zero = city.hp == 0;
            let xp = crate::tactics::experience_gain(
                rules,
                game,
                id,
                crate::tactics::Experience::CityAttack {
                    reduced_to_zero,
                    already_zero,
                },
            );
            let unit = game.units.get_mut(id).unwrap();
            unit.experience = unit.experience.saturating_add(xp);
            if reduced_to_zero && game.units.get(id).unwrap().hp > 0 {
                let barbarian = game
                    .players
                    .get(attacker.owner)
                    .is_some_and(|p| p.kind == PlayerKind::Barbarian);
                if barbarian {
                    if !game.cities.get(c).unwrap().capital {
                        super::capture::raze(rules, game, c).expect("non-capital city");
                        won = true;
                        events.push(format!("Barbarians razed city {}", c.0));
                    }
                } else {
                    super::transfer_city(game, c, attacker.owner).expect("combat owners validated");
                    let city = game.cities.get_mut(c).unwrap();
                    city.hp = 100;
                    city.population = city.population.saturating_sub(1).max(1);
                    city.occupied = true;
                    if game
                        .players
                        .get(attacker.owner)
                        .is_some_and(|p| p.kind == PlayerKind::Major)
                    {
                        game.systems.pending_captures.insert(
                            c,
                            crate::systems::PendingCapture {
                                captor: attacker.owner,
                                previous_owner: owner,
                            },
                        );
                    }
                    assign_citizens(rules, game, c);
                    normalize_followers(game, c);
                    won = true;
                    crate::congress::city_captured(game, c, owner, attacker.owner);
                    emit_game_event(
                        game,
                        GameEvent::CityCaptured {
                            actor: attacker.owner,
                            city: c,
                            previous_owner: owner,
                        },
                    );
                    events.push(format!("Captured city {}", c.0));
                }
            }
        }
    }
    if game.units.get(id).unwrap().hp <= 0 {
        remove_unit(game, id);
    } else if won && !ranged {
        game.units.get_mut(id).unwrap().plot = plot;
        events.extend(crate::tactics::on_unit_enter(rules, game, id));
    }
    // Capturing the final city eliminates the defender and removes its remaining armies.
    if game
        .players
        .get(owner)
        .is_some_and(|p| p.kind == PlayerKind::Major && p.cities.is_empty())
        && matches!(target, AttackTarget::City(_))
    {
        let units = game.players.get(owner).unwrap().units.clone();
        for u in units {
            remove_unit(game, u);
        }
        game.players.get_mut(owner).unwrap().alive = false;
    }
    events.push(format!("Attack dealt {damage}; retaliation {retaliation}"));
}
pub(super) fn assign_citizens(rules: &Ruleset, game: &mut Game, city: CityId) {
    crate::city_economy::assign_citizens(rules, game, city);
}
pub(super) fn complete_production(
    rules: &Ruleset,
    game: &mut Game,
    city: CityId,
    item: Production,
    source: ProductionSource,
    events: &mut Vec<String>,
) {
    let c = game.cities.get(city).unwrap();
    let actor = c.owner;
    let completed_item = item.clone();
    match item {
        Production::Repair(target) => {
            crate::tactics::complete_repair(game, target);
            events.push(format!("City {} completed repair", city.0));
        }
        Production::Unit(k) => {
            if rules.units[&k].can_found
                && crate::diplomacy::settler_consumes_population(game, city)
            {
                game.cities.get_mut(city).unwrap().population = game
                    .cities
                    .get(city)
                    .unwrap()
                    .population
                    .saturating_sub(1)
                    .max(1);
                assign_citizens(rules, game, city);
                normalize_followers(game, city);
            }
            let spawn =
                query::deployment_plot(rules, game, city, &k).expect("production spawn preflight");
            let _unit = spawn_unit_with_origin(rules, game, actor, &k, spawn, Some(city), source);
            events.push(format!("City {} completed {k}", city.0));
        }
        Production::Building(k) => {
            let d = &rules.buildings[&k];
            let district = game
                .cities
                .get(city)
                .unwrap()
                .districts
                .iter()
                .copied()
                .find(|id| {
                    game.districts.get(*id).is_some_and(|d2| {
                        civilization::is_kind(rules, ContentKind::District, &d2.kind, &d.district)
                    })
                })
                .unwrap();
            game.districts
                .get_mut(district)
                .unwrap()
                .buildings
                .insert(k.clone());
            game.cities.get_mut(city).unwrap().walls += d.defense;
            crate::religion::building_completed(game, city, &k);
            events.push(format!("City {} completed {k}", city.0));
        }
        Production::District { kind, plot } => {
            let construction_cost = query::production_cost_in_city(
                rules,
                game,
                city,
                &Production::District {
                    kind: kind.clone(),
                    plot,
                },
            )
            .expect("district cost exists");
            let id = game.districts.insert(District {
                construction_cost,
                city,
                kind: kind.clone(),
                plot,
                ..District::default()
            });
            game.cities.get_mut(city).unwrap().districts.push(id);
            crate::religion::district_completed(game, city, id);
            let preserve_feature = crate::civilization::traits::has(
                rules,
                game.players.get(actor).unwrap(),
                crate::civilization::traits::Trait::NineDragonRiverDelta,
            );
            let p = game.board.get_mut(plot).unwrap();
            p.district = Some(id);
            if !preserve_feature {
                p.feature = None;
            }
            p.improvement = None;
            events.push(format!("Completed {kind}"));
        }
        Production::Wonder { kind, plot } => {
            game.world.wonders.insert(kind.clone(), city);
            crate::religion::wonder_completed(rules, game, city, &kind);
            let tile = game.board.get_mut(plot).unwrap();
            tile.wonder = Some(kind.clone());
            tile.improvement = None;
            tile.feature = None;
            let req = &rules.wonders[&kind].requirements;
            let era = req
                .technology
                .as_ref()
                .and_then(|k| rules.technologies.get(k))
                .map(|d| d.era)
                .into_iter()
                .chain(
                    req.civic
                        .as_ref()
                        .and_then(|k| rules.civics.get(k))
                        .map(|d| d.era),
                )
                .max()
                .unwrap_or(crate::model::Era::Ancient);
            research_boosts::record(game, actor, BoostEvent::WonderCompleted { era });
            events.push(format!("Completed wonder {kind}"));
        }
        Production::Project(k) => {
            let history = match k.as_str() {
                "launch_earth_satellite" => Some(Historical::SatelliteLaunched),
                "launch_moon_landing" => Some(Historical::MoonLanding),
                "launch_mars_colony" => Some(Historical::MarsColony),
                _ => None,
            };
            if let Some(h) = history {
                research_boosts::record(game, actor, BoostEvent::Occurred(h));
            }
            crate::air::on_project_completed(game, actor, &k);
            if k == "create_product" {
                crate::culture::product_project_completed(game, city);
            }
            *game
                .cities
                .get_mut(city)
                .unwrap()
                .completed_projects
                .entry(k.clone())
                .or_default() += 1;
            let d = &rules.projects[&k];
            let p = game.players.get_mut(actor).unwrap();
            p.gold += d.completion_yields.gold;
            p.faith += d.completion_yields.faith;
            p.science_progress += d.completion_yields.science;
            p.culture_progress += d.completion_yields.culture;
            if let Some(class) = &d.great_person_class {
                *p.great_people_points.entry(class.clone()).or_default() += d.great_person_points;
            }
            let c = game.cities.get_mut(city).unwrap();
            c.food += d.completion_yields.food;
            c.production_progress += d.completion_yields.production;
            events.extend(crate::systems::project_completed(
                rules, game, actor, city, &k,
            ));
            events.push(format!("Completed project {k}"));
        }
    }
    emit_game_event(
        game,
        GameEvent::ProductionCompleted {
            actor,
            city,
            item: completed_item,
            source,
        },
    );
}
pub(super) fn legal_commands(rules: &Ruleset, game: &Game, actor: PlayerId) -> Vec<Command> {
    if game.phase == Phase::Finished {
        return vec![];
    }
    let Some(p) = game.players.get(actor) else {
        return vec![];
    };
    let mut candidates = Vec::new();
    for unit in &p.units {
        let Some(u) = game.units.get(*unit) else {
            continue;
        };
        for to in game.board.neighbors(u.plot) {
            candidates.push(Command::MoveUnit { unit: *unit, to });
        }
        let range = rules.units.get(&u.kind).map_or(1, |d| {
            if d.ranged.max(d.bombard) > 0 {
                query::unit_stats(rules, game, *unit).unwrap().range
            } else {
                1
            }
        });
        for (id, t) in game.units.iter() {
            if t.owner != actor
                && query::at_war(game, actor, t.owner)
                && p.visible.contains(&t.plot)
                && game
                    .board
                    .distance(u.plot, t.plot)
                    .is_some_and(|d| d <= range)
            {
                candidates.push(Command::Attack {
                    attacker: *unit,
                    target: AttackTarget::Unit(id),
                });
            }
        }
        for (id, c) in game.cities.iter() {
            if c.owner != actor
                && query::at_war(game, actor, c.owner)
                && p.visible.contains(&c.plot)
                && game
                    .board
                    .distance(u.plot, c.plot)
                    .is_some_and(|d| d <= range)
            {
                candidates.push(Command::Attack {
                    attacker: *unit,
                    target: AttackTarget::City(id),
                });
            }
        }
        candidates.extend([
            Command::FoundCity {
                settler: *unit,
                name: format!("{} {}", p.name, p.cities.len() + 1),
            },
            Command::SkipUnit { unit: *unit },
            Command::FortifyUnit { unit: *unit },
            Command::PromoteUnit { unit: *unit },
            Command::UpgradeUnit { unit: *unit },
            Command::RepairTile { builder: *unit },
            Command::RemoveFeature { builder: *unit },
        ]);
        for improvement in rules.improvements.keys() {
            candidates.push(Command::ImproveTile {
                builder: *unit,
                improvement: improvement.clone(),
            });
        }
    }
    for city in &p.cities {
        let Some(c) = game.cities.get(*city) else {
            continue;
        };
        let mut production: Vec<_> = rules
            .units
            .keys()
            .cloned()
            .map(Production::Unit)
            .chain(rules.buildings.keys().cloned().map(Production::Building))
            .chain(rules.projects.keys().cloned().map(Production::Project))
            .collect();
        for plot in &c.territory {
            for kind in rules.districts.keys() {
                production.push(Production::District {
                    kind: kind.clone(),
                    plot: *plot,
                });
            }
            for kind in rules.wonders.keys() {
                production.push(Production::Wonder {
                    kind: kind.clone(),
                    plot: *plot,
                });
            }
        }
        production.extend(
            crate::tactics::repair_candidates(game, *city)
                .into_iter()
                .map(Production::Repair),
        );
        for item in production {
            candidates.push(Command::SetProduction {
                city: *city,
                production: item.clone(),
            });
            for currency in [Currency::Gold, Currency::Faith] {
                candidates.push(Command::Purchase {
                    city: *city,
                    item: item.clone(),
                    currency,
                });
            }
        }
        for focus in [
            CitizenFocus::Balanced,
            CitizenFocus::Food,
            CitizenFocus::Production,
            CitizenFocus::Gold,
            CitizenFocus::Science,
            CitizenFocus::Culture,
            CitizenFocus::Faith,
        ] {
            candidates.push(Command::SetCitizenFocus { city: *city, focus });
        }
    }
    for technology in rules.technologies.keys() {
        candidates.push(Command::ChooseResearch {
            technology: technology.clone(),
        });
    }
    for civic in rules.civics.keys() {
        candidates.push(Command::ChooseCivic {
            civic: civic.clone(),
        });
    }
    for government in rules.governments.keys() {
        candidates.push(Command::SetGovernment {
            government: government.clone(),
        });
    }
    for key in rules.policies.keys() {
        let mut policies = p.policies.iter().cloned().collect::<Vec<_>>();
        if let Some(i) = policies.iter().position(|k| k == key) {
            policies.remove(i);
        } else {
            policies.push(key.clone());
        }
        candidates.push(Command::SetPolicies { policies });
    }
    candidates.extend(
        crate::systems::legal_commands(rules, game, actor)
            .into_iter()
            .map(Command::System),
    );
    candidates.push(Command::EndTurn);
    candidates
        .into_iter()
        .filter(|cmd| validate(rules, game, actor, cmd).is_ok())
        .collect()
}

pub(super) fn normalize_followers(game: &mut Game, city: CityId) {
    let old = game
        .systems
        .religion
        .population
        .get(&city)
        .copied()
        .unwrap_or_else(|| game.cities.get(city).unwrap().population);
    crate::religion::on_population_changed(game, city, old);
}
