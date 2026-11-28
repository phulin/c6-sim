//! Sequential City-State Military selection and its later operation start.

use std::cell::OnceCell;

use super::{
    city_state_assault::{self, AssaultSite},
    city_state_assault_evaluation::{
        AssaultCandidate, AssaultEnemy, AssaultEvaluation, AssaultRally, AssaultTarget,
        MINIMUM_ASSAULT_ROSTER, includes_enemy_odds_power, select_city_assault,
    },
    city_state_assault_geography::{capture_geography, rally_geography},
    city_state_assault_knowledge::KnownCity,
    city_state_assault_luxury::{
        CityBuildLuxuryYields, PriorEconomicGoldBonus, luxury_capture_value_q8,
    },
    city_state_assault_power::local_unit_power,
    city_state_assault_strategics::strategic_capture_value_q8,
    city_state_assault_trade::has_connection,
    city_state_assault_valuation::{CaptureContext, KnownCaptureCity, capture_value_q8},
    city_state_assault_war_score::is_at_war_in_relations,
};
use crate::{
    content::STOCK_RULESET_ID,
    ids::{PlayerId, PlotId},
    model::{Game, PlayerKind},
    rules::Ruleset,
};

const ENEMY_LOCAL_RADIUS: u32 = 3;
const RALLY_LOCAL_RADIUS: u32 = 10;

struct CityStateIntel<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    owner: PlayerId,
    trained_melee: u32,
    land_strength: u32,
    cities: &'a [KnownCity],
    rallies: Vec<(AssaultSite, i64)>,
    luxury_yields: OnceCell<CityBuildLuxuryYields>,
    prior_gold_bonus: PriorEconomicGoldBonus,
}

struct EvaluatedTarget<'a> {
    known: &'a KnownCity,
    capture_value_q8: i32,
    rallies: Vec<AssaultRally>,
}

impl EvaluatedTarget<'_> {
    fn candidate_input(&self) -> AssaultTarget<'_> {
        AssaultTarget {
            city: self.known.city,
            plot: self.known.center,
            known_live_city_center: true,
            has_cached_trade_connection: true,
            active_operation_target: false,
            remembered_defenses: self.known.num_defenses(),
            defensive_districts: self.known.num_defensive_districts(),
            capture_value_q8: self.capture_value_q8,
            rallies: &self.rallies,
        }
    }
}

struct EvaluatedEnemy<'a> {
    player: PlayerId,
    trained_melee: u32,
    targets: Vec<EvaluatedTarget<'a>>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CaptureAssetsUnavailable {
    MissingDistrictObservation,
    GreatWorks,
}

enum CaptureAsset<'a> {
    Luxury(&'a str),
    Strategic(&'a str),
}

fn additional_capture_value_q8(
    city: &KnownCity,
    mut value_q8: impl FnMut(CaptureAsset<'_>) -> i32,
) -> Result<i32, CaptureAssetsUnavailable> {
    let assets = city
        .capture_assets
        .as_ref()
        .ok_or(CaptureAssetsUnavailable::MissingDistrictObservation)?;
    if !assets.great_works.is_empty() {
        return Err(CaptureAssetsUnavailable::GreatWorks);
    }
    Ok(assets
        .luxuries
        .iter()
        .map(|resource| CaptureAsset::Luxury(resource.as_str()))
        .chain(
            assets
                .strategics
                .iter()
                .map(|resource| CaptureAsset::Strategic(resource.as_str())),
        )
        .fold(0i32, |total, asset| total.saturating_add(value_q8(asset))))
}

fn strongest_trained_melee(game: &Game, player: PlayerId) -> u32 {
    game.systems
        .tactics
        .strongest_melee
        .get(&player)
        .copied()
        .unwrap_or(0)
        .max(0) as u32
}

fn land_military_strength(game: &Game, player: PlayerId) -> u32 {
    crate::tactics::stock_land_military_strength(game, player)
        .unwrap_or(0)
        .max(0) as u32
}

fn local_to_target(game: &Game, target: PlotId, plot: PlotId) -> bool {
    game.board
        .distance(target, plot)
        .is_some_and(|distance| distance <= ENEMY_LOCAL_RADIUS)
}

impl<'a> CityStateIntel<'a> {
    fn evaluate_enemy(
        &self,
        enemy: PlayerId,
        known_targets: Vec<&'a KnownCity>,
    ) -> EvaluatedEnemy<'a> {
        let trained_melee = strongest_trained_melee(self.game, enemy);
        let land_strength = land_military_strength(self.game, enemy);
        let war_score_q8 = self
            .game
            .systems
            .npc
            .city_state_assault_war_score
            .score_q8(self.owner, enemy)
            .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
        let targets = known_targets
            .into_iter()
            .filter_map(|known| {
                self.evaluate_target(known, trained_melee, land_strength, war_score_q8)
            })
            .collect();
        EvaluatedEnemy {
            player: enemy,
            trained_melee,
            targets,
        }
    }

    fn evaluate_target(
        &self,
        known: &'a KnownCity,
        enemy_trained_melee: u32,
        enemy_land_strength: u32,
        war_score_q8: i32,
    ) -> Option<EvaluatedTarget<'a>> {
        let additional_value_q8 = additional_capture_value_q8(known, |asset| match asset {
            CaptureAsset::Luxury(resource) => luxury_capture_value_q8(
                self.rules,
                self.game,
                self.owner,
                resource,
                || {
                    self.luxury_yields.get_or_init(|| {
                        CityBuildLuxuryYields::capture(self.rules, self.game, self.owner)
                    })
                },
                self.prior_gold_bonus,
            ),
            CaptureAsset::Strategic(resource) => {
                strategic_capture_value_q8(self.rules, self.game, self.owner, resource)
            }
        })
        .ok()?;
        let geography = capture_geography(self.game, self.owner, known)?;
        let projected_loyalty_q8 = crate::diplomacy::hypothetical_capture_loyalty_q8(
            self.rules, self.game, self.owner, known.city,
        )?;
        let enemy_local_army_strength = self
            .local_enemy_units(known, self.trained_melee as i32 - 30)
            + self.remembered_strikes(known);
        let capture_value_q8 = capture_value_q8(
            Some(KnownCaptureCity {
                neutral_city_value: known.neutral_city_value(),
                projected_loyalty_q8,
                additional_value_q8,
                defense_with_strike: known.defense(true).max(0) as u32,
            }),
            CaptureContext {
                own_strongest_melee: self.trained_melee,
                enemy_strongest_melee: enemy_trained_melee,
                own_land_army_strength: self.land_strength,
                enemy_land_army_strength: enemy_land_strength,
                enemy_local_army_strength,
                nearest_own_city_distance: geography.nearest_own_city_distance,
                distance_scale: geography.distance_scale,
                nearby_enemy_cities: &geography.nearby_enemy_cities,
                war_score_q8,
            },
        );
        if capture_value_q8 <= 0 {
            return None;
        }
        let enemy_power = if includes_enemy_odds_power(self.trained_melee, enemy_trained_melee) {
            self.local_enemy_units(known, 0)
        } else {
            0
        };
        let rallies = self
            .rallies
            .iter()
            .filter_map(|&(rally, friendly_power)| {
                let geography = rally_geography(self.game, rally.plot, known.center)?;
                Some(AssaultRally {
                    city: rally.city,
                    plot: rally.plot,
                    distance: geography.distance,
                    geography: geography.geography,
                    friendly_power,
                    enemy_power,
                })
            })
            .collect();
        Some(EvaluatedTarget {
            known,
            capture_value_q8,
            rallies,
        })
    }

    fn local_enemy_units(&self, target: &KnownCity, minimum_base_combat: i32) -> i64 {
        local_unit_power(
            self.rules,
            self.game,
            self.owner,
            target.owner,
            target.center,
            ENEMY_LOCAL_RADIUS,
            minimum_base_combat,
        )
    }

    fn remembered_strikes(&self, target: &KnownCity) -> i64 {
        self.cities
            .iter()
            .filter(|city| city.owner == target.owner)
            .flat_map(KnownCity::positive_strikes)
            .filter(|&(plot, _)| local_to_target(self.game, target.center, plot))
            .map(|(_, strike)| i64::from(strike))
            .sum()
    }
}

/// Freeze Military's candidate before the next Targets sweep and AI Trade refresh.
pub(crate) fn freeze_candidate(
    rules: &Ruleset,
    game: &Game,
    owner: PlayerId,
) -> Option<AssaultCandidate> {
    if rules.id != STOCK_RULESET_ID || game.ruleset_id != rules.id {
        return None;
    }
    let player = game
        .players
        .get(owner)
        .filter(|player| player.alive && player.kind == PlayerKind::CityState)?;
    let roster_size = game.units.owner_roster_count(owner);
    if roster_size < MINIMUM_ASSAULT_ROSTER {
        return None;
    }
    let registry = &game.systems.npc.city_state_assaults;
    // This sequential update runs once per actor. The one City Assault slot
    // also excludes any target already assigned to the owner's City Assault.
    let active_city_assaults = usize::from(registry.active(owner).is_some());
    if active_city_assaults != 0 {
        return None;
    }
    let cities = game
        .systems
        .npc
        .city_state_assault_knowledge
        .known_cities(owner);
    let mut opponents = game
        .players
        .ids()
        .filter_map(|enemy| {
            if enemy == owner || !is_at_war_in_relations(game, owner, enemy) {
                return None;
            }
            let known_targets: Vec<_> = cities
                .iter()
                .filter(|known| {
                    known.owner == enemy
                        && known.num_defenses() <= known.num_defensive_districts()
                        && (AssaultSite {
                            city: known.city,
                            plot: known.center,
                        })
                        .is_owned_city(game, enemy)
                        && player.cities.iter().any(|&rally| {
                            game.cities
                                .get(rally)
                                .is_some_and(|city| city.owner == owner)
                                && has_connection(game, rally, known.city)
                        })
                })
                .collect();
            (!known_targets.is_empty()).then_some((enemy, known_targets))
        })
        .peekable();
    if opponents.peek().is_none() {
        return None;
    }
    let rallies: Vec<_> = player
        .cities
        .iter()
        .filter_map(|&city| {
            let site = AssaultSite {
                city,
                plot: game.cities.get(city)?.plot,
            };
            site.is_owned_city(game, owner).then(|| {
                let power =
                    local_unit_power(rules, game, owner, owner, site.plot, RALLY_LOCAL_RADIUS, 0);
                (site, power)
            })
        })
        .collect();
    if rallies.is_empty() {
        return None;
    }
    let intel = CityStateIntel {
        rules,
        game,
        owner,
        trained_melee: strongest_trained_melee(game, owner),
        land_strength: land_military_strength(game, owner),
        cities,
        rallies,
        luxury_yields: OnceCell::new(),
        prior_gold_bonus: game
            .systems
            .npc
            .city_state_assault_economic
            .gold_bonus(owner),
    };
    let evaluated: Vec<_> = opponents
        .map(|(enemy, known_targets)| intel.evaluate_enemy(enemy, known_targets))
        .collect();
    let targets: Vec<Vec<_>> = evaluated
        .iter()
        .map(|enemy| {
            enemy
                .targets
                .iter()
                .map(EvaluatedTarget::candidate_input)
                .collect()
        })
        .collect();
    let enemies: Vec<_> = evaluated
        .iter()
        .zip(&targets)
        .map(|(enemy, targets)| AssaultEnemy {
            player: enemy.player,
            at_war: true,
            strongest_melee: enemy.trained_melee,
            targets,
        })
        .collect();
    select_city_assault(&AssaultEvaluation {
        roster_size,
        active_city_assaults,
        started_this_update: false,
        own_strongest_melee: intel.trained_melee,
        enemies: &enemies,
    })
}

pub(crate) fn start_from_candidate(
    game: &mut Game,
    owner: PlayerId,
    candidate: Option<AssaultCandidate>,
) {
    if let Some(candidate) = candidate {
        city_state_assault::register(game, owner, candidate);
    }
}

/// Team strength for an operation update after the current Targets sweep.
pub(crate) fn refreshed_enemy_team_strength(
    rules: &Ruleset,
    game: &Game,
    observer: PlayerId,
    enemy: PlayerId,
    target: PlotId,
) -> i64 {
    let units = local_unit_power(rules, game, observer, enemy, target, ENEMY_LOCAL_RADIUS, 0);
    let defense: i64 = game
        .systems
        .npc
        .city_state_assault_knowledge
        .known_cities(observer)
        .iter()
        .filter(|city| city.owner == enemy && local_to_target(game, target, city.center))
        .map(|city| i64::from(city.defense(false)))
        .sum();
    let units = if defense > 0
        && game
            .players
            .get(enemy)
            .is_some_and(|player| player.kind == PlayerKind::Major)
    {
        units.max(i64::from(strongest_trained_melee(game, enemy)))
    } else {
        units
    };
    units + defense
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::DistrictKind;
    use crate::{
        Command, Simulator,
        congress::{Enactment, Resolution, Side, Target as CongressTarget},
        culture::{Slot, Work, WorkKind},
        geography::map_regions::{Area, AreaId, MapRegion, MapRegionId, Partition},
        hex::Board,
        ids::CityId,
        model::{City, District, Era, Improvement, Plot, Production, Terrain, Unit, UnitStore},
        modifier::{Condition, Effect, Modifier, Target},
        policy::{Policy, RandomPolicy},
        query,
        setup::{GameConfig, GameDifficulty, StartEra, new_game},
        yields::Yields,
    };
    use std::sync::Arc;

    const ENEMY: PlayerId = PlayerId(0);
    const OTHER_MAJOR: PlayerId = PlayerId(1);
    const OWNER: PlayerId = PlayerId(2);
    const RALLY: PlotId = PlotId(32);
    const TARGET: PlotId = PlotId(36);
    const RESOURCE: PlotId = PlotId(37);

    struct Fixture {
        sim: Simulator,
        origin: CityId,
        target: CityId,
    }

    impl Fixture {
        fn new(roster_size: u32) -> Self {
            let rules = Arc::new(Ruleset::stock());
            let mut game = new_game(
                &rules,
                GameConfig {
                    start_era: StartEra::Ancient,
                    difficulty: Some(GameDifficulty::Prince),
                    major_players: 2,
                    city_states: 1,
                    barbarians: false,
                    tribal_villages: false,
                    ..GameConfig::default()
                },
            )
            .unwrap();
            game.board = Board::new(
                14,
                7,
                false,
                Plot {
                    terrain: Terrain::Grassland,
                    ..Plot::default()
                },
            );
            let area = AreaId(0);
            let region = MapRegionId(0);
            let count = game.board.plots.len();
            game.systems.geography = crate::geography::State {
                map_regions: Some(Partition {
                    plot_areas: Some(vec![area; count]),
                    plot_regions: (0..count as u32)
                        .map(|plot| (PlotId(plot), region))
                        .collect(),
                    regions: vec![MapRegion {
                        id: region,
                        area: Some(area),
                    }],
                    areas: [(area, Area { size: count })].into(),
                }),
                ..Default::default()
            };
            game.systems.environment = Default::default();
            game.systems.tactics = Default::default();
            game.units = UnitStore::new_stock();
            for (_, player) in game.players.iter_mut() {
                player.units.clear();
                player.visible.clear();
                player.discovered.clear();
                player.known_plots.clear();
                player.known_cliff_edges = Default::default();
            }
            let origin = add_city(&mut game, OWNER, RALLY);
            let target = add_city(&mut game, ENEMY, TARGET);
            add_city(&mut game, OTHER_MAJOR, PlotId(83));
            for plot in 29..29 + roster_size {
                crate::lifecycle::insert_unit(
                    &mut game,
                    Unit {
                        owner: OWNER,
                        kind: "warrior".into(),
                        plot: PlotId(plot),
                        hp: 100,
                        ..Unit::default()
                    },
                );
            }
            game.systems.tactics.strongest_melee.insert(OWNER, 20);
            game.systems.tactics.strongest_melee.insert(ENEMY, 20);
            // Exercise startup against an empty target without a Palace defense bonus.
            game.players.get_mut(ENEMY).unwrap().palace_pillaged = true;
            game.players.get_mut(OWNER).unwrap().met.insert(ENEMY);
            game.players.get_mut(ENEMY).unwrap().met.insert(OWNER);
            let mut sim = Simulator::new(rules, game).unwrap();
            crate::engine::initialize_first_activation(&sim.rules, &mut sim.game);
            Self {
                sim,
                origin,
                target,
            }
        }

        fn activate_city_state(&mut self) {
            self.end_turn();
            while self.sim.game.active_player != OWNER {
                self.end_turn();
            }
        }

        fn end_turn(&mut self) {
            let actor = self.sim.game.active_player;
            let mut policy = RandomPolicy::new(1);
            loop {
                let view = self.sim.player_view().unwrap();
                if view.obligations().is_empty() {
                    break;
                }
                let decision = policy.choose_view(&view).unwrap().unwrap();
                self.sim.execute(actor, decision).unwrap();
            }
            self.sim.execute(actor, Command::EndTurn).unwrap();
        }

        fn discover_target(&mut self) {
            self.sim
                .game
                .players
                .get_mut(OWNER)
                .unwrap()
                .discovered
                .insert(TARGET);
        }

        fn declare_war(&mut self) {
            crate::diplomacy::enact_emergency_war(&mut self.sim.game, OWNER, ENEMY);
        }

        fn known_target(&self) -> Option<&KnownCity> {
            self.sim
                .game
                .systems
                .npc
                .city_state_assault_knowledge
                .known_cities(OWNER)
                .iter()
                .find(|city| city.city == self.target)
        }

        fn candidate(&self) -> Option<AssaultCandidate> {
            freeze_candidate(&self.sim.rules, &self.sim.game, OWNER)
        }

        fn active(&self) -> Option<&city_state_assault::CityAssault> {
            self.sim.game.systems.npc.city_state_assaults.active(OWNER)
        }

        fn add_resource(&mut self, plot: PlotId, kind: &str) {
            self.sim
                .game
                .cities
                .get_mut(self.target)
                .unwrap()
                .territory
                .insert(plot);
            let tile = self.sim.game.board.get_mut(plot).unwrap();
            tile.owner = Some(ENEMY);
            tile.improvement = Some(Improvement {
                kind: "farm".into(),
                pillaged: false,
            });
            tile.resource = Some(kind.into());
        }

        fn with_snapshot(&self, saved: &str) -> Self {
            Self {
                sim: Simulator::from_snapshot_json(Arc::clone(&self.sim.rules), saved).unwrap(),
                origin: self.origin,
                target: self.target,
            }
        }

        fn reload(&mut self) {
            let saved = self.sim.snapshot_json().unwrap();
            self.sim = Simulator::from_snapshot_json(Arc::clone(&self.sim.rules), &saved).unwrap();
        }
    }

    fn add_city(game: &mut Game, owner: PlayerId, plot: PlotId) -> CityId {
        let city = game.cities.insert(City {
            owner,
            founder: owner,
            plot,
            population: 3,
            hp: 200,
            loyalty: 100,
            territory: [plot].into(),
            ..City::default()
        });
        let district = game.insert_district(District {
            city,
            kind: DistrictKind::CityCenter,
            plot,
            ..District::default()
        });
        game.cities.get_mut(city).unwrap().districts.push(district);
        let player = game.players.get_mut(owner).unwrap();
        player.cities.push(city);
        player.capital = Some(city);
        let tile = game.board.get_mut(plot).unwrap();
        tile.owner = Some(owner);
        tile.city = Some(city);
        tile.district = Some(district);
        city
    }

    #[test]
    fn fresh_targets_lag_a_cached_trade_route_and_survive_reload() {
        let mut f = Fixture::new(3);
        f.discover_target();
        assert!(!has_connection(&f.sim.game, f.origin, f.target));
        // Seed the older peace-time connection independently of the city
        // report to isolate the missing Targets input at the first freeze.
        crate::npc::city_state_assault_trade::refresh(
            &f.sim.rules,
            &mut f.sim.game,
            OWNER,
            &[f.target],
        );
        assert!(f.known_target().is_none());
        assert!(has_connection(&f.sim.game, f.origin, f.target));
        f.declare_war();

        f.activate_city_state();
        assert!(f.active().is_none());
        assert_eq!(
            additional_capture_value_q8(f.known_target().unwrap(), |_| unreachable!()),
            Ok(0)
        );
        assert!(has_connection(&f.sim.game, f.origin, f.target));
        let candidate = f.candidate().unwrap();
        assert_eq!(candidate.target_city, f.target);
        assert_eq!(candidate.rally_city, f.origin);
        assert!(candidate.capture_value_q8 - candidate.score_q8 > 256);

        f.reload();
        f.activate_city_state();
        let expected = f.active().unwrap().clone();
        assert_eq!(expected.stage, city_state_assault::AssaultStage::Preparing);
        assert_eq!(expected.target.city, f.target);
        assert_eq!(expected.rally.city, f.origin);
        assert_eq!(expected.enemy, ENEMY);
        assert_eq!(expected.trigger_value, candidate.capture_value_q8 >> 8);
        assert_eq!(expected.land_members.len(), 3);
        f.reload();
        assert_eq!(f.active(), Some(&expected));
    }

    #[test]
    fn military_starts_from_frozen_capture_knowledge_after_targets_refresh() {
        let mut f = Fixture::new(3);
        f.discover_target();
        assert!(!has_connection(&f.sim.game, f.origin, f.target));
        f.activate_city_state();
        assert!(has_connection(&f.sim.game, f.origin, f.target));
        f.end_turn();
        f.declare_war();
        let prior_capture_value = f.candidate().unwrap().capture_value_q8;
        f.add_resource(RESOURCE, "diamonds");
        assert_eq!(
            additional_capture_value_q8(f.known_target().unwrap(), |_| unreachable!()),
            Ok(0)
        );
        assert_eq!(f.candidate().unwrap().capture_value_q8, prior_capture_value);

        f.activate_city_state();
        assert!(
            f.known_target()
                .unwrap()
                .capture_assets
                .as_ref()
                .unwrap()
                .luxuries
                .iter()
                .any(|kind| kind.as_str() == "diamonds")
        );
        let active = f.active().unwrap();
        assert_eq!(active.target.city, f.target);
        assert_eq!(active.trigger_value, prior_capture_value >> 8);
    }

    #[test]
    fn remembered_luxuries_add_distinct_q8_values_with_current_congress_bans() {
        let mut f = Fixture::new(3);
        f.add_resource(RESOURCE, "diamonds");
        f.add_resource(PlotId(38), "diamonds");
        f.add_resource(PlotId(50), "silk");
        f.discover_target();
        f.activate_city_state();
        f.declare_war();

        let known = f.known_target().unwrap();
        assert_eq!(
            additional_capture_value_q8(known, |asset| match asset {
                CaptureAsset::Luxury("diamonds") => 257,
                CaptureAsset::Luxury("silk") => 259,
                _ => unreachable!(),
            }),
            Ok(516)
        );
        let both = f.candidate().unwrap().capture_value_q8;
        for (resource, difference) in [("diamonds", 15_867), ("silk", 2 * 15_867)] {
            f.sim.game.systems.congress.active.push(Enactment {
                resolution: Resolution::LuxuryPolicy,
                side: Side::B,
                target: CongressTarget::Resource(resource.into()),
                expires: f.sim.game.turn + 10,
            });
            assert_eq!(both - f.candidate().unwrap().capture_value_q8, difference);
        }
        f.activate_city_state();
        assert_eq!(f.active().unwrap().trigger_value, (both - 2 * 15_867) >> 8);
    }

    #[test]
    fn remembered_strategics_add_one_value_per_resource_type() {
        let mut f = Fixture::new(3);
        for player in [OWNER, ENEMY] {
            f.sim
                .game
                .players
                .get_mut(player)
                .unwrap()
                .technologies
                .extend(["bronze_working".into(), "iron_working".into()]);
        }
        f.add_resource(RESOURCE, "iron");
        f.add_resource(PlotId(38), "iron");
        f.discover_target();
        f.activate_city_state();
        f.declare_war();

        let value = strategic_capture_value_q8(&f.sim.rules, &f.sim.game, OWNER, "iron");
        assert!(value > 0);
        assert_eq!(
            additional_capture_value_q8(f.known_target().unwrap(), |asset| match asset {
                CaptureAsset::Strategic("iron") => value,
                _ => unreachable!(),
            }),
            Ok(value)
        );
        let capture = f.candidate().unwrap().capture_value_q8;
        // The target's deposits come from Targets knowledge. The buyer's
        // spendable stock is read live when Military values those deposits.
        f.sim.game.board.get_mut(RESOURCE).unwrap().resource = None;
        f.sim.game.board.get_mut(PlotId(38)).unwrap().resource = None;
        assert_eq!(f.candidate().unwrap().capture_value_q8, capture);
        f.sim
            .game
            .players
            .get_mut(OWNER)
            .unwrap()
            .resources
            .insert("iron".into(), 40);
        assert!(f.candidate().unwrap().capture_value_q8 < capture);
    }

    #[test]
    fn remembered_great_works_prevent_automatic_start() {
        let mut f = Fixture::new(3);
        f.add_resource(PlotId(50), "silk");
        let game = &mut f.sim.game;
        let plot = PlotId(51);
        let mut theater = District {
            city: f.target,
            kind: DistrictKind::TheaterSquare,
            plot,
            ..District::default()
        };
        theater.buildings.install("amphitheater".into());
        let district = game.insert_district(theater);
        let city = game.cities.get_mut(f.target).unwrap();
        city.districts.push(district);
        city.territory.insert(plot);
        let tile = game.board.get_mut(plot).unwrap();
        tile.owner = Some(ENEMY);
        tile.district = Some(district);
        game.systems.culture.works.push(Work {
            name: "Fixture Writing".into(),
            creator: String::new(),
            kind: WorkKind::Writing,
            era: Era::Ancient,
            origin: ENEMY,
            location: Slot {
                city: f.target,
                building: "amphitheater".into(),
                index: 0,
            }
            .into(),
        });
        f.discover_target();
        f.activate_city_state();
        assert!(has_connection(&f.sim.game, f.origin, f.target));
        f.declare_war();
        assert_eq!(
            additional_capture_value_q8(f.known_target().unwrap(), |_| unreachable!()),
            Err(CaptureAssetsUnavailable::GreatWorks)
        );
        assert!(f.candidate().is_none());
        f.activate_city_state();
        assert!(f.active().is_none());
    }

    #[test]
    fn restored_military_uses_prior_gold_and_current_building_yields_for_luxuries() {
        let mut f = Fixture::new(3);
        f.add_resource(RESOURCE, "diamonds");
        f.discover_target();
        let rules = Arc::make_mut(&mut f.sim.rules);
        rules.buildings.get_mut("granary").unwrap().maintenance = 900;
        rules.buildings.get_mut("monument").unwrap().yields = Yields {
            gold: 3200,
            ..Yields::ZERO
        };
        let center = f.sim.game.cities.get(f.origin).unwrap().districts[0];
        f.sim
            .game
            .districts
            .get_mut(center)
            .unwrap()
            .buildings
            .install("granary".into());
        f.sim.game.players.get_mut(OWNER).unwrap().gold.set_cents(0);
        assert!(
            f.sim
                .game
                .systems
                .npc
                .city_state_assault_economic
                .is_empty()
        );
        f.activate_city_state();

        // Treasury settles -2.5 Gold. Bankruptcy puts the stock back at zero.
        assert_eq!(f.sim.game.players.get(OWNER).unwrap().gold.cents(), 0);
        let prior = PriorEconomicGoldBonus::from_last_income_q8(-640);
        assert_eq!(
            f.sim
                .game
                .systems
                .npc
                .city_state_assault_economic
                .gold_bonus(OWNER),
            prior
        );
        assert!(has_connection(&f.sim.game, f.origin, f.target));
        f.declare_war();
        let balance = query::amenities(&f.sim.rules, &f.sim.game, f.origin);
        let city = f.sim.game.cities.get_mut(f.origin).unwrap();
        // The next, profitable Treasury activation removes the bankruptcy Amenity penalty.
        city.amenities_bonus -= balance + 2;
        city.modifiers.push(Modifier {
            target: Target::City,
            condition: Condition::Always,
            effect: Effect::FlatYields(Yields {
                gold: 1200,
                ..Yields::ZERO
            }),
        });
        let monument = Production::Building("monument".into());
        f.sim
            .execute(
                OWNER,
                Command::SetProduction {
                    city: f.origin,
                    production: monument.clone(),
                },
            )
            .unwrap();
        let bank = &mut f.sim.game.cities.get_mut(f.origin).unwrap().production_bank;
        let unfinished_bank = bank.clone();
        bank.credit(Some(&monument), 6000).unwrap();

        let saved = f.sim.snapshot_json().unwrap();
        let mut before_completion = f.with_snapshot(&saved);
        let mut legacy = serde_json::from_str::<serde_json::Value>(&saved).unwrap();
        assert!(
            legacy["game"]["systems"]["npc"]
                .as_object_mut()
                .unwrap()
                .remove("city_state_assault_economic")
                .is_some()
        );
        let mut without_prior_gold = f.with_snapshot(&legacy.to_string());
        f.reload();

        before_completion
            .sim
            .game
            .cities
            .get_mut(f.origin)
            .unwrap()
            .production_bank = unfinished_bank;
        before_completion.activate_city_state();
        without_prior_gold.activate_city_state();
        f.activate_city_state();

        for branch in [&f, &before_completion, &without_prior_gold] {
            assert_eq!(
                query::amenities(&branch.sim.rules, &branch.sim.game, branch.origin),
                -1
            );
            assert!(
                branch
                    .sim
                    .game
                    .systems
                    .npc
                    .city_state_assault_economic
                    .is_empty()
            );
            assert_eq!(branch.active().unwrap().target.city, branch.target);
        }
        let trigger = f.active().unwrap().trigger_value;
        assert!(trigger > before_completion.active().unwrap().trigger_value);
        assert!(trigger > without_prior_gold.active().unwrap().trigger_value);
    }

    #[test]
    fn a_production_completion_counts_toward_the_same_activation_roster_minimum() {
        let mut f = Fixture::new(2);
        f.discover_target();
        f.activate_city_state();
        assert!(has_connection(&f.sim.game, f.origin, f.target));
        f.declare_war();
        assert!(f.candidate().is_none());
        let warrior = Production::Unit("warrior".into());
        f.sim
            .execute(
                OWNER,
                Command::SetProduction {
                    city: f.origin,
                    production: warrior.clone(),
                },
            )
            .unwrap();
        let city = f.sim.game.cities.get_mut(f.origin).unwrap();
        city.production_bank.credit(Some(&warrior), 4000).unwrap();

        f.activate_city_state();
        assert_eq!(f.sim.game.units.owner_roster_count(OWNER), 3);
        assert_eq!(f.active().unwrap().target.city, f.target);
    }

    #[test]
    fn refreshed_team_strength_floors_signed_units_once_when_a_major_city_has_defense() {
        let mut f = Fixture::new(3);
        let support = PlotId(38);
        add_city(&mut f.sim.game, ENEMY, support);
        f.sim.game.systems.tactics.strongest_melee.insert(ENEMY, 45);
        f.discover_target();
        f.sim
            .game
            .players
            .get_mut(OWNER)
            .unwrap()
            .discovered
            .insert(support);
        crate::lifecycle::insert_unit(
            &mut f.sim.game,
            Unit {
                owner: ENEMY,
                kind: "battering_ram".into(),
                plot: PlotId(34),
                hp: 50,
                ..Unit::default()
            },
        );
        f.activate_city_state();
        let defenses: Vec<_> = f
            .sim
            .game
            .systems
            .npc
            .city_state_assault_knowledge
            .known_cities(OWNER)
            .iter()
            .filter(|city| city.owner == ENEMY)
            .map(|city| i64::from(city.defense(false)))
            .collect();
        assert_eq!(defenses.len(), 2);
        assert!(defenses.iter().all(|&defense| defense > 0));
        let total_defense = defenses.iter().sum::<i64>();
        let strength = |f: &Fixture, plot| {
            refreshed_enemy_team_strength(&f.sim.rules, &f.sim.game, OWNER, ENEMY, plot)
        };
        assert_eq!(strength(&f, TARGET), 45 + total_defense);
        assert_eq!(strength(&f, PlotId(31)), -5);
        f.sim.game.players.get_mut(ENEMY).unwrap().kind = PlayerKind::FreeCities;
        assert_eq!(strength(&f, TARGET), -5 + total_defense);
    }
}
