//! Free recruitment and live team status for saved City-State City Assaults.

use super::{
    city_state_assault::{self, AssaultStage, CityAssault},
    city_state_assault_evaluation::AssaultDefinition,
    city_state_assault_roster::{AssaultRoster, AssaultUnit, MissingStockUnitId},
    city_state_assault_team::{
        LandRecruit, LandRoleMask, LandStrengthRequirement, LandTeamCounts, NavalTeamCounts,
    },
};
use crate::{
    ids::{PlayerId, UnitId},
    model::{Game, Unit},
    rules::{Ruleset, UnitDef},
};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AssaultTeam {
    Land,
    Naval,
}

/// Current target and trained melee strength as supplied by the caller.
#[derive(Clone, Copy, Debug)]
pub(crate) struct AssaultStrength {
    pub(crate) target: i32,
    pub(crate) owner_trained_melee: i32,
    pub(crate) enemy_trained_melee: i32,
}

impl AssaultStrength {
    fn land_score(self, requirement: LandStrengthRequirement) -> i64 {
        requirement.required_score(
            self.target,
            self.owner_trained_melee,
            self.enemy_trained_melee,
        )
    }

    fn land_ready_score(self, definition: AssaultDefinition) -> i64 {
        self.land_score(match definition {
            AssaultDefinition::AttackEnemyCity => LandStrengthRequirement::AttackEnemyCity,
            AssaultDefinition::WartimeAttackEnemyCity => {
                LandStrengthRequirement::WartimeAttackEnemyCity
            }
        })
    }

    fn naval_full_score(self) -> i64 {
        NavalTeamCounts::full_strength_score(
            self.target,
            self.owner_trained_melee,
            self.enemy_trained_melee,
        )
    }
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct AssaultTeamStatus<'a> {
    pub(crate) members: &'a [UnitId],
    pub(crate) recruitment_score: i64,
    pub(crate) readiness_score: i64,
    /// The team meets the requirements to leave the rally.
    pub(crate) ready: bool,
    /// The team meets the full-strength requirement after accounting for wounds.
    pub(crate) full_strength: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct AssaultTeamsStatus<'a> {
    pub(crate) land: AssaultTeamStatus<'a>,
    pub(crate) naval: Option<AssaultTeamStatus<'a>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AssaultRecruitmentError {
    NoActiveAssault,
    NoNavalTeam,
    InvalidTeamOrder,
    RosterUnavailable,
    MemberUnavailable(UnitId),
    MissingStockUnitId(UnitId),
    AssignmentsRejected,
}

struct TeamRoster<'a> {
    members: &'a [UnitId],
    units: Vec<AssaultUnit>,
}

impl<'a> TeamRoster<'a> {
    fn read(
        roster: &AssaultRoster<'_>,
        members: &'a [UnitId],
    ) -> Result<Self, AssaultRecruitmentError> {
        let units = members
            .iter()
            .map(|&id| {
                roster
                    .member(id)
                    .ok_or(AssaultRecruitmentError::MemberUnavailable(id))
            })
            .collect::<Result<_, _>>()?;
        Ok(Self { members, units })
    }

    fn roles(&self) -> impl Iterator<Item = LandRoleMask> + '_ {
        self.units.iter().map(|unit| unit.roles)
    }

    fn recruitment_score(&self) -> i64 {
        self.units
            .iter()
            .map(|unit| i64::from(unit.recruitment_score()))
            .sum()
    }

    fn status(&self, assess_strength: impl FnOnce(i64) -> (bool, bool)) -> AssaultTeamStatus<'a> {
        let readiness_score = self
            .units
            .iter()
            .map(|unit| i64::from(unit.readiness_score()))
            .sum();
        let (ready, full_strength) = assess_strength(readiness_score);
        AssaultTeamStatus {
            members: self.members,
            recruitment_score: self.recruitment_score(),
            readiness_score,
            ready,
            full_strength,
        }
    }
}

fn active_roster<'a, 'game>(
    rules: &'a Ruleset,
    game: &'game Game,
    owner: PlayerId,
) -> Result<(&'game CityAssault, AssaultRoster<'a>), AssaultRecruitmentError>
where
    'game: 'a,
{
    let assault = game
        .systems
        .npc
        .city_state_assaults
        .active(owner)
        .ok_or(AssaultRecruitmentError::NoActiveAssault)?;
    let roster = AssaultRoster::new(rules, game, owner, assault.rally.plot)
        .ok_or(AssaultRecruitmentError::RosterUnavailable)?;
    Ok((assault, roster))
}

/// Read the saved rosters in assignment order and assess their live strength.
pub(crate) fn team_status<'a>(
    rules: &Ruleset,
    game: &'a Game,
    owner: PlayerId,
    strength: AssaultStrength,
) -> Result<AssaultTeamsStatus<'a>, AssaultRecruitmentError> {
    let (assault, roster) = active_roster(rules, game, owner)?;
    let land = TeamRoster::read(&roster, &assault.land_members)?;
    let land_counts = LandTeamCounts::from_roles(land.roles());
    let land = land.status(|score| {
        (
            land_counts.is_ready(score, strength.land_ready_score(assault.definition)),
            land_counts.is_ready(
                score,
                strength.land_score(LandStrengthRequirement::FullStrength),
            ),
        )
    });
    let naval = assault
        .naval_members
        .as_deref()
        .map(|members| {
            let naval = TeamRoster::read(&roster, members)?;
            let naval_counts = NavalTeamCounts::from_roles(naval.roles());
            Ok(naval.status(|score| {
                (
                    naval_counts.is_ready(score),
                    naval_counts.is_full_strength(
                        score,
                        strength.target,
                        strength.owner_trained_melee,
                        strength.enemy_trained_melee,
                    ),
                )
            }))
        })
        .transpose()?;
    Ok(AssaultTeamsStatus { land, naval })
}

/// Run free recruitment for the requested teams in caller-supplied order.
/// The eligibility predicate supplies the controller's availability and unit filters.
pub(crate) fn recruit_free_units(
    rules: &Ruleset,
    game: &mut Game,
    owner: PlayerId,
    teams: &[AssaultTeam],
    strength: AssaultStrength,
    mut eligible: impl FnMut(UnitId, &Unit, &UnitDef) -> bool,
) -> Result<Vec<UnitId>, AssaultRecruitmentError> {
    use AssaultTeam::{Land, Naval};
    if !matches!(teams, [Land] | [Naval] | [Land, Naval] | [Naval, Land]) {
        return Err(AssaultRecruitmentError::InvalidTeamOrder);
    }
    let (assault, roster) = active_roster(rules, game, owner)?;
    if teams.contains(&Naval) && assault.naval_members.is_none() {
        return Err(AssaultRecruitmentError::NoNavalTeam);
    }
    let mut next = assault.clone();
    let npc = &game.systems.npc;
    let mut candidates = roster.free_recruits(|id, unit, definition| {
        !npc.city_state_assaults.contains_member(id)
            && !npc.city_state_defenses.contains_member(id)
            && eligible(id, unit, definition)
    });
    let initial = assault.stage == AssaultStage::Preparing;
    let mut recruits = Vec::new();
    for (index, &team) in teams.iter().enumerate() {
        if index > 0 {
            let selected: BTreeSet<_> = recruits.iter().copied().collect();
            candidates.retain(|candidate| !selected.contains(&candidate.unit));
            candidates =
                roster
                    .in_stock_id_order(candidates)
                    .map_err(|MissingStockUnitId(id)| {
                        AssaultRecruitmentError::MissingStockUnitId(id)
                    })?;
        }
        let members = match team {
            Land => &mut next.land_members,
            Naval => next.naval_members.as_mut().unwrap(),
        };
        let current = TeamRoster::read(&roster, members)?;
        let added = select_team_recruits(
            team,
            assault.definition,
            initial,
            strength,
            &current,
            &candidates,
        );
        members.extend(added.iter().copied());
        recruits.extend(added);
    }
    if !recruits.is_empty()
        && !city_state_assault::replace_members(game, owner, next.land_members, next.naval_members)
    {
        return Err(AssaultRecruitmentError::AssignmentsRejected);
    }
    Ok(recruits)
}

fn select_team_recruits(
    team: AssaultTeam,
    definition: AssaultDefinition,
    initial: bool,
    strength: AssaultStrength,
    current: &TeamRoster<'_>,
    candidates: &[LandRecruit],
) -> Vec<UnitId> {
    let starting_score = current.recruitment_score();
    match team {
        AssaultTeam::Land => {
            let required = if initial {
                strength.land_ready_score(definition)
            } else {
                strength.land_score(LandStrengthRequirement::FullStrength)
            };
            LandTeamCounts::from_roles(current.roles()).select_recruits(
                candidates,
                starting_score,
                required,
            )
        }
        AssaultTeam::Naval => {
            let required = if initial {
                i64::from(strength.target)
            } else {
                strength.naval_full_score()
            };
            NavalTeamCounts::from_roles(current.roles()).select_recruits(
                candidates,
                starting_score,
                required,
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        hex::Board,
        ids::PlotId,
        model::{PlayerKind, Plot, Terrain, UnitStore},
        npc::city_state_assault_evaluation::AssaultCandidate,
        setup::{GameConfig, StartEra, new_game},
    };

    const RALLY: PlotId = PlotId(0);
    const TARGET: PlotId = PlotId(25);

    fn fixture(definition: AssaultDefinition, coastal: bool) -> (Ruleset, Game, PlayerId) {
        let rules = Ruleset::stock();
        let mut game = new_game(
            &rules,
            GameConfig {
                major_players: 2,
                city_states: 2,
                start_era: StartEra::Classical,
                barbarians: false,
                tribal_villages: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        let [owner, enemy] = game
            .players
            .iter()
            .filter_map(|(id, player)| (player.kind == PlayerKind::CityState).then_some(id))
            .collect::<Vec<_>>()
            .try_into()
            .unwrap();
        let rally_city = game.players.get(owner).unwrap().cities[0];
        let target_city = game.players.get(enemy).unwrap().cities[0];
        game.board = Board::new(40, 1, false, Plot::default());
        game.systems.geography.wonders.clear();
        game.units = UnitStore::new_stock();
        game.units.bind_types(&rules);
        for (city, plot) in [(rally_city, RALLY), (target_city, TARGET)] {
            game.cities.get_mut(city).unwrap().plot = plot;
            game.board.get_mut(plot).unwrap().city = Some(city);
        }
        if coastal {
            for index in 26..=37 {
                game.board.get_mut(PlotId(index)).unwrap().terrain = Terrain::Coast;
            }
        }
        game.diplomacy.relation_mut(owner, enemy).at_war = true;
        assert!(city_state_assault::register(
            &mut game,
            owner,
            AssaultCandidate {
                definition,
                enemy,
                target_city,
                target_plot: TARGET,
                rally_city,
                rally_plot: RALLY,
                odds: 0.5,
                score_q8: 256,
            },
        ));
        assert_eq!(
            game.systems
                .npc
                .city_state_assaults
                .active(owner)
                .unwrap()
                .naval_members
                .is_some(),
            coastal
        );
        (rules, game, owner)
    }

    fn place(game: &mut Game, owner: PlayerId, kind: &str, distance: u32) -> UnitId {
        game.units.insert(Unit {
            owner,
            kind: kind.into(),
            plot: PlotId(distance),
            hp: 100,
            ..Unit::default()
        })
    }

    fn raw_score(rules: &Ruleset, game: &Game, owner: PlayerId, members: &[UnitId]) -> i32 {
        let roster = AssaultRoster::new(rules, game, owner, RALLY).unwrap();
        members
            .iter()
            .map(|&id| roster.member(id).unwrap().recruitment_score())
            .sum()
    }

    fn strength(target: i32, owner: i32, enemy: i32) -> AssaultStrength {
        AssaultStrength {
            target,
            owner_trained_melee: owner,
            enemy_trained_melee: enemy,
        }
    }

    fn recruit(
        rules: &Ruleset,
        game: &mut Game,
        owner: PlayerId,
        team: AssaultTeam,
        strength: AssaultStrength,
    ) -> Vec<UnitId> {
        recruit_free_units(rules, game, owner, &[team], strength, |_, _, _| true).unwrap()
    }

    #[test]
    fn one_land_recruit_fills_both_role_deficits_and_is_assigned_once() {
        let (rules, mut game, owner) = fixture(AssaultDefinition::WartimeAttackEnemyCity, false);
        let warrior = place(&mut game, owner, "warrior", 0);
        let fighters =
            std::array::from_fn::<_, 3, _>(|_| place(&mut game, owner, "barbarian_horseman", 0));
        let saved = vec![fighters[2], warrior, fighters[0], fighters[1]];
        assert!(city_state_assault::replace_members(
            &mut game,
            owner,
            saved.clone(),
            None
        ));
        let new_warrior = place(&mut game, owner, "warrior", 1);
        let mut expected = saved;
        expected.push(new_warrior);
        let strength = strength(raw_score(&rules, &game, owner, &expected), 0, 0);

        assert!(
            !team_status(&rules, &game, owner, strength)
                .unwrap()
                .land
                .ready
        );
        assert_eq!(
            recruit(&rules, &mut game, owner, AssaultTeam::Land, strength),
            [new_warrior]
        );
        let status = team_status(&rules, &game, owner, strength).unwrap();
        assert_eq!(status.land.members, expected);
        assert_eq!(status.land.readiness_score, i64::from(strength.target));
        assert!(status.land.ready);
        assert!(status.land.full_strength);
        assert_eq!(status.naval, None);
    }

    #[test]
    fn a_wounded_roster_uses_raw_strength_for_recruitment_and_live_strength_for_readiness() {
        let (rules, mut game, owner) = fixture(AssaultDefinition::WartimeAttackEnemyCity, false);
        let saved = (0..5)
            .map(|_| place(&mut game, owner, "warrior", 0))
            .collect::<Vec<_>>();
        let raw = raw_score(&rules, &game, owner, &saved);
        let wounded = saved[0];
        game.units.get_mut(wounded).unwrap().hp = 69;
        assert!(city_state_assault::replace_members(
            &mut game, owner, saved, None
        ));
        place(&mut game, owner, "warrior", 1);

        let initial_boundary = strength(raw - 10, 28, 21);
        assert!(
            recruit(
                &rules,
                &mut game,
                owner,
                AssaultTeam::Land,
                initial_boundary
            )
            .is_empty()
        );
        let status = team_status(&rules, &game, owner, initial_boundary).unwrap();
        assert_eq!(status.land.recruitment_score, i64::from(raw));
        assert_eq!(status.land.readiness_score, i64::from(raw - 3));
        assert!(!status.land.ready);
        let live_boundary = strength(raw - 13, 28, 21);
        assert!(
            team_status(&rules, &game, owner, live_boundary)
                .unwrap()
                .land
                .ready
        );

        let live_full_boundary = strength(raw - 3 - 63, 28, 21);
        assert!(
            team_status(&rules, &game, owner, live_full_boundary)
                .unwrap()
                .land
                .full_strength
        );
        let above_live_full = strength(live_full_boundary.target + 1, 28, 21);
        assert!(
            !team_status(&rules, &game, owner, above_live_full)
                .unwrap()
                .land
                .full_strength
        );
    }

    #[test]
    fn land_recruitment_remains_unlimited_and_uses_the_saved_stage_for_strength() {
        let (rules, mut game, owner) = fixture(AssaultDefinition::AttackEnemyCity, false);
        let saved = (0..4)
            .map(|_| place(&mut game, owner, "warrior", 0))
            .collect::<Vec<_>>();
        let first = place(&mut game, owner, "warrior", 11);
        let second = place(&mut game, owner, "warrior", 15);
        let third = place(&mut game, owner, "warrior", 16);
        place(&mut game, owner, "warrior", 21);
        let initial_raw =
            raw_score(&rules, &game, owner, &saved) + raw_score(&rules, &game, owner, &[first]);
        let strength = strength(initial_raw - 31, 21, 28);
        assert!(city_state_assault::replace_members(
            &mut game, owner, saved, None
        ));

        assert_eq!(
            recruit(&rules, &mut game, owner, AssaultTeam::Land, strength),
            [first]
        );
        let status = team_status(&rules, &game, owner, strength).unwrap();
        assert!(status.land.ready);
        assert!(!status.land.full_strength);
        let higher_target = AssaultStrength {
            target: strength.target + 1,
            ..strength
        };
        assert!(
            !team_status(&rules, &game, owner, higher_target)
                .unwrap()
                .land
                .ready
        );
        assert!(recruit(&rules, &mut game, owner, AssaultTeam::Land, strength).is_empty());
        assert_eq!(
            game.systems
                .npc
                .city_state_assaults
                .active(owner)
                .unwrap()
                .stage,
            AssaultStage::Preparing
        );

        assert!(city_state_assault::set_stage(
            &mut game,
            owner,
            AssaultStage::Approach
        ));
        assert_eq!(
            recruit(&rules, &mut game, owner, AssaultTeam::Land, strength),
            [second, third]
        );
        assert!(
            team_status(&rules, &game, owner, strength)
                .unwrap()
                .land
                .full_strength
        );
        assert_eq!(
            game.systems
                .npc
                .city_state_assaults
                .active(owner)
                .unwrap()
                .stage,
            AssaultStage::Approach
        );
    }

    #[test]
    fn naval_departure_is_ready_empty_and_recruitment_uses_its_own_thresholds() {
        let (rules, mut game, owner) = fixture(AssaultDefinition::AttackEnemyCity, true);
        let first = place(&mut game, owner, "galley", 11);
        let second = place(&mut game, owner, "galley", 12);
        let third = place(&mut game, owner, "galley", 15);
        let fourth = place(&mut game, owner, "galley", 16);
        place(&mut game, owner, "galley", 21);
        let ship_score = raw_score(&rules, &game, owner, &[first]);
        let strength = strength(2 * ship_score, 28, ship_score);
        let empty = team_status(&rules, &game, owner, strength)
            .unwrap()
            .naval
            .unwrap();
        assert!(empty.members.is_empty());
        assert!(empty.ready);
        assert!(!empty.full_strength);
        assert_eq!(
            recruit(&rules, &mut game, owner, AssaultTeam::Naval, strength),
            [first, second]
        );
        let preparing = team_status(&rules, &game, owner, strength)
            .unwrap()
            .naval
            .unwrap();
        assert_eq!(preparing.members, [first, second]);
        assert!(preparing.ready);
        assert!(!preparing.full_strength);

        assert!(city_state_assault::set_stage(
            &mut game,
            owner,
            AssaultStage::Assault
        ));
        assert_eq!(
            recruit(&rules, &mut game, owner, AssaultTeam::Naval, strength),
            [third, fourth]
        );
        let ongoing = team_status(&rules, &game, owner, strength)
            .unwrap()
            .naval
            .unwrap();
        assert_eq!(ongoing.members, [first, second, third, fourth]);
        assert!(ongoing.full_strength);
    }

    fn assign_defense(game: &mut Game, owner: PlayerId, members: &[UnitId]) {
        let city = game.players.get(owner).unwrap().cities[0];
        game.systems.npc.city_state_defenses = serde_json::from_value(serde_json::json!({
            (city.0.to_string()): { "owner": owner, "members": members }
        }))
        .unwrap();
    }

    #[test]
    fn checked_admission_excludes_saved_assault_and_defense_members() {
        let (rules, mut game, owner) = fixture(AssaultDefinition::AttackEnemyCity, true);
        let assigned_naval = place(&mut game, owner, "galley", 0);
        let defender = place(&mut game, owner, "galley", 0);
        let ineligible = place(&mut game, owner, "galley", 0);
        let available = place(&mut game, owner, "galley", 0);
        assert!(city_state_assault::replace_members(
            &mut game,
            owner,
            Vec::new(),
            Some(vec![assigned_naval]),
        ));
        assign_defense(&mut game, owner, &[defender]);
        let strength = strength(1000, 0, 0);
        let recruits = recruit_free_units(
            &rules,
            &mut game,
            owner,
            &[AssaultTeam::Naval],
            strength,
            |id, _, _| {
                assert!(id != assigned_naval && id != defender);
                id != ineligible
            },
        )
        .unwrap();
        assert_eq!(recruits, [available]);
        let saved = game.systems.npc.city_state_assaults.clone();

        assign_defense(&mut game, owner, &[defender, assigned_naval]);
        assert_eq!(
            recruit_free_units(
                &rules,
                &mut game,
                owner,
                &[AssaultTeam::Naval],
                strength,
                |_, _, _| true
            ),
            Err(AssaultRecruitmentError::AssignmentsRejected)
        );
        assert_eq!(game.systems.npc.city_state_assaults, saved);
    }

    #[test]
    fn the_second_team_recruits_from_the_shared_pool_in_full_stock_id_order() {
        use AssaultTeam::{Land, Naval};
        let (rules, mut game, owner) = fixture(AssaultDefinition::AttackEnemyCity, true);
        let recycled = place(&mut game, owner, "galley", 1);
        let earlier = place(&mut game, owner, "galley", 1);
        game.units.remove(recycled).unwrap();
        let later = place(&mut game, owner, "galley", 1);
        let warrior = place(&mut game, owner, "warrior", 1);
        let strength = strength(raw_score(&rules, &game, owner, &[earlier]), 0, 0);

        let mut naval_only = game.clone();
        assert_eq!(
            recruit(&rules, &mut naval_only, owner, Naval, strength),
            [later]
        );
        let mut without_land_candidate = game.clone();
        assert_eq!(
            recruit_free_units(
                &rules,
                &mut without_land_candidate,
                owner,
                &[Land, Naval],
                strength,
                |id, _, _| id != warrior,
            )
            .unwrap(),
            [earlier]
        );

        let mut visited = Vec::new();
        let assigned = recruit_free_units(
            &rules,
            &mut game,
            owner,
            &[Land, Naval],
            strength,
            |id, _, _| {
                visited.push(id);
                true
            },
        )
        .unwrap();
        assert_eq!(visited, [later, earlier, warrior]);
        assert_eq!(assigned, [warrior, earlier]);
        let status = team_status(&rules, &game, owner, strength).unwrap();
        assert_eq!(status.land.members, [warrior]);
        assert_eq!(status.naval.unwrap().members, [earlier]);
    }

    #[test]
    fn a_legacy_pool_requires_stock_ids_only_for_the_second_team() {
        use AssaultTeam::{Land, Naval};
        let (rules, mut game, owner) = fixture(AssaultDefinition::AttackEnemyCity, true);
        game.units = UnitStore::new();
        game.units.bind_types(&rules);
        let warrior = place(&mut game, owner, "warrior", 1);
        let ship = place(&mut game, owner, "galley", 1);
        let strength = strength(20, 0, 0);
        let saved = game.systems.npc.city_state_assaults.clone();

        assert_eq!(
            recruit_free_units(
                &rules,
                &mut game,
                owner,
                &[Land, Naval],
                strength,
                |_, _, _| true
            ),
            Err(AssaultRecruitmentError::MissingStockUnitId(ship))
        );
        assert_eq!(game.systems.npc.city_state_assaults, saved);
        assert_eq!(recruit(&rules, &mut game, owner, Land, strength), [warrior]);
        assert_eq!(recruit(&rules, &mut game, owner, Naval, strength), [ship]);
    }
}
