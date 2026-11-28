//! Explicit external fixture choices. Neutral fillers isolate other mechanics from card perks.
use c6_sim::model::GovernmentKind;
use c6_sim::research::membership::CivicId;
use c6_sim::{
    Command, Simulator,
    ids::PlayerId,
    model::PolicyKind,
    ordinary_content,
    rules::{PolicyDef, PolicySlot},
};

pub fn repair(s: &mut Simulator, actor: PlayerId) {
    if !ordinary_content::policy_loadout(&s.rules, &s.game, actor)
        .unwrap()
        .repair_required
    {
        return;
    }
    let keys: Vec<_> = s
        .game
        .players
        .get(actor)
        .unwrap()
        .policies
        .iter()
        .filter(|&key| ordinary_content::policy_allowed(&s.rules, &s.game, actor, key).is_ok())
        .collect();
    select(s, actor, &keys);
}
pub fn select(s: &mut Simulator, actor: PlayerId, requested: &[PolicyKind]) {
    const MARKERS: [CivicId; 8] = [
        CivicId::MilitaryTradition,
        CivicId::NavalTradition,
        CivicId::MilitaryTraining,
        CivicId::Mercenaries,
        CivicId::RecordedHistory,
        CivicId::Theology,
        CivicId::DramaAndPoetry,
        CivicId::DivineRight,
    ];
    let marker = MARKERS[actor.0 as usize];
    std::sync::Arc::make_mut(&mut s.rules)
        .civics
        .entry(marker.into())
        .or_insert_with(|| c6_sim::rules::ResearchDef {
            cost: 1,
            ..Default::default()
        });
    s.game.players.get_mut(actor).unwrap().civics.insert(marker);
    let slots = ordinary_content::policy_slots(&s.rules, &s.game, actor).unwrap();
    let kinds = [
        PolicySlot::Military,
        PolicySlot::Economic,
        PolicySlot::Diplomatic,
        PolicySlot::Wildcard,
    ];
    let mut counts = [0u32; 4];
    let mut target = requested.to_vec();
    for key in requested {
        let i = kinds
            .iter()
            .position(|slot| *slot == s.rules.policies[*key].slot)
            .unwrap();
        counts[i] += 1;
    }
    let wildcard_used = counts[3]
        + (0..3)
            .map(|i| counts[i].saturating_sub(slots[i]))
            .sum::<u32>();
    use PolicyKind::*;
    // These fixed identities are reserved for neutral fixture definitions. Roles
    // are disjoint so changing one slot's capacity leaves other fillers intact.
    let fillers: [&[PolicyKind]; 4] = [
        &[
            AfterActionReports,
            DrillManuals,
            GrandArmee,
            Limitanei,
            MilitaryResearch,
            SecondStrikeCapability,
            StrategicAirForce,
            ThirdAlternative,
        ],
        &[
            Collectivization,
            HeritageTourism,
            Ilkum,
            MandalaState,
            PopularFront,
            PraetorianGuard,
            SatelliteBroadcasts,
            TradeConfederation,
        ],
        &[
            Containment,
            CultureIndustry,
            Decentralization,
            DespoticPaternalism,
            DisinformationCampaign,
            FreeEnquiry,
            Praetorium,
            Sakdina,
        ],
        &[
            FutureCounterCulture,
            FutureCounterDiplomatic,
            FutureVictoryCulture,
            FutureVictoryDiplomatic,
            LiteraryTradition,
            Navigation,
            Symphonies,
            TravelingMerchants,
        ],
    ];
    for (i, pool) in fillers.into_iter().enumerate() {
        let used = if i == 3 { wildcard_used } else { counts[i] };
        let mut remaining = slots[i].saturating_sub(used);
        for &key in pool {
            if remaining == 0 {
                break;
            }
            let selected_elsewhere = s
                .game
                .players
                .iter()
                .any(|(id, player)| id != actor && player.policies.contains(key));
            if requested.contains(&key) || selected_elsewhere {
                continue;
            }
            let catalog = &mut std::sync::Arc::make_mut(&mut s.rules).policies;
            if let Some(civic) = catalog.get(key).and_then(|card| card.requirements.civic)
                && MARKERS.contains(&civic)
                && civic != marker
            {
                continue;
            }
            catalog.insert(
                key,
                PolicyDef {
                    slot: kinds[i],
                    requirements: c6_sim::rules::Requirements {
                        civic: Some(marker),
                        ..Default::default()
                    },
                    ..Default::default()
                },
            );
            target.push(key);
            remaining -= 1;
        }
        assert_eq!(
            remaining, 0,
            "neutral policy fixture exhausted its stock identities"
        );
    }
    if target
        .iter()
        .copied()
        .collect::<c6_sim::model::InstalledPolicies>()
        != s.game.players.get(actor).unwrap().policies
        || ordinary_content::policy_loadout(&s.rules, &s.game, actor)
            .is_ok_and(|loadout| loadout.repair_required)
    {
        // Neutral fixture cards can be installed even when several comparison
        // configurations use the same stored turn.
        let player = s.game.players.get_mut(actor).unwrap();
        let access_before_setup = player.free_configuration;
        player.free_configuration = true;
        player.last_policy_change_turn = None;
        s.execute(actor, Command::SetPolicies { policies: target })
            .unwrap();
        s.game.players.get_mut(actor).unwrap().free_configuration = access_before_setup;
    }
}

/// Complete a raw-state fixture through the same checked external selection.
/// Call during fixture setup, before taking observations/RNG baselines or queuing tested callbacks.
#[allow(dead_code)]
pub fn repair_state(
    rules: &mut c6_sim::rules::Ruleset,
    game: &mut c6_sim::model::Game,
    actor: PlayerId,
) {
    let active = game.active_player;
    let mut sim = Simulator {
        rules: std::sync::Arc::new(rules.clone()),
        game: game.clone(),
    };
    sim.game.active_player = actor;
    repair(&mut sim, actor);
    sim.game.active_player = active;
    *rules = (*sim.rules).clone();
    *game = sim.game;
}

/// Declare a controlled, benefit-free government for isolated card-effect fixtures.
/// Capacity remains installed rules data and is still checked normally.
#[allow(dead_code)]
pub fn neutral_government(
    rules: &mut c6_sim::rules::Ruleset,
    game: &mut c6_sim::model::Game,
    actor: PlayerId,
    slots: [u32; 4],
) {
    let kind = [GovernmentKind::Autocracy, GovernmentKind::Oligarchy][actor.0 as usize];
    rules.governments.insert(
        kind,
        c6_sim::rules::GovernmentDef {
            military_slots: slots[0],
            economic_slots: slots[1],
            diplomatic_slots: slots[2],
            wildcard_slots: slots[3],
            ..Default::default()
        },
    );
    let p = game.players.get_mut(actor).unwrap();
    p.government_history = c6_sim::government::initial_history(Some(kind));
    p.last_adopted_government_by_tier = Default::default();
    p.government_phase = Default::default();
    p.government = Some(kind);
}
