//! City production repairs; builders cannot repair district structures.
use super::*;
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RepairTarget {
    District(DistrictId),
    Building {
        district: DistrictId,
        building: String,
    },
    Wonder(PlotId),
}
impl RepairTarget {
    pub fn district(&self) -> Option<DistrictId> {
        match self {
            Self::District(id) | Self::Building { district: id, .. } => Some(*id),
            Self::Wonder(_) => None,
        }
    }
}
pub fn validate_repair(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    target: &RepairTarget,
) -> Result<(), String> {
    let c = game.cities.get(city).ok_or("missing repair city")?;
    if let RepairTarget::Wonder(plot) = target {
        let kind = crate::production::pillaged_wonder_at(game, city, *plot)
            .ok_or("pillaged Wonder does not belong to repair city")?;
        let definition = rules
            .wonders
            .get(kind.as_str())
            .ok_or("unknown repair Wonder")?;
        if rules.id == crate::content::STOCK_RULESET_ID {
            let owner = game
                .players
                .get(c.owner)
                .ok_or("missing repair city owner")?;
            if !crate::query::research_requirements_met(owner, &definition.requirements) {
                return Err("repair prerequisites unmet".into());
            }
            let prerequisites = stock_wonder_building_prerequisites(kind.as_str());
            if !prerequisites.is_empty()
                && !c.districts.iter().any(|id| {
                    game.districts.get(*id).is_some_and(|district| {
                        crate::production::district_completed(district)
                            && district.buildings.unpillaged().any(|actual| {
                                prerequisites.iter().any(|required| {
                                    crate::civilization::is_kind(
                                        rules,
                                        crate::civilization::ContentKind::Building,
                                        actual,
                                        required,
                                    )
                                })
                            })
                    })
                })
            {
                return Err("repair prerequisite building first".into());
            }
            if crate::environment::flood_at(game, *plot) {
                return Err("Wonder repair plot is flooded".into());
            }
        }
        return Ok(());
    }
    let id = target.district().unwrap();
    let d = game
        .districts
        .get(id)
        .filter(|d| d.city == city)
        .ok_or("repair target belongs to another city")?;
    if !crate::production::district_completed(d) {
        return Err("unfinished district cannot be repaired".into());
    }
    if !c.districts.contains(&id) {
        return Err("district not owned by repair city".into());
    }
    match target {
        RepairTarget::District(_) => {
            if d.pillaged {
                Ok(())
            } else {
                Err("district is intact".into())
            }
        }
        RepairTarget::Building { building, .. } => {
            if building == "palace" {
                return Err("the Palace cannot be repaired manually".into());
            }
            let def = rules
                .buildings
                .get(building)
                .ok_or("unknown repair building")?;
            if d.pillaged {
                return Err("repair district before its buildings".into());
            }
            if !d.buildings.is_pillaged(building) {
                return Err("building is intact or not present".into());
            }
            if !repair_building_prerequisites_met(rules, &d.buildings, def) {
                return Err("repair prerequisite building first".into());
            }
            Ok(())
        }
        RepairTarget::Wonder(_) => unreachable!("handled Wonder repair"),
    }
}

fn stock_wonder_building_prerequisites(wonder: &str) -> &'static [&'static str] {
    match wonder {
        "big_ben" => &["bank"],
        "colosseum" => &["arena"],
        "estadio_do_maracana" => &["stadium"],
        "great_library" => &["library"],
        "great_lighthouse" => &["lighthouse"],
        "great_zimbabwe" => &["market"],
        "mahabodhi_temple" => &["temple"],
        "oxford_university" | "university_of_sankore" => &["university"],
        "ruhr_valley" => &["factory"],
        "terracotta_army" => &["barracks", "stable"],
        _ => &[],
    }
}
/// Production owed after damage, in hundredths, before any later repair work.
pub fn repair_cost(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    target: &RepairTarget,
) -> Option<i32> {
    validate_repair(rules, game, city, target).ok()?;
    let original = match target {
        RepairTarget::Building { district, building }
            if rules.id == crate::content::STOCK_RULESET_ID =>
        {
            let full = stock_building_cost(rules, game, city, building)?;
            let baseline = game
                .districts
                .get(*district)?
                .buildings
                .repair_baseline(building)
                .map_or(initial_repair_progress(full), u64::from);
            return Some(hundredths(full.saturating_sub(baseline)));
        }
        RepairTarget::Building { building, .. } => rules.buildings.get(building)?.cost,
        RepairTarget::District(id) => {
            let d = game.districts.get(*id)?;
            if d.construction_cost > 0 {
                d.construction_cost
            } else {
                crate::city_economy::district_cost(rules, game, city, d.kind)?
            }
        }
        RepairTarget::Wonder(plot) => {
            let kind = crate::production::pillaged_wonder_at(game, city, *plot)?;
            let cost = rules.wonders.get(kind.as_str())?.cost;
            // Installed Wonders are pillaged by weapons of mass destruction.
            return if rules.id == crate::content::STOCK_RULESET_ID {
                Some(hundredths(stock_cost(game, whole_cost(cost)?)))
            } else {
                Some(cost)
            };
        }
    };
    Some(original.saturating_add(3).saturating_div(4).max(1))
}

pub(crate) fn repair_building_prerequisites_met(
    rules: &Ruleset,
    buildings: &BuildingInventory,
    definition: &crate::rules::BuildingDef,
) -> bool {
    let present = |key: &String| {
        if rules.id == crate::content::STOCK_RULESET_ID {
            buildings.unpillaged().any(|actual| {
                crate::civilization::is_kind(
                    rules,
                    crate::civilization::ContentKind::Building,
                    actual,
                    key,
                )
            })
        } else {
            buildings.is_unpillaged(key)
        }
    };
    definition
        .prerequisite_building
        .as_ref()
        .is_none_or(present)
        && (definition.prerequisite_building_any.is_empty()
            || definition.prerequisite_building_any.iter().any(present))
}

fn whole_cost(cost: i32) -> Option<u64> {
    u64::try_from(cost).ok().map(|cost| cost / 100)
}

fn hundredths(whole: u64) -> i32 {
    (whole.min(i32::MAX as u64 / 100) * 100) as i32
}

fn initial_repair_progress(full: u64) -> u64 {
    full * 75 / 100
}

fn stock_cost(game: &Game, base: u64) -> u64 {
    use crate::setup::StartEra::*;

    let whole = base.saturating_mul(u64::from(crate::environment::speed_percent(game))) / 100;
    let production_rate = match game.world.start_era {
        Ancient | Classical => 0,
        Medieval | Renaissance => 10,
        Industrial | Modern => 20,
        Atomic | Information => 30,
    };
    let retained = (100 - production_rate) * 256 / 100;
    whole.saturating_mul(retained) / 256
}

fn stock_building_cost(rules: &Ruleset, game: &Game, city: CityId, building: &str) -> Option<u64> {
    let whole = if building == "flood_barrier" {
        crate::environment::stock_flood_barrier_base_price(game, city)
    } else {
        whole_cost(rules.buildings.get(building)?.cost)?
    };
    Some(stock_cost(game, whole))
}

pub(crate) fn pillage_building(rules: &Ruleset, game: &mut Game, id: DistrictId, building: &str) {
    let Some(district) = game.districts.get(id) else {
        return;
    };
    if !district.buildings.is_unpillaged(building) {
        return;
    }
    // All other ordinary Building prices are stable over a match.
    let baseline = (building == "flood_barrier" && rules.id == crate::content::STOCK_RULESET_ID)
        .then(|| stock_building_cost(rules, game, district.city, building))
        .flatten()
        .map(|full| initial_repair_progress(full).min(u64::from(u32::MAX)) as u32);
    let buildings = &mut game.districts.get_mut(id).unwrap().buildings;
    if let Some(baseline) = baseline {
        buildings.set_repair_baseline(building, baseline);
    } else {
        buildings.set_pillaged(building, true);
    }
}
pub fn repair_candidates(game: &Game, city: CityId) -> Vec<RepairTarget> {
    let Some(c) = game.cities.get(city) else {
        return vec![];
    };
    let mut out = vec![];
    for id in &c.districts {
        let Some(d) = game.districts.get(*id) else {
            continue;
        };
        if d.pillaged {
            out.push(RepairTarget::District(*id));
        }
        out.extend(
            d.buildings
                .pillaged()
                .filter(|building| building.as_str() != "palace")
                .map(|building| RepairTarget::Building {
                    district: *id,
                    building: building.clone(),
                }),
        );
    }
    out.extend(crate::production::pillaged_wonder_plots(game, city).map(RepairTarget::Wonder));
    out
}
/// The production engine validates the target before completing this transition.
pub fn complete_repair(rules: &Ruleset, game: &mut Game, target: RepairTarget) {
    match target {
        RepairTarget::District(id) => {
            let district = game
                .districts
                .get_mut(id)
                .expect("validated repair district");
            district.set_pillaged(false);
            let plot = district.plot;
            crate::air::clear_fallout(game, plot);
        }
        RepairTarget::Building { district, building } => {
            let d = game
                .districts
                .get_mut(district)
                .expect("validated repair district");
            d.buildings.set_pillaged(&building, false);
            let city = d.city;
            crate::religion::building_repaired(game, city, &building);
        }
        RepairTarget::Wonder(plot) => crate::production::repair_wonder(rules, game, plot),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flood_barrier_keeps_damage_time_baseline_after_sea_level_changes() {
        let rules = Ruleset::stock();
        let mut game = crate::setup::new_game(
            &rules,
            crate::setup::GameConfig {
                major_players: 2,
                city_states: 0,
                barbarians: false,
                ..Default::default()
            },
        )
        .unwrap();
        let owner = game.active_player;
        let city_plot = PlotId(0);
        let lowlands = game.board.neighbors(city_plot);
        let city = game.cities.insert(City {
            owner,
            plot: city_plot,
            territory: [city_plot, lowlands[0], lowlands[1]].into(),
            ..Default::default()
        });
        let district = game.districts.insert(District {
            city,
            plot: city_plot,
            kind: DistrictKind::CityCenter,
            buildings: ["flood_barrier".to_owned()].into(),
            ..Default::default()
        });
        game.cities.get_mut(city).unwrap().districts.push(district);
        game.systems.environment.hazards.remove(&city_plot);
        for (i, plot) in lowlands.into_iter().take(2).enumerate() {
            game.board.get_mut(plot).unwrap().owner = Some(owner);
            let hazard = game.systems.environment.hazards.entry(plot).or_default();
            hazard.lowland = Some(1);
            hazard.flooded = true;
            hazard.submerged = i == 0;
        }
        let barrier = RepairTarget::Building {
            district,
            building: "flood_barrier".into(),
        };
        pillage_building(&rules, &mut game, district, "flood_barrier");
        assert_eq!(repair_cost(&rules, &game, city, &barrier), Some(4_000));
        game.systems.environment.climate_phase = 2;
        pillage_building(&rules, &mut game, district, "flood_barrier");
        assert_eq!(repair_cost(&rules, &game, city, &barrier), Some(36_000));

        let snapshot = serde_json::to_string(&game).unwrap();
        let mut loaded: Game = serde_json::from_str(&snapshot).unwrap();
        assert_eq!(repair_cost(&rules, &loaded, city, &barrier), Some(36_000));
        complete_repair(&rules, &mut loaded, barrier.clone());
        assert_eq!(repair_cost(&rules, &loaded, city, &barrier), None);
        pillage_building(&rules, &mut loaded, district, "flood_barrier");
        assert_eq!(repair_cost(&rules, &loaded, city, &barrier), Some(12_000));
    }
}
