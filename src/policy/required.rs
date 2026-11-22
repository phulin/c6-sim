//! Borrowed mandatory choices for ordinary major-player activations.
use super::RandomPolicy;
use crate::{
    action_space::{ActionFamily, ActionSpace, Availability},
    engine::{Command, Obligation, ObligationPriority},
    ids::CityId,
    player_view::{ConstructionCategory, ConstructionMethod, PlayerView},
    production::QueueEdit,
    research::ResearchKind,
    rng::Rng,
};

impl RandomPolicy {
    pub(super) fn choose_required(&mut self, view: &PlayerView<'_>) -> Option<Command> {
        use Obligation::{Civic, Production, Research};

        let obligations = view.obligations();
        if !view.is_alive() {
            return None;
        }
        if obligations.iter().map(Obligation::priority).max()
            == Some(ObligationPriority::PolicyLoadout)
        {
            return self.choose_policy_loadout(view);
        }
        if !obligations
            .iter()
            .all(|need| matches!(need, Production(_) | Research | Civic))
        {
            return None;
        }
        if !obligations.iter().any(|need| matches!(need, Production(_))) {
            // Direct research choices determine the track order in the export.
            // Preserve the original two draws on research-only decisions.
            let mut required = [Research, Civic]
                .into_iter()
                .filter(|need| obligations.contains(need));
            let index = self.rng.below(required.clone().count() as u32)?;
            let need = required.nth(index as usize)?;
            return self.choose_track(view, &need);
        }

        let mut required: Vec<_> = obligations.iter().collect();
        while let Some(need) = draw(&mut self.rng, &mut required) {
            let command = match need {
                Production(city) => self.choose_production(view, *city),
                _ => self.choose_track(view, need),
            };
            if command.is_some() {
                return command;
            }
        }
        None
    }

    fn choose_policy_loadout(&mut self, view: &PlayerView<'_>) -> Option<Command> {
        let options = view.policy_loadout_options().ok()?;
        let governments = view
            .government_options()
            .into_iter()
            .map(|(government, _)| Command::SetGovernment { government });
        let obligations = view.obligations();
        let mut actions = ActionSpace::default();
        actions.extend_finite(governments, obligations);
        if let Some(options) = options {
            actions.families.push(options.family(obligations));
        }
        ActionSpace::sample_families(
            &mut self.rng,
            actions.families.iter(),
            obligations,
            ActionFamily::sample,
        )
    }

    fn choose_track(&mut self, view: &PlayerView<'_>, need: &Obligation) -> Option<Command> {
        let kind = match need {
            Obligation::Research => ResearchKind::Technology,
            Obligation::Civic => ResearchKind::Civic,
            _ => return None,
        };
        let mut commands = view.research_options(kind);
        commands.retain(|command| need.resolves(command));
        draw(&mut self.rng, &mut commands)
    }

    fn choose_production(&mut self, view: &PlayerView<'_>, city: CityId) -> Option<Command> {
        use ConstructionCategory::{Buildings, Districts, Projects, Repairs, Units, Wonders};

        let construction = view.construction();
        let local = construction.city(city).ok()?;
        let mut categories = vec![Units, Buildings, Projects, Districts, Wonders, Repairs];
        while let Some(category) = draw(&mut self.rng, &mut categories) {
            let mut items = local.candidates(category, ConstructionMethod::Select);
            items.retain(|(_, choice)| {
                !matches!(choice.availability, Availability::Unconfirmed { .. })
            });
            if let Some((item, _)) = draw(&mut self.rng, &mut items) {
                return Some(
                    if local.selected_item_can_start_as_append(&item)
                        && self.rng.below(2) == Some(1)
                    {
                        Command::EditProductionQueue {
                            city,
                            edit: QueueEdit::Append { item },
                        }
                    } else {
                        Command::SetProduction {
                            city,
                            production: item,
                        }
                    },
                );
            }
        }
        None
    }
}

fn draw<T>(rng: &mut Rng, candidates: &mut Vec<T>) -> Option<T> {
    let index = rng.below(u32::try_from(candidates.len()).ok()?)?;
    Some(candidates.swap_remove(index as usize))
}

#[cfg(test)]
mod tests {
    use super::super::Policy;
    use super::*;
    use crate::{
        engine::{Error, Simulator},
        ids::{PlayerId, PlotId},
        model::{
            City, District, DistrictLayout, Feature, Plot, Production, Terrain as TileTerrain,
        },
        production::ConstructionStatus,
        rules::Ruleset,
        setup::{GameConfig, new_game},
    };
    use std::sync::Arc;

    fn no_export() -> Result<crate::action_space::ActionSpace, Error> {
        panic!("ordinary mandatory choices requested a compatibility export")
    }

    fn first_city() -> (Simulator, CityId) {
        let rules = Arc::new(Ruleset::stock());
        let game = new_game(
            &rules,
            GameConfig {
                width: 24,
                height: 16,
                seed: 37,
                major_players: 2,
                city_states: 0,
                ..GameConfig::default()
            },
        )
        .unwrap();
        let mut sim = Simulator::new(rules, game).unwrap();
        let view = sim.player_view().unwrap();
        let settler = view.eligible_founders()[0];
        let actor = view.player();
        let name = view.founding_option(settler).suggested_name;
        sim.execute(actor, Command::FoundCity { settler, name })
            .unwrap();
        let city = sim.game.players.get(actor).unwrap().cities[0];
        (sim, city)
    }

    #[test]
    fn borrowed_required_resolves_reachable_founding_and_research_in_one_activation() {
        let (mut sim, city) = first_city();
        let mut session = sim.decision_session();
        let mut policy = RandomPolicy::with_budget(17, 1);
        for remaining in (1..=3).rev() {
            let view = session.player_view().unwrap();
            assert_eq!(view.obligations().len(), remaining);
            assert!(!view.can_end_turn());
            let actor = view.player();
            let command = policy.choose_stock_view(&view, no_export).unwrap().unwrap();
            assert!(
                view.obligations()
                    .iter()
                    .any(|need| need.resolves(&command))
            );
            assert!(view.allows(&command).unwrap());
            assert!(
                session
                    .decision_frame()
                    .unwrap()
                    .action_space()
                    .contains(&command)
            );
            session.execute(actor, command).unwrap();
        }
        let view = session.player_view().unwrap();
        assert!(view.owned_city(city).unwrap().production.is_some());
        assert!(view.obligations().is_empty());
        assert_eq!(
            policy.choose_stock_view(&view, no_export).unwrap(),
            Some(Command::EndTurn)
        );
    }

    #[test]
    fn borrowed_required_samples_both_cities_both_tracks_and_both_start_methods() {
        let (mut sim, first) = first_city();
        let actor = sim.game.active_player;
        let center = sim.game.cities.get(first).unwrap().plot;
        let second = add_city(&mut sim, actor, center);

        let before = sim.game.rng.clone();
        let session = sim.decision_session();
        let view = session.player_view().unwrap();
        let legacy = session.decision_frame().unwrap();
        let mut seen = [false; 6];
        for seed in 0..48 {
            let mut a = RandomPolicy::new(seed);
            let mut b = RandomPolicy::new(seed);
            for _ in 0..2 {
                let command = a.choose_stock_view(&view, no_export).unwrap().unwrap();
                assert_eq!(
                    b.choose_stock_view(&view, no_export).unwrap(),
                    Some(command.clone())
                );
                assert_eq!(a.rng, b.rng);
                assert!(legacy.action_space().contains(&command), "{command:?}");
                assert!(
                    view.obligations()
                        .iter()
                        .any(|need| need.resolves(&command))
                );
                match command {
                    Command::SetProduction { city, .. } => {
                        seen[usize::from(city == second)] = true;
                        seen[2] = true;
                    }
                    Command::EditProductionQueue {
                        city,
                        edit: QueueEdit::Append { .. },
                    } => {
                        seen[usize::from(city == second)] = true;
                        seen[3] = true;
                    }
                    Command::ChooseResearch { .. }
                    | Command::ChooseResearchDestination {
                        kind: ResearchKind::Technology,
                        ..
                    } => seen[4] = true,
                    Command::ChooseCivic { .. }
                    | Command::ChooseResearchDestination {
                        kind: ResearchKind::Civic,
                        ..
                    } => seen[5] = true,
                    _ => panic!("{command:?}"),
                }
            }
        }
        assert_eq!(seen, [true; 6]);
        assert_eq!(session.game().rng, before);
    }

    fn add_city(sim: &mut Simulator, owner: PlayerId, away_from: PlotId) -> CityId {
        let board = &mut sim.game.board;
        let plot = (0..board.plots.len() as u32)
            .map(PlotId)
            .find(|&plot| {
                let tile = board.get(plot).unwrap();
                matches!(tile.terrain, TileTerrain::Grassland | TileTerrain::Plains)
                    && tile.owner.is_none()
                    && board.distance(plot, away_from).unwrap() >= 4
            })
            .unwrap();
        let city = sim.game.cities.insert(City {
            name: "Another city".into(),
            owner,
            founder: owner,
            plot,
            population: 1,
            territory: [plot].into_iter().collect(),
            ..City::default()
        });
        let district = sim.game.districts.insert(District {
            city,
            kind: "city_center".into(),
            plot,
            ..District::default()
        });
        sim.game
            .cities
            .get_mut(city)
            .unwrap()
            .districts
            .push(district);
        let tile = board.get_mut(plot).unwrap();
        tile.owner = Some(owner);
        tile.city = Some(city);
        tile.district = Some(district);
        let player = sim.game.players.get_mut(owner).unwrap();
        player.cities.push(city);
        player.known_plots.insert(plot, tile.clone());
        player.discovered.insert(plot);
        player.visible.insert(plot);
        city
    }

    fn district_game(kind: &str) -> (Simulator, CityId, PlotId) {
        let (mut sim, city) = first_city();
        let actor = sim.game.active_player;
        let center = sim.game.cities.get(city).unwrap().plot;
        let site = sim.game.board.geometry().neighbors(center)[0];
        let rules = Arc::make_mut(&mut sim.rules);
        rules.units.clear();
        rules.buildings.clear();
        rules.projects.clear();
        rules.wonders.clear();
        rules
            .districts
            .retain(|key, _| key == "city_center" || key == kind);
        let city_data = sim.game.cities.get_mut(city).unwrap();
        city_data.territory = [center, site].into_iter().collect();
        let player = sim.game.players.get_mut(actor).unwrap();
        player
            .technologies
            .extend(["writing".into(), "buttress".into()]);
        player.research.selected = Some("pottery".into());
        player.civic_research.selected = Some("code_of_laws".into());
        let tile = Plot {
            owner: Some(actor),
            terrain: TileTerrain::Grassland,
            ..Plot::default()
        };
        *sim.game.board.get_mut(site).unwrap() = tile.clone();
        player.known_plots.insert(site, tile);
        player.discovered.insert(site);
        player.visible.insert(site);
        (sim, city, site)
    }

    #[test]
    fn borrowed_required_samples_policy_loadout_and_government_in_frame_order() {
        let (mut sim, city) = first_city();
        let actor = sim.game.active_player;
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .civics
            .insert("code_of_laws".into());
        sim.game
            .systems
            .environment
            .eras
            .entry(actor)
            .or_default()
            .pending_dedication = true;

        for government_changes in [false, true] {
            if government_changes {
                let player = sim.game.players.get_mut(actor).unwrap();
                player.civics.insert("political_philosophy".into());
                player.free_configuration = true;
            }
            let view = sim.player_view().unwrap();
            let frame = sim.decision_frame().unwrap();
            assert!(view.obligations().contains(&Obligation::Production(city)));
            assert!(view.obligations().contains(&Obligation::Dedication));
            assert!(view.obligations().contains(&Obligation::Research));
            assert!(view.obligations().contains(&Obligation::PolicyLoadout));
            let mut saw_government = false;
            let mut saw_loadout = false;
            for seed in 0..24 {
                let mut borrowed = RandomPolicy::with_budget(seed, 0);
                let mut exported = RandomPolicy::with_budget(seed, 0);
                for _ in 0..2 {
                    let order = borrowed
                        .choose_stock_view(&view, no_export)
                        .unwrap()
                        .unwrap();
                    assert_eq!(exported.choose_frame(&frame), Some(order.clone()));
                    assert_eq!(borrowed.rng, exported.rng);
                    assert_eq!(borrowed.activation.used, exported.activation.used);
                    assert!(view.allows(&order).unwrap());
                    saw_government |= matches!(order, Command::SetGovernment { .. });
                    saw_loadout |= matches!(order, Command::SetPolicies { .. });
                }
            }
            assert_eq!(saw_government, government_changes);
            assert!(saw_loadout);
        }
    }

    #[test]
    fn captured_city_keeps_compatibility_priority_over_policy_loadout() {
        let (mut sim, city) = first_city();
        let actor = sim.game.active_player;
        let player = sim.game.players.get_mut(actor).unwrap();
        player.civics.insert("code_of_laws".into());
        player.civics.insert("political_philosophy".into());
        player.free_configuration = true;
        sim.game.systems.pending_captures.insert(
            city,
            crate::systems::PendingCapture {
                captor: actor,
                previous_owner: PlayerId(1),
            },
        );
        let view = sim.player_view().unwrap();
        let frame = sim.decision_frame().unwrap();
        assert!(view.obligations().contains(&Obligation::PolicyLoadout));
        assert!(view.government_options().is_empty());
        assert!(view.policy_loadout_options().unwrap().is_none());
        let mut borrowed = RandomPolicy::new(17);
        let mut exported = RandomPolicy::new(17);
        let mut used_compatibility = false;
        let order = borrowed
            .choose_stock_view(&view, || {
                used_compatibility = true;
                Ok(frame.action_space().clone())
            })
            .unwrap()
            .unwrap();
        assert!(used_compatibility);
        assert!(Obligation::CapturedCity(city).resolves(&order));
        assert_eq!(exported.choose_frame(&frame), Some(order));
        assert_eq!(borrowed.rng, exported.rng);
    }

    #[test]
    fn unavailable_policy_loadout_preserves_compatibility_error_and_rng() {
        let (mut sim, _) = first_city();
        let actor = sim.game.active_player;
        sim.game.players.get_mut(actor).unwrap().government = "unknown".into();
        let view = sim.player_view().unwrap();
        assert!(view.obligations().contains(&Obligation::PolicyLoadout));
        let mut policy = RandomPolicy::new(17);
        let initial_rng = policy.rng.clone();
        let mut used_compatibility = false;
        let result = policy.choose_stock_view(&view, || {
            used_compatibility = true;
            view.action_space()
        });
        assert!(used_compatibility);
        assert!(matches!(result, Err(Error::Invalid(reason)) if reason == "unknown government"));
        assert_eq!(policy.rng, initial_rng);
    }

    #[test]
    fn borrowed_required_starts_a_continuous_process_by_direct_selection() {
        let (mut sim, city, _) = district_game("none");
        let project = "process";
        Arc::make_mut(&mut sim.rules).projects.insert(
            project.into(),
            crate::rules::ProjectDef {
                name: "Production process".into(),
                process: Some(crate::rules::ProjectProcess::Food),
                ..Default::default()
            },
        );
        let view = sim.player_view().unwrap();
        let legacy = sim.decision_frame().unwrap();
        let item = Production::Project(project.into());
        let select = Command::SetProduction {
            city,
            production: item.clone(),
        };
        let append = Command::EditProductionQueue {
            city,
            edit: QueueEdit::Append { item },
        };
        assert!(legacy.action_space().contains(&select));
        assert!(!legacy.action_space().contains(&append));
        for seed in 0..8 {
            assert_eq!(
                RandomPolicy::new(seed)
                    .choose_stock_view(&view, no_export)
                    .unwrap(),
                Some(select.clone())
            );
        }
    }

    #[test]
    fn borrowed_required_skips_unconfirmed_placement_and_uses_compatibility_when_empty() {
        let (mut sim, city, site) = district_game("campus");
        let actor = sim.game.active_player;
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .visible
            .remove(&site);
        let view = sim.player_view().unwrap();
        let legacy = sim.decision_frame().unwrap();
        let item = Production::District {
            kind: "campus".into(),
            plot: site,
            layout: DistrictLayout::SinglePlot,
        };
        let order = Command::SetProduction {
            city,
            production: item.clone(),
        };
        assert!(matches!(
            view.assess_construction(city, &item, ConstructionMethod::Select)
                .unwrap()
                .availability,
            Availability::Unconfirmed { .. }
        ));
        assert!(!legacy.action_space().contains(&order));
        let mut policy = RandomPolicy::new(17);
        let mut used_compatibility = false;
        let picked = policy
            .choose_stock_view(&view, || {
                used_compatibility = true;
                Ok(legacy.action_space().clone())
            })
            .unwrap();
        assert!(used_compatibility);
        assert_eq!(picked, None);
        assert!(policy.activation.used.is_empty());

        // An empty production family cannot prevent a selectable research choice.
        sim.game.players.get_mut(actor).unwrap().research.selected = None;
        let view = sim.player_view().unwrap();
        assert!(view.obligations().contains(&Obligation::Research));
        for seed in 0..8 {
            let order = RandomPolicy::new(seed)
                .choose_stock_view(&view, no_export)
                .unwrap()
                .unwrap();
            assert!(Obligation::Research.resolves(&order));
        }
    }

    #[test]
    fn borrowed_required_retries_admitted_conditional_production_after_engine_denial() {
        let (mut sim, city, site) = district_game("dam");
        let actor = sim.game.active_player;
        let geometry = sim.game.board.geometry();
        let hex = geometry.hex(site).unwrap();
        let center = sim.game.cities.get(city).unwrap().plot;
        let (left, right, tributary) = (0..6)
            .find_map(|side| {
                let [Some(left), Some(right), Some(tributary)] =
                    [0, 1, 2].map(|offset| geometry.id_at(hex.neighbor((side + offset) % 6)))
                else {
                    return None;
                };
                (![left, right, tributary].contains(&center)).then_some((left, right, tributary))
            })
            .unwrap();
        let other = sim
            .game
            .players
            .iter()
            .find(|(id, _)| *id != actor)
            .unwrap()
            .0;
        let foreign = add_city(&mut sim, other, center);
        let edge = |a: PlotId, b: PlotId| (a.min(b), a.max(b));
        sim.game.board.river_edges = [edge(site, left), edge(site, right)].into_iter().collect();
        let player = sim.game.players.get_mut(actor).unwrap();
        for plot in [site, left, right] {
            let observed = player.known_plots.get(&plot).cloned().unwrap_or_default();
            let tile = Plot {
                feature: Some(Feature::Floodplains),
                river: true,
                terrain: TileTerrain::Grassland,
                ..observed
            };
            sim.game.board.get_mut(plot).unwrap().clone_from(&tile);
            player.known_plots.insert(plot, tile);
            player.discovered.insert(plot);
            player.visible.insert(plot);
        }
        player.known_plots.remove(&tributary);
        player.discovered.remove(&tributary);
        player.visible.remove(&tributary);
        // The completed Dam belongs to another city on a bank outside vision.
        let hidden_dam = sim.game.districts.insert(District {
            city: foreign,
            kind: "dam".into(),
            plot: left,
            construction: ConstructionStatus::Complete,
            ..District::default()
        });
        let foreign_city = sim.game.cities.get_mut(foreign).unwrap();
        foreign_city.districts.push(hidden_dam);
        foreign_city.territory.insert(left);
        let tile = sim.game.board.get_mut(left).unwrap();
        tile.district = Some(hidden_dam);
        tile.owner = Some(other);
        player.visible.remove(&left);
        let item = Production::District {
            kind: "dam".into(),
            plot: site,
            layout: DistrictLayout::SinglePlot,
        };
        let select = Command::SetProduction {
            city,
            production: item.clone(),
        };
        let append = Command::EditProductionQueue {
            city,
            edit: QueueEdit::Append { item },
        };
        let mut policy = RandomPolicy::with_budget(17, 1);
        for attempt in 1..=5 {
            let view = sim.player_view().unwrap();
            let legacy = sim.decision_frame().unwrap();
            for command in [&select, &append] {
                assert!(matches!(
                    legacy.action_space().availability(command),
                    Some(Availability::Conditional { .. })
                ));
            }
            let order = policy.choose_stock_view(&view, no_export).unwrap().unwrap();
            assert!(order == select || order == append);
            assert!(matches!(sim.execute(actor, order), Err(Error::Invalid(_))));
            assert_eq!(policy.activation.count, attempt);
            assert!(sim.game.cities.get(city).unwrap().production.is_none());
        }
    }
}
