use crate::ids::UnitId;
use std::collections::BTreeSet;

/// Roles supplied by the operation's unit evaluator. A unit can have several.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LandRole {
    Melee,
    Combat,
    Ranged,
    Siege,
    CivilianLeader,
    Civilian,
    Naval,
    Air,
}

impl LandRole {
    const ALL: [Self; 8] = [
        Self::Melee,
        Self::Combat,
        Self::Ranged,
        Self::Siege,
        Self::CivilianLeader,
        Self::Civilian,
        Self::Naval,
        Self::Air,
    ];
    // The loaded team requirements visit Combat before Melee.
    const MINIMUM_ORDER: [Self; 2] = [Self::Combat, Self::Melee];

    const fn minimum(self) -> usize {
        match self {
            Self::Melee => 2,
            Self::Combat => 5,
            _ => 0,
        }
    }

    const fn maximum(self) -> Option<usize> {
        match self {
            Self::Melee => None,
            Self::Combat => Some(16),
            Self::Ranged | Self::Siege => Some(3),
            Self::CivilianLeader => Some(1),
            Self::Civilian | Self::Naval | Self::Air => Some(0),
        }
    }

    pub(crate) const fn mask(self) -> LandRoleMask {
        LandRoleMask(1 << self as u8)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct LandRoleMask(u8);

impl LandRoleMask {
    pub(crate) const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    pub(crate) const fn contains(self, role: LandRole) -> bool {
        self.0 & role.mask().0 != 0
    }

    const fn contains_all(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

/// A live, unprocessed, available ordinary unit in the controller's candidate list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LandRecruit {
    pub unit: UnitId,
    pub roles: LandRoleMask,
    pub combat_score: i32,
    pub rally_distance: u32,
}

pub(crate) fn recruit_combat_score(combat: i32, ranged_combat: i32) -> i32 {
    combat.max(ranged_combat)
}

pub(crate) fn member_combat_score(combat: i32, ranged_combat: i32, wounds: u32) -> i32 {
    recruit_combat_score(combat, ranged_combat) - (wounds as f32 * 0.1) as i32
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LandStrengthRequirement {
    AttackEnemyCity,
    WartimeAttackEnemyCity,
    FullStrength,
}

impl LandStrengthRequirement {
    pub(crate) fn required_score(
        self,
        target_strength: i32,
        owner_trained_melee: i32,
        enemy_trained_melee: i32,
    ) -> i64 {
        let lesser_trained_melee = i64::from(owner_trained_melee.min(enemy_trained_melee));
        let multiplier_numerator = match self {
            Self::AttackEnemyCity => 3,
            Self::WartimeAttackEnemyCity => 1,
            Self::FullStrength => 6,
        };
        i64::from(target_strength) + (lesser_trained_melee * multiplier_numerator).div_euclid(2)
    }
}

/// Role counts of the land team's current, still-assigned units.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct LandTeamCounts([usize; LandRole::ALL.len()]);

impl LandTeamCounts {
    pub(crate) fn from_roles(members: impl IntoIterator<Item = LandRoleMask>) -> Self {
        let mut team = Self::default();
        for roles in members {
            team.add_member(roles);
        }
        team
    }

    pub(crate) fn add_member(&mut self, roles: LandRoleMask) {
        for role in LandRole::ALL {
            if roles.contains(role) {
                self.0[role as usize] += 1;
            }
        }
    }

    pub(crate) fn count(&self, role: LandRole) -> usize {
        self.0[role as usize]
    }

    pub(crate) fn deficits(&self) -> LandRoleMask {
        self.roles_matching(|role| self.count(role) < role.minimum())
    }

    pub(crate) fn open_roles(&self) -> LandRoleMask {
        self.roles_matching(|role| role.maximum().is_none_or(|max| self.count(role) < max))
    }

    pub(crate) fn meets_minimum(&self) -> bool {
        self.deficits() == LandRoleMask::default()
    }

    pub(crate) fn is_ready(&self, team_score: i64, minimum_qualifying_score: i64) -> bool {
        self.meets_minimum() && team_score >= minimum_qualifying_score
    }

    /// Select additions from distinct eligible candidates in their supplied order.
    /// `team_score` sums uninjured combat scores of distinct current members.
    pub(crate) fn select_recruits(
        &self,
        candidates: &[LandRecruit],
        team_score: i64,
        minimum_qualifying_score: i64,
    ) -> Vec<UnitId> {
        let minimum = self.minimum_recruits(candidates);
        // An overlapping recruit can be selected by several requirements. Each selection
        // contributes toward the strength pass before assignment deduplicates the units.
        let strength = team_score
            + minimum
                .iter()
                .map(|candidate| i64::from(candidate.combat_score))
                .sum::<i64>();
        let mut selected = BTreeSet::new();
        let mut recruits: Vec<_> = minimum
            .iter()
            .map(|candidate| candidate.unit)
            .filter(|&unit| selected.insert(unit))
            .collect();

        let open_roles = self.open_roles();
        let matching = candidates.iter().filter(|candidate| {
            candidate.roles != LandRoleMask::default()
                && open_roles.contains_all(candidate.roles)
                && !selected.contains(&candidate.unit)
        });
        append_strength_recruits(&mut recruits, matching, strength, minimum_qualifying_score);

        recruits
    }

    /// Every requirement samples the starting counts and candidate list.
    fn minimum_recruits(&self, candidates: &[LandRecruit]) -> Vec<LandRecruit> {
        let open_roles = self.open_roles();
        let mut recruits = Vec::new();
        for role in LandRole::MINIMUM_ORDER {
            let missing = role.minimum().saturating_sub(self.count(role));
            if missing == 0 {
                continue;
            }
            let allowed_roles = open_roles.union(role.mask());
            let mut matching: Vec<_> = candidates
                .iter()
                .copied()
                .filter(|candidate| {
                    candidate.roles.contains(role) && allowed_roles.contains_all(candidate.roles)
                })
                .collect();
            if matching.len() > missing {
                matching.sort_by_key(|candidate| candidate.rally_distance);
                matching.truncate(missing);
            }
            recruits.extend(matching);
        }
        recruits
    }

    fn roles_matching(&self, predicate: impl Fn(LandRole) -> bool) -> LandRoleMask {
        LandRole::ALL
            .into_iter()
            .filter(|&role| predicate(role))
            .fold(LandRoleMask::default(), |mask, role| {
                mask.union(role.mask())
            })
    }
}

fn append_strength_recruits<'a>(
    recruits: &mut Vec<UnitId>,
    matching: impl Iterator<Item = &'a LandRecruit>,
    mut strength: i64,
    minimum_qualifying_score: i64,
) {
    if strength >= minimum_qualifying_score {
        return;
    }

    let mut matching: Vec<_> = matching.collect();
    matching.sort_by_key(|candidate| candidate.rally_distance);
    for candidate in matching {
        recruits.push(candidate.unit);
        strength += i64::from(candidate.combat_score);
        if strength >= minimum_qualifying_score {
            break;
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct NavalTeamCounts {
    has_non_naval_member: bool,
    has_civilian_leader: bool,
}

impl NavalTeamCounts {
    const INITIAL_RECRUITMENT_RANGE: u32 = 10;

    pub(crate) fn from_roles(members: impl IntoIterator<Item = LandRoleMask>) -> Self {
        let mut team = Self::default();
        for roles in members {
            team.add_member(roles);
        }
        team
    }

    pub(crate) fn add_member(&mut self, roles: LandRoleMask) {
        self.has_non_naval_member |= !roles.contains(LandRole::Naval);
        self.has_civilian_leader |= roles.contains(LandRole::CivilianLeader);
    }

    pub(crate) fn meets_minimum(&self) -> bool {
        !self.has_non_naval_member
    }

    pub(crate) fn is_ready(&self, team_score: i64) -> bool {
        self.meets_minimum() && team_score >= 0
    }

    pub(crate) fn full_strength_score(
        target_strength: i32,
        owner_trained_melee: i32,
        enemy_trained_melee: i32,
    ) -> i64 {
        i64::from(target_strength) + 2 * i64::from(owner_trained_melee.min(enemy_trained_melee))
    }

    pub(crate) fn is_full_strength(
        &self,
        team_score: i64,
        target_strength: i32,
        owner_trained_melee: i32,
        enemy_trained_melee: i32,
    ) -> bool {
        self.meets_minimum()
            && team_score
                >= Self::full_strength_score(
                    target_strength,
                    owner_trained_melee,
                    enemy_trained_melee,
                )
    }

    /// `team_score` uses the uninjured scores of the current members. Initial
    /// recruitment uses the target's strength as `minimum_qualifying_score`.
    pub(crate) fn select_recruits(
        &self,
        candidates: &[LandRecruit],
        team_score: i64,
        minimum_qualifying_score: i64,
        initial_recruitment: bool,
    ) -> Vec<UnitId> {
        let matching = candidates.iter().filter(|candidate| {
            candidate.roles.contains(LandRole::Naval)
                && !(self.has_civilian_leader && candidate.roles.contains(LandRole::CivilianLeader))
                && (!initial_recruitment
                    || candidate.rally_distance <= Self::INITIAL_RECRUITMENT_RANGE)
        });
        let mut recruits = Vec::new();
        append_strength_recruits(
            &mut recruits,
            matching,
            team_score,
            minimum_qualifying_score,
        );
        recruits
    }
}

#[cfg(test)]
mod tests {
    use super::{LandRole::*, *};

    #[test]
    fn overlapping_tags_count_toward_each_minimum() {
        let melee = Melee.mask().union(Combat.mask());
        let ranged = Ranged.mask().union(Combat.mask());
        let mut counts = LandTeamCounts::from_roles([melee, ranged, ranged, ranged]);

        assert_eq!(counts.count(Melee), 1);
        assert_eq!(counts.count(Combat), 4);
        assert_eq!(counts.count(Ranged), 3);
        assert_eq!(counts.deficits(), melee);
        assert!(!counts.meets_minimum());

        counts.add_member(ranged);
        assert_eq!(counts.deficits(), Melee.mask());

        counts.add_member(melee);
        assert!(counts.meets_minimum());
    }

    #[test]
    fn caps_and_deficits_are_independent() {
        let supported = Melee
            .mask()
            .union(Combat.mask())
            .union(Ranged.mask())
            .union(Siege.mask())
            .union(CivilianLeader.mask());
        assert_eq!(LandTeamCounts::default().open_roles(), supported);

        let siege_and_ranged = Siege.mask().union(Ranged.mask()).union(Combat.mask());
        let mut counts = LandTeamCounts::from_roles([siege_and_ranged; 2]);
        assert_eq!(counts.open_roles(), supported);

        counts.add_member(siege_and_ranged);
        counts.add_member(CivilianLeader.mask());
        assert_eq!(counts.open_roles(), Melee.mask().union(Combat.mask()));

        for _ in 3..16 {
            counts.add_member(Combat.mask());
        }
        assert_eq!(counts.open_roles(), Melee.mask());
        assert_eq!(counts.deficits(), Melee.mask());
    }

    fn recruit(unit: u32, roles: LandRoleMask, combat_score: i32, distance: u32) -> LandRecruit {
        LandRecruit {
            unit: UnitId(unit),
            roles,
            combat_score,
            rally_distance: distance,
        }
    }

    #[test]
    fn minimum_pass_uses_the_starting_roster_for_each_requirement() {
        let melee = Melee.mask().union(Combat.mask());
        let ranged = Ranged.mask().union(Combat.mask());
        let counts = LandTeamCounts::from_roles([melee, ranged, Combat.mask()]);
        let first = recruit(10, melee, 20, 2);
        let tied = recruit(1, melee, 70, 2);
        let farther = recruit(2, melee, 90, 4);
        let candidates = [farther, first, tied];

        assert_eq!(counts.minimum_recruits(&candidates), [first, tied, first]);
        assert_eq!(
            counts.minimum_recruits(&candidates[..2]),
            [farther, first, first]
        );
    }

    #[test]
    fn saturated_overlapping_tags_block_recruits_for_unmet_roles() {
        let ranged = Ranged.mask().union(Combat.mask());
        let counts = LandTeamCounts::from_roles([ranged; 3]);
        let capped = recruit(1, ranged.union(Melee.mask()), 90, 0);
        let naval = recruit(2, Combat.mask().union(Naval.mask()), 50, 1);
        let allowed = recruit(3, Combat.mask().union(Melee.mask()), 20, 3);

        assert_eq!(
            counts.minimum_recruits(&[capped, naval, allowed]),
            [allowed, allowed]
        );
    }

    #[test]
    fn planning_counts_overlapping_selections_before_assignment_deduplicates() {
        let melee = Melee.mask().union(Combat.mask());
        let mut counts = LandTeamCounts::from_roles([melee, Combat.mask(), Combat.mask()]);
        let shared = recruit(4, melee, 20, 1);
        let extra = recruit(5, Combat.mask(), 20, 2);
        let candidate = recruit(6, Combat.mask(), 40, 3);

        assert_eq!(
            counts.select_recruits(&[shared, extra, candidate], 40, 100),
            [shared.unit, extra.unit]
        );
        counts.add_member(shared.roles);
        counts.add_member(extra.roles);
        assert!(!counts.is_ready(80, 100));
        assert!(counts.is_ready(100, 100));
    }

    #[test]
    fn strength_pass_uses_the_starting_caps_and_prefers_units_near_the_rally() {
        let melee = Melee.mask().union(Combat.mask());
        let ranged = Ranged.mask().union(Combat.mask());
        let counts = LandTeamCounts::from_roles([melee, melee, ranged, ranged]);
        let minimum = recruit(7, ranged, 20, 1);
        let first_strength = recruit(8, ranged, 40, 2);
        let second_strength = recruit(3, ranged, 60, 2);
        let strong_but_farther = recruit(4, ranged, 90, 3);
        let no_matching_requirement = recruit(0, LandRoleMask::default(), 90, 0);
        let candidates = [
            first_strength,
            strong_but_farther,
            minimum,
            second_strength,
            no_matching_requirement,
        ];

        assert_eq!(
            counts.select_recruits(&candidates, 80, 180),
            [minimum.unit, first_strength.unit, second_strength.unit]
        );
    }

    #[test]
    fn readiness_requires_role_minima_and_the_attack_plans_have_distinct_strength_thresholds() {
        let attack = LandStrengthRequirement::AttackEnemyCity.required_score(43, 21, 21);
        let wartime = LandStrengthRequirement::WartimeAttackEnemyCity.required_score(43, 25, 21);
        let full = LandStrengthRequirement::FullStrength.required_score(43, 21, 27);
        assert_eq!(attack, 74);
        assert_eq!(wartime, 53);
        assert_eq!(full, 106);
        let melee = Melee.mask().union(Combat.mask());
        let mut counts = LandTeamCounts::from_roles([melee, melee, Combat.mask(), Combat.mask()]);
        assert!(!counts.is_ready(100, wartime));
        counts.add_member(Combat.mask());
        assert!(counts.is_ready(60, wartime));
        assert!(!counts.is_ready(60, attack));
        assert!(!counts.is_ready(105, full));
        assert!(counts.is_ready(106, full));
    }

    #[test]
    fn planning_power_uses_the_greater_runtime_strength_and_readiness_accounts_for_wounds() {
        assert_eq!(recruit_combat_score(25, 15), 25);
        assert_eq!(recruit_combat_score(23, 25), 25);
        assert_eq!(member_combat_score(23, 25, 19), 24);
        assert_eq!(member_combat_score(23, 25, 20), 23);
        assert_eq!(member_combat_score(23, 25, 99), 16);
    }

    #[test]
    fn empty_naval_team_is_ready_and_full_strength_uses_the_lesser_melee_score() {
        let empty = NavalTeamCounts::default();
        assert!(empty.meets_minimum());
        assert!(empty.is_ready(0));
        assert!(!empty.is_ready(-1));
        assert!(!empty.is_full_strength(0, 43, 21, 27));

        let counts = NavalTeamCounts::from_roles([Naval.mask()]);
        assert!(counts.is_ready(0));
        assert!(!counts.is_full_strength(84, 43, 21, 27));
        assert!(counts.is_full_strength(85, 43, 21, 27));
        assert!(counts.is_full_strength(85, 43, 27, 21));
    }

    #[test]
    fn empty_naval_team_can_recruit_to_target_strength_during_initial_recruitment() {
        let counts = NavalTeamCounts::default();
        let target_strength = 45;
        let near = recruit(1, Naval.mask(), 20, 2);
        let at_initial_limit = recruit(2, Naval.mask(), 20, 10);
        let outside_initial_limit = recruit(3, Naval.mask(), 40, 11);
        let candidates = [at_initial_limit, outside_initial_limit, near];

        assert!(counts.is_ready(0));
        assert_eq!(
            counts.select_recruits(&candidates, 0, target_strength, true),
            [near.unit, at_initial_limit.unit]
        );
        assert_eq!(
            counts.select_recruits(&candidates, 0, target_strength, false),
            [near.unit, at_initial_limit.unit, outside_initial_limit.unit]
        );
        assert_eq!(
            counts.select_recruits(&candidates, 25, target_strength, true),
            [near.unit]
        );
        assert!(
            counts
                .select_recruits(&candidates, 45, target_strength, true)
                .is_empty()
        );
    }

    #[test]
    fn every_naval_team_member_requires_the_naval_role() {
        let naval_melee = Naval.mask().union(Melee.mask());
        let naval_ranged = Naval.mask().union(Ranged.mask());
        let additional_roles = Air
            .mask()
            .union(Civilian.mask())
            .union(Siege.mask())
            .union(Combat.mask());
        let embarked_melee = recruit(1, Combat.mask().union(Melee.mask()), 100, 0);
        let melee_ships = [
            recruit(2, naval_melee, 15, 1),
            recruit(3, naval_melee, 15, 2),
        ];
        let ranged_ship = recruit(4, naval_ranged.union(additional_roles), 15, 3);
        let candidates = [embarked_melee, melee_ships[0], ranged_ship, melee_ships[1]];

        assert_eq!(
            NavalTeamCounts::default().select_recruits(&candidates, 0, 45, true),
            [melee_ships[0].unit, melee_ships[1].unit, ranged_ship.unit]
        );
        let counts = NavalTeamCounts::from_roles([naval_melee, naval_ranged]);
        assert!(counts.is_ready(30));
        let invalid = NavalTeamCounts::from_roles([naval_melee, embarked_melee.roles]);
        assert!(!invalid.is_ready(115));
        assert!(!invalid.is_full_strength(115, 43, 21, 27));
    }

    #[test]
    fn naval_recruitment_uses_pre_batch_admiral_cap_and_stable_rally_order() {
        let admiral = Naval.mask().union(CivilianLeader.mask());
        let first = recruit(5, admiral, 0, 1);
        let tied = recruit(4, admiral, 0, 1);
        let ship = recruit(3, Naval.mask(), 20, 2);
        let stronger_but_farther = recruit(2, Naval.mask(), 60, 3);
        let candidates = [stronger_but_farther, first, ship, tied];

        assert_eq!(
            NavalTeamCounts::default().select_recruits(&candidates, 0, 20, true),
            [first.unit, tied.unit, ship.unit]
        );
        let counts = NavalTeamCounts::from_roles([admiral]);
        assert_eq!(
            counts.select_recruits(&candidates, 0, 20, true),
            [ship.unit]
        );
    }
}
