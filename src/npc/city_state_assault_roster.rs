//! Live unit inputs for a City Assault team.

use super::{
    BARBARIAN_HORSEMAN,
    city_state_assault_team::{
        LandRecruit, LandRole, LandRoleMask, member_combat_score, recruit_combat_score,
    },
};
use crate::{
    content::STOCK_RULESET_ID,
    ids::{PlayerId, PlotId, UnitId},
    model::{Game, Unit, UnitKind},
    rules::{Ruleset, UnitClass, UnitDef},
};

fn roles(kind: &UnitKind, class: UnitClass) -> LandRoleMask {
    use LandRole::*;
    match (kind.as_str(), class) {
        (BARBARIAN_HORSEMAN, _) => Combat.mask(),
        ("great_general", _) => CivilianLeader.mask(),
        ("great_admiral", _) => CivilianLeader.mask().union(Naval.mask()),
        ("military_engineer", _) => Civilian.mask(),
        ("archaeologist" | "rock_band", _) => LandRoleMask::default(),
        (
            _,
            UnitClass::Melee
            | UnitClass::AntiCavalry
            | UnitClass::LightCavalry
            | UnitClass::HeavyCavalry,
        ) => Combat.mask().union(Melee.mask()),
        (_, UnitClass::Ranged) => Combat.mask().union(Ranged.mask()),
        (_, UnitClass::Siege) => Combat.mask().union(Ranged.mask()).union(Siege.mask()),
        (_, UnitClass::GiantDeathRobot) => Combat.mask().union(Melee.mask()).union(Ranged.mask()),
        ("skirmisher" | "ranger" | "spec_ops" | "warakaq", UnitClass::Recon) => Ranged.mask(),
        (_, UnitClass::NavalMelee) => Combat.mask().union(Melee.mask()).union(Naval.mask()),
        (_, UnitClass::NavalRanged | UnitClass::NavalRaider) => {
            Combat.mask().union(Ranged.mask()).union(Naval.mask())
        }
        (_, UnitClass::NavalCarrier) => Combat.mask().union(Naval.mask()),
        (_, UnitClass::AirFighter) => Combat.mask().union(Air.mask()),
        (_, UnitClass::AirBomber) => Combat.mask(),
        (_, UnitClass::Civilian) => Civilian.mask(),
        (_, UnitClass::Recon | UnitClass::Religious | UnitClass::Support) => {
            LandRoleMask::default()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AssaultUnit {
    pub(crate) unit: UnitId,
    pub(crate) roles: LandRoleMask,
    pub(crate) rally_distance: u32,
    combat: i32,
    ranged_combat: i32,
    wounds: u32,
}

impl AssaultUnit {
    pub(crate) fn recruit(self) -> LandRecruit {
        LandRecruit {
            unit: self.unit,
            roles: self.roles,
            combat_score: self.recruitment_score(),
            rally_distance: self.rally_distance,
        }
    }

    pub(crate) fn recruitment_score(self) -> i32 {
        recruit_combat_score(self.combat, self.ranged_combat)
    }

    pub(crate) fn readiness_score(self) -> i32 {
        member_combat_score(self.combat, self.ranged_combat, self.wounds)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct MissingStockUnitId(pub(crate) UnitId);

/// The controller supplies assignment, processed and obsolescence eligibility.
/// Team membership uses UnitIds, which excludes standalone Great People.
pub(crate) struct AssaultRoster<'a> {
    rules: &'a Ruleset,
    game: &'a Game,
    owner: PlayerId,
    rally: PlotId,
}

impl<'a> AssaultRoster<'a> {
    pub(crate) fn new(
        rules: &'a Ruleset,
        game: &'a Game,
        owner: PlayerId,
        rally: PlotId,
    ) -> Option<Self> {
        (rules.id == STOCK_RULESET_ID
            && game.players.get(owner).is_some_and(|player| player.alive)
            && game.board.get(rally).is_some())
        .then_some(Self {
            rules,
            game,
            owner,
            rally,
        })
    }

    pub(crate) fn member(&self, id: UnitId) -> Option<AssaultUnit> {
        let (unit, definition) = self.live_unit(id)?;
        self.facts(id, unit, definition)
    }

    pub(crate) fn free_recruits(
        &self,
        eligible: impl FnMut(UnitId, &Unit, &UnitDef) -> bool,
    ) -> Vec<LandRecruit> {
        self.eligible_units(eligible)
            .map(AssaultUnit::recruit)
            .collect()
    }

    pub(crate) fn transfer_recruits(
        &self,
        eligible: impl FnMut(UnitId, &Unit, &UnitDef) -> bool,
    ) -> Result<Vec<LandRecruit>, MissingStockUnitId> {
        self.in_stock_id_order(self.eligible_units(eligible).map(AssaultUnit::recruit))
    }

    pub(crate) fn in_stock_id_order(
        &self,
        recruits: impl IntoIterator<Item = LandRecruit>,
    ) -> Result<Vec<LandRecruit>, MissingStockUnitId> {
        let mut ordered = Vec::new();
        for recruit in recruits {
            let stock_id = self
                .game
                .units
                .stock_owner_unit_id(recruit.unit)
                .ok_or(MissingStockUnitId(recruit.unit))?;
            ordered.push((stock_id.raw(), recruit));
        }
        ordered.sort_unstable_by_key(|&(stock_id, _)| stock_id);
        Ok(ordered.into_iter().map(|(_, recruit)| recruit).collect())
    }

    fn eligible_units(
        &self,
        mut eligible: impl FnMut(UnitId, &Unit, &UnitDef) -> bool,
    ) -> impl Iterator<Item = AssaultUnit> {
        self.game
            .units
            .ids_for_owner_in_slot_order(self.owner)
            .filter_map(move |id| {
                let (unit, definition) = self.live_unit(id)?;
                if !eligible(id, unit, definition) {
                    return None;
                }
                self.facts(id, unit, definition)
            })
    }

    fn live_unit(&self, id: UnitId) -> Option<(&Unit, &UnitDef)> {
        let unit = self.game.units.get(id)?;
        if unit.owner != self.owner
            || unit.hp <= 0
            || self.game.board.get(unit.plot).is_none()
            || self
                .game
                .units
                .detached_owner_units()
                .is_some_and(|detached| detached.contains(&id))
        {
            return None;
        }
        Some((unit, self.rules.units.get_kind(&unit.kind)?))
    }

    fn facts(&self, id: UnitId, unit: &Unit, definition: &UnitDef) -> Option<AssaultUnit> {
        let rally_distance = self.game.board.distance(self.rally, unit.plot)?;
        let strengths =
            crate::tactics::stock_raw_combat_strengths(self.rules, self.game, id, unit, definition);
        Some(AssaultUnit {
            unit: id,
            roles: roles(&unit.kind, definition.class),
            rally_distance,
            combat: strengths.melee,
            ranged_combat: strengths.ranged,
            wounds: (100 - unit.hp).max(0) as u32,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{LandRole::*, *};
    use crate::{
        model::{UnitStore, UnplacedUnit},
        setup::{GameConfig, new_game},
    };

    const OWNER: PlayerId = PlayerId(0);
    const OTHER: PlayerId = PlayerId(1);
    const RALLY: PlotId = PlotId(0);

    fn game(rules: &Ruleset, units: UnitStore) -> Game {
        let mut game = new_game(
            rules,
            GameConfig {
                major_players: 2,
                city_states: 0,
                barbarians: false,
                ..GameConfig::default()
            },
        )
        .unwrap();
        game.units = units;
        game.units.bind_types(rules);
        game
    }

    fn place(game: &mut Game, kind: &str, owner: PlayerId, plot: PlotId) -> UnitId {
        game.units.insert(Unit {
            kind: kind.into(),
            owner,
            plot,
            hp: 100,
            ..Unit::default()
        })
    }

    #[test]
    fn roles_follow_installed_kind_and_class() {
        let rules = Ruleset::stock();
        let mut game = game(&rules, UnitStore::new_stock());
        for (kinds, expected) in [
            (
                &[
                    "warrior",
                    "spearman",
                    "horseman",
                    "heavy_chariot",
                    "warrior_monk",
                ][..],
                &[Melee, Combat][..],
            ),
            (&["barbarian_horseman", "bomber", "jet_bomber"], &[Combat]),
            (&["archer"], &[Combat, Ranged]),
            (&["catapult"], &[Combat, Ranged, Siege]),
            (&["giant_death_robot"], &[Combat, Melee, Ranged]),
            (&["skirmisher", "ranger", "spec_ops", "warakaq"], &[Ranged]),
            (&["galley"], &[Combat, Melee, Naval]),
            (&["quadrireme", "privateer"], &[Combat, Ranged, Naval]),
            (&["aircraft_carrier"], &[Combat, Naval]),
            (&["biplane", "fighter", "jet_fighter"], &[Combat, Air]),
            (
                &[
                    "great_prophet",
                    "settler",
                    "builder",
                    "trader",
                    "naturalist",
                    "spy",
                    "military_engineer",
                ],
                &[Civilian],
            ),
            (
                &[
                    "scout",
                    "archaeologist",
                    "rock_band",
                    "apostle",
                    "missionary",
                    "battering_ram",
                ],
                &[],
            ),
        ] {
            let expected = expected.iter().fold(LandRoleMask::default(), |mask, role| {
                mask.union(role.mask())
            });
            for kind in kinds {
                let id = place(&mut game, kind, OWNER, RALLY);
                let roster = AssaultRoster::new(&rules, &game, OWNER, RALLY).unwrap();
                assert_eq!(roster.member(id).unwrap().roles, expected, "{kind}");
            }
        }
        assert_eq!(
            roles(&"great_general".into(), UnitClass::Civilian),
            CivilianLeader.mask()
        );
        assert_eq!(
            roles(&"great_admiral".into(), UnitClass::Civilian),
            CivilianLeader.mask().union(Naval.mask())
        );
    }

    #[test]
    fn pools_use_owner_slot_order_and_unsigned_full_stock_id_order() {
        let rules = Ruleset::stock();
        let mut game = game(&rules, UnitStore::new_stock());
        let foreign_older = place(&mut game, "warrior", OTHER, RALLY);
        let recycled = place(&mut game, "warrior", OWNER, RALLY);
        let earlier = place(&mut game, "warrior", OWNER, RALLY);
        game.units.remove(recycled).unwrap();
        // Advance the owner generation across the sign bit with one reusable slot.
        for _ in 2..0x7fff {
            let filler = place(&mut game, "warrior", OWNER, RALLY);
            game.units.remove(filler).unwrap();
        }
        let later = place(&mut game, "warrior", OWNER, RALLY);
        game.units
            .transfer_owner(foreign_older, OWNER, None)
            .unwrap();
        assert_eq!(
            game.units.stock_owner_unit_id(later).unwrap().raw(),
            0x8000_0000
        );
        assert!(foreign_older < earlier && earlier < later);

        let roster = AssaultRoster::new(&rules, &game, OWNER, RALLY).unwrap();
        let ids = |recruits: Vec<LandRecruit>| {
            recruits
                .into_iter()
                .map(|recruit| recruit.unit)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            ids(roster.free_recruits(|_, _, _| true)),
            [later, earlier, foreign_older]
        );
        assert_eq!(
            ids(roster.transfer_recruits(|_, _, _| true).unwrap()),
            [earlier, later, foreign_older]
        );
        assert_eq!(
            ids(roster.free_recruits(|id, _, _| id != earlier)),
            [later, foreign_older]
        );
        assert_eq!(
            ids(roster.transfer_recruits(|id, _, _| id != later).unwrap()),
            [earlier, foreign_older]
        );
    }

    #[test]
    fn checked_recruits_exclude_nonresident_units_and_obey_supplied_eligibility() {
        let mut rules = Ruleset::stock();
        rules.units.get_mut("warrior").unwrap().obsolete_civic =
            Some("political_philosophy".into());
        let mut game = game(&rules, UnitStore::new_stock());
        game.players
            .get_mut(OWNER)
            .unwrap()
            .civics
            .insert("political_philosophy".into());
        let obsolete = place(&mut game, "warrior", OWNER, RALLY);
        let available = place(&mut game, "archer", OWNER, RALLY);
        let detached = place(&mut game, "spy", OWNER, RALLY);
        game.units.detach_owner_slot(detached, None);
        let dead = place(&mut game, "warrior", OWNER, RALLY);
        game.units.get_mut(dead).unwrap().hp = 0;
        let invalid_plot = place(&mut game, "warrior", OWNER, PlotId(u32::MAX));
        let missing_kind = place(&mut game, "uninstalled", OWNER, RALLY);
        let foreign = place(&mut game, "warrior", OTHER, RALLY);
        let unplaced = game.units.insert_unplaced(UnplacedUnit {
            owner: OWNER,
            kind: "warrior".into(),
            ..UnplacedUnit::default()
        });

        let roster = AssaultRoster::new(&rules, &game, OWNER, RALLY).unwrap();
        for id in [
            detached,
            dead,
            invalid_plot,
            missing_kind,
            foreign,
            unplaced,
        ] {
            assert_eq!(roster.member(id), None);
        }
        assert!(AssaultRoster::new(&rules, &game, OWNER, PlotId(u32::MAX)).is_none());
        let valid = roster.free_recruits(|_, _, _| true);
        assert_eq!(
            valid.iter().map(|recruit| recruit.unit).collect::<Vec<_>>(),
            [obsolete, available]
        );
        let owner = game.players.get(OWNER).unwrap();
        let eligible = |_, _: &Unit, definition: &UnitDef| {
            !crate::unit_economy::hard_obsolete(owner, definition)
        };
        assert_eq!(roster.free_recruits(eligible), [valid[1]]);
        assert_eq!(roster.transfer_recruits(eligible).unwrap(), [valid[1]]);
    }

    #[test]
    fn legacy_transfer_order_is_only_required_for_eligible_unordered_units() {
        let rules = Ruleset::stock();
        let mut game = game(&rules, UnitStore::new());
        let eligible = place(&mut game, "warrior", OWNER, RALLY);
        let roster = AssaultRoster::new(&rules, &game, OWNER, RALLY).unwrap();

        assert_eq!(roster.free_recruits(|_, _, _| true)[0].unit, eligible);
        assert_eq!(
            roster.transfer_recruits(|_, _, _| true),
            Err(MissingStockUnitId(eligible))
        );
        assert!(
            roster
                .transfer_recruits(|_, _, _| false)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn instance_strength_keeps_roles_and_applies_wounds_only_to_readiness() {
        let rules = Ruleset::stock();
        let mut game = game(&rules, UnitStore::new_stock());
        let archer = place(&mut game, "archer", OWNER, PlotId(1));
        let catapult = place(&mut game, "catapult", OWNER, RALLY);
        let warrior = place(&mut game, "warrior", OWNER, RALLY);
        let original_roles = AssaultRoster::new(&rules, &game, OWNER, RALLY)
            .unwrap()
            .member(warrior)
            .unwrap()
            .roles;
        crate::tactics::set_formation(&rules, &mut game, archer, 2);
        let wounded = game.units.get_mut(archer).unwrap();
        wounded.hp = 69;
        wounded.promotions.insert("volley".into());
        game.units.get_mut(warrior).unwrap().embarked = true;

        let roster = AssaultRoster::new(&rules, &game, OWNER, RALLY).unwrap();
        let archer = roster.member(archer).unwrap();
        assert_eq!(archer.roles, Combat.mask().union(Ranged.mask()));
        assert_eq!(archer.rally_distance, 1);
        assert_eq!(
            archer.recruit().combat_score,
            rules.units["archer"].ranged + 10
        );
        assert_eq!(archer.readiness_score(), archer.recruit().combat_score - 3);

        let catapult = roster.member(catapult).unwrap();
        assert!(rules.units["catapult"].bombard > rules.units["catapult"].melee);
        assert_eq!(
            catapult.recruit().combat_score,
            rules.units["catapult"].melee
        );

        let warrior = roster.member(warrior).unwrap();
        assert_eq!(warrior.roles, original_roles);
        assert_eq!(warrior.recruit().combat_score, 10);
    }
}
