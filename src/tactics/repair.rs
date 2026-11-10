//! City production repairs; builders cannot repair district structures.
use super::*;
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RepairTarget {
    District(DistrictId),
    Building {
        district: DistrictId,
        building: String,
    },
}
impl RepairTarget {
    pub fn district(&self) -> DistrictId {
        match self {
            Self::District(id) | Self::Building { district: id, .. } => *id,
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
    let d = game
        .districts
        .get(target.district())
        .filter(|d| d.city == city)
        .ok_or("repair target belongs to another city")?;
    if !crate::production::district_completed(d) {
        return Err("unfinished district cannot be repaired".into());
    }
    if !c.districts.contains(&target.district()) {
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
        RepairTarget::Building { district, building } => {
            let def = rules
                .buildings
                .get(building)
                .ok_or("unknown repair building")?;
            if d.pillaged {
                return Err("repair district before its buildings".into());
            }
            if !game
                .systems
                .tactics
                .pillaged_buildings
                .get(district)
                .is_some_and(|b| b.contains(building))
            {
                return Err("building is intact or not present".into());
            }
            if def
                .prerequisite_building
                .as_ref()
                .is_some_and(|k| !d.buildings.contains(k))
                || !def.prerequisite_building_any.is_empty()
                    && !def
                        .prerequisite_building_any
                        .iter()
                        .any(|k| d.buildings.contains(k))
            {
                return Err("repair prerequisite building first".into());
            }
            Ok(())
        }
    }
}
/// Costs use hundredths production and ceil to a hundredth, with a minimum of 1.
pub fn repair_cost(
    rules: &Ruleset,
    game: &Game,
    city: CityId,
    target: &RepairTarget,
) -> Option<i32> {
    validate_repair(rules, game, city, target).ok()?;
    let original = match target {
        RepairTarget::Building { building, .. } => rules.buildings.get(building)?.cost,
        RepairTarget::District(id) => {
            let d = game.districts.get(*id)?;
            if d.construction_cost > 0 {
                d.construction_cost
            } else {
                crate::query::production_cost_in_city(
                    rules,
                    game,
                    city,
                    &Production::District {
                        kind: d.kind.clone(),
                        plot: d.plot,
                    },
                )?
            }
        }
    };
    Some(original.saturating_add(3).saturating_div(4).max(1))
}
pub fn repair_candidates(game: &Game, city: CityId) -> Vec<RepairTarget> {
    let Some(c) = game.cities.get(city) else {
        return vec![];
    };
    let mut out = vec![];
    for id in &c.districts {
        if game.districts.get(*id).is_some_and(|d| d.pillaged) {
            out.push(RepairTarget::District(*id));
        }
        if let Some(buildings) = game.systems.tactics.pillaged_buildings.get(id) {
            out.extend(buildings.iter().map(|building| RepairTarget::Building {
                district: *id,
                building: building.clone(),
            }));
        }
    }
    out
}
/// The production engine validates the target before completing this transition.
pub fn complete_repair(game: &mut Game, target: RepairTarget) {
    match target {
        RepairTarget::District(id) => {
            game.districts
                .get_mut(id)
                .expect("validated repair district")
                .pillaged = false
        }
        RepairTarget::Building { district, building } => {
            let city = game
                .districts
                .get(district)
                .expect("validated repair district")
                .city;
            let repaired = building.clone();
            game.systems
                .tactics
                .pillaged_buildings
                .get_mut(&district)
                .expect("validated pillage state")
                .remove(&building);
            game.districts
                .get_mut(district)
                .expect("validated repair district")
                .buildings
                .insert(building);
            crate::religion::building_repaired(game, city, &repaired);
        }
    }
}
