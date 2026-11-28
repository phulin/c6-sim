//! Trusted city observations used by stock City-State City Assault.
use crate::{
    capital,
    content::STOCK_RULESET_ID,
    ids::{CityId, PlayerId, PlotId},
    model::{Game, Player, PlayerKind, WonderKind},
    query,
    rules::Ruleset,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CityStateAssaultKnowledge(BTreeMap<PlayerId, ObserverKnowledge>);

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
struct ObserverKnowledge(Vec<KnownCity>);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct KnownCity {
    pub(crate) city: CityId,
    pub(crate) owner: PlayerId,
    pub(crate) center: PlotId,
    pub(crate) population: u32,
    pub(crate) original_capital: bool,
    pub(crate) current_capital: bool,
    pub(crate) production: i32,
    pub(crate) science: i32,
    pub(crate) culture: i32,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) wonders: BTreeSet<WonderKind>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    sampled_this_activation: bool,
}

impl KnownCity {
    pub(crate) fn neutral_city_value(&self) -> i32 {
        let capital_value = if self.original_capital {
            200
        } else {
            100 * i64::from(self.current_capital)
        };
        let yields = i64::from(self.production) + i64::from(self.science) + i64::from(self.culture);
        let value = 450
            + 50 * i64::from(self.population / 5)
            + capital_value
            + 80 * self.wonders.len() as i64
            + 7 * yields;
        value.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
    }
}

impl CityStateAssaultKnowledge {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn known_cities(&self, actor: PlayerId) -> &[KnownCity] {
        self.0
            .get(&actor)
            .map_or(&[], |knowledge| knowledge.0.as_slice())
    }

    pub(crate) fn known_city_ids(&self, actor: PlayerId) -> impl Iterator<Item = CityId> + '_ {
        self.known_cities(actor).iter().map(|city| city.city)
    }
}

impl ObserverKnowledge {
    fn observe_plot(&mut self, rules: &Ruleset, game: &Game, plot: PlotId, check_wonder: bool) {
        let Some(tile) = game.board.get(plot) else {
            return;
        };
        if let Some(district) = tile.district {
            let Some(district) = game.districts.get(district).filter(|d| d.plot == plot) else {
                return;
            };
            self.observe_city(rules, game, district.city);
        } else if check_wonder {
            let wonder = game
                .world
                .wonder_sites
                .get(&plot)
                .map(|site| (site.city, &site.kind))
                .or_else(|| {
                    let kind = tile.wonder.as_ref()?;
                    Some((*game.world.wonders.get(kind)?, kind))
                });
            if let Some((city, kind)) = wonder
                && let Some(known) = self.observe_city(rules, game, city)
            {
                known.wonders.insert(kind.clone());
            }
        }
    }

    fn observe_city(
        &mut self,
        rules: &Ruleset,
        game: &Game,
        city: CityId,
    ) -> Option<&mut KnownCity> {
        let live = game.cities.get(city)?;
        let index = self.0.iter().position(|known| known.city == city);
        if let Some(index) = index
            && self.0[index].sampled_this_activation
        {
            return Some(&mut self.0[index]);
        }
        let facts = query::city_yield_facts(rules, game, city).expect("live city has yield facts");
        let mut snapshot = KnownCity {
            city,
            owner: live.owner,
            center: live.plot,
            population: live.population,
            original_capital: capital::is_protected(game, city),
            current_capital: capital::is_current(game, city),
            production: facts.build_production.category.raw_q8().div_euclid(256) as i32,
            science: facts.stock_science_q8.div_euclid(256),
            culture: facts.stock_culture_q8.div_euclid(256),
            wonders: BTreeSet::new(),
            sampled_this_activation: true,
        };
        if let Some(index) = index {
            let known = &mut self.0[index];
            snapshot.wonders = std::mem::take(&mut known.wonders);
            *known = snapshot;
            Some(known)
        } else {
            self.0.push(snapshot);
            self.0.last_mut()
        }
    }
}

fn observer<'a>(rules: &Ruleset, game: &'a Game, actor: PlayerId) -> Option<&'a Player> {
    game.players.get(actor).filter(|player| {
        rules.id == STOCK_RULESET_ID && player.alive && player.kind == PlayerKind::CityState
    })
}

/// Accept a district reveal after its sight is published, in the caller's order.
pub(crate) fn on_plot_revealed(rules: &Ruleset, game: &mut Game, actor: PlayerId, plot: PlotId) {
    let Some(player) = observer(rules, game, actor) else {
        return;
    };
    let visible = player.visible.contains(&plot);
    if !visible && !player.discovered.contains(&plot) {
        return;
    }
    let mut knowledge = take_knowledge(game, actor);
    knowledge.observe_plot(rules, game, plot, false);
    store_knowledge(game, actor, knowledge);
}

/// Start a new sampling window and visit revealed plots in ascending order.
pub(crate) fn sweep_activation(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    if observer(rules, game, actor).is_none() {
        return;
    }
    let mut knowledge = take_knowledge(game, actor);
    for city in &mut knowledge.0 {
        city.sampled_this_activation = false;
    }
    let player = game.players.get(actor).expect("City-State observer");
    for &plot in player.discovered.union(&player.visible) {
        knowledge.observe_plot(rules, game, plot, player.visible.contains(&plot));
    }
    store_knowledge(game, actor, knowledge);
}

fn take_knowledge(game: &mut Game, actor: PlayerId) -> ObserverKnowledge {
    game.systems
        .npc
        .city_state_assault_knowledge
        .0
        .remove(&actor)
        .unwrap_or_default()
}

fn store_knowledge(game: &mut Game, actor: PlayerId, knowledge: ObserverKnowledge) {
    if !knowledge.0.is_empty() {
        game.systems
            .npc
            .city_state_assault_knowledge
            .0
            .insert(actor, knowledge);
    }
}

/// Removal or transfer invalidates the old registration even for observers under fog.
pub(crate) fn forget_city(game: &mut Game, city: CityId) {
    game.systems
        .npc
        .city_state_assault_knowledge
        .0
        .retain(|_, knowledge| {
            knowledge.0.retain(|known| known.city != city);
            !knowledge.0.is_empty()
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        engine::initialize_first_activation,
        hex::Board,
        lifecycle::{self, CityTransfer},
        model::{City, District, Plot, WonderLayout, WonderSite},
        npc::city_state_assault_trade::has_connection,
        production::ConstructionStatus,
        setup::{GameConfig, StartEra, new_game},
    };

    const MAJOR: PlayerId = PlayerId(0);
    const OTHER_MAJOR: PlayerId = PlayerId(1);

    struct Fixture {
        rules: Ruleset,
        game: Game,
        observer: PlayerId,
    }

    impl Fixture {
        fn new() -> Self {
            Self::new_at_era(StartEra::Ancient)
        }

        fn new_at_era(start_era: StartEra) -> Self {
            let rules = Ruleset::stock();
            let mut game = new_game(
                &rules,
                GameConfig {
                    major_players: 2,
                    city_states: 0,
                    barbarians: false,
                    tribal_villages: false,
                    start_era,
                    ..GameConfig::default()
                },
            )
            .unwrap();
            game.board = Board::new(12, 1, false, Plot::default());
            let observer = game.players.insert(Player {
                kind: PlayerKind::CityState,
                alive: true,
                ..Player::default()
            });
            Self {
                rules,
                game,
                observer,
            }
        }

        fn city(&mut self, owner: PlayerId, center: u32) -> CityId {
            let city = self.game.cities.insert(City {
                owner,
                founder: owner,
                plot: PlotId(center),
                population: 3,
                loyalty: 100,
                ..City::default()
            });
            self.game.players.get_mut(owner).unwrap().cities.push(city);
            self.game.board.get_mut(PlotId(center)).unwrap().city = Some(city);
            self.district(city, center, "city_center");
            city
        }

        fn district(&mut self, city: CityId, plot: u32, kind: &str) {
            let plot = PlotId(plot);
            let district = self.game.insert_district(District {
                city,
                kind: kind.into(),
                plot,
                ..District::default()
            });
            let live = self.game.cities.get_mut(city).unwrap();
            live.districts.push(district);
            live.territory.insert(plot);
            let tile = self.game.board.get_mut(plot).unwrap();
            tile.district = Some(district);
            tile.owner = Some(live.owner);
        }

        fn reveal(&mut self, plot: u32, visible: bool) {
            let player = self.game.players.get_mut(self.observer).unwrap();
            player.discovered.insert(PlotId(plot));
            if visible {
                player.visible.insert(PlotId(plot));
            }
            on_plot_revealed(&self.rules, &mut self.game, self.observer, PlotId(plot));
        }

        fn sweep(&mut self) {
            sweep_activation(&self.rules, &mut self.game, self.observer);
        }

        fn ids(&self) -> Vec<CityId> {
            self.game
                .systems
                .npc
                .city_state_assault_knowledge
                .known_city_ids(self.observer)
                .collect()
        }

        fn records(&self) -> &[KnownCity] {
            self.game
                .systems
                .npc
                .city_state_assault_knowledge
                .known_cities(self.observer)
        }
    }

    #[test]
    fn district_reveal_order_is_preserved_across_activation_sweeps() {
        let mut f = Fixture::new();
        let first = f.city(MAJOR, 0);
        let second = f.city(OTHER_MAJOR, 2);
        f.district(second, 9, "campus");

        f.reveal(9, true);
        assert_eq!(f.ids(), [second]);
        assert_eq!(f.records()[0].center, PlotId(2));
        assert!(
            !f.game
                .players
                .get(f.observer)
                .unwrap()
                .discovered
                .contains(&PlotId(2))
        );

        f.reveal(0, true);
        f.reveal(2, true);
        f.sweep();
        assert_eq!(f.ids(), [second, first]);
    }

    #[test]
    fn first_sample_per_activation_survives_save_and_deduplicates_districts() {
        let mut f = Fixture::new();
        let city = f.city(MAJOR, 0);
        f.district(city, 1, "campus");
        f.district(city, 2, "commercial_hub");
        f.reveal(0, true);
        let original = f.records()[0].clone();

        let live = f.game.cities.get_mut(city).unwrap();
        live.population = 12;
        capital::city_founded(&mut f.game, MAJOR, city);
        f.reveal(1, true);
        assert_eq!(f.records(), std::slice::from_ref(&original));

        f.game = serde_json::from_str(&serde_json::to_string(&f.game).unwrap()).unwrap();
        f.reveal(2, true);
        assert_eq!(f.records(), std::slice::from_ref(&original));
        f.sweep();
        assert_eq!(f.ids(), [city]);
        assert_eq!(f.records()[0].population, 12);
        assert!(f.records()[0].original_capital);
        assert!(f.records()[0].current_capital);
        assert!(f.records()[0].science > original.science);
        assert!(f.records()[0].culture > original.culture);
    }

    #[test]
    fn transfer_invalidation_removes_a_hidden_registration_and_replacement_appends() {
        let mut f = Fixture::new();
        let old = f.city(MAJOR, 0);
        let other = f.city(OTHER_MAJOR, 2);
        f.reveal(0, true);
        f.reveal(2, true);
        let player = f.game.players.get_mut(f.observer).unwrap();
        player.discovered.remove(&PlotId(0));
        player.visible.remove(&PlotId(0));
        assert_eq!(f.ids(), [old, other]);

        assert!(CityTransfer::prepare(&f.rules, &f.game, old, MAJOR).is_err());
        assert_eq!(f.ids(), [old, other]);
        CityTransfer::prepare(&f.rules, &f.game, old, OTHER_MAJOR)
            .unwrap()
            .apply(&f.rules, &mut f.game);
        assert_eq!(f.ids(), [other]);
        f.sweep();
        assert_eq!(f.ids(), [other]);
        f.reveal(0, true);
        assert_eq!(f.ids(), [other, old]);
        assert_eq!(f.records()[1].owner, OTHER_MAJOR);
    }

    #[test]
    fn razing_retires_the_city_for_every_observer() {
        let mut f = Fixture::new();
        let city = f.city(MAJOR, 1);
        let remaining = f.city(OTHER_MAJOR, 2);
        f.reveal(1, true);
        f.reveal(2, true);
        let second_observer = f.game.players.insert(Player {
            kind: PlayerKind::CityState,
            alive: true,
            discovered: [PlotId(1)].into_iter().collect(),
            ..Player::default()
        });
        sweep_activation(&f.rules, &mut f.game, second_observer);
        assert_eq!(
            f.game
                .systems
                .npc
                .city_state_assault_knowledge
                .known_cities(second_observer)[0]
                .city,
            city,
        );

        lifecycle::raze_city(&f.rules, &mut f.game, city).unwrap();

        assert_eq!(f.ids(), [remaining]);
        assert!(
            f.game
                .systems
                .npc
                .city_state_assault_knowledge
                .known_cities(second_observer)
                .is_empty()
        );
    }

    #[test]
    fn first_activation_publishes_sight_then_sweeps_and_connects_in_a_later_era() {
        let mut f = Fixture::new_at_era(StartEra::Classical);
        let origin = f.city(f.observer, 0);
        let newly_seen = f.city(MAJOR, 1);
        let already_revealed = f.city(OTHER_MAJOR, 4);
        f.game.active_player = f.observer;
        f.game
            .players
            .get_mut(f.observer)
            .unwrap()
            .discovered
            .insert(PlotId(4));
        assert!(f.ids().is_empty());
        assert!(!has_connection(&f.game, origin, newly_seen));

        initialize_first_activation(&f.rules, &mut f.game);

        assert!(f.game.systems.npc.opening_combat.is_none());
        assert_eq!(f.ids(), [origin, newly_seen, already_revealed]);
        assert!(has_connection(&f.game, origin, newly_seen));
        assert!(has_connection(&f.game, origin, already_revealed));
    }

    #[test]
    fn sweep_can_register_from_a_visible_wonder_and_remembers_distinct_types_under_fog() {
        let mut f = Fixture::new();
        let wonder_city = f.city(MAJOR, 6);
        let district_city = f.city(OTHER_MAJOR, 2);
        let place_wonder = |game: &mut Game, plot, kind: &str| {
            game.world.wonder_sites.insert(
                PlotId(plot),
                WonderSite {
                    city: wonder_city,
                    kind: kind.into(),
                    layout: WonderLayout::default(),
                    status: ConstructionStatus::Placed,
                    admitted_feature: None,
                },
            );
        };
        place_wonder(&mut f.game, 0, "oracle");
        place_wonder(&mut f.game, 1, "pyramids");
        let player = f.game.players.get_mut(f.observer).unwrap();
        player.discovered.extend([PlotId(0), PlotId(2)]);
        f.reveal(1, true);
        assert!(f.records().is_empty());

        f.sweep();
        assert_eq!(f.ids(), [wonder_city, district_city]);
        assert_eq!(f.records()[0].wonders, BTreeSet::from(["pyramids".into()]));

        f.game.world.wonder_sites.remove(&PlotId(1));
        f.game.board.get_mut(PlotId(3)).unwrap().wonder = Some("stonehenge".into());
        f.game
            .world
            .wonders
            .insert("stonehenge".into(), wonder_city);
        let player = f.game.players.get_mut(f.observer).unwrap();
        player.visible.remove(&PlotId(1));
        f.reveal(3, true);
        assert_eq!(f.records()[0].wonders.len(), 1);
        f.sweep();
        f.sweep();
        assert_eq!(
            f.records()[0].wonders,
            BTreeSet::from(["pyramids".into(), "stonehenge".into()]),
        );
    }

    #[test]
    fn old_save_starts_empty_and_sweeps_fogged_live_districts_in_plot_order() {
        let mut f = Fixture::new();
        let first_id = f.city(MAJOR, 11);
        let second_id = f.city(OTHER_MAJOR, 5);
        f.district(first_id, 7, "campus");
        let player = f.game.players.get_mut(f.observer).unwrap();
        player.discovered.extend([PlotId(7), PlotId(5)]);
        player.known_plots.insert(PlotId(7), Plot::default());
        let save = serde_json::to_string(&f.game).unwrap();
        assert!(!save.contains("city_state_assault_knowledge"));
        f.game = serde_json::from_str(&save).unwrap();
        assert!(f.ids().is_empty());
        f.sweep();
        assert_eq!(f.ids(), [second_id, first_id]);
    }

    #[test]
    fn neutral_city_value_uses_whole_signed_yields_and_prefers_original_capital_value() {
        let mut known = KnownCity {
            city: CityId(0),
            owner: MAJOR,
            center: PlotId(0),
            population: 12,
            original_capital: true,
            current_capital: true,
            production: 8,
            science: -3,
            culture: 1,
            wonders: BTreeSet::from(["pyramids".into(), "oracle".into()]),
            sampled_this_activation: true,
        };
        assert_eq!(known.neutral_city_value(), 952);
        known.original_capital = false;
        assert_eq!(known.neutral_city_value(), 852);
        known.current_capital = false;
        assert_eq!(known.neutral_city_value(), 752);
    }
}
