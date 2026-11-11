# Alcázar automatic fortification

This independent, approximate simulator implements the public Alcázar description:
an occupying unit receives +4 defense and immediately gains two turns of
fortification. Public references:

- [Gathering Storm Civilopedia: Alcázar](https://www.civilopedia.net/en-US/gathering-storm/improvements/improvement_alcazar/)
- [Civilization Wiki: Alcázar](https://civilization.fandom.com/wiki/Alc%C3%A1zar_%28Civ6%29)

The existing military defense consumer supplies the +4 exactly once. The shared
fortification query now reads `ImprovementDef::automatic_fortification`; stock
Alcázar, Fort, Roman Fort, Pā and Great Wall definitions opt in. Custom definitions
can opt in or out, and a removed definition cannot confer automatic fortification.
This capability is independent of flat improvement defense. Missing fields in
older serialized custom rules default to false; reinstall stock rules to obtain
the stock capabilities.

Automatic fortification derives +6 from the current unpillaged improvement. It
does not change unit activity, standing orders, the ordinary fortified flag or
stored fortified turns. Ordinary fortification and this +6 use their maximum;
they do not add together. Movement onto an Alcázar grants the bonus immediately;
movement away or pillage removes it, and repair restores it. Construction still
requires the existing Granada ability, but current suzerainty and plot ownership
do not gate an already built improvement's defensive effect.

This preserves the simulator's existing fort convention for all occupying units,
including units lacking ordinary fortify capability and religious defenders.
Religious combat consumes the shared +6 fortification query; it continues to omit
the separate military-only +4 improvement-defense query. Existing fort terrain
and ownership behavior remains unchanged. These conventions are bounded simulator
behavior, not claims of native game parity or a complete fort subsystem.

`tests/alcazar_fortification.rs` checks real movement and repair, transient action
history, manual nonstacking, loss of suzerainty, plot owner changes, custom and
removed definitions, seeded military and religious combat, snapshot replay and RNG.
