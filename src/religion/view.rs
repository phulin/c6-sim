use super::*;
/// Complete own-city religious facts; none are inferred from hidden occupancy.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CityReligionFacts {
    pub holy_site: bool,
    pub founding_sites: BTreeSet<PlotId>,
    pub active_buildings: BTreeSet<String>,
    pub prices: BTreeMap<String, Option<i32>>,
    pub warrior_monks: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Observation {
    pub faith: i32,
    pub purchase_counts: BTreeMap<String, u32>,
    pub extra_promotions: BTreeMap<UnitId, u32>,
    pub secular_pressure: BTreeMap<CityId, i32>,
    pub inquisitions: BTreeSet<ReligionId>,
    pub promotion_cycle: BTreeSet<String>,
    pub worship_construction_era: BTreeMap<CityId, Era>,
    pub surviving_dar_e_mehr: BTreeSet<CityId>,
    pub pending_unit_grants: Vec<PendingReligiousUnit>,
    pub pantheon: Option<String>,
    pub founded_religion: Option<ReligionId>,
    /// Beliefs and founders are public; undiscovered holy-city locations are redacted.
    pub religions: Vec<(ReligionId, Religion)>,
    pub city_majorities: BTreeMap<CityId, Option<ReligionId>>,
    pub own_pressure: BTreeMap<CityId, BTreeMap<ReligionId, i32>>,
    pub pending_promotions: BTreeMap<UnitId, Vec<String>>,
    pub religion_limit: usize,
    pub may_found_religion: bool,
    pub available_beliefs: Vec<String>,
    pub cities: BTreeMap<CityId, CityReligionFacts>,
    pub allied_players: BTreeSet<PlayerId>,
    pub religious_allies: BTreeSet<PlayerId>,
    /// Public World Religion resolutions permitting condemnation without war.
    pub peace_condemn_religions: BTreeSet<ReligionId>,
    /// Public, currently visible city centers/defensive districts that bar entry.
    pub visible_sanctuaries: BTreeSet<PlotId>,
}
pub fn observe(rules: &Ruleset, game: &Game, actor: PlayerId) -> Option<Observation> {
    let p = game.players.get(actor)?;
    let religions = game
        .world
        .religions
        .iter()
        .map(|(id, r)| {
            let mut r = r.clone();
            if r.holy_city.is_some_and(|c| {
                game.cities
                    .get(c)
                    .is_none_or(|c| c.owner != actor && !p.visible.contains(&c.plot))
            }) {
                r.holy_city = None;
            }
            (id, r)
        })
        .collect();
    Some(Observation {
        faith: p.faith,
        surviving_dar_e_mehr: game
            .systems
            .religion
            .surviving_dar_e_mehr
            .iter()
            .copied()
            .filter(|c| game.cities.get(*c).is_some_and(|c| c.owner == actor))
            .collect(),
        pending_unit_grants: game
            .systems
            .religion
            .pending_unit_grants
            .iter()
            .filter(|r| r.owner == actor)
            .cloned()
            .collect(),
        extra_promotions: game
            .systems
            .religion
            .extra_promotions
            .iter()
            .filter(|(id, _)| game.units.get(**id).is_some_and(|u| u.owner == actor))
            .map(|(&id, &n)| (id, n))
            .collect(),
        purchase_counts: game
            .systems
            .religion
            .purchase_counts
            .get(&actor)
            .cloned()
            .unwrap_or_default(),
        secular_pressure: game
            .systems
            .religion
            .secular_pressure
            .iter()
            .filter(|(id, _)| game.cities.get(**id).is_some_and(|c| c.owner == actor))
            .map(|(&id, &v)| (id, v))
            .collect(),
        inquisitions: game
            .systems
            .religion
            .inquisitions
            .iter()
            .copied()
            .filter(|r| {
                p.religion == Some(*r)
                    || game
                        .cities
                        .iter()
                        .any(|(_, c)| c.owner == actor && majority(c) == Some(*r))
            })
            .collect(),
        promotion_cycle: game
            .systems
            .religion
            .promotion_cycle
            .get(&actor)
            .cloned()
            .unwrap_or_default(),
        worship_construction_era: game
            .systems
            .religion
            .dar_e_mehr_since
            .iter()
            .filter(|(id, _)| game.cities.get(**id).is_some_and(|c| c.owner == actor))
            .map(|(&id, &v)| (id, v))
            .collect(),
        pantheon: p.pantheon.clone(),
        founded_religion: p.religion,
        religions,
        city_majorities: game
            .cities
            .iter()
            .filter(|(_, c)| c.owner == actor || p.visible.contains(&c.plot))
            .map(|(id, c)| (id, majority(c)))
            .collect(),
        own_pressure: game
            .cities
            .iter()
            .filter(|(_, c)| c.owner == actor)
            .map(|(id, c)| (id, c.religious_pressure.clone()))
            .collect(),
        pending_promotions: game
            .systems
            .religion
            .promotion_choices
            .iter()
            .filter(|(id, _)| game.units.get(**id).is_some_and(|u| u.owner == actor))
            .map(|(&id, _)| (id, super::promotion_choices(game, id)))
            .collect(),
        religion_limit: super::religion_limit(game),
        may_found_religion: crate::civilization::complete::can_found_religion(rules, game, actor),
        available_beliefs: beliefs()
            .into_iter()
            .filter(|b| available(rules, game, b.key, b.category))
            .map(|b| b.key.into())
            .collect(),
        cities: game
            .cities
            .iter()
            .filter(|(_, c)| c.owner == actor)
            .map(|(id, c)| {
                let mut founding_sites: BTreeSet<_> = c
                    .districts
                    .iter()
                    .filter_map(|d| game.districts.get(*d))
                    .filter(|d| {
                        crate::production::district_operational(d)
                            && district_is(rules, &d.kind, "holy_site")
                    })
                    .map(|d| d.plot)
                    .collect();
                for &u in &p.units {
                    if let Some(unit) = game.units.get(u)
                        && wonder_founding_site(rules, game, id, unit.plot)
                    {
                        founding_sites.insert(unit.plot);
                    }
                }
                let active_buildings = ["shrine", "temple"]
                    .into_iter()
                    .chain(
                        beliefs()
                            .into_iter()
                            .filter(|b| b.category == Category::Worship)
                            .map(|b| b.key),
                    )
                    .filter(|key| building(rules, game, id, key))
                    .map(String::from)
                    .collect();
                let prices = PurchaseKind::ALL
                    .into_iter()
                    .map(PurchaseKind::key)
                    .map(|kind| (kind.into(), purchase_cost(rules, game, id, kind)))
                    .collect();
                (
                    id,
                    CityReligionFacts {
                        holy_site: holy_site(rules, game, id),
                        founding_sites,
                        active_buildings,
                        prices,
                        warrior_monks: follower_belief_active(rules, game, id, "warrior_monks"),
                    },
                )
            })
            .collect(),
        allied_players: game
            .players
            .ids()
            .filter(|&other| {
                other != actor
                    && game
                        .diplomacy
                        .relation(actor, other)
                        .is_some_and(|r| r.alliance)
            })
            .collect(),
        religious_allies: game
            .players
            .ids()
            .filter(|&other| {
                other != actor
                    && crate::diplomacy::alliance_no_religious_pressure(game, actor, other)
            })
            .collect(),
        peace_condemn_religions: game
            .world
            .religions
            .iter()
            .filter(|(id, _)| crate::congress::can_condemn_at_peace(game, actor, *id))
            .map(|(id, _)| id)
            .collect(),
        visible_sanctuaries: p
            .visible
            .iter()
            .copied()
            .filter(|&plot| {
                game.board
                    .get(plot)
                    .is_some_and(|tile| theological_sanctuary(rules, game, actor, tile))
            })
            .collect(),
    })
}

pub(super) fn command_family(command: Command, conditional: bool) -> crate::action_space::Family {
    use crate::action_space::{ActionFamily, Availability, Family};
    let availability = if conditional {
        let reason = match command {
            Command::Purchase { .. } => {
                "Deployment depends on unseen terrain, ownership or occupancy"
            }
            _ => "Requires undiscovered occupancy, ownership, or foreign religious identity",
        };
        Availability::Conditional {
            reason: reason.into(),
        }
    } else {
        Availability::Known
    };
    Family {
        availability,
        resolves: Vec::new(),
        choices: ActionFamily::Religion(vec![command]),
    }
}

pub(super) fn founding_family(
    prophet: UnitId,
    cities: Vec<CityId>,
    additional_beliefs: Vec<String>,
    followers: Vec<String>,
    excluded: Vec<String>,
) -> crate::action_space::Family {
    use crate::action_space::{
        ActionFamily, Availability, Family, NameConstraint, ReligionFoundingOptions,
    };
    let mut suggested_name = "Religion".to_string();
    let mut suffix = 1;
    while excluded.contains(&suggested_name) {
        suffix += 1;
        suggested_name = format!("Religion {suffix}");
    }
    Family {
        availability: Availability::Known,
        resolves: Vec::new(),
        choices: ActionFamily::FoundReligion(ReligionFoundingOptions {
            prophet,
            cities,
            additional_beliefs,
            followers,
            name: NameConstraint {
                max_bytes: 80,
                excluded,
            },
            suggested_name,
        }),
    }
}
