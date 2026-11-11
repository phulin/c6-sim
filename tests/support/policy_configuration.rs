//! Explicit external fixture choices. Neutral fillers isolate other mechanics from card perks.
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
        for n in used..slots[i] {
            let key = format!("fixture_neutral_{}_{i}_{n}", actor.0);
            std::sync::Arc::make_mut(&mut s.rules)
                .policies
                .entry(key.clone())
                .or_insert_with(|| PolicyDef {
                    slot: kinds[i],
                    requirements: c6_sim::rules::Requirements {
                        civic: Some(marker.clone()),
                        ..Default::default()
                    },
                    ..Default::default()
                });
            target.push(key);
        }
    }
    if target
        .iter()
        .cloned()
        .collect::<std::collections::BTreeSet<_>>()
        != s.game.players.get(actor).unwrap().policies
    {
        s.execute(actor, Command::SetPolicies { policies: target })
            .unwrap();
    }
}
