//! Public-reference armed-emergency goals and persistent gameplay rewards.
//! These types are deliberately separate from scored competition medals.
use crate::ids::{CityId, PlayerId};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArmedKind {
    Military,
    CityState,
    Betrayal,
    Nuclear,
}
impl ArmedKind {
    pub fn standard_turns(self) -> u32 {
        match self {
            Self::Military | Self::CityState => 30,
            Self::Betrayal | Self::Nuclear => 60,
        }
    }
    pub fn active_member_strength(self) -> i32 {
        match self {
            Self::Military | Self::Nuclear => 2,
            _ => 0,
        }
    }
    pub fn active_target_strength(self) -> i32 {
        if self == Self::Betrayal { -3 } else { 0 }
    }
    pub fn active_movement(self) -> i32 {
        if self == Self::CityState { 0 } else { 1 }
    }
    pub fn active_city_loyalty(self) -> i32 {
        if self == Self::Betrayal { 0 } else { 20 }
    }
}
/// Closed immutable result. Eligibility and contribution are frozen at finish;
/// reward queries never infer membership from current diplomatic relationships.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArmedResult {
    pub kind: ArmedKind,
    pub target: PlayerId,
    pub city: CityId,
    pub restored_owner: PlayerId,
    pub members: BTreeSet<PlayerId>,
    pub contributors: BTreeSet<PlayerId>,
    pub members_won: bool,
}
impl ArmedResult {
    pub fn strength_delta(&self, attacker: PlayerId, defender: PlayerId) -> i32 {
        if self.members_won
            && matches!(self.kind, ArmedKind::Nuclear | ArmedKind::Betrayal)
            && attacker == self.target
            && self.contributors.contains(&defender)
        {
            -3
        } else {
            0
        }
    }
    pub fn target_city_strike(&self, attacker: PlayerId, defender: PlayerId) -> i32 {
        if !self.members_won
            && self.kind == ArmedKind::Military
            && attacker == self.target
            && self.members.contains(&defender)
        {
            2
        } else {
            0
        }
    }
    pub fn healing(&self, actor: PlayerId, territory_owner: PlayerId) -> i32 {
        if self.members_won
            && self.kind == ArmedKind::Military
            && self.contributors.contains(&actor)
            && territory_owner == self.target
        {
            5
        } else {
            0
        }
    }
    pub fn member_envoy_income(&self, actor: PlayerId, city_state: PlayerId, envoys: u32) -> i32 {
        if self.members_won
            && self.kind == ArmedKind::CityState
            && self.contributors.contains(&actor)
            && city_state == self.restored_owner
        {
            i32::try_from(envoys)
                .unwrap_or(i32::MAX)
                .saturating_mul(100)
        } else {
            0
        }
    }
    pub fn target_city_state_trade_gold(&self, actor: PlayerId, destination: CityId) -> i32 {
        if !self.members_won
            && self.kind == ArmedKind::CityState
            && actor == self.target
            && destination == self.city
        {
            200
        } else {
            0
        }
    }
    pub fn member_loyalty_pressure_delta(&self, actor: PlayerId) -> i32 {
        if !self.members_won && self.kind == ArmedKind::Nuclear && self.members.contains(&actor) {
            -1
        } else {
            0
        }
    }
    /// The public source establishes reduced weariness but not its magnitude.
    /// This simulator's explicit independent policy is a fifty percent reduction.
    pub fn war_weariness_percent(&self, actor: PlayerId, opponent: PlayerId) -> i32 {
        if !self.members_won
            && self.kind == ArmedKind::Betrayal
            && actor == self.target
            && self.members.contains(&opponent)
        {
            -50
        } else {
            0
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn result(kind: ArmedKind, won: bool) -> ArmedResult {
        ArmedResult {
            kind,
            target: PlayerId(0),
            city: CityId(0),
            restored_owner: PlayerId(2),
            members: [PlayerId(1), PlayerId(3)].into_iter().collect(),
            contributors: [PlayerId(1)].into_iter().collect(),
            members_won: won,
        }
    }
    #[test]
    fn permanent_rewards_require_the_correct_emergency_side_and_contribution() {
        let military = result(ArmedKind::Military, true);
        assert_eq!(military.healing(PlayerId(1), PlayerId(0)), 5);
        assert_eq!(military.healing(PlayerId(3), PlayerId(0)), 0);
        let nuclear = result(ArmedKind::Nuclear, true);
        assert_eq!(nuclear.strength_delta(PlayerId(0), PlayerId(1)), -3);
        assert_eq!(nuclear.strength_delta(PlayerId(1), PlayerId(0)), 0);
        let citystate = result(ArmedKind::CityState, true);
        assert_eq!(
            citystate.member_envoy_income(PlayerId(1), PlayerId(2), 3),
            300
        );
        assert_eq!(
            citystate.member_envoy_income(PlayerId(1), PlayerId(4), 3),
            0
        );
    }
}
