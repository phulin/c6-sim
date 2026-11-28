//! Directed stock War Score used by City-State City Assault.
#[cfg(test)]
use crate::model::UnitKind;
use crate::{
    fortifications::{self, FortifiedSite},
    ids::{CityId, PlayerId, UnitId},
    model::{Game, PlayerKind, Unit},
    rules::Ruleset,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

const ONE_POINT_Q8: i64 = 256;
const NO_PLAYER: PlayerId = PlayerId(u32::MAX);

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CityStateAssaultWarScore(BTreeMap<PlayerId, BTreeMap<PlayerId, i64>>);

impl CityStateAssaultWarScore {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Signed score from the acting player's perspective, in units of 1/256.
    pub fn score_q8(&self, actor: PlayerId, opponent: PlayerId) -> i64 {
        self.0
            .get(&actor)
            .and_then(|scores| scores.get(&opponent))
            .copied()
            .unwrap_or(0)
    }

    fn add(&mut self, actor: PlayerId, opponent: PlayerId, change: i64) {
        if change == 0 {
            return;
        }
        let next = self.score_q8(actor, opponent).saturating_add(change);
        if next == 0 {
            self.clear(actor, opponent);
        } else {
            self.0.entry(actor).or_default().insert(opponent, next);
        }
    }

    fn clear(&mut self, actor: PlayerId, opponent: PlayerId) {
        if let Some(scores) = self.0.get_mut(&actor) {
            scores.remove(&opponent);
            if scores.is_empty() {
                self.0.remove(&actor);
            }
        }
    }
}

pub(crate) fn on_war_declared(game: &mut Game, actor: PlayerId, target: PlayerId) {
    {
        let scores = &mut game.systems.npc.city_state_assault_war_score;
        scores.clear(actor, target);
        scores.clear(target, actor);
    }
}

/// Called once during a qualifying Targets activation for the acting player.
pub(crate) fn decay_at_targets_activation(_rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    if !game.players.get(actor).is_some_and(|player| player.alive) {
        return;
    }
    let Some(mut scores) = game
        .systems
        .npc
        .city_state_assault_war_score
        .0
        .remove(&actor)
    else {
        return;
    };
    scores.retain(|&opponent, score| {
        if opponent != NO_PLAYER && !is_at_war_in_relations(game, actor, opponent) {
            let magnitude = score.unsigned_abs();
            let points = if magnitude > (1000 * ONE_POINT_Q8) as u64 {
                100
            } else {
                10
            };
            let change = magnitude.min((points * ONE_POINT_Q8) as u64) as i64;
            *score -= change * score.signum();
        }
        *score != 0
    });
    if !scores.is_empty() {
        game.systems
            .npc
            .city_state_assault_war_score
            .0
            .insert(actor, scores);
    }
}

pub(crate) fn is_at_war_in_relations(game: &Game, actor: PlayerId, opponent: PlayerId) -> bool {
    use PlayerKind::{Barbarian, CityState, FreeCities, Major};

    let kind = |id| {
        game.players
            .get(id)
            .filter(|player| player.alive)
            .map(|player| player.kind)
    };
    let (Some(actor_kind), Some(opponent_kind)) = (kind(actor), kind(opponent)) else {
        return false;
    };
    // Stock initializes these pairings in the relation table even though the
    // simulator supplies their hostility implicitly. The other special pairs
    // can be tactically hostile without a war entry in that table.
    matches!(
        (actor_kind, opponent_kind),
        (Barbarian, Major | CityState)
            | (Major | CityState, Barbarian)
            | (FreeCities, Major)
            | (Major, FreeCities)
    ) || game
        .diplomacy
        .relation(actor, opponent)
        .is_some_and(|relation| relation.at_war)
}

#[derive(Clone, Copy)]
pub(crate) struct UnitValue(i64);

impl UnitValue {
    pub(crate) fn snapshot(rules: &Ruleset, game: &Game, id: UnitId, unit: &Unit) -> Self {
        // Unit definitions store production in hundredths. The score uses whole base cost.
        let cost = i64::from(rules.units[unit.kind].cost / 100);
        // Simulator promotion levels start at zero, corresponding to a stock unit's level one.
        let promotions = i64::from(crate::tactics::promotion_level(game, id));
        Self(((cost >> 2) + promotions * (cost >> 4)) * ONE_POINT_Q8)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct DefendingDistrict {
    city: CityId,
    inner_hp: i32,
}

impl DefendingDistrict {
    pub(crate) fn after_combat(
        rules: &Ruleset,
        game: &Game,
        before: &FortifiedSite,
    ) -> Option<Self> {
        let after = fortifications::site(rules, game, before.id)?;
        // A City Center can keep its simulator CityId during a capture. The old
        // city's registration is unavailable to this event once ownership changes.
        (after.city == before.city && after.owner == before.owner).then_some(Self {
            city: before.city,
            inner_hp: after.inner_hp,
        })
    }
}

/// The combat participants are interpreted in order of stock score precedence.
pub(crate) fn record_combat(
    game: &mut Game,
    attacker: PlayerId,
    defender: PlayerId,
    attacker_loss: Option<UnitValue>,
    defender_loss: Option<UnitValue>,
    district: Option<DefendingDistrict>,
) {
    let [attack_change, defend_change] = if let Some(UnitValue(value)) = attacker_loss {
        [-value, value]
    } else if let Some(UnitValue(value)) = defender_loss {
        [value, -value]
    } else if let Some(site) = district {
        let knowledge = &game.systems.npc.city_state_assault_knowledge;
        let factor_q8 = if site.inner_hp <= 0 { 76 } else { 5 };
        let value = |observer| {
            knowledge
                .known_cities(observer)
                .iter()
                .find(|known| known.city == site.city)
                .map_or(0, |known| i64::from(known.neutral_city_value()))
        };
        [factor_q8 * value(attacker), -factor_q8 * value(defender)]
    } else {
        return;
    };
    let scores = &mut game.systems.npc.city_state_assault_war_score;
    scores.add(attacker, defender, attack_change);
    scores.add(defender, attacker, defend_change);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::DistrictKind;
    use crate::research::membership::TechnologyId;
    use crate::{
        MovementPoints, diplomacy,
        engine::{AttackTarget, Command, Simulator},
        fortifications::{DistrictFortification, FortifiedSiteId},
        hex::Board,
        ids::{DistrictId, PlotId},
        model::{City, District, Player, Plot, Terrain},
        npc::city_state_assault_knowledge::on_plot_revealed,
        rules::AttackMode,
        setup::{GameConfig, new_game},
        tactics,
    };
    use std::sync::Arc;

    const MAJOR: PlayerId = PlayerId(0);
    const OTHER_MAJOR: PlayerId = PlayerId(1);

    fn fixture() -> (Ruleset, Game) {
        let rules = Ruleset::stock();
        let mut game = new_game(
            &rules,
            GameConfig {
                major_players: 2,
                city_states: 0,
                barbarians: false,
                tribal_villages: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        game.units = Default::default();
        game.board = Board::new(
            12,
            8,
            false,
            Plot {
                terrain: Terrain::Grassland,
                ..Plot::default()
            },
        );
        for (_, player) in game.players.iter_mut() {
            player.units.clear();
            player.visible.clear();
            player.discovered.clear();
        }
        (rules, game)
    }

    fn scores(game: &Game, a: PlayerId, b: PlayerId) -> [i64; 2] {
        let history = &game.systems.npc.city_state_assault_war_score;
        [history.score_q8(a, b), history.score_q8(b, a)]
    }

    fn unit(game: &mut Game, actor: PlayerId, plot: PlotId, kind: UnitKind, hp: i32) -> UnitId {
        let id = game.units.insert(Unit {
            owner: actor,
            kind,
            plot,
            hp,
            movement: MovementPoints::from_whole(2),
            attacks_remaining: 1,
            ..Unit::default()
        });
        game.players.get_mut(actor).unwrap().units.push(id);
        id
    }

    fn district(game: &mut Game, city: CityId, plot: PlotId, kind: DistrictKind) -> DistrictId {
        let id = game.insert_district(District {
            city,
            kind,
            plot,
            fortification: (kind == DistrictKind::Encampment).then(DistrictFortification::default),
            ..District::default()
        });
        let live = game.cities.get_mut(city).unwrap();
        live.territory.insert(plot);
        live.districts.push(id);
        let tile = game.board.get_mut(plot).unwrap();
        tile.owner = Some(live.owner);
        tile.district = Some(id);
        id
    }

    fn city(game: &mut Game, owner: PlayerId, plot: PlotId) -> CityId {
        let city = game.cities.insert(City {
            owner,
            founder: owner,
            plot,
            hp: 200,
            population: 3,
            loyalty: 100,
            ..City::default()
        });
        game.players.get_mut(owner).unwrap().cities.push(city);
        game.board.get_mut(plot).unwrap().city = Some(city);
        district(game, city, plot, DistrictKind::CityCenter);
        city
    }

    #[test]
    fn targets_activation_decays_only_peaceful_scores_for_its_actor() {
        let (rules, mut game) = fixture();
        let neutral = game.players.insert(Player::default());
        let war = game.players.insert(Player {
            alive: true,
            ..Player::default()
        });
        let small = game.players.insert(Player::default());
        game.diplomacy.relation_mut(MAJOR, war).at_war = true;
        let saved = serde_json::to_string(&game).unwrap();
        assert!(!saved.contains("city_state_assault_war_score"));
        game = serde_json::from_str(&saved).unwrap();
        let history = &mut game.systems.npc.city_state_assault_war_score;
        history.add(MAJOR, OTHER_MAJOR, 256_000);
        history.add(OTHER_MAJOR, MAJOR, -256_000);
        history.add(MAJOR, neutral, -256_001);
        history.add(MAJOR, war, 256_001);
        history.add(MAJOR, small, -5);
        let saved = serde_json::to_string(&game).unwrap();
        game = serde_json::from_str(&saved).unwrap();
        assert_eq!(scores(&game, MAJOR, neutral), [-256_001, 0]);

        decay_at_targets_activation(&rules, &mut game, MAJOR);
        assert_eq!(scores(&game, MAJOR, OTHER_MAJOR), [253_440, -256_000]);
        assert_eq!(scores(&game, MAJOR, neutral), [-230_401, 0]);
        assert_eq!(scores(&game, MAJOR, war), [256_001, 0]);
        assert_eq!(scores(&game, MAJOR, small), [0, 0]);
        decay_at_targets_activation(&rules, &mut game, OTHER_MAJOR);
        assert_eq!(scores(&game, MAJOR, OTHER_MAJOR), [253_440, -253_440]);
    }

    #[test]
    fn targets_decay_uses_native_special_player_relations() {
        let (rules, mut game) = fixture();
        let mut player = |kind, alive| {
            game.players.insert(Player {
                kind,
                alive,
                ..Player::default()
            })
        };
        let city_state = player(PlayerKind::CityState, true);
        let free = player(PlayerKind::FreeCities, true);
        let barbarian = player(PlayerKind::Barbarian, true);
        let defeated = player(PlayerKind::Barbarian, false);
        let unresolved = PlayerId(999);
        for (actor, opponent) in [
            (city_state, free),
            (free, city_state),
            (city_state, barbarian),
            (free, barbarian),
            (free, MAJOR),
            (MAJOR, free),
            (city_state, defeated),
            (defeated, city_state),
            (city_state, unresolved),
            (city_state, NO_PLAYER),
        ] {
            game.systems
                .npc
                .city_state_assault_war_score
                .add(actor, opponent, 5120);
        }

        for actor in [city_state, free, MAJOR, defeated] {
            decay_at_targets_activation(&rules, &mut game, actor);
        }
        assert_eq!(scores(&game, city_state, free), [2560, 2560]);
        assert_eq!(scores(&game, city_state, barbarian), [5120, 0]);
        assert_eq!(scores(&game, free, barbarian), [2560, 0]);
        assert_eq!(scores(&game, MAJOR, free), [5120, 5120]);
        assert_eq!(scores(&game, city_state, defeated), [2560, 5120]);
        assert_eq!(scores(&game, city_state, unresolved), [2560, 0]);
        assert_eq!(scores(&game, city_state, NO_PLAYER), [5120, 0]);
    }

    #[test]
    fn peace_keeps_scores_and_the_next_declaration_clears_both_directions() {
        let (_, mut game) = fixture();
        diplomacy::enact_emergency_war(&mut game, MAJOR, OTHER_MAJOR);
        record_combat(
            &mut game,
            MAJOR,
            OTHER_MAJOR,
            None,
            Some(UnitValue(512)),
            None,
        );
        diplomacy::peace_after_liberation(&mut game, MAJOR, OTHER_MAJOR);
        assert_eq!(scores(&game, MAJOR, OTHER_MAJOR), [512, -512]);
        diplomacy::enact_emergency_war(&mut game, OTHER_MAJOR, MAJOR);
        assert!(game.systems.npc.city_state_assault_war_score.is_empty());
    }

    #[test]
    fn district_scoring_uses_each_observers_city_value_and_final_inner_hp() {
        let (rules, mut game) = fixture();
        let observer = game.players.insert(Player {
            kind: PlayerKind::CityState,
            alive: true,
            ..Player::default()
        });
        let center = PlotId(14);
        let city = city(&mut game, MAJOR, center);
        let encampment = PlotId(15);
        let encampment_id = district(&mut game, city, encampment, DistrictKind::Encampment);
        game.players
            .get_mut(observer)
            .unwrap()
            .visible
            .insert(encampment);
        on_plot_revealed(&rules, &mut game, observer, encampment);
        let value = i64::from(
            game.systems
                .npc
                .city_state_assault_knowledge
                .known_cities(observer)[0]
                .neutral_city_value(),
        );
        game.players
            .get_mut(MAJOR)
            .unwrap()
            .technologies
            .insert(TechnologyId::Steel);
        let site = fortifications::site(&rules, &game, FortifiedSiteId::City(city)).unwrap();
        assert!(site.remaining > 0);
        // An unchanged result and an outer-only hit both use the below-max factor.
        for wall_damage in [0, 20] {
            fortifications::apply_site_damage(&mut game, &site, wall_damage, 0, 1);
            let hit = DefendingDistrict::after_combat(&rules, &game, &site);
            record_combat(&mut game, observer, MAJOR, None, None, hit);
        }
        fortifications::apply_site_damage(&mut game, &site, 0, 200, 1);
        let hit = DefendingDistrict::after_combat(&rules, &game, &site);
        record_combat(&mut game, observer, MAJOR, None, None, hit);
        assert_eq!(scores(&game, observer, MAJOR), [15 * value, 0]);

        let site =
            fortifications::site(&rules, &game, FortifiedSiteId::District(encampment_id)).unwrap();
        fortifications::apply_site_damage(&mut game, &site, 0, 100, 0);
        let hit = DefendingDistrict::after_combat(&rules, &game, &site);
        record_combat(&mut game, MAJOR, observer, None, None, hit);
        assert_eq!(scores(&game, observer, MAJOR), [-61 * value, 0]);

        // Unit deaths take priority even if a district result is available.
        record_combat(
            &mut game,
            observer,
            MAJOR,
            Some(UnitValue(256)),
            Some(UnitValue(512)),
            hit,
        );
        assert_eq!(scores(&game, observer, MAJOR), [-61 * value - 256, 256]);
        record_combat(&mut game, observer, MAJOR, None, Some(UnitValue(512)), hit);
        assert_eq!(scores(&game, observer, MAJOR), [-61 * value + 256, -256]);

        let before = fortifications::site(&rules, &game, FortifiedSiteId::City(city)).unwrap();
        game.cities.get_mut(city).unwrap().owner = observer;
        assert!(DefendingDistrict::after_combat(&rules, &game, &before).is_none());
    }

    #[test]
    fn armed_unit_attack_records_loss_at_base_definition_value_and_stored_level() {
        let (rules, mut game) = fixture();
        let attacker = unit(&mut game, MAJOR, PlotId(14), UnitKind::Warrior, 100);
        let defender = unit(&mut game, OTHER_MAJOR, PlotId(15), UnitKind::Warrior, 1);
        let promotions = &mut game.units.get_mut(defender).unwrap().promotions;
        promotions.insert_id(crate::tactics::PromotionId::Battlecry);
        promotions.insert_id(crate::tactics::PromotionId::Commando);
        game.systems.tactics.promotion_levels.insert(defender, 2);
        game.diplomacy.relation_mut(MAJOR, OTHER_MAJOR).at_war = true;
        crate::visibility::refresh_visibility(&rules, &mut game);
        let mut sim = Simulator {
            rules: Arc::new(rules),
            game,
        };
        sim.execute(
            MAJOR,
            Command::Attack {
                attacker,
                target: AttackTarget::Unit(defender),
                mode: AttackMode::Melee,
            },
        )
        .unwrap();
        assert!(!sim.game.units.contains(defender));
        let value = 14 * ONE_POINT_Q8;
        assert_eq!(scores(&sim.game, MAJOR, OTHER_MAJOR), [value, -value]);
    }

    #[test]
    fn fortified_site_shots_record_unit_loss_for_city_center_and_encampment() {
        let (rules, game) = fixture();
        for encampment in [false, true] {
            let mut game = game.clone();
            let city = city(&mut game, MAJOR, PlotId(14));
            game.systems.tactics.strongest_ranged.insert(MAJOR, 40);
            game.players
                .get_mut(MAJOR)
                .unwrap()
                .technologies
                .insert(TechnologyId::Steel);
            game.players
                .get_mut(MAJOR)
                .unwrap()
                .visible
                .insert(PlotId(15));
            game.diplomacy.relation_mut(MAJOR, OTHER_MAJOR).at_war = true;
            let target = unit(&mut game, OTHER_MAJOR, PlotId(15), UnitKind::Warrior, 1);
            let shot = if encampment {
                let district = district(&mut game, city, PlotId(16), DistrictKind::Encampment);
                tactics::Command::DistrictRangedAttack { district, target }
            } else {
                tactics::Command::CityRangedAttack { city, target }
            };
            tactics::prepare_defensive_strike(&rules, &game, MAJOR, &shot)
                .unwrap()
                .apply(&rules, &mut game);
            assert!(!game.units.contains(target));
            let value = 10 * ONE_POINT_Q8;
            assert_eq!(scores(&game, MAJOR, OTHER_MAJOR), [value, -value]);
        }
    }
}
