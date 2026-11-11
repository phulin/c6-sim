# Activation activity, recovery and ordinary fortification

This independent approximate simulator stores one authoritative `Unit.activity` enum (`Idle`, `Active`, `Attacked`). A rest-breaking action makes it active and removes existing ordinary fortification. Movement (including admitted attempts stopped by hidden blockers), attacks, pillage, construction/clearing/removal, promotions, upgrades, formation merges, air orders, trader travel and forced displacement/capture exhaustion count as activity. Successful repair alone, Skip and Fortify spend readiness without setting this fact. A repair after earlier activity cannot restore rest. Failed command validation changes neither activity nor RNG.

Movement allowance resets, escort readiness reconciliation and extra movement/attack grants do not set or clear activity. On incoming activation, normal and religious recovery inspect the previous activation's fact before readiness resets and explicitly reset to Idle afterward. Snapshot continuation preserves it; observation and validation are read-only. Active-healing capabilities, naval territory/ability restrictions, Cothon full healing and policy restrictions still apply separately. Religious Holy Site recovery requires Idle; existing Monastery/religious bonuses that allow movement still exclude Attacked. Carried aircraft following a moving carrier do not perform activity; forced evacuation and flying orders do. Active traders retain their travel state until their route releases them.

Ordinary Fortify requires the installed definition's explicit `can_fortify` permission, independent of movement allowance or combat stats. Stock land melee, ranged, anti-cavalry, recon and siege definitions receive permission; unique replacements inherit it. Mounted light/heavy cavalry, naval, air, Giant Death Robots, civilian, support and religious definitions do not. Mechanized Infantry remains eligible as infantry. Custom definitions can explicitly opt in or out. Ordinary defense rechecks the definition; Fort-like improvements continue to grant their independent automatic fortification, including to religious occupants.

Chosen timing profile: an idle Fortify order requests a stance but grants no immediate ordinary bonus. At the outgoing activation settlement an eligible, entirely inactive unit accrues one level, capped at two (+3/+6 defense). An active unit ordered to Fortify accrues nothing that activation and receives no ordinary rest healing; it can accrue next activation if it remains inactive. Taking damage alone does not break rest or the stance. This explicit simulator profile resolves differing public descriptions of first-turn timing; it is not a claim of native parity.

Public sources consulted:

- [Official Civilization VI manual](https://downloads.2kgames.com/civilization/vi/manuals/eu/CIV_VI_25TH_ONLINE_MANUAL_ENG.pdf), printed pp82–83: fortification increases over two turns; movement/attacks remove it; nonmilitary/mounted/naval/armored/air units use Sleep. [Text mirror](https://studylib.net/doc/28036658/civ-vi-25th-online-manual-eng). The stock profile treats siege as land ranged and armored as cavalry/GDR, preserving infantry eligibility. Religious ordinary fortification is excluded under the nonmilitary description; the independent improvement bonus remains available.
- [Rome Gathering Storm guide](https://steamcommunity.com/sharedfiles/filedetails/?id=2244514508), Aftermath: a Legion repairing before movement/combat also heals. The activity fact preserves this distinction without treating arbitrary unspent movement as proof of rest.
- [Civilopedia Fort](https://www.civilopedia.net/en-US/gathering-storm/improvements/improvement_fort/): independent automatic fortification; [Fort reference](https://civilization.fandom.com/wiki/Fort_%28Civ6%29) notes religious occupants receive that benefit.


Persistent [standing orders](unit-orders.md) are separate from this activity fact.
Wake and attention resumption do not grant readiness or break rest. An explicit
repair resumes policy attention while retaining its existing recovery and defense
semantics; merely transporting a carried aircraft changes neither fact.
