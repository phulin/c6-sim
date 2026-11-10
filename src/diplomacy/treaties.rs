use super::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CasusBelli {
    Surprise,
    Formal,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AllianceKind {
    Research,
    Cultural,
    Economic,
    Religious,
    Military,
}
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Terms {
    /// Gold is in hundredths, as in the rest of the simulator.
    pub gold: i32,
    pub gold_per_turn: i32,
    /// One-time strategic stock transfers; luxury lease mechanics are unsupported.
    pub resources: BTreeMap<String, i32>,
    /// Grants the receiving player access to the giver's territory only.
    pub open_borders: bool,
    pub friendship: bool,
    pub alliance: Option<AllianceKind>,
    pub peace: bool,
}
impl Terms {
    fn is_empty(&self) -> bool {
        self.gold == 0
            && self.gold_per_turn == 0
            && self.resources.is_empty()
            && !self.open_borders
            && !self.friendship
            && self.alliance.is_none()
            && !self.peace
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Offer {
    pub proposer: PlayerId,
    pub target: PlayerId,
    pub give: Terms,
    pub receive: Terms,
    pub duration: u32,
    pub expires: u32,
    pub resolved: bool,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Treaty {
    pub from: PlayerId,
    pub to: PlayerId,
    pub terms: Terms,
    pub until: u32,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Denouncement {
    pub by: PlayerId,
    pub since: u32,
    pub until: u32,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct War {
    pub aggressor: PlayerId,
    pub started: u32,
    pub casus_belli: CasusBelli,
}
fn affordable(rules: &Ruleset, game: &Game, who: PlayerId, t: &Terms) -> bool {
    let p = game.players.get(who).unwrap();
    t.gold >= 0
        && t.gold_per_turn >= 0
        && p.gold >= t.gold
        && t.resources.iter().all(|(k, &n)| {
            n > 0
                && p.resources.get(k).copied().unwrap_or(0) >= n
                && rules
                    .resources
                    .get(k)
                    .is_some_and(|r| r.class == crate::rules::ResourceClass::Strategic)
        })
}
pub(super) fn validate_offer(
    rules: &Ruleset,
    game: &Game,
    actor: PlayerId,
    target: PlayerId,
    give: &Terms,
    receive: &Terms,
    duration: u32,
) -> Result<(), String> {
    if !contact(game, actor, target)
        || !matches!(
            game.players.get(target).unwrap().kind,
            PlayerKind::Major | PlayerKind::CityState
        )
        || !(10..=30).contains(&duration)
        || give.is_empty() && receive.is_empty()
        || !affordable(rules, game, actor, give)
        || !affordable(rules, game, target, receive)
    {
        return Err("invalid or unaffordable diplomatic terms".into());
    }
    let citystate = game.players.get(target).unwrap().kind == PlayerKind::CityState
        || game.players.get(actor).unwrap().kind == PlayerKind::CityState;
    if citystate
        && (!give.peace
            || !receive.peace
            || give.friendship
            || receive.friendship
            || give.alliance.is_some()
            || receive.alliance.is_some()
            || give.open_borders
            || receive.open_borders
            || give.gold_per_turn != 0
            || receive.gold_per_turn != 0
            || !give.resources.is_empty()
            || !receive.resources.is_empty())
    {
        return Err("city-state agreements only support peace and immediate reparations".into());
    }
    if citystate {
        let (cs, major) = if game.players.get(target).unwrap().kind == PlayerKind::CityState {
            (target, actor)
        } else {
            (actor, target)
        };
        if suzerain(game, cs).is_some_and(|s| crate::systems::is_at_war(game, s, major)) {
            return Err(
                "city-state cannot conclude peace against its suzerain's war alignment".into(),
            );
        }
    }
    let war = crate::systems::is_at_war(game, actor, target);
    if give.peace != receive.peace
        || give.friendship != receive.friendship
        || give.alliance != receive.alliance
    {
        return Err("mutual treaty terms must match".into());
    }
    if war != give.peace {
        return Err("wartime deals must mutually conclude peace".into());
    }
    if give.peace
        && game
            .systems
            .diplomacy
            .wars
            .get(&Diplomacy::key(actor, target))
            .is_some_and(|w| game.turn.saturating_sub(w.started) < 10)
    {
        return Err("war must last ten turns before peace".into());
    }
    let relation = game.diplomacy.relation(actor, target);
    if give.friendship
        && (relation.is_some_and(|r| r.friendship || r.alliance)
            || give.alliance.is_some()
            || give.peace)
    {
        return Err("friendship already active or conflicts with terms".into());
    }
    if give.alliance.is_some()
        && (relation.is_none_or(|r| !r.friendship || r.alliance) || give.peace)
    {
        return Err("an alliance requires an existing friendship".into());
    }
    for (from, to, terms) in [(actor, target, give), (target, actor, receive)] {
        if terms.open_borders && has_open_borders(game, from, to) {
            return Err("open borders already granted".into());
        }
    }
    Ok(())
}
pub fn has_open_borders(game: &Game, owner: PlayerId, visitor: PlayerId) -> bool {
    if owner == visitor {
        return true;
    }
    if crate::systems::is_at_war(game, owner, visitor) {
        return false;
    }
    game.diplomacy
        .relation(owner, visitor)
        .is_some_and(|r| r.alliance)
        || game.systems.diplomacy.treaties.iter().any(|t| {
            t.from == owner && t.to == visitor && t.until > game.turn && t.terms.open_borders
        })
}
pub(super) fn accept_offer(game: &mut Game, offer: Offer) {
    let partners = [offer.proposer, offer.target];
    let new_alliance = (offer.give.alliance.is_some() || offer.receive.alliance.is_some())
        && game
            .diplomacy
            .relation(offer.proposer, offer.target)
            .is_none_or(|r| !r.alliance);
    let until = game.turn.saturating_add(offer.duration);
    for (from, to, terms) in [
        (offer.proposer, offer.target, offer.give),
        (offer.target, offer.proposer, offer.receive),
    ] {
        let p = game.players.get_mut(from).unwrap();
        p.gold -= terms.gold;
        for (k, n) in &terms.resources {
            *p.resources.entry(k.clone()).or_default() -= n;
        }
        let p = game.players.get_mut(to).unwrap();
        p.gold = p.gold.saturating_add(terms.gold);
        for (k, n) in &terms.resources {
            let v = p.resources.entry(k.clone()).or_default();
            *v = v.saturating_add(*n);
        }
        let r = game.diplomacy.relation_mut(from, to);
        if terms.peace {
            r.at_war = false;
            r.peace_until = game.turn.saturating_add(10);
        }
        if terms.friendship {
            r.friendship = true;
        }
        if terms.alliance.is_some() {
            r.alliance = true;
        }
        game.systems.diplomacy.treaties.push(Treaty {
            from,
            to,
            terms,
            until,
        });
    }
    if new_alliance {
        for partner in partners {
            crate::research_boosts::record(
                game,
                partner,
                crate::research_boosts::Event::Occurred(
                    crate::research_boosts::Historical::AllianceFormed,
                ),
            );
        }
    }
}
pub(super) fn validate_war(
    game: &Game,
    actor: PlayerId,
    target: PlayerId,
    casus_belli: CasusBelli,
) -> Result<(), String> {
    if !contact(game, actor, target)
        || crate::systems::is_at_war(game, actor, target)
        || game
            .diplomacy
            .relation(actor, target)
            .is_some_and(|r| r.friendship || r.alliance || r.peace_until > game.turn)
        || game.players.get(target).is_some_and(|p| {
            p.kind == PlayerKind::CityState && suzerain(game, target) == Some(actor)
        })
    {
        return Err("war declaration blocked by contact or treaty".into());
    }
    if casus_belli == CasusBelli::Formal
        && !game
            .systems
            .diplomacy
            .denouncements
            .get(&Diplomacy::key(actor, target))
            .is_some_and(|d| {
                d.by == actor && d.until > game.turn && game.turn.saturating_sub(d.since) >= 5
            })
    {
        return Err("formal war requires a five-turn-old denouncement".into());
    }
    Ok(())
}
pub(super) fn declare_war(
    game: &mut Game,
    actor: PlayerId,
    target: PlayerId,
    casus_belli: CasusBelli,
) {
    let new_war = !crate::systems::is_at_war(game, actor, target);
    sever_treaties(game, actor, target);
    let turn = game.turn;
    let r = game.diplomacy.relation_mut(actor, target);
    r.at_war = true;
    r.grievances = r
        .grievances
        .saturating_add(if casus_belli == CasusBelli::Surprise {
            150
        } else {
            100
        });
    game.systems.diplomacy.wars.insert(
        Diplomacy::key(actor, target),
        War {
            aggressor: actor,
            started: turn,
            casus_belli,
        },
    );
    if new_war {
        crate::research_boosts::record(
            game,
            target,
            crate::research_boosts::Event::Occurred(
                crate::research_boosts::Historical::DeclarationOfWarReceived,
            ),
        );
    }
    // Neither surprise nor the reduced formal-war contract implements a
    // qualifying advanced casus belli. Do not award that historical event.
    let routes: Vec<_> = game
        .trade_routes
        .iter()
        .filter(|(_, r)| {
            (r.owner == actor
                && game
                    .cities
                    .get(r.destination)
                    .is_some_and(|c| c.owner == target))
                || (r.owner == target
                    && game
                        .cities
                        .get(r.destination)
                        .is_some_and(|c| c.owner == actor))
        })
        .map(|(id, _)| id)
        .collect();
    for id in routes {
        game.trade_routes.remove(id);
    }
    // Amani is expelled from a hostile city-state immediately.
    for from in [actor, target] {
        let other = if from == actor { target } else { actor };
        let assigned: Vec<_> = game
            .players
            .get(from)
            .unwrap()
            .governors
            .iter()
            .filter(|g| {
                g.city
                    .and_then(|id| game.cities.get(id))
                    .is_some_and(|c| c.owner == other)
            })
            .map(|g| g.kind.clone())
            .collect();
        for kind in assigned {
            if kind == "amani" {
                assign_governor(game, from, GovernorKind::Amani, None);
            }
        }
    }
}
fn sever_treaties(game: &mut Game, a: PlayerId, b: PlayerId) {
    game.systems
        .diplomacy
        .treaties
        .retain(|t| Diplomacy::key(t.from, t.to) != Diplomacy::key(a, b));
    let r = game.diplomacy.relation_mut(a, b);
    r.open_borders = false;
    r.friendship = false;
    r.alliance = false;
}
pub(super) fn expire_and_pay(game: &mut Game) -> Vec<String> {
    let mut events = vec![];
    game.systems
        .diplomacy
        .denouncements
        .retain(|_, d| d.until > game.turn);
    let treaties = std::mem::take(&mut game.systems.diplomacy.treaties);
    for treaty in treaties {
        let active = treaty.until >= game.turn
            && game.players.get(treaty.from).is_some_and(|p| p.alive)
            && game.players.get(treaty.to).is_some_and(|p| p.alive);
        if active {
            let payment = treaty.terms.gold_per_turn;
            if payment > 0 {
                let p = game.players.get_mut(treaty.from).unwrap();
                // Debt is retained rather than silently dropping contractual installments.
                p.gold = p.gold.saturating_sub(payment);
                let p = game.players.get_mut(treaty.to).unwrap();
                p.gold = p.gold.saturating_add(payment);
            }
            if treaty.until > game.turn {
                game.systems.diplomacy.treaties.push(treaty);
            } else {
                events.push("Diplomatic agreement expired".into());
            }
        } else {
            events.push("Diplomatic agreement expired".into());
        }
    }
    for (&key, r) in &mut game.diplomacy.relations {
        r.friendship = game
            .systems
            .diplomacy
            .treaties
            .iter()
            .any(|t| Diplomacy::key(t.from, t.to) == key && t.terms.friendship);
        r.alliance = game
            .systems
            .diplomacy
            .treaties
            .iter()
            .any(|t| Diplomacy::key(t.from, t.to) == key && t.terms.alliance.is_some());
        if !r.at_war {
            r.grievances = r.grievances.saturating_sub(5).max(0);
        }
    }
    events
}
pub(super) fn align_city_state_wars(game: &mut Game) {
    let stale: Vec<_> = game
        .systems
        .diplomacy
        .aligned_wars
        .iter()
        .filter(|(key, suz)| {
            let a = PlayerId((**key >> 32) as u32);
            let b = PlayerId(**key as u32);
            let (cs, major) = if game
                .players
                .get(a)
                .is_some_and(|p| p.kind == PlayerKind::CityState)
            {
                (a, b)
            } else {
                (b, a)
            };
            suzerain(game, cs) != Some(**suz) || !crate::systems::is_at_war(game, **suz, major)
        })
        .map(|(&key, _)| key)
        .collect();
    for key in stale {
        game.systems.diplomacy.aligned_wars.remove(&key);
        if let Some(r) = game.diplomacy.relations.get_mut(&key) {
            r.at_war = false;
        }
    }
    let states: Vec<_> = game
        .players
        .iter()
        .filter(|(_, p)| p.kind == PlayerKind::CityState && p.alive)
        .map(|(id, _)| id)
        .collect();
    let majors: Vec<_> = game
        .players
        .iter()
        .filter(|(_, p)| p.kind == PlayerKind::Major && p.alive)
        .map(|(id, _)| id)
        .collect();
    for cs in states {
        if let Some(suz) = suzerain(game, cs) {
            for &major in &majors {
                if major == suz {
                    continue;
                }
                let war = crate::systems::is_at_war(game, suz, major);
                let old = crate::systems::is_at_war(game, cs, major);
                let key = Diplomacy::key(cs, major);
                if war && !old {
                    declare_war(game, cs, major, CasusBelli::Formal);
                    game.systems.diplomacy.aligned_wars.insert(key, suz);
                } else if !war && old && game.systems.diplomacy.aligned_wars.remove(&key).is_some()
                {
                    game.diplomacy.relation_mut(cs, major).at_war = false;
                }
            }
        }
    }
}
