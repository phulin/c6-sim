# Bilateral leader trade yields

This independent approximate public-rules profile evaluates leader contributions
for both route endpoints, using the abilities installed in the ruleset rather
than matching leader names. These are not original-game parity claims.

- Cleopatra: foreign routes ending in her cities give the origin +2 Food and
  destination +2 Gold. Existing catalog outgoing +4 Gold remains separate.
- Poundmaker: outgoing routes give the origin +1 Food per operational Camp or
  Pasture in the destination city's owned territory. Routes ending in his cities
  give that destination +1 Gold per such improvement, including domestic routes.
  Foreign routes from Poundmaker do **not** give the other civilization this Gold.
- Wilhelmina: foreign incoming routes give the destination +2 Culture; existing
  outgoing +2 Culture stays in the catalog without another outgoing trait grant.

The Poundmaker interpretation corrects the older task premise that a sender's
ability always funds both cities. The public Civilopedia explicitly distinguishes
outgoing Food to Poundmaker from incoming Gold to Poundmaker. A route from Cree
to Cleopatra combines Cree origin Food with Cleopatra's additional origin Food
and Egyptian recipient Gold. A domestic Cree route funds both its cities.

Origin contributions enter existing sender route percentage modifiers, including
Portugal's +50%; destination contributions are unscaled by sender modifiers.
Public descriptions do not establish all modifier interactions, improvement
ownership edge cases or pillage timing. This profile counts only nonpillaged
Camp/Pasture tiles owned by the destination owner within its city territory.
The destination's general city modifiers continue to apply through city income.
The existing independent foreign route passing-city +1 Gold remains separate.

Queries use live ownership and improvement state. Dead/missing/wrong-owner
traders, missing endpoints, lost origin ownership, war and trade embargoes pay no
income even before deferred cleanup. Normal cancellation, plunder and city
ownership callbacks remove route contracts. No new persisted state is needed.
Recipient income flows through existing city growth, treasury, border culture,
and civic research settlement. A combined leader definition composes naturally.

Unchosen-route previews omit hidden foreign destination improvements from these
trait estimates. Preview.yields_complete is false when potentially relevant
improvement facts were omitted, including remembered hidden improvements. This
flag covers these infrastructure traits, not every pre-existing preview mechanic.
Established route owners receive the actual live income aggregate: it is their
own economic fact even when the underlying foreign infrastructure is hidden.
Foreign observers continue to receive no private itinerary or yield view.
This does not claim to redesign every pre-existing route preview fact.

Public references (consulted 2026-11-11):

- [Poundmaker Civilopedia](https://www.civilopedia.net/en-US/rise-and-fall/civilizations/leader_poundmaker/)
- [Rise and Fall manual, Poundmaker](https://steamcdn-a.akamaihd.net/steam/apps/645402/manuals/CIV_VI_EXP_ONLINE_MANUAL_ENG.PDF)
- [Cleopatra wiki](https://civilization.fandom.com/wiki/Cleopatra_%28Civ6%29)
- [Wilhelmina Civilopedia](https://www.civilopedia.net/en-US/gathering-storm/civilizations/leader_wilhelmina/)
