//! Trusted city observations used by stock City-State City Assault.
use crate::{
    capital,
    ids::{CityId, DistrictId, PlayerId, PlotId},
    model::{Game, Player, PlayerKind, ResourceKind, WonderKind},
    query,
    rules::{ResourceClass, Ruleset},
    tactics::{CombatStrength, sample_district_defense},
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) defensive_districts: Vec<KnownDefensiveDistrict>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) capture_assets: Option<KnownCaptureAssets>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    sampled_this_activation: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct KnownCaptureAssets {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) great_works: Vec<u32>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) luxuries: BTreeSet<ResourceKind>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) strategics: BTreeSet<ResourceKind>,
}

impl KnownCaptureAssets {
    fn read(rules: &Ruleset, game: &Game, city: CityId) -> Option<Self> {
        let live = game.cities.get(city)?;
        let culture = &game.systems.culture;
        let mut assets = Self {
            great_works: culture
                .works
                .iter()
                .enumerate()
                .filter_map(|(index, work)| {
                    let id = u32::try_from(index).ok()?;
                    (work.location.city() == Some(city) && !culture.destroyed_works.contains(&id))
                        .then_some(id)
                })
                .collect(),
            ..Self::default()
        };
        for &plot in &live.territory {
            if game
                .board
                .distance(live.plot, plot)
                .is_none_or(|distance| distance > 3)
            {
                continue;
            }
            let Some(tile) = game.board.get(plot).filter(|tile| {
                tile.owner == Some(live.owner)
                    && tile
                        .improvement
                        .as_ref()
                        .is_some_and(|improvement| !improvement.pillaged)
            }) else {
                continue;
            };
            let Some(resource) = &tile.resource else {
                continue;
            };
            if !crate::resources::resource_revealed(rules, game, live.owner, resource.as_str()) {
                continue;
            }
            match rules.resources[resource.as_str()].class {
                ResourceClass::Luxury => {
                    assets.luxuries.insert(resource.clone());
                }
                ResourceClass::Strategic => {
                    assets.strategics.insert(resource.clone());
                }
                ResourceClass::Bonus => {}
            }
        }
        Some(assets)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct KnownDefensiveDistrict {
    pub(crate) district: DistrictId,
    pub(crate) plot: PlotId,
    pub(crate) defense_q8: i64,
    pub(crate) walled_defense_q8: i64,
    pub(crate) strike: i32,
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

    pub(crate) fn num_defensive_districts(&self) -> usize {
        self.defensive_districts.len()
    }

    pub(crate) fn num_defenses(&self) -> usize {
        self.defensive_districts
            .iter()
            .map(|site| usize::from(site.defense_q8 > 0) + usize::from(site.walled_defense_q8 > 0))
            .sum()
    }

    pub(crate) fn defense(&self, include_all: bool) -> i32 {
        let scale = CombatStrength::SCALE;
        let strongest = self
            .defensive_districts
            .iter()
            .map(|site| {
                (site.defense_q8.div_euclid(scale) - 10)
                    .max(site.walled_defense_q8.div_euclid(scale))
            })
            .max()
            .unwrap_or(0)
            .max(0);
        let total = if include_all {
            self.defensive_districts
                .iter()
                .map(|site| {
                    if site.walled_defense_q8 > 0 {
                        i128::from(strongest + 10) * i128::from(scale)
                    } else {
                        i128::from(site.defense_q8)
                    }
                })
                .sum::<i128>()
                .div_euclid(i128::from(scale))
        } else {
            i128::from(strongest)
        };
        total.clamp(i128::from(i32::MIN), i128::from(i32::MAX)) as i32
    }

    pub(crate) fn positive_strikes(&self) -> impl Iterator<Item = (PlotId, i32)> + '_ {
        self.defensive_districts
            .iter()
            .filter(|site| site.strike > 0)
            .map(|site| (site.plot, site.strike))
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
    fn observe_plot(
        &mut self,
        rules: &Ruleset,
        game: &Game,
        plot: PlotId,
        check_wonder: bool,
        sampled_assets: Option<&mut BTreeSet<CityId>>,
    ) {
        let Some(tile) = game.board.get(plot) else {
            return;
        };
        if let Some(id) = tile.district {
            let Some(district) = game.districts.get(id).filter(|d| d.plot == plot) else {
                return;
            };
            if let Some(known) = self.observe_city(rules, game, district.city) {
                if sampled_assets.is_none_or(|sampled| sampled.insert(district.city)) {
                    known.capture_assets = KnownCaptureAssets::read(rules, game, district.city);
                }
                let Some(defense) = sample_district_defense(rules, game, id) else {
                    return;
                };
                let observation = KnownDefensiveDistrict {
                    district: id,
                    plot,
                    defense_q8: defense.defense.raw_q8(),
                    walled_defense_q8: defense.walled_defense.raw_q8(),
                    strike: defense.strike,
                };
                if let Some(site) = known
                    .defensive_districts
                    .iter_mut()
                    .find(|site| site.district == id)
                {
                    *site = observation;
                } else {
                    known.defensive_districts.push(observation);
                }
            }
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
                known.wonders.insert(*kind);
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
            defensive_districts: Vec::new(),
            capture_assets: None,
            sampled_this_activation: true,
        };
        if let Some(index) = index {
            let known = &mut self.0[index];
            snapshot.wonders = std::mem::take(&mut known.wonders);
            snapshot.defensive_districts = std::mem::take(&mut known.defensive_districts);
            snapshot.capture_assets = known.capture_assets.take();
            *known = snapshot;
            Some(known)
        } else {
            self.0.push(snapshot);
            self.0.last_mut()
        }
    }
}

fn observer<'a>(_rules: &Ruleset, game: &'a Game, actor: PlayerId) -> Option<&'a Player> {
    game.players
        .get(actor)
        .filter(|player| player.alive && player.kind == PlayerKind::CityState)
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
    knowledge.observe_plot(rules, game, plot, false, None);
    store_knowledge(game, actor, knowledge);
}

/// Start a new sampling window and visit revealed plots in ascending order.
pub(crate) fn sweep_activation(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    sweep_revealed(rules, game, actor, true);
}

pub(crate) fn sweep_deactivation(rules: &Ruleset, game: &mut Game, actor: PlayerId) {
    sweep_revealed(rules, game, actor, false);
}

fn sweep_revealed(rules: &Ruleset, game: &mut Game, actor: PlayerId, new_activation: bool) {
    if observer(rules, game, actor).is_none() {
        return;
    }
    let mut knowledge = take_knowledge(game, actor);
    if new_activation {
        for city in &mut knowledge.0 {
            city.sampled_this_activation = false;
        }
    }
    let player = game.players.get(actor).expect("City-State observer");
    let mut sampled_assets = BTreeSet::new();
    for &plot in player.discovered.union(&player.visible) {
        knowledge.observe_plot(
            rules,
            game,
            plot,
            player.visible.contains(&plot),
            Some(&mut sampled_assets),
        );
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
    use crate::model::DistrictKind;
    use crate::{
        culture::{Slot, Work, WorkKind, WorkLocation},
        engine::{Command, Simulator, initialize_first_activation},
        fortifications::{self, FortifiedSiteId},
        hex::Board,
        lifecycle::{self, CityTransfer},
        model::{City, District, Era, Improvement, Plot, Unit, WonderLayout, WonderSite},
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

    #[test]
    fn capture_assets_are_replaced_by_district_observations_and_kept_by_wonder_observations() {
        let mut f = Fixture::new();
        let city = f.city(MAJOR, 4);
        let other = f.city(OTHER_MAJOR, 11);
        let site = |city, index| {
            WorkLocation::Slotted(Slot {
                city,
                building: "palace".into(),
                index,
            })
        };
        for location in [
            site(city, 0),
            site(city, 0),
            site(other, 0),
            WorkLocation::Reserve { owner: MAJOR },
        ] {
            f.game.systems.culture.works.push(Work {
                name: "Test Work".into(),
                creator: "Test Writer".into(),
                kind: WorkKind::Writing,
                era: Era::Ancient,
                origin: MAJOR,
                location,
            });
        }
        f.game.systems.culture.destroyed_works.insert(1);
        for (plot, kind, pillaged, assigned) in [
            (1, "diamonds", false, true),
            (2, "diamonds", false, true),
            (3, "coffee", true, true),
            (5, "iron", false, true),
            (6, "salt", false, false),
            (7, "wheat", false, true),
            (8, "spices", false, true),
        ] {
            let plot = PlotId(plot);
            let tile = f.game.board.get_mut(plot).unwrap();
            tile.owner = Some(MAJOR);
            tile.resource = Some(kind.into());
            tile.improvement = Some(Improvement {
                kind: "farm".into(),
                pillaged,
            });
            if assigned {
                f.game.cities.get_mut(city).unwrap().territory.insert(plot);
            }
        }
        f.game
            .players
            .get_mut(f.observer)
            .unwrap()
            .technologies
            .insert("bronze_working".into());
        f.reveal(4, false);
        let remembered = KnownCaptureAssets {
            great_works: vec![0],
            luxuries: ["diamonds".into()].into(),
            strategics: BTreeSet::new(),
        };
        assert_eq!(f.records()[0].capture_assets.as_ref(), Some(&remembered));

        let mut legacy = serde_json::to_value(&f.records()[0]).unwrap();
        legacy.as_object_mut().unwrap().remove("capture_assets");
        let legacy: KnownCity = serde_json::from_value(legacy).unwrap();
        assert_eq!(legacy.capture_assets, None);

        f.game
            .players
            .get_mut(MAJOR)
            .unwrap()
            .technologies
            .insert("bronze_working".into());
        f.game.systems.culture.works[0].location = WorkLocation::Reserve { owner: MAJOR };
        f.game.world.wonders.insert(WonderKind::Pyramids, city);
        f.game.board.get_mut(PlotId(9)).unwrap().wonder = Some(WonderKind::Pyramids);
        let player = f.game.players.get_mut(f.observer).unwrap();
        player.discovered.remove(&PlotId(4));
        player.visible.insert(PlotId(9));
        f.sweep();
        assert_eq!(f.records()[0].capture_assets.as_ref(), Some(&remembered));
        assert!(f.records()[0].wonders.contains(&WonderKind::Pyramids));
        let population = f.records()[0].population;

        f.game.cities.get_mut(city).unwrap().population += 1;
        f.game.board.get_mut(PlotId(1)).unwrap().improvement = None;
        f.game.board.get_mut(PlotId(2)).unwrap().improvement = None;
        f.reveal(4, false);
        let refreshed = KnownCaptureAssets {
            great_works: Vec::new(),
            luxuries: BTreeSet::new(),
            strategics: ["iron".into()].into(),
        };
        assert_eq!(f.records()[0].population, population);
        assert_eq!(f.records()[0].capture_assets.as_ref(), Some(&refreshed));
        let saved = serde_json::to_string(&f.game).unwrap();
        f.game = serde_json::from_str(&saved).unwrap();
        assert_eq!(f.records()[0].capture_assets.as_ref(), Some(&refreshed));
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
            self.district(city, center, DistrictKind::CityCenter);
            city
        }

        fn district(&mut self, city: CityId, plot: u32, kind: DistrictKind) -> DistrictId {
            let plot = PlotId(plot);
            let district = self.game.insert_district(District {
                city,
                kind,
                plot,
                ..District::default()
            });
            let live = self.game.cities.get_mut(city).unwrap();
            live.districts.push(district);
            live.territory.insert(plot);
            let tile = self.game.board.get_mut(plot).unwrap();
            tile.district = Some(district);
            tile.owner = Some(live.owner);
            fortifications::initialize_district(&self.rules, &mut self.game, district);
            district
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
    fn samples_only_revealed_defensive_sites_even_after_base_city_was_cached() {
        let mut f = Fixture::new();
        let city = f.city(MAJOR, 4);
        let encampment = f.district(city, 2, DistrictKind::Encampment);
        let center = f.game.board.get(PlotId(4)).unwrap().district.unwrap();
        f.game.systems.tactics.strongest_melee.insert(MAJOR, 20);
        f.game.cities.get_mut(city).unwrap().hp = 0;
        fortifications::set_inner(&mut f.game, FortifiedSiteId::District(encampment), 0);

        f.reveal(2, true);
        let known = &f.records()[0];
        assert_eq!(known.center, PlotId(4));
        assert_eq!(known.num_defensive_districts(), 1);
        assert_eq!(known.num_defenses(), 1);
        assert_eq!(known.defensive_districts[0].district, encampment);
        assert_eq!(known.defense(false), 2);
        assert_eq!(known.defense(true), 12);

        f.game.cities.get_mut(city).unwrap().population = 5;
        f.reveal(4, true);
        let known = &f.records()[0];
        assert_eq!(known.population, 3);
        assert_eq!(known.defensive_districts[1].district, center);
        assert_eq!(known.num_defenses(), 2);
        assert_eq!(known.defense(true), 24);
    }

    #[test]
    fn fog_sweep_resamples_live_sites_and_retains_removed_district_ids() {
        let mut f = Fixture::new();
        let city = f.city(MAJOR, 0);
        let encampment = f.district(city, 1, DistrictKind::Encampment);
        f.game.systems.tactics.strongest_melee.insert(MAJOR, 20);
        f.reveal(1, false);
        f.reveal(0, false);
        let first = f.records()[0].defensive_districts[0].clone();
        assert_eq!(first.district, encampment);
        assert_eq!(first.defense_q8, 12 * 256);

        f.game.systems.tactics.strongest_melee.insert(MAJOR, 25);
        f.sweep();
        let resampled = f.records()[0].defensive_districts[0].clone();
        assert_eq!(resampled.district, first.district);
        assert_eq!(resampled.defense_q8, 17 * 256);
        lifecycle::remove_district(&f.rules, &mut f.game, encampment);
        let replacement = f.district(city, 1, DistrictKind::Encampment);
        f.sweep();
        assert_eq!(f.records()[0].defensive_districts[0], resampled);
        assert_eq!(f.records()[0].defensive_districts[2].district, replacement);

        let records = f.records().to_vec();
        f.game = serde_json::from_str(&serde_json::to_string(&f.game).unwrap()).unwrap();
        assert_eq!(f.records(), records);
        let mut legacy = serde_json::to_value(&records[0]).unwrap();
        legacy
            .as_object_mut()
            .unwrap()
            .remove("defensive_districts");
        let legacy: KnownCity = serde_json::from_value(legacy).unwrap();
        assert_eq!(legacy.num_defensive_districts(), 0);
        assert_eq!(legacy.defense(true), 0);
    }

    #[test]
    fn strongest_foreign_plot_defender_wins_on_unwounded_strength_and_entry_order() {
        let mut f = Fixture::new();
        let city = f.city(MAJOR, 4);
        f.game.systems.tactics.strongest_melee.insert(MAJOR, 20);
        for (owner, kind, hp) in [
            (OTHER_MAJOR, "warrior", 37),
            (MAJOR, "archer", 100),
            (MAJOR, "warrior", 100),
            (MAJOR, "fighter", 100),
        ] {
            f.game.units.insert(Unit {
                owner,
                kind: kind.into(),
                plot: PlotId(4),
                hp,
                ..Unit::default()
            });
        }
        f.game.cities.get_mut(city).unwrap().hp = 1;
        f.game.board.get_mut(PlotId(4)).unwrap().hills = true;
        f.reveal(4, true);

        let known = &f.records()[0];
        assert_eq!(known.defensive_districts[0].defense_q8, 20 * 256 - 10 * 161);
        assert_eq!(known.defense(false), 3);
        assert_eq!(known.defense(true), 13);
    }

    #[test]
    fn wall_strength_and_strike_follow_each_sites_remaining_outer_defense() {
        let mut f = Fixture::new();
        let city = f.city(MAJOR, 0);
        let encampment = f.district(city, 1, DistrictKind::Encampment);
        let center = f.game.board.get(PlotId(0)).unwrap().district.unwrap();
        f.game.systems.tactics.strongest_melee.insert(MAJOR, 30);
        f.game.systems.tactics.strongest_ranged.insert(MAJOR, 22);
        let center_buildings = &mut f.game.districts.get_mut(center).unwrap().buildings;
        center_buildings.install("ancient_walls".into());
        f.game.cities.get_mut(city).unwrap().outer_defense.damage = 99;
        let district_fort = f
            .game
            .districts
            .get_mut(encampment)
            .unwrap()
            .fortification
            .as_mut()
            .unwrap();
        district_fort.outer.damage = 100;
        f.game.cities.get_mut(city).unwrap().hp = 100;
        f.game.systems.tactics.city_attacks.insert(city);
        f.reveal(0, true);
        f.reveal(1, true);

        let known = &f.records()[0];
        assert_eq!(known.defensive_districts[0].defense_q8, 25 * 256);
        assert_eq!(known.defensive_districts[0].walled_defense_q8, 25 * 256);
        assert_eq!(known.defensive_districts[1].defense_q8, 22 * 256);
        assert_eq!(known.defensive_districts[1].walled_defense_q8, 0);
        assert_eq!(known.num_defenses(), 3);
        assert_eq!(
            known.positive_strikes().collect::<Vec<_>>(),
            [(PlotId(0), 22)]
        );
        assert_eq!(known.defense(false), 25);
        assert_eq!(known.defense(true), 57);

        f.game
            .districts
            .get_mut(center)
            .unwrap()
            .buildings
            .remove("ancient_walls");
        f.game
            .players
            .get_mut(MAJOR)
            .unwrap()
            .technologies
            .insert("steel".into());
        f.sweep();
        let known = &f.records()[0];
        assert_eq!(known.num_defenses(), 4);
        assert_eq!(known.defense(false), 22);
        assert_eq!(known.defense(true), 64);
        assert_eq!(
            known.positive_strikes().collect::<Vec<_>>(),
            [(PlotId(0), 22), (PlotId(1), 22)],
        );
    }

    #[test]
    fn signed_q8_defense_is_summed_before_flooring_and_strike_does_not_count() {
        let mut f = Fixture::new();
        let city = f.city(MAJOR, 0);
        f.district(city, 1, DistrictKind::Encampment);
        f.reveal(0, true);
        f.reveal(1, true);
        let mut knowledge = f.records()[0].clone();
        let sites = &mut knowledge.defensive_districts;
        sites[0].defense_q8 = 13 * 256 + 192;
        sites[1].defense_q8 = -2 * 256 + 192;
        sites[1].strike = 3;

        assert_eq!(knowledge.num_defensive_districts(), 2);
        assert_eq!(knowledge.num_defenses(), 1);
        assert_eq!(knowledge.defense(false), 3);
        assert_eq!(knowledge.defense(true), 12);
        assert_eq!(
            knowledge.positive_strikes().collect::<Vec<_>>(),
            [(PlotId(1), 3)]
        );
    }

    #[test]
    fn end_turn_resamples_revealed_defense_without_resetting_base_city_samples() {
        let mut f = Fixture::new_at_era(StartEra::Classical);
        let city = f.city(MAJOR, 0);
        f.city(OTHER_MAJOR, 2);
        f.game.active_player = f.observer;
        f.game.systems.tactics.strongest_melee.insert(MAJOR, 25);
        f.reveal(0, false);
        f.game.cities.get_mut(city).unwrap().population = 5;
        f.game.systems.tactics.strongest_melee.insert(MAJOR, 30);

        let mut sim = Simulator {
            rules: f.rules.clone().into(),
            game: f.game,
        };
        sim.execute(f.observer, Command::EndTurn).unwrap();
        f.game = sim.game;
        assert_ne!(f.game.active_player, f.observer);
        assert_eq!(f.records()[0].population, 3);
        assert_eq!(f.records()[0].defense(true), 20);
        let live_population = f.game.cities.get(city).unwrap().population;
        f.sweep();
        assert_eq!(f.records()[0].population, live_population);
    }

    #[test]
    fn district_reveal_order_is_preserved_across_activation_sweeps() {
        let mut f = Fixture::new();
        let first = f.city(MAJOR, 0);
        let second = f.city(OTHER_MAJOR, 2);
        f.district(second, 9, DistrictKind::Campus);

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
        f.district(city, 1, DistrictKind::Campus);
        f.district(city, 2, DistrictKind::CommercialHub);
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

        assert!(f.game.systems.npc.opening_combat.is_some());
        assert!(crate::npc::opening_combat::opening_warrior_count(&f.game, f.observer).is_none());
        assert!(crate::npc::opening_combat::city_state_build_combat(&f.game, f.observer).is_none());
        assert_eq!(f.ids(), [origin, newly_seen, already_revealed]);
        assert!(has_connection(&f.game, origin, newly_seen));
        assert!(has_connection(&f.game, origin, already_revealed));
    }

    #[test]
    fn sweep_can_register_from_a_visible_wonder_and_remembers_distinct_types_under_fog() {
        let mut f = Fixture::new();
        let wonder_city = f.city(MAJOR, 6);
        let district_city = f.city(OTHER_MAJOR, 2);
        let place_wonder = |game: &mut Game, plot, kind| {
            game.world.wonder_sites.insert(
                PlotId(plot),
                WonderSite {
                    city: wonder_city,
                    kind,
                    layout: WonderLayout::default(),
                    status: ConstructionStatus::Placed,
                    admitted_feature: None,
                },
            );
        };
        place_wonder(&mut f.game, 0, WonderKind::Oracle);
        place_wonder(&mut f.game, 1, WonderKind::Pyramids);
        let player = f.game.players.get_mut(f.observer).unwrap();
        player.discovered.extend([PlotId(0), PlotId(2)]);
        f.reveal(1, true);
        assert!(f.records().is_empty());

        f.sweep();
        assert_eq!(f.ids(), [wonder_city, district_city]);
        assert_eq!(
            f.records()[0].wonders,
            BTreeSet::from([WonderKind::Pyramids])
        );
        assert_eq!(f.records()[0].num_defensive_districts(), 0);

        f.game.world.wonder_sites.remove(&PlotId(1));
        f.game.board.get_mut(PlotId(3)).unwrap().wonder = Some(WonderKind::Stonehenge);
        f.game
            .world
            .wonders
            .insert(WonderKind::Stonehenge, wonder_city);
        let player = f.game.players.get_mut(f.observer).unwrap();
        player.visible.remove(&PlotId(1));
        f.reveal(3, true);
        assert_eq!(f.records()[0].wonders.len(), 1);
        f.sweep();
        f.sweep();
        assert_eq!(
            f.records()[0].wonders,
            BTreeSet::from([WonderKind::Pyramids, WonderKind::Stonehenge]),
        );
    }

    #[test]
    fn old_save_starts_empty_and_sweeps_fogged_live_districts_in_plot_order() {
        let mut f = Fixture::new();
        let first_id = f.city(MAJOR, 11);
        let second_id = f.city(OTHER_MAJOR, 5);
        f.district(first_id, 7, DistrictKind::Campus);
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
            wonders: BTreeSet::from([WonderKind::Pyramids, WonderKind::Oracle]),
            defensive_districts: Vec::new(),
            capture_assets: None,
            sampled_this_activation: true,
        };
        assert_eq!(known.neutral_city_value(), 952);
        known.original_capital = false;
        assert_eq!(known.neutral_city_value(), 852);
        known.current_capital = false;
        assert_eq!(known.neutral_city_value(), 752);
    }
}
