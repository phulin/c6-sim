//! External decisions from owned state and explicitly disclosed diplomatic facts.
use super::*;
use crate::{
    action_space::{
        ActionFamily, Amount, Availability, DealOptions, Family, JointWarOption, Knowledge,
        TermsBudget, TermsOptions,
    },
    engine::Obligation,
    visibility::Observation as PlayerObservation,
};
use std::collections::BTreeSet;
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DiplomaticPeer {
    /// Leader/civilization identities and the observer's own relationship are public.
    pub civilization: String,
    pub leader: String,
    pub relation: Relationship,
    pub denouncements: Vec<Denouncement>,
    pub war: Option<War>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DiplomacyEligibility {
    pub finished: bool,
    /// Recipient-owned response grants; receipt does not require reciprocal map contact.
    /// Historical observations without grants cannot advertise a confirmed response.
    #[serde(default)]
    pub pending_offer_responses: BTreeSet<u32>,
    /// The observer's own admissible commitments. Partner civics, contacts and
    /// treaties remain undisclosed and are rechecked only when accepting.
    /// Missing historical context advertises no confirmed commitments.
    #[serde(default)]
    pub joint_war_commitments: Vec<JointWarOption>,
    pub peers: BTreeMap<PlayerId, DiplomaticPeer>,
    pub incidents: Vec<DiplomaticIncident>,
    pub defections: BTreeSet<CityId>,
    #[serde(default)]
    pub defection_intents: BTreeMap<CityId, DefectionIntent>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub refusable_defections: BTreeSet<CityId>,
    pub pending_dispositions: BTreeSet<CityId>,
    pub issued_quests: BTreeMap<PlayerId, Quest>,
    pub quest_completed: BTreeSet<PlayerId>,
    /// City-states to which the observer may send Envoys during its own aligned wars.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub wartime_envoy_targets: BTreeSet<PlayerId>,
    /// Issuer-owned grant: available requests, without recipient private inventories.
    /// Missing historical observation context yields no confirmed issuance choices.
    #[serde(default)]
    pub quest_offers: BTreeMap<PlayerId, Vec<Quest>>,
    /// Only overrides caused by this actor's own public identity.
    pub early_civics: Vec<(CasusBelli, String)>,
    pub budget: Knowledge<TermsBudget>,
    /// Only this actor's uncommitted domestic copies; imports cannot be re-exported.
    pub luxury_exports: BTreeMap<String, i32>,
    /// Capacity of the observer's own strategic resource stockpile.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub strategic_stockpile_capacity: Option<i32>,
}
pub(super) fn observe_eligibility(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
) -> DiplomacyEligibility {
    let state = &game.systems.diplomacy;
    let defection_intents: BTreeMap<_, _> = state
        .defections
        .iter()
        .filter(|(city, intent)| intent.recipient == actor && valid_defection(game, **city, intent))
        .map(|(&city, &intent)| (city, intent))
        .collect();
    let peers: BTreeMap<_, _> = game
        .players
        .get(actor)
        .into_iter()
        .flat_map(|p| p.met.iter())
        .filter_map(|&id| {
            let p = game.players.get(id)?;
            let mut relation = game
                .diplomacy
                .relation(actor, id)
                .cloned()
                .unwrap_or_default();
            relation.at_war = crate::systems::is_at_war(game, actor, id);
            Some((
                id,
                DiplomaticPeer {
                    civilization: p.civilization.clone(),
                    leader: p.leader.clone(),
                    relation,
                    denouncements: state
                        .denouncements
                        .iter()
                        .filter(|(key, d)| {
                            let a = PlayerId((**key >> 32) as u32);
                            let b = PlayerId(**key as u32);
                            Diplomacy::key(a, b) == Diplomacy::key(actor, id)
                                && (d.by == actor || d.by == id)
                        })
                        .map(|(_, d)| d.clone())
                        .collect(),
                    war: state.wars.get(&Diplomacy::key(actor, id)).cloned(),
                },
            ))
        })
        .collect();
    DiplomacyEligibility {
        finished: game.phase == Phase::Finished,
        pending_offer_responses: state
            .offers
            .iter()
            .enumerate()
            .filter(|(_, offer)| super::negotiation::pending_offer_response(game, actor, offer))
            .map(|(id, _)| id as u32)
            .collect(),
        joint_war_commitments: game
            .players
            .iter()
            .filter(|(target, p)| {
                *target != actor
                    && p.alive
                    && matches!(p.kind, PlayerKind::Major | PlayerKind::CityState)
                    && (game
                        .players
                        .get(actor)
                        .is_some_and(|p| p.met.contains(target))
                        || crate::systems::is_at_war(game, actor, *target))
            })
            .filter_map(|(target, _)| {
                let casus: Vec<_> = CAUSES
                    .iter()
                    .copied()
                    .filter(|&casus| {
                        super::treaties::validate_joint_war_commitment(game, actor, target, casus)
                            .is_ok()
                    })
                    .collect();
                (!casus.is_empty()).then_some(JointWarOption { target, casus })
            })
            .collect(),
        wartime_envoy_targets: peers
            .iter()
            .filter(|&(&target, peer)| {
                peer.relation.at_war
                    && is_living_city_state(game, target)
                    && aligned_enemy_suzerain(game, actor, target).is_some()
            })
            .map(|(&target, _)| target)
            .collect(),
        peers,
        incidents: state
            .incidents
            .iter()
            .filter(|i| i.victim == actor)
            .cloned()
            .collect(),
        defections: defection_intents.keys().copied().collect(),
        refusable_defections: defection_intents
            .keys()
            .copied()
            .filter(|&city| crate::lifecycle::FreeCityTransfer::prepare(rules, game, city).is_ok())
            .collect(),
        defection_intents,
        pending_dispositions: game
            .systems
            .pending_captures
            .iter()
            .filter(|(_, p)| p.captor == actor)
            .map(|(&c, _)| c)
            .collect(),
        issued_quests: state
            .city_states
            .get(&actor)
            .map(|s| s.quests.clone())
            .unwrap_or_default(),
        quest_completed: state
            .quest_completed_era
            .iter()
            .filter(|(cs, _, era)| *cs == actor && *era == game.world.era)
            .map(|(_, p, _)| *p)
            .collect(),
        quest_offers: observe_quest_offers(rules, game, actor),
        early_civics: CAUSES
            .iter()
            .filter_map(|&c| {
                crate::civilization::complete::early_casus(game, actor, c).map(|k| (c, k.into()))
            })
            .collect(),
        budget: Knowledge::Unknown,
        luxury_exports: crate::resources::luxury_export_capacity(rules, game, actor),
        strategic_stockpile_capacity: Some(crate::ordinary_content::resource_stockpile_capacity(
            rules, game, actor,
        )),
    }
}
/// Rules-aware projection publishes the observer's economy and payable levy quotes.
pub fn observe_with_rules(rules: &Ruleset, game: &Game, actor: PlayerId) -> Observation {
    // Loyalty and the terms budget sample the same owner city yields; compute them once.
    let city_facts: Option<Vec<_>> = game
        .players
        .get(actor)
        .map(|p| crate::query::owner_city_yield_facts(rules, game, actor, &p.cities).collect());
    let city_gold = city_facts.as_ref().map(|facts| {
        facts
            .iter()
            .map(|(_, facts)| i64::from(facts.yields.gold))
            .sum::<i64>()
    });
    let mut view = super::negotiation::observe_with_city_facts(rules, game, actor, city_facts);
    let Some(budget) = city_gold.and_then(|city_gold| {
        super::treaties::project_terms_budget_with_city_gold(rules, game, actor, city_gold)
    }) else {
        return view;
    };
    view.eligibility.budget = Knowledge::Known(budget);
    if !view.eligibility.finished {
        for state in &mut view.governors_citystates.city_states {
            state.levy_gold = levy_offer_gold(rules, game, actor, state.player);
        }
    }
    view
}
const CAUSES: [CasusBelli; 11] = [
    CasusBelli::Surprise,
    CasusBelli::Formal,
    CasusBelli::HolyWar,
    CasusBelli::Liberation,
    CasusBelli::Reconquest,
    CasusBelli::Protectorate,
    CasusBelli::Colonial,
    CasusBelli::TerritorialExpansion,
    CasusBelli::GoldenAge,
    CasusBelli::Retribution,
    CasusBelli::Ideological,
];
const ALLIANCES: [AllianceKind; 5] = [
    AllianceKind::Research,
    AllianceKind::Cultural,
    AllianceKind::Economic,
    AllianceKind::Religious,
    AllianceKind::Military,
];
fn conditional(reason: &str) -> Availability {
    Availability::Conditional {
        reason: reason.into(),
    }
}
fn finite(out: &mut Vec<Family>, command: Command, availability: Availability) {
    out.push(Family {
        availability,
        resolves: vec![],
        choices: ActionFamily::Diplomacy(vec![command]),
    });
}
fn denounced(peer: &DiplomaticPeer, turn: u32) -> bool {
    peer.denouncements.iter().any(|d| d.is_active(turn))
}
fn pending(view: &Observation, actor: PlayerId, target: PlayerId, turn: u32) -> bool {
    view.offers
        .values()
        .any(|o| o.proposer == actor && o.target == target && !o.resolved && o.expires > turn)
}
fn has_civic(o: &PlayerObservation, v: &Observation, c: CasusBelli) -> bool {
    v.eligibility
        .early_civics
        .iter()
        .find(|(cause, _)| *cause == c)
        .map(|(_, k)| k.as_str())
        .or(c.civic())
        .is_none_or(|k| o.player.civics.contains(k))
}
fn justified(
    o: &PlayerObservation,
    v: &Observation,
    peer: &DiplomaticPeer,
    target: PlayerId,
    c: CasusBelli,
) -> bool {
    if c == CasusBelli::Surprise {
        return true;
    }
    let promise = c == CasusBelli::Formal
        && v.promises.values().any(|p| {
            p.by == target
                && p.to == o.player_id
                && p.broken.is_some_and(|t| o.turn.saturating_sub(t) <= 30)
        });
    promise
        || peer
            .denouncements
            .iter()
            .any(|d| d.supports_casus(o.turn, c))
}
fn war_locked(
    o: &PlayerObservation,
    v: &Observation,
    target: PlayerId,
    peer: &DiplomaticPeer,
) -> bool {
    peer.relation.at_war
        || peer.relation.friendship
        || peer.relation.alliance
        || peer.relation.peace_until > o.turn
        || o.domains.congress.as_ref().is_some_and(|congress| {
            congress.emergencies.iter().any(|emergency| {
                emergency.started
                    && !emergency.resolved
                    && emergency.deadline > o.turn
                    && !emergency.kind.aid()
                    && emergency.members.contains(&o.player_id)
                    && emergency.members.contains(&target)
            })
        })
        || v.governors_citystates
            .city_states
            .iter()
            .any(|cs| cs.player == target && cs.known_suzerain == Some(o.player_id))
}
pub(crate) fn defection_family(city: CityId, can_refuse: bool) -> Family {
    let choices = [false, true]
        .into_iter()
        .filter(|accept| *accept || can_refuse)
        .map(|accept| Command::RespondDefection { city, accept })
        .collect();
    Family {
        availability: Availability::Known,
        resolves: vec![Obligation::Defection(city)],
        choices: ActionFamily::Diplomacy(choices),
    }
}

/// No reconstructed Game, RNG, validation probes or private counterpart inventory.
pub fn action_options(rules: &Ruleset, o: &PlayerObservation) -> Vec<Family> {
    let mut out = vec![];
    let Some(view) = o.domains.diplomacy.as_ref() else {
        return out;
    };
    let actor = o.player_id;
    if view.eligibility.finished
        || !o.player.alive
        || !matches!(o.player.kind, PlayerKind::Major | PlayerKind::CityState)
    {
        return out;
    }
    for (&id, offer) in &view.offers {
        if offer.resolved || offer.expires <= o.turn {
            continue;
        }
        if offer.proposer == actor && o.player.kind == PlayerKind::Major {
            finite(
                &mut out,
                Command::Withdraw { offer: id },
                Availability::Known,
            );
        }
        if offer.target == actor && view.eligibility.pending_offer_responses.contains(&id) {
            finite(
                &mut out,
                Command::Respond {
                    offer: id,
                    accept: false,
                },
                Availability::Known,
            );
            finite(
                &mut out,
                Command::Respond {
                    offer: id,
                    accept: true,
                },
                conditional(
                    "Both baskets are rechecked at acceptance; the proposer may have changed assets",
                ),
            );
        }
    }
    if o.player.kind == PlayerKind::CityState {
        city_state_options(rules, o, view, &mut out);
        return out;
    }
    for (&id, promise) in &view.promises {
        if promise.by == actor && promise.accepted.is_none() && promise.expires > o.turn {
            for accept in [false, true] {
                finite(
                    &mut out,
                    Command::RespondPromise {
                        promise: id,
                        accept,
                    },
                    Availability::Known,
                );
            }
        }
    }
    for &city in &view.eligibility.defections {
        out.push(defection_family(
            city,
            view.eligibility.refusable_defections.contains(&city),
        ));
    }
    governor_options(o, &mut out);
    let can_propose = proposed_offer_expiry(o.turn).is_ok();
    for (&target, known) in &o.known_players {
        if !known.alive
            || target == actor
            || !matches!(known.kind, PlayerKind::Major | PlayerKind::CityState)
        {
            continue;
        }
        let Some(peer) = view.eligibility.peers.get(&target) else {
            continue;
        };
        if known.kind == PlayerKind::CityState {
            if can_dispatch_envoy(o.player.unassigned_envoys, known.at_war, || {
                view.eligibility.wartime_envoy_targets.contains(&target)
            }) {
                finite(
                    &mut out,
                    Command::SendEnvoy { city_state: target },
                    Availability::Known,
                );
            }
            if view
                .governors_citystates
                .city_states
                .iter()
                .any(|cs| cs.player == target && cs.levy_gold.is_some())
            {
                finite(
                    &mut out,
                    Command::LevyArmy { city_state: target },
                    Availability::Known,
                );
            }
        }
        if known.kind == PlayerKind::Major
            && denouncement_expiry(
                o.turn,
                Some(&peer.relation),
                peer.denouncements
                    .iter()
                    .any(|d| d.by == actor && d.is_active(o.turn)),
            )
            .is_ok()
        {
            finite(&mut out, Command::Denounce { target }, Availability::Known);
        }
        if !war_locked(o, view, target, peer) {
            for cause in CAUSES {
                if known.kind == PlayerKind::CityState && cause != CasusBelli::Surprise {
                    continue;
                }
                if !has_civic(o, view, cause) || !justified(o, view, peer, target, cause) {
                    continue;
                }
                if cause == CasusBelli::HolyWar && o.player.religion.is_none()
                    || cause == CasusBelli::Ideological
                        && !matches!(
                            o.player.government.as_str(),
                            "democracy" | "fascism" | "communism"
                        )
                    || cause == CasusBelli::Colonial && o.player.era < Era::Medieval
                    || cause == CasusBelli::Retribution
                        && !view.promises.values().any(|p| {
                            p.by == target
                                && p.to == actor
                                && p.broken.is_some_and(|t| o.turn.saturating_sub(t) <= 30)
                        })
                {
                    continue;
                }

                let peaceful = crate::civilization::traits::has(
                    rules,
                    &o.player,
                    crate::civilization::traits::Trait::FourFacesPeace,
                );
                if peaceful
                    && (known.kind == PlayerKind::CityState || cause == CasusBelli::Surprise)
                    || cause == CasusBelli::Surprise && peer.civilization == "canada"
                {
                    continue;
                }
                if cause == CasusBelli::GoldenAge
                    && !o
                        .domains
                        .environment
                        .as_ref()
                        .and_then(|e| e.era.as_ref())
                        .is_some_and(|e| {
                            matches!(
                                e.age,
                                crate::environment::Age::Golden | crate::environment::Age::Heroic
                            ) && e
                                .dedications
                                .contains(&crate::environment::Dedication::ToArms)
                        })
                {
                    continue;
                }
                finite(
                    &mut out,
                    Command::DeclareWar {
                        target,
                        casus_belli: cause,
                    },
                    if matches!(cause, CasusBelli::Surprise | CasusBelli::Formal) {
                        Availability::Known
                    } else {
                        conditional(
                            "Casus eligibility depends on disclosed history and current target conditions",
                        )
                    },
                );
            }
        }
        if !known.at_war && known.kind == PlayerKind::Major {
            if can_propose && !denounced(peer, o.turn) && !pending(view, actor, target, o.turn) {
                let existing = view
                    .missions
                    .iter()
                    .find(|m| m.from == actor && m.to == target);
                for embassy in [false, true] {
                    if mission_available(
                        o.player.gold,
                        o.player.civics.contains("diplomatic_service"),
                        existing,
                        embassy,
                    ) {
                        finite(
                            &mut out,
                            Command::SendMission { target, embassy },
                            Availability::Known,
                        );
                    }
                }
            }
            if o.player.diplomatic_favor >= 30 {
                for kind in PromiseKind::ALL {
                    if assess_promise_request(
                        o.turn,
                        actor,
                        target,
                        kind,
                        &view.eligibility.incidents,
                        view.promises.values(),
                    )
                    .is_ok()
                    {
                        finite(
                            &mut out,
                            Command::RequestPromise { target, kind },
                            Availability::Known,
                        );
                    }
                }
            }
        }
        if can_propose
            && (known.kind == PlayerKind::Major || known.at_war)
            && !pending(view, actor, target, o.turn)
            && (!known.at_war
                || peer
                    .war
                    .as_ref()
                    .is_none_or(|w| o.turn.saturating_sub(w.started) >= 10))
        {
            out.push(Family {
                availability: conditional(
                    "Counterpart assets and coupled treaty conditions may be undisclosed",
                ),
                resolves: vec![],
                choices: ActionFamily::NegotiatedDeal(Box::new(deal_options(
                    rules, o, view, target, known.kind, peer,
                ))),
            });
        }
    }
    out
}
/// A city-state is entitled to know which requests it can issue. This domain
/// grant is published only to that issuer, not to a major or another city-state.
fn observe_quest_offers(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
) -> BTreeMap<PlayerId, Vec<Quest>> {
    let Some(issuer) = quest_issuer(game, actor) else {
        return BTreeMap::new();
    };
    let targets: Vec<_> = issuer
        .met
        .iter()
        .copied()
        .filter(|target| validate_quest_recipient(game, actor, target).is_ok())
        .collect();
    if targets.is_empty() {
        return BTreeMap::new();
    }
    let choices: Vec<_> = rules
        .technologies
        .keys()
        .flat_map(|k| {
            [
                Quest::Research(k.clone()),
                Quest::BoostTechnology(k.clone()),
            ]
        })
        .chain(rules.civics.keys().cloned().map(Quest::BoostCivic))
        .chain(
            rules
                .districts
                .keys()
                .cloned()
                .map(Quest::ConstructDistrict),
        )
        .chain(rules.units.keys().cloned().map(Quest::TrainUnit))
        .chain(
            crate::culture::Class::ALL
                .into_iter()
                .map(Quest::RecruitGreatPerson),
        )
        .chain([Quest::TradeRoute, Quest::ConvertReligion])
        .chain(nearby_quest_outposts(game, actor))
        .filter(|quest| match quest {
            Quest::BoostTechnology(key) => {
                key != crate::research::ResearchKind::Technology.repeatable_key()
            }
            Quest::BoostCivic(key) => key != crate::research::ResearchKind::Civic.repeatable_key(),
            _ => true,
        })
        .collect();

    targets
        .into_iter()
        .filter_map(|target| {
            let offers: Vec<_> = choices
                .iter()
                .filter(|quest| eligible_quest_kind(rules, game, actor, &target, quest))
                .cloned()
                .collect();
            (!offers.is_empty()).then_some((target, offers))
        })
        .collect()
}
fn city_state_options(
    _rules: &Ruleset,
    _o: &PlayerObservation,
    v: &Observation,
    out: &mut Vec<Family>,
) {
    for (&target, offers) in &v.eligibility.quest_offers {
        for quest in offers {
            finite(
                out,
                Command::IssueQuest {
                    target,
                    quest: quest.clone(),
                },
                Availability::Known,
            );
        }
    }
}
fn governor_options(o: &PlayerObservation, out: &mut Vec<Family>) {
    let titles = o.player.governor_titles;
    for kind in GovernorKind::ALL {
        if check_governor_leader(&o.player.leader, kind).is_err() {
            continue;
        }
        let governor = o.player.governors.iter().find(|g| g.kind == kind.key());
        if let Some(g) = governor {
            if check_assignment(g, o.turn, None).is_ok() {
                finite(
                    out,
                    Command::AssignGovernor { kind, city: None },
                    Availability::Known,
                );
            }
            if titles > 0 {
                for promotion in Promotion::ALL {
                    if check_promotion(g, titles, promotion).is_ok() {
                        finite(
                            out,
                            Command::PromoteGovernor { kind, promotion },
                            Availability::Known,
                        );
                    }
                }
            }
        } else if check_appointment(titles, false).is_err() {
            continue;
        }
        for (city, c) in &o.cities {
            let city = *city;
            let own = c.owner == o.player_id && c.owned.is_some();
            let known_peaceful_host =
                if !own && matches!(kind, GovernorKind::Amani | GovernorKind::Ibrahim) {
                    o.known_players
                        .get(&c.owner)
                        .filter(|p| {
                            p.alive
                                && !p.at_war
                                && o.known_tiles
                                    .get(&c.plot)
                                    .is_some_and(|p| p.city == Some(city))
                        })
                        .map(|p| (p.kind, c.capital))
                } else {
                    None
                };
            if !eligible_governor_destination(kind, own, known_peaceful_host) {
                continue;
            }
            let availability = if own || kind == GovernorKind::Amani {
                Availability::Known
            } else {
                conditional("Foreign Ibrahim assignment requires the target's current capital")
            };
            let command = if let Some(g) = governor {
                if check_assignment(g, o.turn, Some(city)).is_err() {
                    continue;
                }
                Command::AssignGovernor {
                    kind,
                    city: Some(city),
                }
            } else {
                Command::AppointGovernor { kind, city }
            };
            finite(out, command, availability);
        }
    }
}
fn amount(max: i32) -> Amount {
    Amount {
        maximum: Knowledge::Known(max.max(0)),
    }
}
fn own_work_ids(o: &PlayerObservation) -> Vec<u32> {
    let Some(culture) = o.domains.culture.as_ref() else {
        return vec![];
    };
    culture
        .works
        .iter()
        .filter(|(id, w)| match w.kind {
            crate::culture::WorkKind::Art(_) => culture.actions.as_ref().is_none_or(|f| {
                f.work_placed_turn
                    .get(id)
                    .is_none_or(|&t| o.turn.saturating_sub(t) >= 10)
            }),
            crate::culture::WorkKind::Artifact => {
                if matches!(w.location, crate::culture::WorkLocation::Reserve { .. }) { return true; }
                culture
                    .works
                    .iter()
                    .filter(|(_, a)| {
                        a.location.city() == w.location.city()
                            && a.location.building() == w.location.building()
                    })
                    .count()
                    == culture
                        .slots
                        .iter()
                        .filter(|s| Some(s.city) == w.location.city() && Some(s.building.as_str()) == w.location.building())
                        .count()
            }
            _ => true,
        })
        .map(|(id, _)| *id)
        .collect()
}
fn deal_options(
    rules: &Ruleset,
    o: &PlayerObservation,
    v: &Observation,
    target: PlayerId,
    kind: PlayerKind,
    peer: &DiplomaticPeer,
) -> DealOptions {
    let duration = negotiated_deal_duration(o.game_speed_percent.unwrap_or(100));
    let mut give = TermsOptions {
        gold: amount(o.player.gold),
        gold_per_turn: amount(o.player.gold.max(0)),
        diplomatic_favor: amount(o.player.diplomatic_favor),
        budget: v.eligibility.budget.clone(),
        ..TermsOptions::default()
    };
    // The exact budget varies with duration; the broad scalar cap must not
    // silently remove feasible income-backed contracts from the factored domain.
    give.gold_per_turn.maximum = Knowledge::Unknown;
    let mut receive = TermsOptions {
        gold: Amount {
            maximum: Knowledge::Unknown,
        },
        gold_per_turn: Amount {
            maximum: Knowledge::Unknown,
        },
        diplomatic_favor: Amount {
            maximum: Knowledge::Unknown,
        },
        cities: Knowledge::Unknown,
        ..TermsOptions::default()
    };
    if kind == PlayerKind::CityState {
        give.gold_per_turn = amount(0);
        give.diplomatic_favor = amount(0);
        receive.gold_per_turn = amount(0);
        receive.diplomatic_favor = amount(0);
        receive.cities = Knowledge::Known(vec![]);
        give.peace = true;
        receive.peace = true;
        return DealOptions {
            target,
            give,
            receive,
            duration,
            peace_required: true,
        };
    }
    for (key, resource) in &rules.resources {
        match resource.class {
            crate::rules::ResourceClass::Strategic => {
                let cap = v.eligibility.strategic_stockpile_capacity;
                let own =
                    crate::unit_economy::strategic_offer_limit(&o.player, key, cap.unwrap_or(0));
                give.resources.insert(key.clone(), amount(own));
                let incoming = cap.map_or(
                    Amount {
                        maximum: Knowledge::Unknown,
                    },
                    |cap| amount(cap.saturating_sub(o.player.available_resource(key))),
                );
                receive.resources.insert(key.clone(), incoming);
            }
            crate::rules::ResourceClass::Luxury => {
                give.luxuries.insert(
                    key.clone(),
                    amount(v.eligibility.luxury_exports.get(key).copied().unwrap_or(0)),
                );
                receive.luxuries.insert(
                    key.clone(),
                    Amount {
                        maximum: Knowledge::Unknown,
                    },
                );
            }
            _ => {}
        }
    }
    give.cities = Knowledge::Known(
        o.cities
            .iter()
            .filter(|(id, c)| {
                c.owned.is_some()
                    && c.owner == o.player_id
                    && !c.protected_capital
                    && o.player.capital != Some(*id)
                    && c.hp >= 200
                    && !v.eligibility.pending_dispositions.contains(id)
                    && c.walls
                        >= o.owned_districts
                            .iter()
                            .filter(|(_, d)| d.city == *id)
                            .flat_map(|(_, d)| d.buildings.unpillaged())
                            .filter_map(|k| rules.buildings.get(k))
                            .map(|b| b.defense)
                            .sum::<i32>()
            })
            .map(|(id, _)| *id)
            .collect(),
    );
    give.prisoners = Knowledge::Known(
        o.espionage
            .prisoners
            .iter()
            .filter(|(_, owner)| **owner == target)
            .map(|(&id, _)| id)
            .collect(),
    );
    receive.prisoners=Knowledge::Known(o.espionage.agents.iter().filter(|(_,s)|matches!(s.status,crate::espionage::MissionState::Captured{captor} if captor==target)).map(|(&id,_)|id).collect());
    give.great_works = Knowledge::Unknown;
    give.work_options = Some(crate::action_space::WorkOptions {
        sources: if o.domains.culture.is_some() {
            Knowledge::Known(own_work_ids(o))
        } else {
            Knowledge::Unknown
        },
        destinations: Knowledge::Unknown,
    });
    receive.great_works = Knowledge::Unknown;
    receive.work_options = Some(crate::action_space::WorkOptions {
        sources: Knowledge::Unknown,
        destinations: o
            .domains
            .culture
            .as_ref()
            .map_or(Knowledge::Unknown, |c| Knowledge::Known(c.slots.clone())),
    });
    give.peace = peer.relation.at_war;
    receive.peace = give.peace;
    if !peer.relation.at_war {
        let clear = !denounced(peer, o.turn);
        give.friendship = clear && !peer.relation.friendship && !peer.relation.alliance;
        receive.friendship = give.friendship;
        if clear
            && peer.relation.friendship
            && !peer.relation.alliance
            && o.player.civics.contains("civil_service")
        {
            let kinds: Vec<_> = ALLIANCES
                .into_iter()
                .filter(|kind| {
                    !v.alliances
                        .values()
                        .any(|a| a.until > o.turn && a.kind == *kind)
                })
                .collect();
            give.alliances = kinds.clone();
            receive.alliances = kinds;
        }
        // Counterpart civic/mission capacity stays conditional, not truth-filtered.
        give.open_borders = clear
            && o.player.civics.contains("early_empire")
            && !peer.relation.alliance
            && !v.treaties.iter().any(|t| {
                t.from == o.player_id && t.to == target && t.until > o.turn && t.terms.open_borders
            });
        receive.open_borders = clear
            && o.player.civics.contains("early_empire")
            && !peer.relation.alliance
            && !v.treaties.iter().any(|t| {
                t.from == target && t.to == o.player_id && t.until > o.turn && t.terms.open_borders
            });
        let existing = v
            .missions
            .iter()
            .find(|m| m.from == o.player_id && m.to == target);
        let has_diplomatic_service = o.player.civics.contains("diplomatic_service");
        give.delegation =
            clear && mission_available(o.player.gold, has_diplomatic_service, existing, false);
        give.embassy =
            clear && mission_available(o.player.gold, has_diplomatic_service, existing, true);
        receive.delegation = clear
            && !v
                .missions
                .iter()
                .any(|m| m.from == target && m.to == o.player_id);
        receive.embassy = clear
            && !v
                .missions
                .iter()
                .any(|m| m.from == target && m.to == o.player_id && m.embassy);
        if clear && o.player.civics.contains("foreign_trade") {
            let wars: Vec<_> = v
                .eligibility
                .joint_war_commitments
                .iter()
                .filter(|option| option.target != target)
                .cloned()
                .collect();
            give.joint_wars = wars.clone();
            receive.joint_wars = wars;
        }
    }
    DealOptions {
        target,
        give,
        receive,
        duration,
        peace_required: peer.relation.at_war,
    }
}
