use super::*;
use crate::ids::PlayerId;
use crate::{
    model::{Game, Key, PlayerKind},
    research::ResearchKind,
    rules::{ResourceClass, Ruleset, UnitClass},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RewardCategory {
    Culture,
    Gold,
    Faith,
    Military,
    Science,
    Survivors,
    Diplomacy,
}

impl RewardCategory {
    const COUNT: u32 = 7;
    const BASE_WEIGHT: u32 = 100;

    fn draw_weight(prior_receipts: u32) -> u32 {
        let base = Self::BASE_WEIGHT * Self::COUNT;
        let Some(divisor) = 1u32.checked_shl(prior_receipts) else {
            return 1;
        };
        ((base + divisor / 2) / divisor).max(1)
    }
}

/// Selected outcome. Currency quantities are hundredths, as in the player ledger.
/// `StrategicResources` records selection without a stockpile credit.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Reward {
    Gold(i32),
    Faith(i32),
    Eurekas(Vec<Key>),
    Inspirations(Vec<Key>),
    Technology(Key),
    Relic,
    Envoy,
    Favor(i32),
    GovernorTitle,
    Unit { id: UnitId, kind: Key },
    Heal { unit: UnitId },
    Experience { unit: UnitId, amount: u32 },
    Resource { kind: Key, amount: i32 },
    StrategicResources,
    Population { city: CityId },
}

enum Grant {
    Fixed(Reward),
    Boost { kind: ResearchKind, count: usize },
    Technology,
    Relic { preferred_city: CityId },
    Unit { kind: Key, plot: PlotId },
    Experience { unit: UnitId, amount: u32 },
}

pub fn place_village(game: &mut Game, plot: PlotId) -> Result<(), String> {
    if !super::camps::open_land(game, plot) || game.units.iter().any(|(_, u)| u.plot == plot) {
        return Err("invalid tribal village location".into());
    }
    game.systems.npc.villages.insert(plot);
    Ok(())
}

pub fn village_available(game: &Game, id: UnitId, plot: PlotId) -> bool {
    village_site(game, plot) && visitor_owner(game, id).is_some()
}

fn village_site(game: &Game, plot: PlotId) -> bool {
    game.systems.npc.villages.contains(&plot)
        && game
            .board
            .get(plot)
            .is_some_and(crate::query::is_passable_land)
        && game
            .systems
            .environment
            .hazards
            .get(&plot)
            .is_none_or(|hazard| !hazard.submerged)
}

fn living_major(game: &Game, actor: PlayerId) -> bool {
    game.players
        .get(actor)
        .is_some_and(|p| p.alive && p.kind == PlayerKind::Major)
}

fn visitor_owner(game: &Game, id: UnitId) -> Option<PlayerId> {
    let unit = game.units.get(id)?;
    (unit.hp > 0 && living_major(game, unit.owner)).then_some(unit.owner)
}

fn city_order(game: &Game, actor: PlayerId, plot: PlotId) -> Vec<CityId> {
    let mut cities: Vec<_> = game
        .cities
        .iter()
        .filter(|(_, c)| c.owner == actor)
        .map(|(id, c)| (game.board.distance(plot, c.plot).unwrap_or(u32::MAX), id))
        .collect();
    cities.sort();
    cities.into_iter().map(|(_, id)| id).collect()
}

fn boost_keys(rules: &Ruleset, game: &Game, actor: PlayerId, kind: ResearchKind) -> Vec<Key> {
    let p = game.players.get(actor).expect("validated reward recipient");
    kind.definitions(rules)
        .iter()
        .filter(|(key, d)| kind.can_receive_boost(p, key) && d.era <= p.era.max(game.world.era))
        .map(|(key, _)| key.clone())
        .collect()
}

fn free_technologies(rules: &Ruleset, game: &Game, actor: PlayerId) -> Vec<Key> {
    let p = game.players.get(actor).expect("validated reward recipient");
    rules
        .technologies
        .keys()
        .filter(|k| {
            !ResearchKind::Technology.completed(p, k)
                && ResearchKind::Technology.available(rules, game, p, k)
        })
        .cloned()
        .collect()
}

fn reward_unit(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    cities: &[CityId],
    family: &str,
) -> Option<Grant> {
    let p = game.players.get(actor)?;
    if family == "trader"
        && crate::query::owned_trader_count(rules, game, actor)
            >= crate::query::trade_capacity(rules, game, actor)
    {
        return None;
    }
    let (key, _) = rules
        .units
        .iter()
        .filter(|(key, d)| {
            (if family == "recon" {
                d.class == UnitClass::Recon
            } else {
                key.as_str() == family
            }) && !rules.unique_content.contains_key(*key)
                && d.requirements
                    .technology
                    .as_ref()
                    .is_none_or(|k| p.technologies.contains(k))
                && d.requirements
                    .civic
                    .as_ref()
                    .is_none_or(|k| p.civics.contains(k))
        })
        .max_by_key(|(key, d)| (d.era, d.melee.max(d.ranged), std::cmp::Reverse(*key)))?;
    cities.iter().find_map(|city| {
        crate::query::deployment_plot(rules, game, *city, key).map(|plot| Grant::Unit {
            kind: key.clone(),
            plot,
        })
    })
}

fn eligible_rewards(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    visitor: Option<UnitId>,
    plot: PlotId,
) -> BTreeMap<RewardCategory, Vec<(u32, Grant)>> {
    use {Grant::Fixed, RewardCategory::*};
    let p = game.players.get(actor).expect("validated reward recipient");
    let cities = city_order(game, actor, plot);
    let stock = rules.id == crate::content::STOCK_RULESET_ID;
    let speed = crate::environment::speed_percent(game);
    let mut out = BTreeMap::<_, Vec<_>>::new();
    let mut add = |category, weight, minimum_turn, grant| {
        if u64::from(game.turn) * 100 >= u64::from(speed) * u64::from(minimum_turn) {
            out.entry(category).or_default().push((weight, grant));
        }
    };
    if let Some(&city) = cities.first() {
        for (amount, weight, turn) in [(120i32, 15, 40u32), (75, 30, 20), (40, 55, 0)] {
            add(
                Gold,
                weight,
                turn,
                Fixed(Reward::Gold(amount.saturating_mul(speed as i32))),
            );
        }
        for (amount, weight, turn) in [(100i32, 15, 60u32), (60, 30, 40), (20, 55, 20)] {
            let cents = amount.saturating_mul(speed as i32);
            let cents = if stock { cents / 100 * 100 } else { cents };
            add(Faith, weight, turn, Fixed(Reward::Faith(cents)));
        }
        if crate::culture::can_create_relic(game, actor, Some(city)) {
            add(
                Culture,
                15,
                0,
                Grant::Relic {
                    preferred_city: city,
                },
            );
        }
        if !stock || visitor.is_some() {
            let population_city = visitor
                .filter(|_| stock)
                .map(|unit| game.units.get(unit).expect("validated reward unit").plot)
                .filter(|&unit_plot| unit_plot != plot)
                .map_or(city, |unit_plot| city_order(game, actor, unit_plot)[0]);
            add(
                Survivors,
                40,
                0,
                Fixed(Reward::Population {
                    city: population_city,
                }),
            );
            if let Some(grant) = reward_unit(rules, game, actor, &cities, "builder") {
                add(Survivors, 35, 0, grant);
            }
            if let Some(grant) = reward_unit(rules, game, actor, &cities, "trader") {
                add(Survivors, 25, 15, grant);
            }
            if let Some(grant) = reward_unit(rules, game, actor, &cities, "recon") {
                add(Military, 35, 0, grant);
            }
        }
        if !free_technologies(rules, game, actor).is_empty() {
            add(Science, 15, 50, Grant::Technology);
        }
    }
    for kind in ResearchKind::ALL {
        let category = match kind {
            ResearchKind::Civic => Culture,
            ResearchKind::Technology if cities.is_empty() => continue,
            ResearchKind::Technology => Science,
        };
        let available = boost_keys(rules, game, actor, kind).len();
        for (count, weight, turn) in [(2, 30, 30), (1, 55, 0)] {
            if available >= count {
                add(category, weight, turn, Grant::Boost { kind, count });
            }
        }
    }
    add(Diplomacy, 15, 30, Fixed(Reward::GovernorTitle));
    add(Diplomacy, 40, 0, Fixed(Reward::Envoy));
    add(Diplomacy, 45, 30, Fixed(Reward::Favor(20)));
    if let Some(unit) = visitor {
        let u = game.units.get(unit).expect("validated reward unit");
        if rules.units.get(u.kind.as_str()).is_some_and(|d| {
            d.melee > 0
                && !matches!(
                    d.class,
                    UnitClass::Civilian | UnitClass::Religious | UnitClass::Support
                )
        }) {
            add(Military, 20, 0, Grant::Experience { unit, amount: 20 });
        }
        if u.hp < 100 {
            add(Military, 25, 0, Fixed(Reward::Heal { unit }));
        }
    }
    let cap = crate::ordinary_content::resource_stockpile_capacity(rules, game, actor);
    let resource = rules
        .resources
        .iter()
        .filter(|(key, d)| {
            d.class == ResourceClass::Strategic
                && p.available_resource(key) < cap
                && if stock {
                    crate::resources::resource_revealed(rules, game, actor, key)
                } else {
                    d.reveal_technology
                        .as_ref()
                        .is_none_or(|t| p.technologies.contains(t))
                }
        })
        // Lexical order gives the stock strategic tie winners, Oil and Iron.
        .max_by_key(|(key, d)| {
            (
                d.reveal_technology
                    .as_ref()
                    .and_then(|t| rules.technologies.get(t))
                    .map(|t| t.era),
                *key,
            )
        });
    if let Some((kind, _)) = resource {
        let amount = crate::unit_economy::scale_standard_amount(20, speed);
        add(
            Military,
            20,
            0,
            Fixed(Reward::Resource {
                kind: kind.clone(),
                amount,
            }),
        );
    } else if stock && visitor.is_none() {
        // Stock annexation skips the Strategic Resources eligibility check.
        add(Military, 20, 0, Fixed(Reward::StrategicResources));
    }
    out
}

/// Award a visitor's reward pool, including Sumeria's Epic Quest.
pub fn grant_reward(
    rules: &Ruleset,
    game: &mut Game,
    unit: UnitId,
    plot: PlotId,
) -> Option<Reward> {
    let actor = visitor_owner(game, unit)?;
    game.board.get(plot)?;
    Some(draw_reward(rules, game, actor, Some(unit), plot))
}

fn draw_reward(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    visitor: Option<UnitId>,
    plot: PlotId,
) -> Reward {
    let receipts = game.systems.npc.village_reward_receipts.get(&actor);
    let pools = eligible_rewards(rules, game, actor, visitor, plot)
        .into_iter()
        .map(|(category, rewards)| {
            let prior = receipts
                .and_then(|counts| counts.get(&category))
                .copied()
                .unwrap_or(0);
            (RewardCategory::draw_weight(prior), (category, rewards))
        })
        .collect();
    let (category, rewards) = draw_weighted(&mut game.rng.gameplay, pools);
    let grant = draw_weighted(&mut game.rng.gameplay, rewards);
    let receipts = game
        .systems
        .npc
        .village_reward_receipts
        .entry(actor)
        .or_default();
    let count = receipts.entry(category).or_default();
    *count = count.saturating_add(1);
    apply(rules, game, actor, grant)
}

fn draw_weighted<T>(rng: &mut crate::rng::Rng, choices: Vec<(u32, T)>) -> T {
    let mut roll = rng
        .below(choices.iter().map(|(weight, _)| weight).sum())
        .expect("eligible village reward");
    let (_, choice) = choices
        .into_iter()
        .find(|(weight, _)| {
            if roll < *weight {
                true
            } else {
                roll -= *weight;
                false
            }
        })
        .unwrap();
    choice
}

fn apply(rules: &Ruleset, game: &mut Game, actor: PlayerId, grant: Grant) -> Reward {
    match grant {
        Grant::Fixed(reward) => {
            apply_fixed(rules, game, actor, &reward);
            reward
        }
        Grant::Experience { unit, amount } => Reward::Experience {
            unit,
            amount: crate::tactics::award_experience(game, unit, amount),
        },
        Grant::Boost { kind, count } => {
            let mut keys = boost_keys(rules, game, actor, kind);
            let mut granted = Vec::with_capacity(count);
            for _ in 0..count {
                let index = game.rng.gameplay.below(keys.len() as u32).unwrap() as usize;
                let key = keys.remove(index);
                crate::research::grant_boost(rules, game, actor, &key, kind)
                    .expect("preflighted village boost");
                granted.push(key);
            }
            match kind {
                ResearchKind::Technology => Reward::Eurekas(granted),
                ResearchKind::Civic => Reward::Inspirations(granted),
            }
        }
        Grant::Technology => {
            let keys = free_technologies(rules, game, actor);
            let index = game.rng.gameplay.below(keys.len() as u32).unwrap() as usize;
            let key = &keys[index];
            crate::engine::grant_research(rules, game, actor, key, false)
                .expect("preflighted village technology");
            Reward::Technology(key.clone())
        }
        Grant::Relic { preferred_city } => {
            assert!(
                crate::culture::create_relic(game, actor, Some(preferred_city)),
                "preflighted village relic"
            );
            Reward::Relic
        }
        Grant::Unit { kind, plot } => {
            crate::formation_production::pricing::record_city_unit(rules, game, actor, &kind);
            let id = crate::engine::create_unit(rules, game, actor, &kind, plot);
            Reward::Unit { id, kind }
        }
    }
}

fn apply_fixed(rules: &Ruleset, game: &mut Game, actor: PlayerId, reward: &Reward) {
    let p = game
        .players
        .get_mut(actor)
        .expect("validated reward recipient");
    match reward {
        Reward::Gold(amount) => p.add_generated_gold_saturating(*amount),
        Reward::Faith(amount) if rules.id == crate::content::STOCK_RULESET_ID => {
            p.faith.credit(&rules.id, *amount);
        }
        Reward::Faith(amount) => p.add_generated_faith(&rules.id, *amount),
        Reward::Envoy => p.unassigned_envoys = p.unassigned_envoys.saturating_add(1),
        Reward::Favor(amount) => crate::congress::add_favor(game, actor, *amount),
        Reward::GovernorTitle => p.grant_governor_titles(rules, 1),
        Reward::Resource { kind, amount } => {
            let stock = p.resources.entry(kind.clone()).or_default();
            *stock = stock.saturating_add(*amount);
            crate::resources::note_resource_owner_change(game, actor);
        }
        Reward::StrategicResources => {}
        Reward::Population { city } => {
            let c = game.cities.get_mut(*city).expect("preflighted reward city");
            let old = c.population;
            c.population = old.saturating_add(1);
            crate::city_economy::population_changed(rules, game, *city, old);
            if !crate::city_economy::uses_stored_workforce(rules) {
                crate::religion::on_population_changed(game, *city, old);
            }
        }
        Reward::Heal { unit } => game.units.get_mut(*unit).expect("preflighted unit").hp = 100,
        _ => unreachable!("reward has its own grant path"),
    }
}

/// Claim a village once. Entry and a validated coastal raid share this effect.
pub fn collect_village(
    rules: &Ruleset,
    game: &mut Game,
    id: UnitId,
    plot: PlotId,
) -> Option<Reward> {
    let actor = visitor_owner(game, id)?;
    village_site(game, plot).then(|| settle_village(rules, game, actor, Some(id), plot))
}

/// Redeem a neutral village after the city has claimed its tile.
pub(crate) fn collect_claimed_village(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    plot: PlotId,
) -> Option<Reward> {
    (village_site(game, plot)
        && living_major(game, actor)
        && game
            .board
            .get(plot)
            .is_some_and(|tile| tile.owner == Some(actor)))
    .then(|| settle_village(rules, game, actor, None, plot))
}

fn settle_village(
    rules: &Ruleset,
    game: &mut Game,
    actor: PlayerId,
    visitor: Option<UnitId>,
    plot: PlotId,
) -> Reward {
    game.systems.npc.villages.remove(&plot);
    crate::culture::record_tribal_village(game, plot, actor);
    let reward = draw_reward(rules, game, actor, visitor, plot);
    if let Some(id) = visitor {
        crate::tactics::award_recon_discovery_experience(
            rules,
            game,
            id,
            crate::tactics::ReconDiscovery::TribalVillage,
        );
    }
    crate::environment::historic_moment(
        game,
        actor,
        crate::environment::HistoricMoment::TribalVillage { plot },
    );
    reward
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stock_village_rewards_requiring_a_unit_are_only_available_to_a_visitor() {
        let mut rules = Ruleset::stock();
        let mut game = crate::setup::new_game(&rules, crate::setup::GameConfig::default()).unwrap();
        game.turn = 20;
        let actor = game.active_player;
        game.units = Default::default();
        let player = game.players.get_mut(actor).unwrap();
        player.units.clear();
        player.civics.insert("foreign_trade".into());
        let [village, near_village, near_visitor, visitor_plot] = [0, 1, 10, 11].map(PlotId);
        for tile in &mut game.board.plots {
            *tile = crate::model::Plot {
                terrain: crate::model::Terrain::Grassland,
                ..Default::default()
            };
        }
        let [village_city, visitor_city] = [near_village, near_visitor].map(|plot| {
            let city = game.cities.insert(crate::model::City {
                owner: actor,
                plot,
                territory: [plot].into(),
                ..Default::default()
            });
            game.players.get_mut(actor).unwrap().cities.push(city);
            let tile = game.board.get_mut(plot).unwrap();
            tile.city = Some(city);
            tile.owner = Some(actor);
            city
        });
        let visitor = game.units.insert(crate::model::Unit {
            owner: actor,
            kind: "warrior".into(),
            plot: visitor_plot,
            hp: 50,
            ..Default::default()
        });
        game.players.get_mut(actor).unwrap().units.push(visitor);

        use RewardCategory::*;
        let claimed = eligible_rewards(&rules, &game, actor, None, village);
        assert!(!claimed.contains_key(&Survivors));
        assert!(matches!(
            claimed[&Military].as_slice(),
            [(20, Grant::Fixed(Reward::StrategicResources))]
        ));
        assert!(claimed.contains_key(&Gold));

        let visited = eligible_rewards(&rules, &game, actor, Some(visitor), village);
        let survivors = &visited[&Survivors];
        assert!(matches!(
            survivors.as_slice(),
            [
                (40, Grant::Fixed(Reward::Population { city })),
                (35, Grant::Unit { kind: builder, .. }),
                (25, Grant::Unit { kind: trader, .. }),
            ] if *city == visitor_city && builder == "builder" && trader == "trader"
        ));
        let military = &visited[&Military];
        assert!(matches!(
            military.as_slice(),
            [
                (35, Grant::Unit { kind: scout, .. }),
                (20, Grant::Experience { unit: xp_unit, .. }),
                (25, Grant::Fixed(Reward::Heal { unit: heal_unit })),
            ] if scout == "scout" && *xp_unit == visitor && *heal_unit == visitor
        ));

        rules.id = "authored".into();
        let claimed = eligible_rewards(&rules, &game, actor, None, village);
        assert!(matches!(
            &claimed[&Survivors][0].1,
            Grant::Fixed(Reward::Population { city }) if *city == village_city
        ));
        assert!(matches!(
            claimed[&Military].as_slice(),
            [(35, Grant::Unit { kind, .. })] if kind == "scout"
        ));
    }

    #[test]
    fn stock_village_strategic_reward_uses_great_person_revelation() {
        let mut rules = Ruleset::stock();
        let mut game = crate::setup::new_game(&rules, crate::setup::GameConfig::default()).unwrap();
        let actor = game.active_player;
        let plot = PlotId(0);
        game.systems
            .culture
            .people_effects
            .revealed_resources
            .insert(actor, ["oil".into()].into());

        let options = eligible_rewards(&rules, &game, actor, None, plot);
        assert!(matches!(
            options[&RewardCategory::Military].as_slice(),
            [(20, Grant::Fixed(Reward::Resource { kind, amount: 20 }))] if kind == "oil"
        ));

        rules.id = "authored".into();
        let options = eligible_rewards(&rules, &game, actor, None, plot);
        assert!(!options.contains_key(&RewardCategory::Military));
    }

    #[test]
    fn stock_village_faith_is_whole_and_bypasses_anarchy() {
        let rules = Ruleset::stock();
        let mut game = crate::setup::new_game(&rules, crate::setup::GameConfig::default()).unwrap();
        game.systems.environment.speed_percent = 67;
        game.turn = 20;
        let actor = game.active_player;
        let city = game.cities.insert(crate::model::City {
            owner: actor,
            plot: PlotId(0),
            ..Default::default()
        });
        let player = game.players.get_mut(actor).unwrap();
        player.cities.push(city);
        player.faith = crate::religion::FaithBalance::from_raw_q8(1);
        player.government_phase = crate::government::GovernmentPhase::Anarchy {
            remaining_owner_settlements: 1,
        };
        let options = eligible_rewards(&rules, &game, actor, None, PlotId(0));
        let reward = &options[&RewardCategory::Faith][0].1;
        let Grant::Fixed(Reward::Faith(amount)) = reward else {
            panic!("faith reward pool contains an unrelated reward");
        };
        assert_eq!(*amount, 1_300);
        apply_fixed(&rules, &mut game, actor, &Reward::Faith(*amount));
        assert_eq!(
            game.players.get(actor).unwrap().faith.raw_q8(),
            13 * 256 + 1
        );
    }

    #[test]
    fn village_strategic_reward_skips_full_resources_and_grants_the_full_scaled_amount() {
        let rules = Ruleset::stock();
        let mut game = crate::setup::new_game(&rules, crate::setup::GameConfig::default()).unwrap();
        game.systems.environment.speed_percent = 67;
        let actor = game.active_player;
        let cap = crate::ordinary_content::resource_stockpile_capacity(&rules, &game, actor);
        let player = game.players.get_mut(actor).unwrap();
        player
            .technologies
            .extend(["combined_arms".into(), "combustion".into(), "radio".into()]);
        player.resources.insert("uranium".into(), cap);
        player.resources.insert("oil".into(), cap + 2);
        player.reserved_resources.insert("oil".into(), 3);

        let options = eligible_rewards(&rules, &game, actor, None, PlotId(0));
        let resource = options[&RewardCategory::Military]
            .iter()
            .find_map(|(_, grant)| match grant {
                Grant::Fixed(reward @ Reward::Resource { .. }) => Some(reward),
                _ => None,
            })
            .unwrap();
        assert_eq!(
            resource,
            &Reward::Resource {
                kind: "oil".into(),
                amount: 13
            }
        );
        apply_fixed(&rules, &mut game, actor, resource);
        let player = game.players.get(actor).unwrap();
        assert_eq!(player.available_resource("oil"), cap + 12);
        crate::unit_economy::trim_stockpile(&rules, &mut game, actor);
        let player = game.players.get(actor).unwrap();
        assert_eq!(player.resources["oil"], cap + 3);
        assert_eq!(player.reserved_resources["oil"], 3);
    }

    #[test]
    fn category_weight_halves_with_stock_rounding_and_a_floor() {
        assert_eq!(
            (0..11).map(RewardCategory::draw_weight).collect::<Vec<_>>(),
            [700, 350, 175, 88, 44, 22, 11, 5, 3, 1, 1]
        );
        assert_eq!(RewardCategory::draw_weight(u32::MAX), 1);
    }
}
