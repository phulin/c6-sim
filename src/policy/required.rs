//! Borrowed mandatory choices for ordinary major-player activations.
use super::RandomPolicy;
#[cfg(test)]
use crate::research::{ResearchKey, membership::CivicId, membership::TechnologyId};
#[cfg(test)]
use crate::model::UnitKind;
use crate::{
    action_space::{ActionFamily, ActionSpace, Availability, Family},
    engine::{Command, Error, Obligation, ObligationPriority},
    ids::CityId,
    player_view::{ConstructionCategory, ConstructionMethod, PlayerView},
    production::QueueEdit,
    research::ResearchKind,
    rng::Rng,
};

enum RequiredFamily<'a> {
    System(Family),
    Local(&'a Obligation),
}

impl RandomPolicy {
    pub(super) fn choose_required(
        &mut self,
        view: &PlayerView<'_>,
    ) -> Result<Option<Command>, Error> {
        use ObligationPriority::{BeforeEndTurn, CapturedCity, PolicyLoadout};

        if !view.is_alive() {
            return Ok(None);
        }
        let obligations = view.obligations();
        let command = match obligations.iter().map(Obligation::priority).max() {
            Some(CapturedCity) => self.choose_captured_city(view),
            Some(PolicyLoadout) => self.choose_policy_loadout(view)?,
            Some(BeforeEndTurn) => {
                if obligations.iter().all(|need| {
                    matches!(
                        need,
                        Obligation::Research | Obligation::Civic | Obligation::Production(_)
                    )
                }) {
                    self.choose_research_or_production(view)
                } else {
                    self.choose_mixed_required(view)
                }
            }
            None => None,
        };
        Ok(command)
    }

    fn choose_captured_city(&mut self, view: &PlayerView<'_>) -> Option<Command> {
        let obligations = view.obligations();
        let mut actions = ActionSpace::default();
        actions.extend_finite(view.captured_city_options()?, obligations);
        ActionSpace::sample_families(
            &mut self.rng,
            actions.families.iter(),
            obligations,
            ActionFamily::sample,
        )
    }

    fn choose_research_or_production(&mut self, view: &PlayerView<'_>) -> Option<Command> {
        use Obligation::{Civic, Production, Research};

        let obligations = view.obligations();
        if !obligations.iter().any(|need| matches!(need, Production(_))) {
            // Use the advertised track order.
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

    fn choose_mixed_required(&mut self, view: &PlayerView<'_>) -> Option<Command> {
        use Obligation::{
            Civic, Congress, Defection, GreatPerson, Production, Research, SpyEscape,
        };

        let obligations = view.obligations();
        // Use the published order for system decisions and open research or a
        // city's construction options only if that choice is drawn.
        let mut families: Vec<_> = obligations
            .iter()
            .filter(|need| matches!(need, Research | Civic))
            .map(RequiredFamily::Local)
            .collect();
        families.extend(view.dedication_options().map(RequiredFamily::System));
        if obligations.contains(&Congress) {
            families.extend(
                view.required_congress_options()
                    .into_iter()
                    .map(RequiredFamily::System),
            );
        }
        families.extend(obligations.iter().filter_map(|need| {
            match need {
                Defection(city) => view.defection_options(*city).map(RequiredFamily::System),
                GreatPerson(class) => view
                    .reserved_great_person_options(*class)
                    .map(RequiredFamily::System),
                Obligation::ArtifactOrigin => {
                    view.artifact_origin_options().map(RequiredFamily::System)
                }
                _ => None,
            }
        }));
        families.extend(
            obligations
                .iter()
                .filter_map(|need| match need {
                    SpyEscape(spy) => Some((need, *spy)),
                    _ => None,
                })
                .flat_map(|(need, spy)| {
                    view.espionage_options(spy)
                        .into_iter()
                        .filter(move |family| family.resolves.contains(need))
                })
                .map(RequiredFamily::System),
        );
        families.extend(
            obligations
                .iter()
                .filter(|need| matches!(need, Production(_)))
                .map(RequiredFamily::Local),
        );

        let first = self.rng.below(u32::try_from(families.len()).ok()?)? as usize;
        families[first..]
            .iter()
            .chain(&families[..first])
            .find_map(|family| match family {
                RequiredFamily::System(family) => family.choices.sample(&mut self.rng),
                RequiredFamily::Local(Production(city)) => self.choose_production(view, *city),
                RequiredFamily::Local(need) => self.choose_track(view, need),
            })
    }

    fn choose_policy_loadout(&mut self, view: &PlayerView<'_>) -> Result<Option<Command>, Error> {
        let options = view.policy_loadout_options()?;
        let governments = view.government_orders();
        let obligations = view.obligations();
        let mut actions = ActionSpace::default();
        actions.extend_finite(governments, obligations);
        if let Some(options) = options {
            actions.families.push(options.family(obligations));
        }
        Ok(ActionSpace::sample_families(
            &mut self.rng,
            actions.families.iter(),
            obligations,
            ActionFamily::sample,
        ))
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
            items.retain(|(item, choice)| {
                !matches!(choice.availability, Availability::Unconfirmed { .. })
                    && !self.activation.production_rejected(city, item)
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
    use super::*;
    use crate::model::DistrictKind;
    use crate::{
        engine::Simulator,
        ids::{PlayerId, PlotId},
        model::{
            City, District, DistrictLayout, Feature, Plot, Production, Terrain as TileTerrain,
        },
        production::ConstructionStatus,
        rules::{Ruleset, UnitClass},
        setup::{GameConfig, new_game},
    };
    use std::sync::Arc;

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
        let actor = sim.game.active_player;
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .civic_research
            .selected = None;
        let mut session = sim.decision_session();
        let mut policy = RandomPolicy::with_budget(17, 1);
        for remaining in (1..=3).rev() {
            let view = session.player_view().unwrap();
            assert_eq!(view.obligations().len(), remaining);
            assert!(!view.can_end_turn());
            let actor = view.player();
            let command = policy.choose_stock_view(&view).unwrap().unwrap();
            assert!(
                view.obligations()
                    .iter()
                    .any(|need| need.resolves(&command))
            );
            assert!(view.allows(&command).unwrap());
            assert!(view.action_space().unwrap().contains(&command));
            session.execute(actor, command).unwrap();
        }
        let view = session.player_view().unwrap();
        assert!(view.owned_city(city).unwrap().production.is_some());
        assert!(view.obligations().is_empty());
        assert_eq!(
            policy.choose_stock_view(&view).unwrap(),
            Some(Command::EndTurn)
        );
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
            kind: DistrictKind::CityCenter,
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

    fn district_game(kind: DistrictKind) -> (Simulator, CityId, PlotId) {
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
            .retain(|key, _| key == DistrictKind::CityCenter || key == kind);
        let city_data = sim.game.cities.get_mut(city).unwrap();
        city_data.territory = [center, site].into_iter().collect();
        let player = sim.game.players.get_mut(actor).unwrap();
        player
            .technologies
            .extend([TechnologyId::Writing, TechnologyId::Buttress]);
        player.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
        player.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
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
    fn captured_city_keeps_priority_over_policy_loadout() {
        use crate::systems::{CaptureDisposition, SystemCommand};

        let (mut sim, city) = first_city();
        let actor = sim.game.active_player;
        let player = sim.game.players.get_mut(actor).unwrap();
        player.civics.insert(CivicId::CodeOfLaws);
        player.civics.insert(CivicId::PoliticalPhilosophy);
        player.free_configuration = true;
        sim.game.systems.pending_captures.insert(
            city,
            crate::systems::PendingCapture {
                captor: actor,
                previous_owner: PlayerId(1),
            },
        );
        let view = sim.player_view().unwrap();
        let actions = view.action_space().unwrap();
        assert!(view.obligations().contains(&Obligation::PolicyLoadout));
        assert!(!view.government_options().is_empty());
        assert!(view.policy_loadout_options().unwrap().is_some());
        let commands = view.captured_city_options().unwrap();
        for order in &commands {
            assert!(view.allows(order).unwrap());
        }
        for city in [city, CityId(u32::MAX)] {
            for disposition in [
                CaptureDisposition::Keep,
                CaptureDisposition::Raze,
                CaptureDisposition::Liberate,
            ] {
                let order =
                    Command::System(SystemCommand::ResolveCapturedCity { city, disposition });
                assert_eq!(view.allows(&order).unwrap(), actions.contains(&order));
            }
        }
        for seed in 0..24 {
            let mut borrowed = RandomPolicy::with_budget(seed, 0);
            let mut expected_rng = Rng::new(seed);
            let order = borrowed.choose_stock_view(&view).unwrap().unwrap();
            assert!(Obligation::CapturedCity(city).resolves(&order));
            assert_eq!(actions.sample(&mut expected_rng), Some(order));
            assert_eq!(borrowed.rng, expected_rng);
        }
    }

    #[test]
    fn unavailable_policy_loadout_returns_error_without_rng() {
        let (mut sim, _) = first_city();
        let actor = sim.game.active_player;
        let missing = crate::model::GovernmentKind::Autocracy;
        std::sync::Arc::make_mut(&mut sim.rules)
            .governments
            .remove(missing);
        sim.game.players.get_mut(actor).unwrap().government = Some(missing);
        let view = sim.player_view().unwrap();
        assert!(view.obligations().contains(&Obligation::PolicyLoadout));
        let mut policy = RandomPolicy::new(17);
        let initial_rng = policy.rng.clone();
        let result = policy.choose_stock_view(&view);
        assert!(matches!(result, Err(Error::Invalid(reason)) if reason == "unknown government"));
        assert_eq!(policy.rng, initial_rng);
    }

    fn add_congress_decisions(sim: &mut Simulator) {
        use crate::congress::{Agenda, Resolution, Session, VotingSession};

        let actor = sim.game.active_player;
        let rival = PlayerId(1);
        let player = sim.game.players.get_mut(actor).unwrap();
        player.diplomatic_favor = 60;
        player.gold.set_cents(500);
        let turn = sim.game.turn;
        sim.game.phase = crate::model::Phase::WorldCongress(VotingSession::Regular);
        let congress = &mut sim.game.systems.congress;
        congress.session = Some(Session {
            opened: turn,
            participants: vec![actor, rival],
            agenda: vec![
                Agenda {
                    resolution: Resolution::MilitaryAdvisory,
                    ballots: Default::default(),
                },
                Agenda {
                    resolution: Resolution::ScoredCompetition(
                        crate::congress::ScoredKind::NobelPeace,
                    ),
                    ballots: Default::default(),
                },
            ],
        });
    }

    #[test]
    fn world_congress_admission_and_policy_draws_match_live_families() {
        use crate::{
            congress::{Command as Vote, EmergencyCommand, Side, Target},
            systems::SystemCommand,
        };

        let (mut sim, city) = first_city();
        let actor = sim.game.active_player;
        add_congress_decisions(&mut sim);
        let player = sim.game.players.get_mut(actor).unwrap();
        player.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
        player.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
        sim.game.cities.get_mut(city).unwrap().production =
            Some(Production::Unit(UnitKind::Warrior.into()));

        let view = sim.player_view().unwrap();
        assert_eq!(view.obligations(), &[Obligation::Congress]);
        let actions = view.action_space().unwrap();
        let families = view.congress_options();
        let advertised: Vec<_> = actions
            .families
            .iter()
            .filter(|family| {
                matches!(
                    family.choices,
                    ActionFamily::CongressBallot(_)
                        | ActionFamily::CongressInvitation(_)
                        | ActionFamily::CongressAid(_)
                        | ActionFamily::Congress(_)
                )
            })
            .collect();
        assert_eq!(
            serde_json::to_value(&families).unwrap(),
            serde_json::to_value(advertised).unwrap()
        );

        for seed in 0..48 {
            let mut borrowed = RandomPolicy::with_budget(seed, 0);
            let mut expected_rng = Rng::new(seed);
            let order = borrowed.choose_stock_view(&view).unwrap().unwrap();
            assert!(view.allows(&order).unwrap());
            assert_eq!(actions.sample(&mut expected_rng), Some(order));
            assert_eq!(borrowed.rng, expected_rng);
        }

        let order = |command| Command::System(SystemCommand::Congress(command));
        for (command, allowed) in [
            (order(Vote::Abstain { agenda: 1 }), false),
            (order(Vote::Abstain { agenda: 2 }), false),
            (
                order(Vote::Vote {
                    agenda: 0,
                    side: Side::B,
                    target: Target::UnitClass(UnitClass::Melee),
                    votes: 3,
                }),
                true,
            ),
            (
                order(Vote::Vote {
                    agenda: 0,
                    side: Side::B,
                    target: Target::Player(actor),
                    votes: 3,
                }),
                false,
            ),
            (
                order(Vote::Vote {
                    agenda: 0,
                    side: Side::B,
                    target: Target::UnitClass(UnitClass::Melee),
                    votes: 5,
                }),
                false,
            ),
            (
                order(Vote::Emergency(EmergencyCommand::Vote {
                    competition: 0,
                    approve: true,
                    votes: 3,
                })),
                false,
            ),
            (
                order(Vote::Emergency(EmergencyCommand::SendAid {
                    competition: 1,
                    gold: 237,
                })),
                false,
            ),
            (Command::EndTurn, false),
        ] {
            assert_eq!(view.allows(&command).unwrap(), allowed, "{command:?}");
            assert_eq!(actions.contains(&command), allowed, "{command:?}");
        }
    }

    #[test]
    fn congress_voting_defers_an_unanswered_spy_escape() {
        use crate::{
            espionage::{MissionState, Spy},
            model::Unit,
        };

        let (mut sim, home) = first_city();
        let actor = sim.game.active_player;
        let rival = PlayerId(1);
        let center = sim.game.cities.get(home).unwrap().plot;
        let target = add_city(&mut sim, rival, center);
        let spy = sim.game.units.insert(Unit {
            owner: actor,
            kind: UnitKind::Spy,
            plot: sim.game.cities.get(target).unwrap().plot,
            hp: 100,
            ..Unit::default()
        });
        sim.game.systems.espionage.spies.insert(
            spy,
            Spy {
                owner: actor,
                level: 0,
                promotions: Default::default(),
                promotion_pending: false,
                sources_until: 0,
                promotion_offers: Default::default(),
                status: MissionState::EscapeChoice {
                    city: target,
                    captor: rival,
                },
                intel: vec![],
            },
        );
        let player = sim.game.players.get_mut(actor).unwrap();
        player.units.push(spy);
        player.research.selected = Some(ResearchKey::Technology(TechnologyId::Pottery));
        player.civic_research.selected = Some(ResearchKey::Civic(CivicId::CodeOfLaws));
        sim.game.cities.get_mut(home).unwrap().production =
            Some(Production::Unit(UnitKind::Warrior.into()));

        let escape = Obligation::SpyEscape(spy);
        for with_congress in [false, true] {
            if with_congress {
                add_congress_decisions(&mut sim);
            }
            let view = sim.player_view().unwrap();
            let actions = view.action_space().unwrap();
            let expected = if with_congress {
                Obligation::Congress
            } else {
                escape.clone()
            };
            assert_eq!(view.obligations(), &[expected]);
            let mut saw_escape = false;
            let mut saw_congress = false;
            for seed in 0..48 {
                let mut borrowed = RandomPolicy::with_budget(seed, 0);
                let mut expected_rng = Rng::new(seed);
                let order = borrowed.choose_stock_view(&view).unwrap().unwrap();
                saw_escape |= escape.resolves(&order);
                saw_congress |= Obligation::Congress.resolves(&order);
                assert!(view.allows(&order).unwrap());
                assert_eq!(actions.sample(&mut expected_rng), Some(order));
                assert_eq!(borrowed.rng, expected_rng);
            }
            assert_eq!(saw_escape, !with_congress);
            assert_eq!(saw_congress, with_congress);
        }
    }

    #[test]
    fn borrowed_required_starts_a_continuous_process_by_direct_selection() {
        let (mut sim, city, _) = district_game(DistrictKind::CityCenter);
        let project = crate::model::ProjectKind::HarborShipping;
        Arc::make_mut(&mut sim.rules).projects.insert(
            project,
            crate::rules::ProjectDef {
                name: "Production process".into(),
                process: Some(crate::rules::ProjectProcess::Food),
                ..Default::default()
            },
        );
        let view = sim.player_view().unwrap();
        let actions = view.action_space().unwrap();
        let item = Production::Project(project);
        let select = Command::SetProduction {
            city,
            production: item.clone(),
        };
        let append = Command::EditProductionQueue {
            city,
            edit: QueueEdit::Append { item },
        };
        assert!(actions.contains(&select));
        assert!(!actions.contains(&append));
        for seed in 0..8 {
            assert_eq!(
                RandomPolicy::new(seed).choose_stock_view(&view).unwrap(),
                Some(select.clone())
            );
        }
    }

    #[test]
    fn borrowed_required_skips_unconfirmed_placement() {
        let (mut sim, city, site) = district_game(DistrictKind::Campus);
        let actor = sim.game.active_player;
        sim.game
            .players
            .get_mut(actor)
            .unwrap()
            .visible
            .remove(&site);
        let view = sim.player_view().unwrap();
        let actions = view.action_space().unwrap();
        let item = Production::District {
            kind: DistrictKind::Campus,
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
        assert!(!actions.contains(&order));
        let mut policy = RandomPolicy::new(17);
        let picked = policy.choose_stock_view(&view).unwrap();
        assert_eq!(picked, None);
        assert!(policy.activation.used.is_empty());

        // An empty production family cannot prevent a selectable research choice.
        sim.game.players.get_mut(actor).unwrap().research.selected = None;
        let view = sim.player_view().unwrap();
        assert!(view.obligations().contains(&Obligation::Research));
        for seed in 0..8 {
            let order = RandomPolicy::new(seed)
                .choose_stock_view(&view)
                .unwrap()
                .unwrap();
            assert!(Obligation::Research.resolves(&order));
        }
    }

    #[test]
    fn borrowed_required_excludes_both_forms_after_conditional_production_denial() {
        let (mut sim, city, site) = district_game(DistrictKind::Dam);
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
        sim.game.board.clear_rivers();
        sim.game.systems.geography.river_names.clear();
        assert!(sim.game.board.set_river(site, left, true));
        assert!(sim.game.board.set_river(site, right, true));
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
            kind: DistrictKind::Dam,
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
            kind: DistrictKind::Dam,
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
        let mut session = sim.decision_session();
        let order = {
            let view = session.player_view().unwrap();
            let actions = view.action_space().unwrap();
            for command in [&select, &append] {
                assert!(matches!(
                    actions.availability(command),
                    Some(Availability::Conditional { .. })
                ));
            }
            let order = policy.choose_stock_view(&view).unwrap().unwrap();
            assert!(order == select || order == append);
            order
        };
        assert_eq!(
            super::super::execute_policy_decision(
                &mut session,
                actor,
                order,
                &mut policy.activation
            ),
            Ok(false)
        );
        let view = session.player_view().unwrap();
        assert_eq!(policy.choose_stock_view(&view).unwrap(), None);
        assert_eq!(policy.activation.count, 1);
        assert!(
            session
                .game()
                .cities
                .get(city)
                .unwrap()
                .production
                .is_none()
        );
    }
}
