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
    pub pending_wonder_units: Vec<PendingReligiousUnit>,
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
        pending_wonder_units: game
            .systems
            .religion
            .pending_wonder_units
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
                if game.world.wonders.get("stonehenge") == Some(&id) {
                    for &u in &p.units {
                        if let Some(u) = game.units.get(u)
                            && game
                                .board
                                .get(u.plot)
                                .is_some_and(|t| t.wonder.as_deref() == Some("stonehenge"))
                        {
                            founding_sites.insert(u.plot);
                        }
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
                let prices = [
                    "missionary",
                    "apostle",
                    "guru",
                    "inquisitor",
                    "warrior_monk",
                ]
                .into_iter()
                .map(|kind| (kind.into(), purchase_cost(rules, game, id, kind)))
                .collect();
                (
                    id,
                    CityReligionFacts {
                        holy_site: holy_site(rules, game, id),
                        founding_sites,
                        active_buildings,
                        prices,
                        warrior_monks: super::follower_belief_active(game, id, "warrior_monks"),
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
        visible_sanctuaries: game
            .board
            .plots
            .iter()
            .enumerate()
            .filter_map(|(i, t)| {
                let plot = PlotId(i as u32);
                if !p.visible.contains(&plot) {
                    return None;
                }
                (t.city
                    .and_then(|id| game.cities.get(id))
                    .is_some_and(|c| c.owner != actor)
                    || t.district
                        .and_then(|id| game.districts.get(id))
                        .is_some_and(|d| {
                            district_is(rules, &d.kind, "encampment")
                                && game.cities.get(d.city).is_some_and(|c| c.owner != actor)
                        }))
                .then_some(plot)
            })
            .collect(),
    })
}

/// Enumerate choices solely from the requesting player's observation. Unknown
/// foreign faiths remain conditional instead of being read from the live game.
pub fn action_options(
    rules: &Ruleset,
    o: &crate::visibility::Observation,
) -> Vec<crate::action_space::Family> {
    use crate::action_space::{
        ActionFamily, Availability, Family, NameConstraint, ReligionFoundingOptions,
    };
    let Some(v) = &o.domains.religion else {
        return Vec::new();
    };
    if !o.player.alive || o.player.kind != PlayerKind::Major {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut add = |command, conditional: bool| {
        out.push(Family {
            availability: if conditional {
                Availability::Conditional {
                    reason:
                        "Requires undiscovered occupancy, ownership, or foreign religious identity"
                            .into(),
                }
            } else {
                Availability::Known
            },
            resolves: Vec::new(),
            choices: ActionFamily::Religion(vec![command]),
        })
    };
    let choices = |category| {
        v.available_beliefs
            .iter()
            .filter(|key| {
                rules.beliefs.contains_key(*key)
                    && definition(key).is_some_and(|b| b.category == category)
            })
            .cloned()
            .collect::<Vec<_>>()
    };
    if v.pantheon.is_none() && v.faith >= 2500 {
        for belief in choices(Category::Pantheon) {
            let reward = match belief.as_str() {
                "religious_settlements" => Some("settler"),
                "fertility_rites" => Some("builder"),
                _ => None,
            };
            let deployment = reward
                .map(|kind| {
                    o.player
                        .capital
                        .and_then(|city| deployment(rules, o, city, kind))
                })
                .unwrap_or(Some(false));
            if let Some(conditional) = deployment {
                add(Command::SelectPantheon { belief }, conditional);
            }
        }
    }
    let near = |a, b| crate::action_space::distance(o, a, b).is_some_and(|n| n <= 1);
    let inquisition_charges = if o
        .player
        .policies
        .iter()
        .filter_map(|k| crate::ordinary_content::policy_rule(k))
        .any(|p| {
            p.effects.iter().any(|e| {
                matches!(
                    e,
                    crate::ordinary_content::PolicyEffect::InquisitionOneCharge
                )
            })
        }) {
        1
    } else {
        3
    };
    for (id, uv) in &o.units {
        let Some(u) = uv.owned.as_ref().filter(|u| u.hp > 0) else {
            continue;
        };
        if u.kind == "apostle" {
            if !u.movement.is_empty() {
                for promotion in v
                    .pending_promotions
                    .get(id)
                    .into_iter()
                    .flatten()
                    .filter(|p| !u.promotions.contains(*p))
                {
                    add(
                        Command::Promote {
                            apostle: *id,
                            promotion: promotion.clone(),
                        },
                        false,
                    )
                }
            }
            let territory = o
                .cities
                .iter()
                .filter_map(|(_, c)| c.owned.as_ref())
                .any(|c| c.plot == u.plot || c.territory.contains(&u.plot));
            let owner = o.known_tiles.get(&u.plot).map(|t| t.owner);
            let own = territory || owner == Some(Some(o.player_id));
            let unknown = !territory && owner.is_none();
            if (own || unknown)
                && let Some((rid, r)) = v
                    .religions
                    .iter()
                    .find(|(rid, r)| Some(*rid) == u.religion && r.founder == o.player_id)
            {
                if u.charges >= 3 {
                    for category in [Category::Founder, Category::Worship, Category::Enhancer] {
                        if !r
                            .beliefs
                            .iter()
                            .any(|k| definition(k).is_some_and(|b| b.category == category))
                        {
                            for belief in choices(category) {
                                add(
                                    Command::Evangelize {
                                        apostle: *id,
                                        belief,
                                    },
                                    unknown,
                                )
                            }
                        }
                    }
                }
                if u.charges >= inquisition_charges && !v.inquisitions.contains(rid) {
                    add(Command::LaunchInquisition { apostle: *id }, unknown)
                }
            }
            if u.charges > 0
                && !u.movement.is_empty()
                && u.promotions.contains("heathen_conversion")
            {
                let targets: Vec<_> = o
                    .units
                    .iter()
                    .filter(|(_, t)| t.owner != o.player_id && near(u.plot, t.plot))
                    .collect();
                let known = targets.iter().any(|(_, t)| {
                    o.known_players
                        .get(&t.owner)
                        .is_some_and(|p| p.kind == PlayerKind::Barbarian)
                });
                if known
                    || targets
                        .iter()
                        .any(|(_, t)| !o.known_players.contains_key(&t.owner))
                {
                    add(Command::ConvertBarbarians { apostle: *id }, !known)
                }
            }
        }
        if u.religion.is_some() && u.charges > 0 && !u.movement.is_empty() {
            for (city, c) in &o.cities {
                if o.visible.contains(&c.plot) && near(u.plot, c.plot) {
                    if matches!(u.kind.as_str(), "missionary" | "apostle") {
                        add(
                            Command::Spread {
                                unit: *id,
                                city: *city,
                            },
                            false,
                        )
                    }
                    if u.kind == "inquisitor" && c.owner == o.player_id {
                        add(
                            Command::RemoveHeresy {
                                unit: *id,
                                city: *city,
                            },
                            false,
                        )
                    }
                }
            }
            if u.kind == "guru" {
                let targets: Vec<_> = o
                    .units
                    .iter()
                    .filter(|(_, t)| {
                        t.hp < 100
                            && religious_kind(&t.kind)
                            && near(u.plot, t.plot)
                            && (t.owner == o.player_id || v.allied_players.contains(&t.owner))
                    })
                    .collect();
                let known = targets
                    .iter()
                    .any(|(_, t)| t.owned.as_ref().is_some_and(|t| t.religion == u.religion));
                if known || targets.iter().any(|(_, t)| t.owned.is_none()) {
                    add(Command::Heal { guru: *id }, !known)
                }
            }
        }
        if u.movement.is_empty() || u.attacks_remaining == 0 {
            continue;
        }
        let military = rules.units.get(&u.kind).is_some_and(|d| !civilian(d.class));
        for (target, t) in &o.units {
            if t.owner == o.player_id
                || !o.visible.contains(&t.plot)
                || !near(u.plot, t.plot)
                || !religious_kind(&t.kind)
            {
                continue;
            }
            if military {
                match o.known_players.get(&t.owner) {
                    Some(p) if p.at_war => add(
                        Command::Condemn {
                            military: *id,
                            religious: *target,
                        },
                        false,
                    ),
                    None => add(
                        Command::Condemn {
                            military: *id,
                            religious: *target,
                        },
                        true,
                    ),
                    Some(_) if !v.peace_condemn_religions.is_empty() => add(
                        Command::Condemn {
                            military: *id,
                            religious: *target,
                        },
                        true,
                    ),
                    _ => {}
                }
            }
            if matches!(u.kind.as_str(), "apostle" | "inquisitor")
                && u.religion.is_some()
                && t.hp > 0
                && !(u.embarked && t.embarked)
                && !v.religious_allies.contains(&t.owner)
                && !v.visible_sanctuaries.contains(&t.plot)
            {
                add(
                    Command::TheologicalCombat {
                        attacker: *id,
                        defender: *target,
                    },
                    true,
                )
            }
        }
    }
    for (city, c) in &o.cities {
        if c.owner != o.player_id {
            continue;
        }
        let Some(f) = v.cities.get(city) else {
            continue;
        };
        let Some(religion) = v.city_majorities.get(city).copied().flatten() else {
            continue;
        };
        if !f.holy_site {
            continue;
        }
        for kind in [
            "missionary",
            "apostle",
            "guru",
            "inquisitor",
            "warrior_monk",
        ] {
            if !f.active_buildings.contains(if kind == "missionary" {
                "shrine"
            } else {
                "temple"
            }) || f
                .prices
                .get(kind)
                .copied()
                .flatten()
                .is_none_or(|cost| cost > v.faith)
                || (kind == "inquisitor" && !v.inquisitions.contains(&religion))
                || (kind == "warrior_monk" && !f.warrior_monks)
            {
                continue;
            }
            let status = if kind == "warrior_monk" {
                deployment(rules, o, *city, kind)
            } else if o
                .units
                .iter()
                .any(|(_, u)| u.plot == c.plot && religious_kind(&u.kind))
            {
                None
            } else {
                Some(!o.visible.contains(&c.plot))
            };
            if let Some(conditional) = status {
                add(
                    Command::Purchase {
                        city: *city,
                        kind: kind.into(),
                    },
                    conditional,
                )
            }
        }
    }
    if v.may_found_religion
        && v.pantheon.is_some()
        && v.founded_religion.is_none()
        && v.religions.len() < v.religion_limit
    {
        let followers = choices(Category::Follower);
        let additional_beliefs = [Category::Founder, Category::Worship, Category::Enhancer]
            .into_iter()
            .flat_map(choices)
            .collect::<Vec<_>>();
        let excluded: Vec<_> = v.religions.iter().map(|(_, r)| r.name.clone()).collect();
        let mut suggested_name = "Religion".to_string();
        let mut suffix = 1;
        while excluded.contains(&suggested_name) {
            suffix += 1;
            suggested_name = format!("Religion {suffix}")
        }
        if !followers.is_empty() && !additional_beliefs.is_empty() {
            for (id, u) in &o.units {
                if u.owned
                    .as_ref()
                    .is_none_or(|u| u.hp <= 0 || u.kind != "great_prophet")
                {
                    continue;
                }
                let cities = v
                    .cities
                    .iter()
                    .filter(|(_, c)| c.founding_sites.contains(&u.plot))
                    .map(|(id, _)| *id)
                    .collect::<Vec<_>>();
                if !cities.is_empty() {
                    out.push(Family {
                        availability: Availability::Known,
                        resolves: Vec::new(),
                        choices: ActionFamily::FoundReligion(ReligionFoundingOptions {
                            prophet: *id,
                            cities,
                            additional_beliefs: additional_beliefs.clone(),
                            followers: followers.clone(),
                            name: NameConstraint {
                                max_bytes: 80,
                                excluded: excluded.clone(),
                            },
                            suggested_name: suggested_name.clone(),
                        }),
                    })
                }
            }
        }
    }
    out
}
fn religious_kind(kind: &str) -> bool {
    matches!(kind, "apostle" | "missionary" | "inquisitor" | "guru")
}
fn civilian(class: crate::rules::UnitClass) -> bool {
    matches!(
        class,
        crate::rules::UnitClass::Civilian
            | crate::rules::UnitClass::Religious
            | crate::rules::UnitClass::Support
    )
}
/// Some(false): a known destination; Some(true): an unknown candidate; None: blocked.
fn deployment(
    rules: &Ruleset,
    o: &crate::visibility::Observation,
    city: CityId,
    kind: &str,
) -> Option<bool> {
    let c = o.cities.iter().find(|(id, _)| *id == city)?.1.plot;
    let d = rules.units.get(kind)?;
    let mut unknown = false;
    for plot in std::iter::once(c).chain(crate::action_space::neighbors(o, c)) {
        let Some(t) = o.known_tiles.get(&plot) else {
            unknown = true;
            continue;
        };
        if matches!(
            t.terrain,
            Terrain::Coast | Terrain::Ocean | Terrain::Mountain
        ) {
            continue;
        }
        if !o.visible.contains(&plot) {
            unknown = true;
            continue;
        }
        if t.owner.is_some_and(|p| p != o.player_id) {
            continue;
        }
        if o.units.iter().any(|(_, u)| {
            u.kind != "spy"
                && u.plot == plot
                && (u.owner != o.player_id
                    || rules
                        .units
                        .get(&u.kind)
                        .is_some_and(|other| civilian(other.class) == civilian(d.class)))
        }) {
            continue;
        }
        if o.visible.contains(&plot) {
            return Some(false);
        }
        unknown = true;
    }
    unknown.then_some(true)
}
