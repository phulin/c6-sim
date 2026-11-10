# Diplomacy, governors, city-states and loyalty

This standalone simulator implements approximate Civilization VI-inspired rules from public documentation. It has no original-engine dependency or parity claim. Public commands live in `diplomacy::Command`, nested under `SystemCommand::Diplomacy`. Call validation before mutation; the engine does this automatically. Immutable queries consume no RNG.

## Decisions and agreements

`Propose` names the recipient, each side's `Terms`, and a duration of 10–30 rounds. `Respond` explicitly accepts or rejects a pending proposal. Proposals expire after ten rounds; proposal submission reserves no assets. Acceptance rechecks both players' assets and the current diplomatic relationship. Only one pending proposal from a given proposer to a given recipient is permitted.

Terms support immediate gold and strategic stock transfers, directional open borders, gold installments, peace, friendship and typed research/cultural/economic/religious/military alliances. Gold uses hundredths. Luxury leases are unsupported. Installments begin at the next round boundary and include the expiry boundary: a ten-round deal has ten payments. Debt retains an unpaid obligation as a negative treasury rather than deleting installments. Open borders and treaty flags expire at their boundary. Alliance kinds identify agreements; their distinct experience/yield bonuses are not yet modeled. Alliance borders are mutual; a unilateral open-border grant is directional.

Peace requires ten elapsed rounds of war and imposes a ten-round peace lock. Independent city-states may explicitly accept peace and immediate reparations; an active suzerain war obligation prevents separate peace. Friendship prevents declarations and is required for alliance acceptance. Surprise war adds 150 aggregate grievances; formal war needs the declarer's denouncement to have existed for five rounds and adds 100. Denouncements last thirty rounds. Peaceful relationship grievances decay by five per round. Grievances are a symmetric aggregate in the existing canonical relationship record; separate victims' directed grievances and advanced casus belli are unsupported. War cancels pairwise agreements and international routes and expels Amani from an enemy city-state. Explicit city-state war alignment follows a unique suzerain; automatically aligned wars end when that obligation ends. Independent city-state wars remain distinct.

No acceptance, declaration, governor selection or quest assignment is selected by this rules module. A city-state policy may explicitly issue an uncompleted technology, district or trade-route quest with `IssueQuest`. Completion awards an envoy once. Generated representative legal actions do not exhaust arbitrary negotiated terms; callers can construct and validate custom offers.

## Governors

All seven identities can be appointed once per major player. Appointment and promotion cost one title; reassignment costs none. A city accepts one of that player's governors. Replacing another assigned governor requires explicitly unassigning it first. Victor establishes in three rounds; the others take five. Reassignment resets establishment and removes effects from the former city. Domestic governor loyalty starts immediately; other effects require establishment.

Implemented effects:

| Governor | Starting effect | Supported promotions |
|---|---|---|
| Victor | +5 city combat strength | Garrison Commander: +4 loyalty to other friendly cities within nine hexes |
| Amani | Counts as two envoys in a peaceful known city-state | Emissary: −2 rival-city loyalty within nine hexes |
| Moksha | +2 faith per modeled specialty district; doubled outgoing religious pressure | Grand Inquisitor: +10 religious strength in city; Laying on of Hands: friendly units in city territory heal fully each round |
| Magnus | +50% harvest production | Provision: trained settlers preserve population; Surplus Logistics: +20% city food |
| Liang | Trained builders gain one charge | Zoning Commissioner: +20% district production |
| Pingala | +15% science and culture | Researcher/Connoisseur: +1 science/culture per citizen |
| Reyna | Double cultural border growth; +3 gold from foreign routes ending in city | Forestry Management: +2 gold per unimproved featured tile; Harbormaster: doubled Commercial Hub/Harbor adjacency; Tax Collector: +2 gold per citizen |

Forestry Management does not add appeal. Surplus Logistics does not alter incoming trade-route food. Garrison Commander does not add unit combat strength. Grand Inquisitor does not implement inquisitor charge behavior. These are explicitly reduced promotion effects. Other promotions, Ibrahim, governor-specific district purchase mechanisms and establishment-time decay are unsupported and have no command variants. Religious hooks are exported for the religion system. Yield, production, training, harvesting and city combat hooks are integrated by the core.

## City-states

Canonical player envoys remain authoritative. Established Amani contributes two effective envoys without changing that count. Suzerainty requires at least three effective envoys and a unique maximum; ties have no suzerain. The typed city-state record names its identity and category. Generated city-states receive deterministic Geneva, Kumasi, Jerusalem, Kabul, Brussels or Zanzibar identities, covering all six categories. Known public identities map to scientific, cultural, religious, militaristic, industrial or trade categories. Unknown custom identities use an explicitly approximate trade category.

The reduced envoy model grants +2 relevant yields in the capital at one envoy (+4 gold for trade states), and again in cities with the relevant active district at three and six envoys. Industrial bonuses apply while producing buildings, districts or wonders; militaristic bonuses apply while producing units. This approximates historical envoy tiers and does not reproduce Gathering Storm's exact building-dependent bonuses. Geneva's peaceful suzerain science and Antananarivo's earned-great-person culture are modeled. Other unique suzerain bonuses, levying armies and city-state liberation are unsupported. Favor still uses the core's existing suzerain upkeep.

## Loyalty and ownership

Loyalty changes use a snapshot of nearby population pressure within nine hexes, weighted by remaining distance, with the city's own population doubled. The relative difference produces a pressure delta capped at ±20. Domestic governors add eight immediately. Ungarrisoned occupied cities lose five; Limitanei adds two with a garrison. The current capital adds one, stored amenity bonuses add up to ±6, and supported governor auras apply. Ages, religion, happiness categories and exact pressure algebra are not reconstructed. Low-loyalty yield and growth penalties are not yet modeled.

A major city at zero loyalty rebels to the persistent `FreeCities` actor through the core ownership-transfer helper. City, district and building identities survive; production, governor, worked-tile assignments and affected routes follow that helper's lifecycle. A former owner is marked eliminated only when both cities and units are empty. A Free City at zero loyalty creates a typed pending defection invitation for the strongest major population influence. `RespondDefection` accepts ownership or declines, restoring loyalty to 100; the rules never silently select the response. Invitations may be deferred. Free City army policy belongs to the NPC subsystem, not loyalty upkeep.

World Congress uses the separate `congress` domain; see its documentation for supported resolutions, votes and emergencies.

## Public references

- [Civilopedia: governors](https://www.civilopedia.net/en-US/gathering-storm/governors/intro/): identities, title costs, assignments and establishment.
- [Civilopedia: Magnus](https://www.civilopedia.net/en-US/gathering-storm/governors/governor_the_resource_manager/): governor specialization.
- [Civilopedia mirror: Connoisseur](https://civ6pedia.x0.com/GS/?l=en_US&p=GOVERNOR_PROMOTION_EDUCATOR_CONNOISSEUR): per-citizen culture.
- [Civilization Wiki: governors](https://civilization.fandom.com/wiki/Governor_(Civ6)): public governor overview and timing.

Values not described as an implemented public mechanic above are simulator approximations, not verified Civilization VI rules.

Additional public references: [City-state types](https://www.civilopedia.net/en-US/gathering-storm/concepts/citystates_2/) and [loyalty overview](https://civ6pedia.x0.com/General/?l=en_US&p=LOYALTY_1).
