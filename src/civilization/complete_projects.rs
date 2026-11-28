//! Unique projects and their explicit identity/placement gates.
use super::*;
use crate::model::DistrictKind;
pub fn install_projects(r: &mut Ruleset) {
    for (key, name, process) in [
        (ProjectKind::LijiaFood, "Lijia (Food)", ProjectProcess::Food),
        (
            ProjectKind::LijiaFaith,
            "Lijia (Faith)",
            ProjectProcess::Faith,
        ),
        (ProjectKind::LijiaGold, "Lijia (Gold)", ProjectProcess::Gold),
    ] {
        r.projects.insert(
            key,
            ProjectDef {
                name: name.into(),
                cost: 0,
                process: Some(process),
                ..Default::default()
            },
        );
    }
    for (key, name, district, cost) in [
        (
            ProjectKind::CourtFestival,
            "Court Festival",
            DistrictKind::TheaterSquare,
            65,
        ),
        (
            ProjectKind::Carnival,
            "Carnival",
            DistrictKind::StreetCarnival,
            65,
        ),
        (
            ProjectKind::WaterCarnival,
            "Carnival (Coastal)",
            DistrictKind::Copacabana,
            65,
        ),
        (
            ProjectKind::MoveCapital,
            "Move Capital",
            DistrictKind::Cothon,
            260,
        ),
    ] {
        r.projects.insert(
            key,
            ProjectDef {
                name: name.into(),
                cost: cost * 100,
                district: Some(district),
                ..Default::default()
            },
        );
    }
}
pub fn validate_project(
    r: &Ruleset,
    g: &Game,
    city: CityId,
    kind: ProjectKind,
) -> Result<(), String> {
    let c = g.cities.get(city).ok_or("unknown city")?;
    let p = g.players.get(c.owner).ok_or("unknown owner")?;
    let allowed = match kind {
        ProjectKind::LijiaFood | ProjectKind::LijiaFaith | ProjectKind::LijiaGold => {
            has(r, p, Trait::Yongle)
        }
        ProjectKind::CourtFestival => has(r, p, Trait::Magnificences),
        ProjectKind::Carnival | ProjectKind::WaterCarnival => has(r, p, Trait::Amazon),
        ProjectKind::MoveCapital => {
            has(r, p, Trait::FounderCarthage)
                && c.founder == c.owner
                && p.capital != Some(city)
                && p.capital_identity.is_some()
                && !p.cities.iter().copied().filter(|id| *id != city).any(|id| {
                    g.cities.get(id).is_some_and(|other| {
                        matches!(
                            other.production,
                            Some(Production::Project(ProjectKind::MoveCapital))
                        )
                    })
                })
        }
        _ => true,
    };
    if allowed {
        Ok(())
    } else {
        Err("project unavailable to this identity or capital".into())
    }
}
pub fn project_completed(
    r: &Ruleset,
    g: &mut Game,
    actor: PlayerId,
    _city: CityId,
    kind: ProjectKind,
) {
    match kind {
        ProjectKind::CourtFestival => {
            let copies = crate::resources::luxury_availability(r, g, actor)
                .values()
                .map(|count| count.saturating_sub(1))
                .sum::<i32>();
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
        ProjectKind::Carnival | ProjectKind::WaterCarnival => {
            let cost = r.projects[kind].cost;
            for class in [
                Class::Engineer,
                Class::Merchant,
                Class::Writer,
                Class::Artist,
                Class::Musician,
            ] {
                crate::culture::award_project_person_points(r, g, actor, class, cost / 5);
            }
        }
        _ => {}
    }
}
