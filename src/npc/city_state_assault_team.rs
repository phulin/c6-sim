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
    ) -> Vec<UnitId> {
        let matching = candidates.iter().filter(|candidate| {
            candidate.roles.contains(LandRole::Naval)
                && !(self.has_civilian_leader && candidate.roles.contains(LandRole::CivilianLeader))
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

    fn recruit(unit: u32, roles: LandRoleMask, combat_score: i32, distance: u32) -> LandRecruit {
        LandRecruit {
            unit: UnitId(unit),
            roles,
            combat_score,
            rally_distance: distance,
        }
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
        let farther = recruit(2, Naval.mask(), 20, 10);
        let farthest = recruit(3, Naval.mask(), 40, 11);
        let candidates = [farther, farthest, near];

        assert!(counts.is_ready(0));
        assert_eq!(
            counts.select_recruits(&candidates, 0, target_strength),
            [near.unit, farther.unit, farthest.unit]
        );
        assert_eq!(
            counts.select_recruits(&candidates, 25, target_strength),
            [near.unit]
        );
        assert!(
            counts
                .select_recruits(&candidates, 45, target_strength)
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
            NavalTeamCounts::default().select_recruits(&candidates, 0, 45),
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
            NavalTeamCounts::default().select_recruits(&candidates, 0, 20),
            [first.unit, tied.unit, ship.unit]
        );
        let counts = NavalTeamCounts::from_roles([admiral]);
        assert_eq!(counts.select_recruits(&candidates, 0, 20), [ship.unit]);
    }
}
