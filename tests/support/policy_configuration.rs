//! Explicit external fixture choices. Neutral fillers isolate other mechanics from card perks.
use c6_sim::model::GovernmentKind;
use c6_sim::{
    Command, Simulator,
    ids::PlayerId,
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
        .filter(|key| ordinary_content::policy_allowed(&s.rules, &s.game, actor, key).is_ok())
        .cloned()
        .collect();
    select(
        s,
        actor,
        &keys.iter().map(String::as_str).collect::<Vec<_>>(),
    );
}
pub fn select(s: &mut Simulator, actor: PlayerId, requested: &[&str]) {
    let marker = format!("fixture_configuration_player_{}", actor.0);
    std::sync::Arc::make_mut(&mut s.rules)
        .civics
        .entry(marker.clone())
        .or_insert_with(|| c6_sim::rules::ResearchDef {
            cost: 1,
            ..Default::default()
        });
    s.game
        .players
        .get_mut(actor)
        .unwrap()
        .civics
        .insert(marker.clone());
    let slots = ordinary_content::policy_slots(&s.rules, &s.game, actor).unwrap();
    let kinds = [
        PolicySlot::Military,
        PolicySlot::Economic,
        PolicySlot::Diplomatic,
        PolicySlot::Wildcard,
    ];
    let mut counts = [0u32; 4];
    let mut target: Vec<String> = requested.iter().map(|key| (*key).into()).collect();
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
    for i in 0..4 {
        let used = if i == 3 { wildcard_used } else { counts[i] };
        let unused = (0..)
            .map(|n| format!("fixture_neutral_{}_{i}_{n}", actor.0))
            .filter(|key| !requested.contains(&key.as_str()));
        for key in unused.take(slots[i].saturating_sub(used) as usize) {
            let catalog = &mut std::sync::Arc::make_mut(&mut s.rules).policies;
            if !catalog.contains_key(&key) {
                catalog.insert(
                    key.clone(),
                    PolicyDef {
                        slot: kinds[i],
                        requirements: c6_sim::rules::Requirements {
                            civic: Some(marker.clone()),
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                );
            }
            target.push(key);
        }
    }
    if target
        .iter()
        .cloned()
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
