# Per-game Future Era research

This independent simulator approximates Civilization VI: Gathering Storm from
public documentation. It does not reproduce the game's unpublished randomization
algorithm or claim original-game parity.

The [Gathering Storm manual](https://cdn.2kgames.com/manuals/civilization-vi/gathering_storm/2KGMKT_CIV6_Gathering_Storm_PC_Online_Manual_V7_US.pdf)
says that Future research prerequisites are chosen at game creation. The
[Future Era reference](https://civilization.fandom.com/wiki/Future_Era_%28Civ6%29)
lists six ordinary technologies (Advanced AI, Advanced Power Cells, Cybernetics,
Predictive Systems, Seasteads and Smart Materials), five ordinary civics
(Cultural Hegemony, Exodus Imperative, Global Warming Mitigation, Information
Warfare and Smart Power Doctrine), and final repeatable Future Tech/Civic.
Ordinary technologies cost 2200 or 2300 science and ordinary civics 3200 or 3300
culture. Offworld Mission costs 2500 science and is the sole prerequisite of
Future Tech, which costs 2600; Future Civic costs 3500 culture. Technology boosts
come from spies; ordinary Future civics have no ordinary Inspiration triggers.
Generic externally awarded boost credits retain the simulator's existing
permissive admission rules; whether native special-source Inspiration rewards
exclude these civics is not established here. No ordinary Future civic trigger
is installed.
These are standard-speed base amounts; simulator values use hundredths and the
existing world-era price adjustment still applies. Smart Materials shares the
ordinary technology cost range; it has no special fixed science price.

Public sources do not specify the sampling algorithm, probabilities, layer widths
or all allowed entry connections. The simulator makes these choices explicit:

- Ordinary research occupies two nonempty cost layers when at least two members
  are installed. A single installed member occupies the first layer.
- Starting from sorted stable keys, Fisher-Yates shuffles members, then a uniform
  split chooses the first layer's size from 1 through member-count minus 1.
- Each entry node draws a nonempty subset of configured earlier research.
  Stock technology anchors are Nanotechnology, Nuclear Fusion and Robotics;
  the stock civic anchor is Near Future Governance. These anchor choices and
  subset probabilities are simulator approximations, not documented native rules.
- Each second-layer node draws a nonempty subset of the first layer. Each
  candidate is independently selected with probability one half; if the subset
  is empty, one candidate is selected uniformly. Sorted prerequisites use AND
  semantics. Layer two adds 100 science/culture to each member's declared base.
- Offworld Mission draws a nonempty subset of the last ordinary technology layer;
  Future Tech then requires Offworld Mission alone. Future Civic draws a nonempty
  subset of the last ordinary civic layer. Earlier branches can remain optional.
  This exact shape/distribution is an approximation, including the two ordinary
  layers; random layouts vary both topology and membership positions.

The fixed outgoing Offworld Mission → Future Tech link is documented. Public
infoboxes omit the generated prerequisites of Offworld itself, which does not
prove Smart Materials can be bypassed. A [public player report](https://www.reddit.com/r/civ/comments/n8jwsg/)
claims a mandatory Smart Materials prerequisite plus random other technologies;
stronger corroboration was not found in the consulted manual, Civilopedia or wiki.
The current sampling profile permits bypass, so that vanilla constraint remains
unresolved rather than established by this implementation.

The final research remains an external-policy decision on every cycle; a funded
cycle clears its selection and preserves ordinary overflow for the next choice.
This feature retains the existing research completion effects rather than adding
new unlocks or silently choosing policy actions.

`Ruleset.future_layout` holds immutable declarations. `Game.research_layout`
holds each generated node's layer, base cost and prerequisites, shared by every
player. Generation consumes the existing gameplay stream after all prior setup
work, in technology-then-civic order; map/policy streams and preceding map,
start, NPC and first-activation generation are unaffected. Within a track draws
are shuffle, split, then predecessor subsets in shuffled-node order, then terminal
sequence order. Singleton subsets still perform their documented subset draws.
No host PRNG, query-time generation or mutable per-game ruleset is used.

The borrowed resolver supplies runtime eligibility, investment/completion, boosts,
legal commands and observation facts. Public `query::can_research` and
`query::research_cost` require Game and player identity. A hidden research cost
returns `None`; no definition-only or player-only compatibility fallback exists.
Lower-level research functions and Game itself expose authoritative state to
trusted hosts, and must not be handed to an external policy as an observation.

Identities, costs and positions stay hidden until all prerequisites are completed,
or the item is boosted or directly discovered. The
[shuffle-mode documentation](https://civilization.fandom.com/wiki/Tech_and_Civic_Shuffle_%28Civ6%29)
describes the analogous research/boost reveal boundary; applying that boundary
to Future layouts is this simulator's explicit interpretation. Observation puts
only revealed nodes in `domains.research_layout`; boosted nodes redact identities
of still-hidden predecessors. The view includes base/current/remaining costs,
revealed prerequisites, a hidden prerequisite count and availability. Legal
choices contain only immediately eligible research. Observing consumes no RNG.

Simulator snapshots persist actual generated facts and RNG. Loading requires the
layout field and validates membership, costs, layer ordering, closure and the
effective static/generated graph's acyclicity. Loading never regenerates facts
from the seed. Root coordinates schema/mechanics revisions for this incompatible
state/API change.

Custom rules opt into generation by explicit membership; an unrelated Future Era
definition retains its own prerequisites and cost. Generated member prices use
that definition's base plus the configured layer increment. Removing a definition
removes it from generation; a removed terminal is skipped, with remaining
terminals following the last ordinary layer. Empty ordinary membership connects
the first installed terminal to entry anchors. Disable a track's configuration to
use only its definitions. Configurations are bounded to 128 ordinary members,
8 terminals and 128 entry anchors; duplicate terminals, conflicting roles,
invalid prices, missing anchors and non-Future members are rejected. Other
content references to a removed definition must still be repaired by the custom
rules author; this feature does not silently delete dependent projects or units.

`tests/future_layout.rs` checks deterministic replay, variation of graph shapes,
public cost/terminal constraints, action selection and completion, boost prices,
repeaters, redaction/reveal, persisted continuation and corruption rejection,
custom definitions/removals, and setup RNG stream isolation. Those are simulator
regressions, not evidence of native parity.
