//! Unique projects and their explicit identity/placement gates.
use super::*;
pub fn install_projects(r: &mut Ruleset) {
    for (key, name, process) in [
        ("lijia_food", "Lijia (Food)", ProjectProcess::Food),
        ("lijia_faith", "Lijia (Faith)", ProjectProcess::Faith),
        ("lijia_gold", "Lijia (Gold)", ProjectProcess::Gold),
    ] {
        r.projects.insert(
            key.into(),
            ProjectDef {
                name: name.into(),
                cost: 0,
                process: Some(process),
                ..Default::default()
            },
        );
    }
    for (key, name, district, cost) in [
        ("court_festival", "Court Festival", "theater_square", 65),
        ("carnival", "Carnival", "street_carnival", 65),
        ("water_carnival", "Carnival (Coastal)", "copacabana", 65),
        ("move_capital", "Move Capital", "cothon", 260),
    ] {
        r.projects.insert(
            key.into(),
            ProjectDef {
                name: name.into(),
                cost: cost * 100,
                district: Some(district.into()),
                ..Default::default()
            },
        );
    }
}
pub fn validate_project(r: &Ruleset, g: &Game, city: CityId, kind: &str) -> Result<(), String> {
    let c = g.cities.get(city).ok_or("unknown city")?;
    let p = g.players.get(c.owner).ok_or("unknown owner")?;
    let allowed = match kind {
        "lijia_food" | "lijia_faith" | "lijia_gold" => has(r, p, Trait::Yongle),
        "court_festival" => has(r, p, Trait::Magnificences),
        "carnival" | "water_carnival" => has(r, p, Trait::Amazon),
        "move_capital" => has(r, p, Trait::FounderCarthage) && p.capital != Some(city),
        _ => true,
    };
    if allowed {
        Ok(())
    } else {
        Err("project unavailable to this identity or capital".into())
    }
}
pub fn project_completed(r: &Ruleset, g: &mut Game, actor: PlayerId, city: CityId, kind: &str) {
    match kind {
        "court_festival" => {
            let copies = g
                .players
                .get(actor)
                .map(|p| {
                    p.resources
                        .iter()
                        .filter(|(key, _)| {
                            r.resources
                                .get(*key)
                                .is_some_and(|d| d.class == ResourceClass::Luxury)
                        })
                        .map(|(_, count)| count.saturating_sub(1))
                        .sum::<i32>()
                })
                .unwrap_or(0);
            let amount = copies.saturating_mul(5000);
            reward(
                r,
                g,
                actor,
                Yields {
                    culture: amount,
                    ..Yields::ZERO
                },
            );
            let targets: Vec<_> = g
                .players
                .iter()
                .filter(|(id, p)| *id != actor && p.kind == PlayerKind::Major && p.alive)
                .map(|(id, _)| id)
                .collect();
            for target in targets {
                crate::culture::accrue_tourism(g, actor, target, i64::from(amount));
            }
        }
        "carnival" | "water_carnival" => {
            let cost = r.projects[kind].cost;
            let p = g.players.get_mut(actor).unwrap();
            for class in [
                Class::Engineer,
                Class::Merchant,
                Class::Writer,
                Class::Artist,
                Class::Musician,
            ] {
                *p.great_people_points.entry(class.key().into()).or_default() += cost / 5;
            }
        }
        "move_capital" => {
            let old = g.players.get(actor).and_then(|p| p.capital);
            if let Some(old) = old {
                for id in g.cities.get(old).unwrap().districts.clone() {
                    if let Some(d) = g.districts.get_mut(id) {
                        d.buildings.remove("palace");
                    }
                }
                g.cities.get_mut(old).unwrap().capital = false;
            }
            g.players.get_mut(actor).unwrap().capital = Some(city);
            g.cities.get_mut(city).unwrap().capital = true;
            if let Some(id) = g
                .cities
                .get(city)
                .unwrap()
                .districts
                .iter()
                .copied()
                .find(|id| {
                    g.districts
                        .get(*id)
                        .is_some_and(|d| d.kind == "city_center")
                })
            {
                g.districts
                    .get_mut(id)
                    .unwrap()
                    .buildings
                    .insert("palace".into());
            }
        }
        _ => {}
    }
}
